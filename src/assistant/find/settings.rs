//! Where the assistant may search for images: nowhere until the user chooses.

use std::path::PathBuf;

use serde::{Deserialize, Serialize};

use crate::assistant::settings::Saved;

/// Where eframe keeps the settings.
const STORAGE_KEY: &str = "assistant_finding";

/// The space that images found may take, in MB.
pub const LIMITS_MB: std::ops::RangeInclusive<u32> = 100..=100_000;

/// What searches the web.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Web {
    #[default]
    None,
    /// The search of the assistant's provider.
    Assistant,
    Brave,
}

impl Web {
    const ALL: [Web; 3] = [Web::None, Web::Assistant, Web::Brave];

    /// The name it is saved under: never change one.
    fn id(self) -> &'static str {
        match self {
            Web::None => "none",
            Web::Assistant => "assistant",
            Web::Brave => "brave",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    #[serde(serialize_with = "web_id", deserialize_with = "known_web")]
    pub web: Web,
    /// The folders allowed, none inside another.
    pub folders: Vec<PathBuf>,
    /// The model may be sent small copies of the pictures in these folders.
    pub look: bool,
    pub limit_mb: u32,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            web: Web::None,
            folders: Vec::new(),
            look: false,
            limit_mb: 2048,
        }
    }
}

impl Settings {
    /// The settings saved by a previous session, or nothing to search.
    pub fn load(storage: Option<&dyn eframe::Storage>) -> Self {
        let saved = storage.and_then(|s| eframe::get_value(s, STORAGE_KEY));
        let mut settings: Self = saved.unwrap_or_default();
        settings.limit_mb = (settings.limit_mb).clamp(*LIMITS_MB.start(), *LIMITS_MB.end());
        settings
    }

    pub fn save(&self, storage: &mut dyn eframe::Storage) {
        let mut saved = self.clone();
        // One that can't be written as text would keep the others from being saved.
        saved.folders.retain(|folder| folder.to_str().is_some());
        eframe::set_value(storage, STORAGE_KEY, &saved);
    }

    /// Allows `folder`. One inside another is searched with it: only the outer one is kept. Links
    /// aren't followed: the disk may not answer, and the window waits.
    pub fn add_folder(&mut self, folder: PathBuf) {
        if (self.folders.iter()).any(|other| folder.starts_with(other)) {
            return;
        }
        self.folders.retain(|other| !other.starts_with(&folder));
        self.folders.push(folder);
    }
}

fn web_id<S: serde::Serializer>(web: &Web, serializer: S) -> Result<S::Ok, S::Error> {
    web.id().serialize(serializer)
}

/// One of a later version counts as none, and the other settings are read.
fn known_web<'de, D: serde::Deserializer<'de>>(deserializer: D) -> Result<Web, D::Error> {
    let id = Saved::deserialize(deserializer)?.text();
    let known = Web::ALL
        .into_iter()
        .find(|web| Some(web.id()) == id.as_deref());
    Ok(known.unwrap_or_default())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::assistant::testing::Memory;

    fn read(saved: &str) -> Settings {
        let mut storage = Memory::default();
        storage.0.insert(STORAGE_KEY.into(), saved.into());
        Settings::load(Some(&storage))
    }

    #[test]
    fn nothing_is_searched_until_chosen() {
        let settings = Settings::load(Some(&Memory::default()));
        assert_eq!(settings, Settings::default());
        assert!(settings.web == Web::None && settings.folders.is_empty() && !settings.look);
        assert_eq!(settings.limit_mb, 2048);
    }

    #[test]
    fn settings_survive_a_restart() {
        let settings = Settings {
            web: Web::Brave,
            folders: vec!["/photos/Été".into(), "/clip art".into()],
            look: true,
            limit_mb: 500,
        };
        let mut storage = Memory::default();
        settings.save(&mut storage);
        assert_eq!(Settings::load(Some(&storage)), settings);
        // What a later version saved, or a damaged value, loses nothing else.
        let read = read("(web:\"of-a-later-version\",folders:[\"/a\"],limit_mb:4)");
        assert_eq!((read.web, read.limit_mb), (Web::None, 100));
        assert_eq!(read.folders, [PathBuf::from("/a")]);
    }

    #[cfg(unix)]
    #[test]
    fn a_folder_that_isnt_text_doesnt_lose_the_others() {
        use std::os::unix::ffi::OsStringExt;
        let odd = std::ffi::OsString::from_vec(b"/caf\xe9".to_vec());
        let settings = Settings {
            folders: vec![odd.into(), "/a".into()],
            ..Settings::default()
        };
        let mut storage = Memory::default();
        settings.save(&mut storage);
        let read = Settings::load(Some(&storage));
        assert_eq!(read.folders, [PathBuf::from("/a")]);
    }

    #[cfg(unix)]
    #[test]
    fn adding_a_folder_doesnt_read_the_disk() {
        // On a drive that doesn't answer, following links would freeze the window.
        let dir = std::env::temp_dir().join(format!("artwork-add-folder-{}", std::process::id()));
        std::fs::create_dir_all(dir.join("real")).unwrap();
        std::os::unix::fs::symlink(dir.join("real"), dir.join("link")).unwrap();
        let mut settings = Settings::default();
        settings.add_folder(dir.join("real"));
        settings.add_folder(dir.join("link"));
        std::fs::remove_dir_all(&dir).ok();
        assert_eq!(settings.folders.len(), 2);
    }

    #[test]
    fn a_folder_inside_another_isnt_added_twice() {
        let mut settings = Settings::default();
        for folder in [
            "/photos/fish",
            "/photos/fish",
            "/photos/fish/koi",
            "/photos-old",
        ] {
            settings.add_folder(folder.into());
        }
        let both = ["/photos/fish", "/photos-old"].map(PathBuf::from);
        assert_eq!(settings.folders, both);
        settings.add_folder("/photos".into());
        let outer = ["/photos-old", "/photos"].map(PathBuf::from);
        assert_eq!(settings.folders, outer);
    }
}
