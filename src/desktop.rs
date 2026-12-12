//! Desktop integration of the AppImage on Linux. Wayland has no window icon that winit
//! can set: the desktop shows the icon of the `.desktop` file named after the window's
//! app id. A package installs one; an AppImage doesn't, so the app, started from one,
//! writes its own `.desktop` file and icon into the user's data folder
//! (`~/.local/share`), its `Exec` line set to the AppImage. Its menu entry then starts
//! the AppImage, where it was last started from.

use std::path::{Path, PathBuf};

use crate::APP_ID;

/// The `.desktop` file the packages install.
const DESKTOP: &str = include_str!("../assets/artwork-creator.desktop");

/// The icon the `.desktop` file names, in the icon theme's 256 px folder.
const ICON: &[u8] = include_bytes!("../assets/icon/png/artwork-creator-256.png");

/// The line that marks a `.desktop` file as written by the app: one without it (the
/// user's own) is left alone.
const MARKER: &str = "X-ArtworkCreator-AppImage=true";

/// Started from an AppImage (`$APPIMAGE` is its path), installs its `.desktop` file and
/// icon, unless a package already installed them. Errors are logged: the app runs
/// without them.
pub fn integrate_appimage() {
    let Some(appimage) = std::env::var_os("APPIMAGE").map(PathBuf::from) else {
        return;
    };
    let Some(data_home) = data_home() else {
        return;
    };
    if let Err(e) = integrate(&appimage, &data_home, &data_dirs()) {
        log::error!("cannot add the AppImage to the desktop's menus: {e}");
    }
}

/// `$XDG_DATA_HOME`, or `~/.local/share`.
fn data_home() -> Option<PathBuf> {
    std::env::var_os("XDG_DATA_HOME")
        .filter(|d| !d.is_empty())
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".local/share")))
}

/// `$XDG_DATA_DIRS`, where the packages install theirs.
fn data_dirs() -> Vec<PathBuf> {
    let dirs = std::env::var("XDG_DATA_DIRS")
        .ok()
        .filter(|d| !d.is_empty())
        .unwrap_or_else(|| "/usr/local/share:/usr/share".into());
    dirs.split(':')
        .filter(|d| !d.is_empty())
        .map(PathBuf::from)
        .collect()
}

/// Writes the `.desktop` file and the icon into `data_home` for `appimage`, unless one
/// of `data_dirs` has the app's `.desktop` file or `data_home` has one the app didn't
/// write. Files already as they should be are not written again.
fn integrate(appimage: &Path, data_home: &Path, data_dirs: &[PathBuf]) -> std::io::Result<()> {
    let name = format!("{APP_ID}.desktop");
    if data_dirs
        .iter()
        .any(|d| d.join("applications").join(&name).is_file())
    {
        return Ok(());
    }
    let desktop = data_home.join("applications").join(&name);
    if let Ok(old) = std::fs::read_to_string(&desktop)
        && !old.lines().any(|l| l == MARKER)
    {
        return Ok(());
    }
    let icon = data_home
        .join("icons/hicolor/256x256/apps")
        .join(format!("{APP_ID}.png"));
    write_if_changed(&icon, ICON)?;
    write_if_changed(&desktop, desktop_entry(appimage).as_bytes())
}

/// The `.desktop` file, its `Exec` line starting `appimage`.
fn desktop_entry(appimage: &Path) -> String {
    let mut entry = String::new();
    for line in DESKTOP.lines() {
        if let Some(args) = line.strip_prefix("Exec=") {
            let args = args.split_once(' ').map_or("", |(_, a)| a);
            entry.push_str(format!("Exec={} {args}", exec_quote(appimage)).trim_end());
        } else {
            entry.push_str(line);
        }
        entry.push('\n');
    }
    entry.push_str(MARKER);
    entry.push('\n');
    entry
}

/// `path` as the program of an `Exec` line: in double quotes, `"`, `` ` ``, `$` and `\`
/// escaped by a backslash, `%` doubled, then each backslash doubled again, the line
/// being a string value.
fn exec_quote(path: &Path) -> String {
    let mut quoted = String::from("\"");
    for c in path.to_string_lossy().chars() {
        match c {
            '"' | '`' | '$' => quoted.push_str(&format!("\\\\{c}")),
            '\\' => quoted.push_str("\\\\\\\\"),
            '%' => quoted.push_str("%%"),
            c => quoted.push(c),
        }
    }
    quoted.push('"');
    quoted
}

/// Writes `bytes` to `path`, its folders created, unless it holds them already.
fn write_if_changed(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    if std::fs::read(path).is_ok_and(|old| old == bytes) {
        return Ok(());
    }
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    std::fs::write(path, bytes)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "artwork-creator-desktop-{name}-{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        dir
    }

    fn desktop(home: &Path) -> PathBuf {
        home.join("applications/artwork-creator.desktop")
    }

    #[test]
    fn writes_the_desktop_file_and_icon() {
        let home = temp("writes");
        integrate(Path::new("/opt/Artwork Creator.AppImage"), &home, &[]).unwrap();
        let entry = std::fs::read_to_string(desktop(&home)).unwrap();
        assert!(entry.contains("\nExec=\"/opt/Artwork Creator.AppImage\" %f\n"));
        assert!(entry.contains("\nIcon=artwork-creator\n"));
        assert!(entry.contains("\nStartupWMClass=artwork-creator\n"));
        assert!(entry.ends_with(&format!("\n{MARKER}\n")));
        let icon = home.join("icons/hicolor/256x256/apps/artwork-creator.png");
        assert_eq!(std::fs::read(icon).unwrap(), ICON);
        // Moved: the entry follows it.
        integrate(Path::new("/tmp/a.AppImage"), &home, &[]).unwrap();
        let entry = std::fs::read_to_string(desktop(&home)).unwrap();
        assert!(entry.contains("\nExec=\"/tmp/a.AppImage\" %f\n"));
        let _ = std::fs::remove_dir_all(&home);
    }

    #[test]
    fn leaves_the_users_own_desktop_file() {
        let home = temp("own");
        std::fs::create_dir_all(home.join("applications")).unwrap();
        std::fs::write(desktop(&home), "[Desktop Entry]\nExec=mine\n").unwrap();
        integrate(Path::new("/opt/a.AppImage"), &home, &[]).unwrap();
        assert_eq!(
            std::fs::read_to_string(desktop(&home)).unwrap(),
            "[Desktop Entry]\nExec=mine\n"
        );
        assert!(!home.join("icons").exists());
        let _ = std::fs::remove_dir_all(&home);
    }

    #[test]
    fn leaves_it_to_an_installed_package() {
        let home = temp("package");
        let system = temp("system");
        std::fs::create_dir_all(system.join("applications")).unwrap();
        std::fs::write(desktop(&system), DESKTOP).unwrap();
        integrate(
            Path::new("/opt/a.AppImage"),
            &home,
            std::slice::from_ref(&system),
        )
        .unwrap();
        assert!(!home.exists());
        let _ = std::fs::remove_dir_all(&system);
    }

    #[test]
    fn quotes_the_exec_path() {
        assert_eq!(
            exec_quote(Path::new("/a b/$x\"%`\\.AppImage")),
            r#""/a b/\\$x\\"%%\\`\\\\.AppImage""#
        );
    }
}
