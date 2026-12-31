//! The providers' API keys: in the system's credential store or, where it can't be reached,
//! in a file only the user can read. They are written nowhere else.

use std::collections::BTreeMap;
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Mutex, PoisonError};

use crate::i18n::tr;

/// The keys' file, in the app's data folder.
const FILE: &str = "assistant-keys.json";

/// A provider's API key. It never shows in `Debug`, so it can't end up in a log.
#[derive(Clone)]
pub struct Key(String);

/// Where a key was stored.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Place {
    System,
    File,
}

/// What is known of a stored key, without the key.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Stored {
    pub place: Place,
    /// The only server it is for, if it was stored for one: see [`Store::set_for`].
    pub server: Option<String>,
}

/// What the keys' file holds, by provider.
#[derive(Default)]
struct KeyFile {
    keys: BTreeMap<String, String>,
    /// It couldn't be parsed.
    damaged: bool,
}

/// The system's credential store.
trait Vault: Send + Sync {
    /// An error when a key may be there but can't be read.
    fn get(&self, provider: &str) -> Result<Option<String>, String>;
    /// False when it couldn't be stored.
    fn set(&self, provider: &str, key: &str) -> bool;
    /// An error when a key may still be there.
    fn remove(&self, provider: &str) -> Result<(), String>;
}

/// Where keys are read and written: the system's store and, behind it, the file.
pub struct Store {
    /// None where only the file is used.
    system: Option<Box<dyn Vault>>,
    file: PathBuf,
    /// How many times each provider's key was set or removed.
    changes: Mutex<BTreeMap<String, u64>>,
}

impl Key {
    /// The key itself, to send to its provider.
    pub fn expose(&self) -> &str {
        &self.0
    }
}

impl std::fmt::Debug for Key {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        f.write_str("Key(..)")
    }
}

impl Store {
    /// The system's store, with a file in `data_dir` for where it can't be reached.
    pub fn system(data_dir: &Path) -> Store {
        Store {
            system: system_vault(),
            file: data_dir.join(FILE),
            changes: Mutex::default(),
        }
    }

    /// The provider's key, if one is stored; an error when there may be one that can't be
    /// read. It can wait for the user to unlock the system's store: don't call it on the UI
    /// thread.
    pub fn get(&self, provider: &str) -> Result<Option<Key>, String> {
        Ok(self.find(provider)?.map(|(key, _)| key))
    }

    /// The provider's key, if it was stored for this server. Like `get`, it can wait for the
    /// user.
    pub fn get_for(&self, provider: &str, server: &str) -> Result<Option<Key>, String> {
        let stored = self.get(provider)?;
        Ok(stored.and_then(|key| match key.0.split_once('\n') {
            Some((of, key)) if of == server => Some(Key(key.to_owned())),
            _ => None,
        }))
    }

    /// What is known of the provider's key, if one is stored. Like `get`, it can wait for the
    /// user.
    pub fn stored(&self, provider: &str) -> Result<Option<Stored>, String> {
        Ok(self.find(provider)?.map(|(key, place)| Stored {
            place,
            server: key.0.split_once('\n').map(|(server, _)| server.to_owned()),
        }))
    }

    /// Stores a key that is for `server` only, in one piece with it: one can't be read as the
    /// other's. It is then read by `get_for`. The rest is as for `set`.
    pub fn set_for(
        &self,
        provider: &str,
        server: &str,
        key: &str,
    ) -> Result<Option<Place>, String> {
        match key.trim() {
            "" => self.set(provider, ""),
            key => self.set(provider, &format!("{server}\n{key}")),
        }
    }

    /// How many times this app has set or removed the provider's key: another number than
    /// before says that a key read then may be an old one.
    pub fn changes(&self, provider: &str) -> u64 {
        let changes = self.changes.lock().unwrap_or_else(PoisonError::into_inner);
        changes.get(provider).copied().unwrap_or(0)
    }

    fn count_change(&self, provider: &str) {
        let mut changes = self.changes.lock().unwrap_or_else(PoisonError::into_inner);
        *changes.entry(provider.into()).or_default() += 1;
    }

    fn find(&self, provider: &str) -> Result<Option<(Key, Place)>, String> {
        // The file first: it only has a key the system's store couldn't take.
        let in_file = self
            .read()
            .map_err(|e| tr!("CANNOT_READ_FILE", path = self.file.display(), e = e))?
            .keys
            .remove(provider);
        Ok(match (in_file, &self.system) {
            (Some(key), _) => Some((Key(key), Place::File)),
            (None, Some(system)) => system.get(provider)?.map(|key| (Key(key), Place::System)),
            (None, None) => None,
        })
    }

    /// Stores the provider's key, without the spaces and line breaks pasted around it, and
    /// says where; an empty one removes it: then None. Like `get`, it can wait for the user.
    pub fn set(&self, provider: &str, key: &str) -> Result<Option<Place>, String> {
        let key = key.trim();
        if key.is_empty() {
            self.remove(provider)?;
            return Ok(None);
        }
        let place = self.store(provider, key);
        // Also after an error: the key may have changed all the same.
        self.count_change(provider);
        place.map(Some)
    }

    fn store(&self, provider: &str, key: &str) -> Result<Place, String> {
        if let Some(system) = &self.system
            && system.set(provider, key)
        {
            // An older key in the file would be read instead.
            self.write(provider, None)?;
            return Ok(Place::System);
        }
        self.write(provider, Some(key))?;
        Ok(Place::File)
    }

    /// Removes the provider's key from the file and the system's store. Like `get`, it can
    /// wait for the user.
    pub fn remove(&self, provider: &str) -> Result<(), String> {
        let removed = self
            .write(provider, None)
            .and_then(|()| match &self.system {
                Some(system) => system.remove(provider),
                None => Ok(()),
            });
        self.count_change(provider);
        removed
    }

    /// The file's keys; none without a file. A file that others can read is made the
    /// user's only.
    fn read(&self) -> std::io::Result<KeyFile> {
        let json = match fs::read(&self.file) {
            Ok(json) => json,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(KeyFile::default()),
            Err(e) => return Err(e),
        };
        #[cfg(unix)]
        tighten(&self.file);
        Ok(match serde_json::from_slice(&json) {
            Ok(keys) => KeyFile {
                keys,
                damaged: false,
            },
            // The parser's error isn't logged: it can quote a key.
            Err(_) => {
                log::warn!("{} is damaged", self.file.display());
                KeyFile {
                    damaged: true,
                    ..KeyFile::default()
                }
            }
        })
    }

    /// Sets or removes a key of the file, leaving the file alone when nothing changes. A
    /// damaged file is always written anew: it may still hold keys.
    fn write(&self, provider: &str, key: Option<&str>) -> Result<(), String> {
        // Nothing to remove, and nothing to create for it.
        if key.is_none() && !self.file.exists() && self.leftovers().is_empty() {
            return Ok(());
        }
        let failed =
            |e: std::io::Error| tr!("CANNOT_WRITE_FILE", path = self.file.display(), e = e);
        // One change at a time, among this process's threads and the other windows.
        static WRITING: Mutex<()> = Mutex::new(());
        let _writing = WRITING.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(dir) = self.file.parent() {
            fs::create_dir_all(dir).map_err(failed)?;
        }
        let _lock = self.lock_file().map_err(failed)?;
        // What a crash left behind can hold keys. No one else is writing now.
        for left in self.leftovers() {
            fs::remove_file(left).map_err(failed)?;
        }
        let mut file = self.read().map_err(failed)?;
        let old = match key {
            Some(key) => file.keys.insert(provider.into(), key.into()),
            None => file.keys.remove(provider),
        };
        if old.as_deref() == key && !file.damaged {
            return Ok(());
        }
        let json = serde_json::to_vec(&file.keys).map_err(|e| failed(e.into()))?;
        // A name of its own, so that no other writer can be at it.
        static COUNT: AtomicU64 = AtomicU64::new(0);
        let count = COUNT.fetch_add(1, Ordering::Relaxed);
        let tmp = self
            .file
            .with_extension(format!("{}-{count}.tmp", std::process::id()));
        write_private(&tmp, &json)
            .and_then(|()| fs::rename(&tmp, &self.file))
            .map_err(|e| {
                fs::remove_file(&tmp).ok();
                failed(e)
            })
    }

    /// Locked until dropped, so that two windows don't change the keys at once. Where the
    /// file system can't lock, the change is made all the same.
    fn lock_file(&self) -> std::io::Result<fs::File> {
        let mut options = fs::OpenOptions::new();
        options.write(true).create(true).truncate(false);
        #[cfg(unix)]
        std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
        let lock = options.open(self.file.with_extension("lock"))?;
        if let Err(e) = lock.lock() {
            log::warn!("cannot lock {}: {e}", self.file.display());
        }
        Ok(lock)
    }

    /// The temporary files of writes that didn't finish.
    fn leftovers(&self) -> Vec<PathBuf> {
        let (Some(dir), Some(stem)) = (self.file.parent(), self.file.file_stem()) else {
            return Vec::new();
        };
        let prefix = format!("{}.", stem.to_string_lossy());
        let entries = fs::read_dir(dir).into_iter().flatten().flatten();
        entries
            .map(|entry| entry.path())
            .filter(|path| {
                let name = path.file_name().unwrap_or_default().to_string_lossy();
                name.starts_with(&prefix) && name.ends_with(".tmp")
            })
            .collect()
    }
}

/// Takes away what others than the user may do with a file.
#[cfg(unix)]
fn tighten(path: &Path) {
    use std::os::unix::fs::PermissionsExt;
    let loose = fs::metadata(path).is_ok_and(|m| m.permissions().mode() & 0o077 != 0);
    if loose && let Err(e) = fs::set_permissions(path, fs::Permissions::from_mode(0o600)) {
        log::warn!("cannot restrict {}: {e}", path.display());
    }
}

/// Writes a new file that only the user can read, from its creation. On Windows the data
/// folder is already the user's only.
fn write_private(path: &Path, data: &[u8]) -> std::io::Result<()> {
    let mut options = fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    let mut file = options.open(path)?;
    file.write_all(data)?;
    file.sync_all()
}

/// The Secret Service on Linux, the Credential Manager on Windows.
#[cfg(any(target_os = "linux", windows))]
fn system_vault() -> Option<Box<dyn Vault>> {
    Some(Box::new(Keyring))
}

#[cfg(not(any(target_os = "linux", windows)))]
fn system_vault() -> Option<Box<dyn Vault>> {
    None
}

#[cfg(any(target_os = "linux", windows))]
struct Keyring;

#[cfg(any(target_os = "linux", windows))]
impl Keyring {
    fn entry(provider: &str) -> keyring::Result<keyring::Entry> {
        keyring::Entry::new(crate::APP_ID, provider)
    }
}

/// What reading from the system's store gave: a key, none, or an error when there may be
/// one that can't be read.
#[cfg(any(target_os = "linux", windows))]
fn key_read(result: keyring::Result<String>) -> Result<Option<String>, String> {
    match result {
        Ok(key) => Ok(Some(key)),
        Err(keyring::Error::NoEntry) => Ok(None),
        Err(e) if no_store(&e) => Ok(None),
        Err(e) => {
            // Its `Display` doesn't quote what was read.
            log::warn!("no key from the system's store: {e}");
            Err(tr!("ASSISTANT_KEY_STORE_UNREADABLE").to_string())
        }
    }
}

/// Whether a deletion left no key behind. Several matching entries are all deleted.
#[cfg(any(target_os = "linux", windows))]
fn key_removed(result: keyring::Result<()>) -> keyring::Result<()> {
    let gone = |result| match result {
        Err(keyring::Error::NoEntry) => Ok(()),
        Err(e) if no_store(&e) => Ok(()),
        result => result,
    };
    match result {
        Err(keyring::Error::Ambiguous(matches)) => {
            matches.iter().try_for_each(|m| gone(m.delete_credential()))
        }
        result => gone(result),
    }
}

/// Whether the computer has no store at all, so no key in it: on Linux, no session bus or
/// no Secret Service on it. Windows always has its Credential Manager.
#[cfg(any(target_os = "linux", windows))]
fn no_store(error: &keyring::Error) -> bool {
    let keyring::Error::PlatformFailure(cause) = error else {
        return false;
    };
    // keyring hides the Secret Service's error type: told apart by what it says.
    let cause = cause.to_string();
    cfg!(target_os = "linux")
        && (cause.contains("no secret service provider or dbus session found")
            || cause.contains("org.freedesktop.DBus.Error.ServiceUnknown"))
}

#[cfg(any(target_os = "linux", windows))]
impl Vault for Keyring {
    fn get(&self, provider: &str) -> Result<Option<String>, String> {
        key_read(Self::entry(provider).and_then(|e| e.get_password()))
    }

    fn set(&self, provider: &str, key: &str) -> bool {
        let set = Self::entry(provider).and_then(|e| e.set_password(key));
        if let Err(e) = &set {
            log::warn!("key not stored in the system's store: {e}");
        }
        set.is_ok()
    }

    fn remove(&self, provider: &str) -> Result<(), String> {
        key_removed(Self::entry(provider).and_then(|e| e.delete_credential()))
            .map_err(|e| tr!("ASSISTANT_KEY_NOT_REMOVED", e = e))
    }
}

#[cfg(test)]
impl Store {
    /// Only the file at `path`.
    pub fn file(path: PathBuf) -> Store {
        Store {
            system: None,
            file: path,
            changes: Mutex::default(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::{Arc, Mutex};

    fn temp_file(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("artwork-keys-{name}-{}", std::process::id()));
        fs::remove_dir_all(&dir).ok();
        dir.join(FILE)
    }

    /// A system store in memory, which can be made unreachable.
    #[derive(Clone, Default)]
    struct FakeStore {
        keys: Arc<Mutex<BTreeMap<String, String>>>,
        unreachable: Arc<Mutex<bool>>,
    }

    impl FakeStore {
        fn unreachable(&self, yes: bool) {
            *self.unreachable.lock().unwrap() = yes;
        }

        fn up(&self) -> bool {
            !*self.unreachable.lock().unwrap()
        }
    }

    impl Vault for FakeStore {
        fn get(&self, provider: &str) -> Result<Option<String>, String> {
            if !self.up() {
                return Err("locked".into());
            }
            Ok(self.keys.lock().unwrap().get(provider).cloned())
        }

        fn set(&self, provider: &str, key: &str) -> bool {
            if self.up() {
                let mut keys = self.keys.lock().unwrap();
                keys.insert(provider.into(), key.into());
            }
            self.up()
        }

        fn remove(&self, provider: &str) -> Result<(), String> {
            if !self.up() {
                return Err("locked".into());
            }
            self.keys.lock().unwrap().remove(provider);
            Ok(())
        }
    }

    fn read(store: &Store, provider: &str) -> Option<String> {
        store.get(provider).unwrap().map(|k| k.expose().to_string())
    }

    fn with_system(path: PathBuf) -> (Store, FakeStore) {
        let fake = FakeStore::default();
        let store = Store {
            system: Some(Box::new(fake.clone())),
            file: path,
            changes: Mutex::default(),
        };
        (store, fake)
    }

    /// A key file that can't be parsed, but still holds a key.
    fn damaged_file(name: &str) -> PathBuf {
        let path = temp_file(name);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(&path, "\"sk-1").unwrap();
        path
    }

    #[test]
    fn a_key_is_kept_trimmed() {
        let store = Store::file(temp_file("trimmed"));
        assert_eq!(store.set("claude", " sk-1\n"), Ok(Some(Place::File)));
        store.set("openai", "sk-2").unwrap();
        assert_eq!(read(&store, "claude").as_deref(), Some("sk-1"));
        store.set("claude", "  ").unwrap();
        assert_eq!(read(&store, "claude"), None);
        assert_eq!(read(&store, "openai").as_deref(), Some("sk-2"));
        store.remove("openai").unwrap();
        assert_eq!(read(&store, "openai"), None);
    }

    #[cfg(unix)]
    #[test]
    fn the_key_file_is_the_users_only() {
        use std::os::unix::fs::PermissionsExt;
        let path = temp_file("mode");
        let store = Store::file(path.clone());
        let mode = || fs::metadata(&path).unwrap().permissions().mode() & 0o777;
        store.set("claude", "sk-1").unwrap();
        assert_eq!(mode(), 0o600);
    }

    #[cfg(unix)]
    #[test]
    fn a_looser_key_file_is_tightened() {
        use std::os::unix::fs::PermissionsExt;
        let path = temp_file("looser");
        let store = Store::file(path.clone());
        let mode = || fs::metadata(&path).unwrap().permissions().mode() & 0o777;
        let loosen = || fs::set_permissions(&path, fs::Permissions::from_mode(0o644)).unwrap();
        store.set("claude", "sk-1").unwrap();
        loosen();
        assert_eq!(read(&store, "claude").as_deref(), Some("sk-1"));
        assert_eq!(mode(), 0o600);
        // A write that changes nothing.
        loosen();
        store.remove("openai").unwrap();
        assert_eq!(mode(), 0o600);
    }

    #[test]
    fn a_key_a_crash_left_in_a_temporary_file_goes_at_the_next_change() {
        let path = temp_file("leftover");
        let store = Store::file(path.clone());
        store.set("claude", "sk-1").unwrap();
        let left = path.with_extension("123-0.tmp");
        fs::write(&left, "sk-1").unwrap();
        store.remove("claude").unwrap();
        assert!(!left.exists());
    }

    #[test]
    fn writes_at_once_lose_no_key() {
        let path = temp_file("at-once");
        std::thread::scope(|scope| {
            for thread in 0..8 {
                let path = path.clone();
                scope.spawn(move || {
                    let store = Store::file(path);
                    for key in 0..10 {
                        store.set(&format!("p{thread}-{key}"), "sk").unwrap();
                    }
                });
            }
        });
        let store = Store::file(path);
        for thread in 0..8 {
            for key in 0..10 {
                let found = read(&store, &format!("p{thread}-{key}"));
                assert_eq!(found.as_deref(), Some("sk"), "p{thread}-{key}");
            }
        }
    }

    #[test]
    fn clearing_a_key_names_no_place() {
        let (store, _) = with_system(temp_file("cleared"));
        store.set("claude", "sk-1").unwrap();
        assert_eq!(store.set("claude", " "), Ok(None));
        assert_eq!(read(&store, "claude"), None);
        let store = Store::file(temp_file("cleared-file"));
        assert_eq!(store.set("claude", ""), Ok(None));
    }

    #[test]
    fn where_a_key_is_and_that_it_changed_are_known() {
        let (store, fake) = with_system(temp_file("place"));
        let place = || store.stored("claude").map(|s| s.map(|s| s.place));
        assert_eq!(place(), Ok(None));
        store.set("claude", "sk-1").unwrap();
        assert_eq!(place(), Ok(Some(Place::System)));
        fake.unreachable(true);
        store.set("claude", "sk-2").unwrap();
        assert_eq!(place(), Ok(Some(Place::File)));
        assert_eq!((store.changes("claude"), store.changes("openai")), (2, 0));
        // It may be gone from the file.
        store.remove("claude").unwrap_err();
        assert_eq!(store.changes("claude"), 3);
    }

    #[test]
    fn a_key_for_a_server_is_given_for_it_only() {
        let (store, _) = with_system(temp_file("server"));
        let get = |server: &str| {
            let key = store.get_for("other", server).unwrap();
            key.map(|key| key.expose().to_owned())
        };
        let server = || store.stored("other").unwrap().unwrap().server;
        store.set_for("other", "https://a", " sk-1\n").unwrap();
        assert_eq!(get("https://a").as_deref(), Some("sk-1"));
        assert_eq!((get("https://b"), get("")), (None, None));
        assert_eq!(server().as_deref(), Some("https://a"));
        // One stored for none is for no server.
        store.set("other", "sk-2").unwrap();
        assert_eq!((get("https://a"), get(""), server()), (None, None, None));
        assert_eq!(store.set_for("other", "https://a", " "), Ok(None));
        assert_eq!(store.stored("other"), Ok(None));
    }

    #[test]
    fn a_store_that_cant_be_read_is_not_a_missing_key() {
        let (store, fake) = with_system(temp_file("locked"));
        store.set("claude", "sk-1").unwrap();
        fake.unreachable(true);
        assert_eq!(store.get("claude").map(|_| ()), Err("locked".into()));
    }

    #[test]
    fn a_damaged_file_doesnt_outlive_remove_or_a_system_set() {
        let path = damaged_file("damaged-removed");
        Store::file(path.clone()).remove("claude").unwrap();
        assert!(!fs::read_to_string(&path).unwrap().contains("sk-"));

        let path = damaged_file("damaged-system");
        let (store, _) = with_system(path.clone());
        assert_eq!(store.set("claude", "sk-2"), Ok(Some(Place::System)));
        assert!(!fs::read_to_string(&path).unwrap().contains("sk-"));
    }

    #[test]
    fn a_key_never_shows_in_debug() {
        let store = Store::file(temp_file("debug"));
        store.set("claude", "sk-secret").unwrap();
        let key = store.get("claude").unwrap().unwrap();
        assert_eq!(format!("{key:?}"), "Key(..)");
    }

    #[test]
    fn a_damaged_key_file_is_written_anew() {
        let store = Store::file(damaged_file("damaged"));
        assert_eq!(read(&store, "claude"), None);
        store.set("claude", "sk-2").unwrap();
        assert_eq!(read(&store, "claude").as_deref(), Some("sk-2"));
    }

    #[test]
    fn the_file_takes_over_while_the_system_store_cant_be_reached() {
        let path = temp_file("fallback");
        let (store, fake) = with_system(path.clone());
        assert_eq!(store.set("claude", "sk-1"), Ok(Some(Place::System)));
        assert_eq!(read(&store, "claude").as_deref(), Some("sk-1"));
        assert!(!path.exists());

        fake.unreachable(true);
        assert_eq!(store.set("claude", "sk-2"), Ok(Some(Place::File)));
        assert_eq!(read(&store, "claude").as_deref(), Some("sk-2"));

        // Reachable again: the newer key in the file isn't hidden by the older one.
        fake.unreachable(false);
        assert_eq!(read(&store, "claude").as_deref(), Some("sk-2"));
        assert_eq!(store.set("claude", "sk-3"), Ok(Some(Place::System)));
        assert!(!fs::read_to_string(&path).unwrap().contains("sk-"));
        assert_eq!(read(&store, "claude").as_deref(), Some("sk-3"));

        // A key the store won't remove is said to be still there.
        fake.unreachable(true);
        assert!(store.remove("claude").is_err());
        fake.unreachable(false);
        store.remove("claude").unwrap();
        assert_eq!(read(&store, "claude"), None);
    }

    #[cfg(any(target_os = "linux", windows))]
    mod system_errors {
        use super::super::*;
        use keyring::Error;
        use keyring::mock::MockCredential;

        fn failure(text: &str) -> Error {
            Error::PlatformFailure(text.into())
        }

        fn locked() -> Error {
            Error::NoStorageAccess("locked".into())
        }

        /// A matching item whose deletion gives `error`, or works.
        fn item(error: Option<Error>) -> Box<keyring::Credential> {
            let item = MockCredential::default();
            keyring::credential::CredentialApi::set_password(&item, "sk").unwrap();
            if let Some(error) = error {
                item.set_error(error);
            }
            Box::new(item)
        }

        #[test]
        fn only_a_key_that_is_gone_counts_as_removed() {
            assert!(key_removed(Ok(())).is_ok());
            assert!(key_removed(Err(Error::NoEntry)).is_ok());
            assert!(key_removed(Err(locked())).is_err());
            assert!(key_removed(Err(failure("connection reset"))).is_err());
        }

        #[test]
        fn every_match_of_an_ambiguous_key_is_removed() {
            let ambiguous = |items| key_removed(Err(Error::Ambiguous(items)));
            assert!(ambiguous(vec![item(None), item(None)]).is_ok());
            assert!(ambiguous(vec![item(None), item(Some(locked()))]).is_err());
        }

        #[test]
        fn a_store_that_cant_be_read_is_an_error() {
            assert_eq!(key_read(Ok("sk".into())), Ok(Some("sk".into())));
            assert_eq!(key_read(Err(Error::NoEntry)), Ok(None));
            let message = key_read(Err(locked())).unwrap_err();
            assert_eq!(message, tr!("ASSISTANT_KEY_STORE_UNREADABLE").to_string());
            assert!(key_read(Err(failure("connection reset"))).is_err());
        }

        #[cfg(target_os = "linux")]
        #[test]
        fn without_a_secret_service_there_is_no_key_to_read_or_remove() {
            // As secret-service says it: no session bus, and a bus without the service.
            for text in [
                "no secret service provider or dbus session found",
                "zbus error: org.freedesktop.DBus.Error.ServiceUnknown: The name is not activatable",
            ] {
                assert_eq!(key_read(Err(failure(text))), Ok(None), "{text}");
                assert!(key_removed(Err(failure(text))).is_ok(), "{text}");
            }
        }
    }
}
