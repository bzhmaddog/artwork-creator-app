//! Looking for a new version of the project's template in the repository it comes from, in
//! the background, when the project is opened. The project is only told of it: see
//! `project_template` for what it can do with it.

use super::*;
use crate::document::RepositoryTemplate;
use crate::template::repository::{self, Repositories};
use crate::template::upload::published;

/// The key of the toast saying the project's template has a new version.
pub(super) const TOAST: &str = "template_version";

/// A new version of the project's template, downloaded but neither installed nor used.
#[derive(Clone, Debug)]
pub(super) struct Released {
    /// The version, as read from its files.
    pub entry: TemplateEntry,
    /// What the project would keep of it.
    pub copy: TemplateCopy,
    /// The user asked to review it: the popup shows. Until then, or put off, the Template
    /// panel has a note.
    pub review: bool,
}

/// The project's template, as looked for in the repositories.
struct Wanted {
    /// The name of its folder.
    id: String,
    vendor: Option<String>,
    name: String,
    version: Option<String>,
    /// Where the project recorded it comes from.
    repository: Option<RepositoryTemplate>,
}

/// What was found of it.
#[derive(Default)]
struct Found {
    /// The template of a repository it is, when the project hadn't recorded it.
    repository: Option<RepositoryTemplate>,
    released: Option<Released>,
}

/// The search going on, for the project's template of folder `id`.
pub(super) struct VersionJob {
    id: String,
    thread: JoinHandle<Found>,
}

/// Looks for `wanted` in the repositories at `urls`, those the user lists: nothing is read
/// from another one, whatever the project says. What can't be read is as if it had nothing new.
fn look(urls: &[String], wanted: &Wanted) -> Found {
    for url in urls {
        let from = published(url);
        if (wanted.repository.as_ref()).is_some_and(|r| r.url != from) {
            continue;
        }
        let index = match repository::fetch_or_saved(url) {
            Ok(index) => index,
            Err(e) => {
                log::warn!("template versions: {url}: {e}");
                continue;
            }
        };
        let entry = index.templates.iter().find(|t| match &wanted.repository {
            Some(r) => t.id == r.id,
            None => t.id == wanted.id && t.name == wanted.name && t.vendor == wanted.vendor,
        });
        let Some(entry) = entry else {
            continue;
        };
        let released = entry
            .newer_than(wanted.version.as_deref())
            .and_then(|version| {
                read(url, entry, version)
                    .map_err(|e| log::warn!("template versions: {}: {e}", entry.id))
                    .ok()
            });
        return Found {
            repository: (wanted.repository.is_none()).then(|| RepositoryTemplate {
                url: from,
                id: entry.id.clone(),
            }),
            released,
        };
    }
    Found::default()
}

/// Downloads `version` of `entry` and checks that a project can use it.
fn read(
    url: &str,
    entry: &repository::Entry,
    version: &repository::Version,
) -> Result<Released, String> {
    let imported = repository::download(url, entry, version)?;
    let copy = TemplateCopy::of_download(&imported)?;
    copy.check(&imported.id)?;
    let folder = copy.files.unpack(&imported.id)?;
    let entry =
        template::read_entry(&folder).ok_or_else(|| tr!("TEMPLATE_NOT_FOUND", id = imported.id))?;
    Ok(Released {
        entry,
        copy,
        review: false,
    })
}

impl ArtworkApp {
    /// Starts looking for a new version of the template of the project just opened, in the
    /// repositories the user lists. What was found for the one open before is forgotten.
    pub(super) fn look_for_template_version(&mut self) {
        self.forget_template_version();
        if self.online {
            self.look_for_template_version_in(|| Repositories::read().list());
        }
    }

    /// Forgets the version found, or being looked for, for the project open until now.
    pub(super) fn forget_template_version(&mut self) {
        self.released = None;
        self.version_job = None;
    }

    /// [`Self::look_for_template_version`] in the repositories `urls` gives, asked on the
    /// search's thread.
    pub(super) fn look_for_template_version_in(
        &mut self,
        urls: impl FnOnce() -> Vec<String> + Send + 'static,
    ) {
        let (Some(id), Some(entry), Some(copy)) = (
            self.doc.template.clone(),
            self.current_entry(),
            &self.doc.template_copy,
        ) else {
            return;
        };
        // One of the user's own, not a repository's.
        if copy.repository.is_none() && self.original_template().is_some() {
            return;
        }
        let wanted = Wanted {
            id: id.clone(),
            vendor: entry.vendor.clone(),
            name: entry.name.clone(),
            version: copy.version.clone(),
            repository: copy.repository.clone(),
        };
        let thread = std::thread::spawn(move || look(&urls(), &wanted));
        self.version_job = Some(VersionJob { id, thread });
    }

    /// Once the search is over: records which template of which repository the project's is,
    /// if it hadn't, and says that it has a new version.
    pub(super) fn template_version_found(&mut self, ctx: &egui::Context) {
        // The project is put aside while a template is edited, and the assistant's alone
        // while it works.
        if self.version_job.is_none() || self.editing.is_some() || self.assistant_running() {
            return;
        }
        let Some(job) = self.version_job.take_if(|job| job.thread.is_finished()) else {
            ctx.request_repaint_after(Duration::from_millis(500));
            return;
        };
        let found = job.thread.join().unwrap_or_default();
        if let Some(repository) = found.repository {
            // No change of the user's: neither a step to undo nor something to save.
            let record = |doc: &mut Document| {
                if doc.template.as_ref() == Some(&job.id)
                    && let Some(copy) = &mut doc.template_copy
                    && copy.repository.is_none()
                {
                    copy.repository = Some(repository.clone());
                }
            };
            record(&mut self.doc);
            self.history.amend(record);
        }
        self.released = found.released;
        let Some((OfferKind::Released, _)) = self.offer() else {
            return;
        };
        let (project, version) = self.template_versions();
        let name = (self.current_entry())
            .map(TemplateEntry::full_name)
            .unwrap_or_default();
        let toast = Toast::new(
            TOAST,
            Intent::Info,
            tr!("TEMPLATE_RELEASED_TITLE"),
            &tr!(
                "TEMPLATE_RELEASED_TOAST",
                name = name,
                version = version,
                project = project
            ),
        );
        self.toasts
            .push(toast.action(tr!("REVIEW_TEMPLATE_CHANGE")));
    }

    /// Opens the popup about the new version found.
    pub(super) fn review_template_version(&mut self) {
        if let Some(released) = &mut self.released {
            released.review = true;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::render::effects::repository::{listed, serve};

    /// A repository with the T16 at `version`, served on this machine: its index's address.
    fn repository_with(version: &str) -> String {
        let dir = std::env::temp_dir().join(format!(
            "artwork-released-{version}-{}-{:?}",
            std::process::id(),
            std::thread::current().id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        let folder = dir.join("cosmox-t16");
        let files = template::TemplateFiles::read(&crate::template::tests::t16()).unwrap();
        files.write_into(&folder).unwrap();
        let json = folder.join("template.json");
        let mut config: serde_json::Value =
            serde_json::from_slice(&std::fs::read(&json).unwrap()).unwrap();
        config["version"] = version.into();
        std::fs::write(&json, config.to_string()).unwrap();
        let entry = template::read_entry(&folder).unwrap();
        let zip = dir.join("t16.zip");
        template::archive::export(&entry, &zip).unwrap();
        let zip = std::fs::read(&zip).unwrap();
        std::fs::remove_dir_all(&dir).ok();
        let file = listed(String::new(), &zip);
        let index = serde_json::json!({
            "format": 1, "name": "Local",
            "templates": [{"id": "cosmox-t16", "name": entry.name, "vendor": entry.vendor,
                "latest": version,
                "versions": [{"version": version, "file":
                    {"url": "t16.zip", "sha256": file.sha256, "size": file.size}}]}]
        });
        let base = serve(vec![
            ("templates.json", index.to_string().into_bytes()),
            ("t16.zip", zip),
        ]);
        format!("{base}templates.json")
    }

    /// An app with a project just opened, whose copy of the T16 comes from `from`.
    fn app_with_project(from: Option<&str>) -> ArtworkApp {
        let mut app = ArtworkApp::for_tests();
        let mut copy = TemplateCopy::of(&crate::template::tests::t16()).unwrap();
        copy.repository = from.map(|url| RepositoryTemplate {
            url: url.into(),
            id: "cosmox-t16".into(),
        });
        app.doc.template = Some("cosmox-t16".into());
        app.doc.template_copy = Some(copy);
        app.load_template();
        app.history.reset(&app.doc);
        app.dirty = false;
        app
    }

    /// Looks for a new version in the repository at `url`, until it is over.
    fn search(app: &mut ArtworkApp, url: &str) {
        let url = url.to_owned();
        app.look_for_template_version_in(move || vec![url]);
        while app.version_job.is_some() {
            std::thread::sleep(Duration::from_millis(5));
            app.template_version_found(&egui::Context::default());
        }
        assert!(app.messages.is_empty(), "{:?}", app.messages);
    }

    fn is_released(app: &ArtworkApp) -> bool {
        matches!(app.offer(), Some((OfferKind::Released, _)))
    }

    #[test]
    fn a_new_version_is_told_then_kept_out_for_good() {
        let url = repository_with("99.0");
        let mut app = app_with_project(None);
        search(&mut app, &url);
        // Which template it is gets recorded, without a change to undo or save.
        let copy = app.doc.template_copy.as_ref().unwrap();
        assert_eq!(copy.repository.as_ref().unwrap().url, url);
        app.history.update(&app.doc, true);
        assert!(!app.is_modified() && !app.history.can_undo());
        // A toast and a note, the popup once asked for.
        assert!(is_released(&app) && app.toasts.is_up(TOAST));
        let ctx = egui::Context::default();
        let title = tr!("TEMPLATE_RELEASED_TITLE");
        let shown = |app: &mut ArtworkApp| {
            let texts = testing::settle(&ctx, |ctx| app.template_differs_modal(ctx));
            texts.iter().any(|(t, _)| t == title)
        };
        assert!(!shown(&mut app));
        app.review_template_version();
        assert!(shown(&mut app));
        let (_, fp) = app.offer().unwrap();
        app.template_choice(false, true, false, fp);
        assert!(app.offer().is_none());
        // Nor when the project is opened again.
        search(&mut app, &url);
        assert!(app.offer().is_none());
        // Another one still is.
        search(&mut app, &repository_with("99.1"));
        assert!(app.offer().is_none(), "not the repository it comes from");
    }

    #[test]
    fn a_new_version_used_replaces_the_project_s_until_undone() {
        let url = repository_with("99.0");
        let mut app = app_with_project(Some(&url));
        let before = app.copy_fingerprint();
        search(&mut app, &url);
        let (_, fp) = app.offer().unwrap();
        app.template_choice(true, false, false, fp.clone());
        assert!(app.comparing.is_some());
        assert_eq!(app.template_versions().1, "99.0");
        app.template_choice(false, false, true, fp);
        assert!(app.offer().is_none() && app.comparing.is_none());
        let version = |app: &ArtworkApp| app.current_entry().unwrap().version.clone();
        assert_eq!(version(&app).as_deref(), Some("99.0"));
        app.history.update(&app.doc, true);
        app.undo();
        assert_eq!(app.copy_fingerprint(), before);
        assert_ne!(version(&app).as_deref(), Some("99.0"));
    }

    #[test]
    fn nothing_is_told_without_a_later_version_or_from_another_repository() {
        let url = repository_with("0.1");
        let mut app = app_with_project(Some(&url));
        search(&mut app, &url);
        assert!(app.released.is_none() && !app.toasts.is_up(TOAST));
        let mut app = app_with_project(Some("https://example.com/templates.json"));
        search(&mut app, &repository_with("99.0"));
        assert!(app.released.is_none());
        // Out of reach: nothing is said.
        search(&mut app, "http://127.0.0.1:1/templates.json");
        assert!(app.released.is_none());
    }

    #[test]
    fn another_template_of_the_same_folder_name_is_not_taken_for_it() {
        let url = repository_with("99.0");
        let mut app = app_with_project(None);
        app.template_entry.as_mut().unwrap().vendor = Some("Another".into());
        search(&mut app, &url);
        assert!(app.released.is_none());
        let copy = app.doc.template_copy.as_ref().unwrap();
        assert_eq!(copy.repository, None);
    }

    #[test]
    fn a_version_found_for_a_project_is_forgotten_with_it() {
        let url = repository_with("99.0");
        let mut app = app_with_project(Some(&url));
        search(&mut app, &url);
        assert!(is_released(&app));
        app.look_for_template_version();
        assert!(app.offer().is_none() && app.version_job.is_none());
    }
}
