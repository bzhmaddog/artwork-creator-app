//! Opening a project: its file read and its images decoded on a thread of their own, with a
//! progress window when that takes a moment. The project open stays until then.

use super::*;
use crate::files::recovery::Orphan;
use std::collections::HashMap;

/// How long opening a project is waited for before its progress window shows: most open sooner,
/// at once then.
const QUICK: Duration = Duration::from_millis(100);
/// Share of the progress bar taken by reading the file; decoding its images takes the rest.
const READ_FILE_SHARE: f32 = 0.1;

/// The project being opened.
pub(super) struct ProjectLoad {
    job: LoadJob<ReadProject>,
    path: PathBuf,
    /// The copy left by a crash it is, when it is recovered.
    orphan: Option<Orphan>,
}

/// A project read by [read_project].
struct ReadProject {
    project: project::Loaded,
    /// The images the textures of its image layers are made of, by layer id.
    images: HashMap<u64, ColorImage>,
    /// The images it doesn't hold, or that can't be decoded.
    missing: Vec<String>,
}

/// The project at `path` with its images decoded: all but their textures, which only the UI
/// thread can make. Says how far it is in `progress`; `None` once canceled there.
fn read_project(path: &Path, progress: &export::Progress) -> Result<Option<ReadProject>, String> {
    progress.set(tr!("OPEN_PROJECT_STEP_FILE"), 0.0);
    let mut project = project::load(path)?;
    // Decoding an image takes about as long as its file is big.
    let size = |data: &Option<Arc<Vec<u8>>>| data.as_ref().map_or(0, |d| d.len());
    let mut total = 0;
    (project.doc).for_each_layer_mut(|l| total += if l.is_drawn() { 0 } else { size(&l.data) });
    project.doc.for_each_pattern_mut(|p| total += size(&p.data));
    let mut done = 0;
    let mut step = |bytes: usize| {
        let part = done as f32 / total.max(1) as f32;
        let fraction = READ_FILE_SHARE + (1.0 - READ_FILE_SHARE) * part;
        progress.set(tr!("OPEN_PROJECT_STEP_IMAGES"), fraction);
        done += bytes;
        !progress.is_canceled()
    };
    let (mut images, mut missing) = (HashMap::new(), Vec::new());
    project.doc.for_each_layer_mut(|layer| {
        if layer.is_drawn() || !step(size(&layer.data)) {
            return;
        }
        match ArtworkApp::decode_image(layer) {
            Ok(color) => {
                images.insert(layer.id, color);
            }
            Err(_) => {
                layer.broken = true;
                missing.push(layer.source.display().to_string());
            }
        }
    });
    // Pattern tiles; a missing one leaves its color or gradient.
    project.doc.for_each_pattern_mut(|p| {
        if step(size(&p.data)) && p.load().is_err() {
            missing.push(p.source.display().to_string());
        }
    });
    if progress.is_canceled() {
        return Ok(None);
    }
    progress.set(tr!("EXPORT_STEP_DONE"), 1.0);
    Ok(Some(ReadProject {
        project,
        images,
        missing,
    }))
}

impl ArtworkApp {
    /// Opens the project at `path`, in place of the one open once it is read. Missing images
    /// are reported and drawn crossed out.
    pub(super) fn open_project_path(&mut self, ctx: &egui::Context, path: PathBuf) {
        self.load_project(ctx, path, None);
    }

    /// Starts opening the project at `path`, the copy of `orphan` when it is recovered; it is
    /// open already if that was quick.
    pub(super) fn load_project(
        &mut self,
        ctx: &egui::Context,
        path: PathBuf,
        orphan: Option<Orphan>,
    ) {
        let read = path.clone();
        let job = LoadJob::start(
            tr!("OPEN_PROJECT_PROGRESS_TITLE"),
            tr!("OPEN_PROJECT_FAILED_UNEXPECTEDLY"),
            move |progress| read_project(&read, progress),
        );
        job.wait(QUICK);
        self.project_load = Some(ProjectLoad { job, path, orphan });
        self.poll_project_load(ctx);
    }

    /// Once the project being opened is read: it, in place of the one open. That one (or the
    /// start screen) stays when it couldn't be read or opening it was canceled.
    pub(super) fn poll_project_load(&mut self, ctx: &egui::Context) {
        let Some(load) = &mut self.project_load else {
            return;
        };
        let Some(loaded) = load.job.poll() else {
            ctx.request_repaint_after(Duration::from_millis(100));
            return;
        };
        let Some(load) = self.project_load.take() else {
            return;
        };
        match loaded {
            Loaded::Read(read) => self.project_read(ctx, *read, load.path, load.orphan),
            Loaded::Canceled => {}
            Loaded::Failed(e) => {
                // A file that can't be opened has no place in Open Recent.
                self.recent.remove(&load.path);
                self.messages.push(e);
            }
        }
    }

    /// The window shown while a project is opened (see [LoadJob::window]).
    pub(super) fn project_load_window(&self, ctx: &egui::Context) {
        if let Some(load) = &self.project_load {
            load.job.window(ctx);
        }
    }

    /// Puts the project read from `path` in place of the one open; as the project `orphan` was
    /// made from, with its changes unsaved, when it is recovered from that copy.
    fn project_read(
        &mut self,
        ctx: &egui::Context,
        read: ReadProject,
        path: PathBuf,
        orphan: Option<Orphan>,
    ) {
        let ReadProject {
            project: project::Loaded { doc, export, newer },
            mut images,
            missing,
        } = read;
        if let Some(version) = newer {
            self.messages
                .push(tr!("PROJECT_FROM_NEWER_APP", version = version));
        }
        self.new_conversation();
        self.doc = doc;
        self.no_project = false;
        // Its choices of what to export, with the app's print settings.
        self.export_settings = self.export_settings.with_choices_of(&export);
        self.saved_export = self.export_settings.clone();
        self.doc.for_each_layer_mut(|layer| {
            if let Some(color) = images.remove(&layer.id) {
                Self::set_image_texture(ctx, layer, color);
            }
        });
        if !missing.is_empty() {
            self.messages
                .push(tr!("IMAGES_NOT_LOADED", files = missing.join("\n")));
        }
        // Text and shapes are laid out now, so opening doesn't count as a change.
        shape::sync(ctx, &mut self.doc, true);
        text::sync(ctx, &mut self.doc, &self.fonts);
        let mut fonts = Vec::new();
        for leaf in self.doc.leaves() {
            if let Some(t) = leaf.layer.text.as_ref().filter(|_| leaf.layer.broken)
                && !fonts.contains(&t.family)
            {
                fonts.push(t.family.clone());
            }
        }
        if !fonts.is_empty() {
            self.messages
                .push(tr!("FONTS_NOT_INSTALLED", fonts = fonts.join("\n")));
        }
        self.update_plugin_versions();
        // Its own copy of its template, placed as that says.
        self.postponed_fingerprint = None;
        self.offered_version = None;
        self.load_template();
        self.look_for_template_version();
        self.selected = None;
        self.canvas.fit_pending = true;
        self.dirty = false;
        self.applied.clear();
        self.history.reset(&self.doc);
        let Some(orphan) = orphan else {
            self.recent.add(&path);
            self.last_saved = modified_time(&path);
            self.project_path = Some(path);
            return;
        };
        self.project_path = orphan.info.original.clone();
        self.last_saved = self.project_path.as_deref().and_then(modified_time);
        self.history.mark_unsaved();
        self.dirty = true;
        self.autosave
            .adopt(orphan, self.history.key(), &self.export_settings);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A project in `dir` with an image layer, another whose image can't be decoded, and a
    /// pattern-filled background.
    fn saved(dir: &Path) -> PathBuf {
        std::fs::create_dir_all(dir).unwrap();
        let mut png = std::io::Cursor::new(Vec::new());
        image::RgbaImage::from_pixel(40, 30, image::Rgba([200, 30, 30, 255]))
            .write_to(&mut png, image::ImageFormat::Png)
            .unwrap();
        let png = png.into_inner();
        let mut doc = Document::default();
        for (name, data) in [("good.png", png), ("bad.png", b"not an image".to_vec())] {
            let id = doc.alloc_id();
            let mut layer = Layer::new(id, name.to_owned(), name.into());
            layer.data = Some(Arc::new(data));
            layer.size_px = [40, 30];
            doc.layers.push(Node::Layer(Box::new(layer)));
        }
        let path = dir.join("p.artwork");
        project::save(&doc, &ExportSettings::default(), &path).unwrap();
        path
    }

    fn temp(name: &str) -> PathBuf {
        std::env::temp_dir().join(format!("artwork-{name}-{}", std::process::id()))
    }

    /// Being opened until it is canceled, as a big one.
    fn slow(path: &str) -> ProjectLoad {
        let job = LoadJob::start("Opening", "Stopped", |progress| {
            progress.set("Images", 0.4);
            while !progress.is_canceled() {
                std::thread::sleep(Duration::from_millis(2));
            }
            Ok(None)
        });
        // Its thread may take a moment to start.
        while job.progress().get().0 < 0.4 {
            std::thread::sleep(Duration::from_millis(1));
        }
        ProjectLoad {
            job,
            path: path.into(),
            orphan: None,
        }
    }

    #[test]
    fn a_project_opens_with_its_images_and_says_which_are_missing() {
        let ctx = egui::Context::default();
        let dir = temp("open");
        let path = saved(&dir);
        let progress = export::Progress::default();
        let read = read_project(&path, &progress).unwrap().unwrap();
        assert_eq!((read.images.len(), read.missing.len()), (1, 1));
        assert_eq!(progress.get().0, 1.0);
        // Canceled meanwhile: nothing.
        progress.cancel();
        assert!(read_project(&path, &progress).unwrap().is_none());

        let mut app = ArtworkApp::for_tests();
        app.open_project_now(&ctx, path.clone());
        std::fs::remove_dir_all(&dir).ok();
        let layers: Vec<(bool, bool)> = (app.doc.leaves().iter())
            .map(|l| (l.layer.texture.is_some(), l.layer.broken))
            .collect();
        assert_eq!(layers.len(), 2);
        assert!(layers.contains(&(true, false)) && layers.contains(&(false, true)));
        assert_eq!(app.messages.len(), 1, "{:?}", app.messages);
        assert_eq!(app.project_path, Some(path.clone()));
        assert!(!app.dirty && app.recent.paths().contains(&path));
    }

    #[test]
    fn nothing_changes_while_a_project_opens_and_canceling_keeps_the_one_open() {
        let ctx = egui::Context::default();
        let mut app = ArtworkApp::for_tests();
        app.add_shape(&ctx, ShapeKind::Ellipse);
        app.project_path = Some("mine.artwork".into());
        app.project_load = Some(slow("other.artwork"));
        let show = |app: &mut ArtworkApp, ctx: &egui::Context| {
            app.poll_project_load(ctx);
            app.project_load_window(ctx);
        };
        let texts = testing::settle(&ctx, |ctx| show(&mut app, ctx));
        assert!(texts.iter().any(|(t, _)| t == "Opening"), "{texts:?}");
        assert!(texts.iter().any(|(t, _)| t.contains("40%")), "{texts:?}");
        app.run_command(&ctx, Command::CloseProject);
        assert!(app.app_locked() && !app.no_project && app.confirm_leave.is_none());
        testing::click(&ctx, tr!("CANCEL"), |ctx| show(&mut app, ctx));
        app.wait_for_project(&ctx);
        assert!(app.messages.is_empty() && !app.app_locked());
        assert_eq!(app.doc.layers.len(), 1);
        assert_eq!(app.project_path, Some("mine.artwork".into()));
    }

    #[test]
    fn a_copy_left_by_a_crash_opens_as_its_project_unsaved() {
        let ctx = egui::Context::default();
        let root = temp("recover");
        let dir = root.join("crashed");
        let path = saved(&dir);
        std::fs::rename(&path, dir.join("project.artwork")).unwrap();
        let info = crate::files::recovery::Info {
            original: Some("/projects/mine.artwork".into()),
            name: "mine".into(),
            saved_at: 1,
        };
        let json = serde_json::to_vec(&info).unwrap();
        std::fs::write(dir.join("info.json"), json).unwrap();
        std::fs::write(dir.join("lock"), b"").unwrap();
        let mut app = ArtworkApp::for_tests();
        app.orphans = crate::files::recovery::orphans(&root);
        assert_eq!(app.orphans.len(), 1);
        app.recover(&ctx);
        app.wait_for_project(&ctx);
        assert_eq!(app.doc.leaves().len(), 2);
        assert_eq!(app.project_path, Some("/projects/mine.artwork".into()));
        assert!(app.dirty && app.orphans.is_empty());
        assert!(app.recent.paths().is_empty(), "the copy isn't listed");
        drop(app);
        std::fs::remove_dir_all(&root).ok();
    }

    /// Draws the window shown while a project opens, to look at it:
    /// `PROJECT_LOAD=out.png cargo test project_load_preview -- --ignored`.
    #[test]
    #[ignore]
    fn project_load_preview() {
        let Ok(path) = std::env::var("PROJECT_LOAD") else {
            return;
        };
        let mut load = slow("other.artwork");
        load.job = LoadJob::start(tr!("OPEN_PROJECT_PROGRESS_TITLE"), "", |progress| {
            progress.set(tr!("OPEN_PROJECT_STEP_IMAGES"), 0.4);
            while !progress.is_canceled() {
                std::thread::sleep(Duration::from_millis(2));
            }
            Ok(None)
        });
        std::thread::sleep(Duration::from_millis(100));
        crate::ui::preview::render(&path, egui::vec2(460.0, 200.0), |ui| {
            load.job.window(ui.ctx());
        });
    }

    /// Times the parts of opening a project of large images:
    /// `cargo test --release project_load_time -- --ignored --nocapture`.
    #[test]
    #[ignore]
    fn project_load_time() {
        let ctx = egui::Context::default();
        let dir = temp("time");
        std::fs::create_dir_all(&dir).unwrap();
        let mut doc = Document::default();
        for k in 0..6u32 {
            let noise = |x: u32, y: u32| (x.wrapping_mul(31) ^ y.wrapping_mul(17 + k)) as u8;
            let img = image::RgbaImage::from_fn(6000, 4000, |x, y| {
                image::Rgba([noise(x, y), noise(y, x), noise(x + y, x), 255])
            });
            let mut png = std::io::Cursor::new(Vec::new());
            img.write_to(&mut png, image::ImageFormat::Png).unwrap();
            let id = doc.alloc_id();
            let mut layer = Layer::new(id, format!("{k}"), format!("{k}.png").into());
            layer.data = Some(Arc::new(png.into_inner()));
            layer.size_px = [6000, 4000];
            doc.layers.push(Node::Layer(Box::new(layer)));
        }
        let path = dir.join("p.artwork");
        project::save(&doc, &ExportSettings::default(), &path).unwrap();
        let start = Instant::now();
        let read = read_project(&path, &export::Progress::default())
            .unwrap()
            .unwrap();
        eprintln!("in the background: {:?}", start.elapsed());
        let start = Instant::now();
        ArtworkApp::for_tests().project_read(&ctx, read, path, None);
        eprintln!("on the UI thread: {:?}", start.elapsed());
        std::fs::remove_dir_all(&dir).ok();
    }
}
