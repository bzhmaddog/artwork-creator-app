//! The app's scratch folder: where it writes files it needs for a moment (a template
//! unpacked to be read, an archive checked before it is installed, a PDF to print).
//!
//! The system's temporary folder is shared by every user on Linux (`/tmp`): a folder
//! there under a name known in advance could be made first by another user, or be a link
//! they made to a folder of ours, and what the app writes or reads there would be theirs
//! to choose. So the app makes one folder of its own there per run, under a random name,
//! made new (never one that was there already) and readable by its user only; the names
//! inside it may then be known in advance. It is removed when the app closes (see
//! [`remove`]).

use std::path::{Path, PathBuf};
use std::sync::OnceLock;

use crate::i18n::tr;

/// How many names are tried before giving up: another one taken is unlikely already.
const TRIES: usize = 16;

static DIR: OnceLock<Result<PathBuf, String>> = OnceLock::new();

/// The scratch folder of this run, made the first time it is asked for.
pub fn dir() -> Result<&'static Path, String> {
    DIR.get_or_init(|| make_private(&std::env::temp_dir(), "artwork-creator"))
        .as_deref()
        .map_err(Clone::clone)
}

/// Removes the scratch folder with all it holds, if it was made.
pub fn remove() {
    if let Some(Ok(dir)) = DIR.get() {
        let _ = std::fs::remove_dir_all(dir);
    }
}

/// Makes a new folder in `parent` named `<prefix>-<random>`, readable and writable by
/// this user only (on Unix; Windows gives each user a temporary folder of their own).
/// Never one already there: a folder, file or link at that name makes it try another.
fn make_private(parent: &Path, prefix: &str) -> Result<PathBuf, String> {
    #[cfg(unix)]
    let builder = {
        use std::os::unix::fs::DirBuilderExt;
        let mut builder = std::fs::DirBuilder::new();
        builder.mode(0o700);
        builder
    };
    #[cfg(not(unix))]
    let builder = std::fs::DirBuilder::new();
    let mut error = None;
    for _ in 0..TRIES {
        let dir = parent.join(format!("{prefix}-{:016x}", random()));
        // Not recursive: it fails if anything is at that name, a link included.
        match builder.create(&dir) {
            Ok(()) => return Ok(dir),
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {
                error = Some(tr!("CANNOT_WRITE_FILE", path = dir.display(), e = e));
            }
            Err(e) => return Err(tr!("CANNOT_WRITE_FILE", path = dir.display(), e = e)),
        }
    }
    Err(error.unwrap_or_default())
}

/// A number no one can tell in advance: the standard library's hash keys are random for
/// each process (and differ from one call to the next), mixed with the time and process.
pub(crate) fn random() -> u64 {
    use std::hash::{BuildHasher, Hasher};
    let mut h = std::collections::hash_map::RandomState::new().build_hasher();
    h.write_u32(std::process::id());
    if let Ok(t) = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH) {
        h.write_u128(t.as_nanos());
    }
    h.finish()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parent(name: &str) -> PathBuf {
        let dir =
            std::env::temp_dir().join(format!("artwork-scratch-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn each_folder_is_new_and_named_unlike_the_others() {
        let parent = parent("new");
        let a = make_private(&parent, "x").unwrap();
        let b = make_private(&parent, "x").unwrap();
        assert_ne!(a, b);
        assert!(a.is_dir() && b.is_dir());
        assert_eq!(a.parent(), Some(parent.as_path()));
        std::fs::remove_dir_all(&parent).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn the_folder_is_its_user_s_only() {
        use std::os::unix::fs::PermissionsExt;
        let parent = parent("private");
        let dir = make_private(&parent, "x").unwrap();
        let mode = std::fs::metadata(&dir).unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o700);
        std::fs::remove_dir_all(&parent).unwrap();
    }

    #[test]
    fn a_parent_that_isnt_there_is_an_error() {
        let parent = parent("missing").join("not here");
        assert!(make_private(&parent, "x").is_err());
        let _ = std::fs::remove_dir_all(parent.parent().unwrap());
    }

    #[test]
    fn the_scratch_folder_is_the_same_for_the_whole_run() {
        let a = dir().unwrap();
        assert!(a.is_dir());
        assert_eq!(dir().unwrap(), a);
    }
}
