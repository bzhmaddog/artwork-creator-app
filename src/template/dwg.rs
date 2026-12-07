//! DWG drawings (AutoCAD's own format), read through a converter installed apart from
//! the app: LibreDWG's `dwg2dxf` or the ODA File Converter. The app doesn't ship one: the
//! file dialogs offer DWG files only when one is found (see [find]), or was chosen in
//! Preferences. The app doesn't read DWG itself: the converter turns the file into a DXF,
//! which is then read as any DXF.
//!
//! The DXF is written to the `dwg` folder of the cache, named by the SHA-256 of the DWG,
//! [CONVERSION] and the converter (so a file converted once by a converter isn't converted
//! again by it, while the other converter makes a DXF of its own) and by the DWG's own
//! name (the dialogs show the DWG's: see [converted_from]). Its OBJECTS and
//! THUMBNAILIMAGE sections are left out (see [DROPPED_SECTIONS]).
//!
//! The conversion runs on a thread of the caller's, the app showing a progress window
//! meanwhile: its Cancel, or [TIME_LIMIT], stops the converter.

use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use crate::export::Progress;
use crate::i18n::tr;

/// The extension of a DWG file.
pub const EXTENSION: &str = "dwg";
/// Largest file converted: a panel's drawing is a few shapes.
const MAX_FILE_BYTES: u64 = 32 * 1024 * 1024;
/// Longest a converter may run: a panel's drawing converts in seconds, so one still
/// running then has hung (the ODA File Converter, a Qt program, can stall without a
/// display), and is stopped.
const TIME_LIMIT: Duration = Duration::from_secs(120);
/// The DXF version the ODA File Converter writes (LibreDWG's keeps the DWG's).
const ODA_VERSION: &str = "ACAD2018";
/// How the DXF is made from the DWG: part of its name in the cache, raised when that
/// changes so that the DWGs converted before are converted again.
const CONVERSION: &str = "3";
/// The sections of the converted DXF left out. Nothing in them is read (the shapes are
/// in ENTITIES and BLOCKS), and the `dxf` crate fails on what LibreDWG writes there: the
/// visual styles' fields in OBJECTS, the preview bitmap in THUMBNAILIMAGE.
const DROPPED_SECTIONS: &[&[u8]] = &[b"OBJECTS", b"THUMBNAILIMAGE"];

/// A converter found on this computer.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Converter {
    /// LibreDWG's `dwg2dxf`.
    LibreDwg(PathBuf),
    /// The ODA File Converter.
    Oda(PathBuf),
}

impl Converter {
    /// Where the program is.
    pub fn path(&self) -> &Path {
        match self {
            Converter::LibreDwg(p) | Converter::Oda(p) => p,
        }
    }

    /// What it is, in the name of the DXFs it makes in the cache and in the preferences
    /// (see [set_preferred]); stays the same across versions.
    pub fn id(&self) -> &'static str {
        match self {
            Converter::LibreDwg(_) => "libredwg",
            Converter::Oda(_) => "oda",
        }
    }

    /// Its name, as Preferences shows it.
    pub fn name(&self) -> &'static str {
        match self {
            Converter::LibreDwg(_) => "LibreDWG dwg2dxf",
            Converter::Oda(_) => "ODA File Converter",
        }
    }
}

/// The converter the user chose in Preferences, if any: used before the ones [find]
/// looks for. Set at startup from the saved preferences, and when it is changed.
static CHOSEN: std::sync::RwLock<Option<PathBuf>> = std::sync::RwLock::new(None);

/// The kind of converter preferred in Preferences (a [Converter::id]), if any: first of
/// those found (see [all_installed]).
static PREFERRED: std::sync::RwLock<Option<String>> = std::sync::RwLock::new(None);

/// Sets the kind of converter preferred, by its [Converter::id] (`None`: dwg2dxf first).
pub fn set_preferred(id: Option<String>) {
    *PREFERRED.write().unwrap_or_else(|e| e.into_inner()) = id;
}

/// The kind of converter preferred in Preferences, if any.
pub fn preferred() -> Option<String> {
    PREFERRED.read().unwrap_or_else(|e| e.into_inner()).clone()
}

/// `all` with the converter of kind `preferred` first, the others in their order.
fn preferred_first(mut all: Vec<Converter>, preferred: Option<&str>) -> Vec<Converter> {
    all.sort_by_key(|c| Some(c.id()) != preferred);
    all
}

/// Sets the converter chosen in Preferences (`None`: find one, see [find]).
pub fn set_chosen(path: Option<PathBuf>) {
    *CHOSEN.write().unwrap_or_else(|e| e.into_inner()) = path;
}

/// The converter chosen in Preferences, if any, whether or not it is still there.
pub fn chosen() -> Option<PathBuf> {
    CHOSEN.read().unwrap_or_else(|e| e.into_inner()).clone()
}

/// The converter the program at `path` is, told by its name (`dwg2dxf` or
/// `ODAFileConverter`, any case, with any suffix such as `.exe`); `None` for any other
/// program, or when there is no file there. On macOS, the ODA File Converter's app bundle
/// stands for the program inside it.
pub fn converter_at(path: &Path) -> Option<Converter> {
    let name = path.file_stem()?.to_string_lossy().to_ascii_lowercase();
    let program = if path.is_dir() {
        // An app bundle: `ODAFileConverter.app/Contents/MacOS/ODAFileConverter`.
        path.join("Contents").join("MacOS").join(path.file_stem()?)
    } else {
        path.to_path_buf()
    };
    if !program.is_file() {
        return None;
    }
    if name.starts_with("dwg2dxf") {
        Some(Converter::LibreDwg(program))
    } else if name.starts_with("odafileconverter") {
        Some(Converter::Oda(program))
    } else {
        None
    }
}

/// Whether `path` is a DWG file, by its extension.
pub fn is_dwg(path: &Path) -> bool {
    path.extension()
        .is_some_and(|x| x.eq_ignore_ascii_case(EXTENSION))
}

/// The DXF the DWG at `path` converts to with `converter` (else the one [find] finds),
/// see the module's doc: converted now unless it was before by that converter, saying so
/// in `progress` and stopped when it is canceled (the result is then of no use). Fails
/// when no converter is installed, or it can't convert the file.
pub fn to_dxf(
    path: &Path,
    progress: &Progress,
    converter: Option<Converter>,
) -> Result<PathBuf, String> {
    to_dxf_with(path, progress, || converter.or_else(find))
}

/// Where the DXF `converter` makes of the DWG at `path` is kept in the cache (see the
/// module's doc), whether or not it is there yet.
fn dxf_path(path: &Path, converter: &Converter) -> Result<PathBuf, String> {
    let cannot_open =
        |e: &dyn std::fmt::Display| tr!("CANNOT_OPEN_FILE", path = path.display(), e = e);
    let size = std::fs::metadata(path).map_err(|e| cannot_open(&e))?.len();
    if size > MAX_FILE_BYTES {
        return Err(cannot_open(&"too large"));
    }
    let bytes = std::fs::read(path).map_err(|e| cannot_open(&e))?;
    let dir = crate::cache_dir()
        .ok_or_else(|| cannot_open(&"no cache folder"))?
        .join("dwg")
        .join(hash(&cache_key(&bytes, converter)));
    let stem = path.file_stem().unwrap_or_else(|| "drawing".as_ref());
    // Its name and `.dxf`: `with_extension` would cut a name holding a dot.
    Ok(dir.join(format!("{}.dxf", stem.to_string_lossy())))
}

/// What the name of the DXF `converter` makes of the DWG `bytes` is the hash of.
fn cache_key(bytes: &[u8], converter: &Converter) -> Vec<u8> {
    [bytes, CONVERSION.as_bytes(), converter.id().as_bytes()].concat()
}

/// As [to_dxf], converted with the converter `find` returns.
fn to_dxf_with(
    path: &Path,
    progress: &Progress,
    find: impl FnOnce() -> Option<Converter>,
) -> Result<PathBuf, String> {
    progress.set(tr!("DWG_CONVERTING"), 0.0);
    let Some(converter) = find() else {
        // No converter: a DXF either one made before still opens.
        return converted_before(path).ok_or_else(|| tr!("DWG_CONVERTER_MISSING").to_string());
    };
    let dxf = dxf_path(path, &converter)?;
    if dxf.is_file() {
        return Ok(dxf);
    }
    convert(&converter, path, &dxf, progress, TIME_LIMIT).map_err(|e| {
        let file = path.file_name().unwrap_or_default().to_string_lossy();
        tr!("DWG_NOT_CONVERTED", file = file, e = e)
    })?;
    Ok(dxf)
}

/// The DXF that a converter of either kind made of the DWG at `path` before, if one is
/// in the cache (dwg2dxf's first).
fn converted_before(path: &Path) -> Option<PathBuf> {
    let kinds = [
        Converter::LibreDwg(PathBuf::new()),
        Converter::Oda(PathBuf::new()),
    ];
    kinds
        .iter()
        .filter_map(|c| dxf_path(path, c).ok())
        .find(|dxf| dxf.is_file())
}

/// For a DXF that [to_dxf] made (in the cache's `dwg` folder), the name of the DWG it was
/// made from: its own, `.dwg` in place of `.dxf`. None for any other file.
pub fn converted_from(dxf: &Path) -> Option<String> {
    let folder = crate::cache_dir()?.join("dwg");
    if dxf.parent()?.parent()? != folder {
        return None;
    }
    let stem = dxf.file_stem()?.to_string_lossy();
    Some(format!("{stem}.{EXTENSION}"))
}

/// The SHA-256 of `bytes`, in hexadecimal.
fn hash(bytes: &[u8]) -> String {
    use sha2::{Digest, Sha256};
    Sha256::digest(bytes)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

/// The converter to use: the one chosen in Preferences (see [set_chosen]) while it is
/// there, else the one [find_installed] finds. The file dialogs offer DWG files only when
/// there is one.
pub fn find() -> Option<Converter> {
    find_with(chosen().as_deref(), find_installed)
}

/// As [find], with `chosen` as the converter chosen and `installed` looking for one.
fn find_with(
    chosen: Option<&Path>,
    installed: impl FnOnce() -> Option<Converter>,
) -> Option<Converter> {
    chosen.and_then(converter_at).or_else(installed)
}

/// The converter installed on this computer: the first of [all_installed].
pub fn find_installed() -> Option<Converter> {
    all_installed().into_iter().next()
}

/// The converters installed on this computer, one of each kind at most, the one preferred
/// in Preferences first (see [set_preferred]), else `dwg2dxf` on the `PATH` first, then
/// the ODA File Converter (on the `PATH`, or where its installer puts it). On macOS, Homebrew's folders are looked in after the `PATH`: an app started
/// from the Finder or the Dock doesn't have them on its `PATH`.
pub fn all_installed() -> Vec<Converter> {
    #[cfg(target_os = "macos")]
    const HOMEBREW: &[&str] = &["/opt/homebrew/bin", "/usr/local/bin"];
    #[cfg(not(target_os = "macos"))]
    const HOMEBREW: &[&str] = &[];
    let path = std::env::var_os("PATH").unwrap_or_default();
    let dirs: Vec<PathBuf> = (std::env::split_paths(&path))
        .chain(HOMEBREW.iter().map(PathBuf::from))
        .collect();
    preferred_first(all_in(&dirs, &oda_install_dirs()), preferred().as_deref())
}

/// As [all_installed], looking for the programs in `dirs`, then for the ODA File
/// Converter in `oda_dirs` too.
fn all_in(dirs: &[PathBuf], oda_dirs: &[PathBuf]) -> Vec<Converter> {
    let exe = |name: &str| format!("{name}{}", std::env::consts::EXE_SUFFIX);
    let on =
        |dirs: &[PathBuf], name: &str| dirs.iter().map(|d| d.join(exe(name))).find(|p| p.is_file());
    let libre = on(dirs, "dwg2dxf").map(Converter::LibreDwg);
    let oda = (on(dirs, "ODAFileConverter").or_else(|| on(oda_dirs, "ODAFileConverter")))
        .map(Converter::Oda);
    libre.into_iter().chain(oda).collect()
}

/// Where the ODA File Converter's installer puts it: on Windows a folder per version in
/// `Program Files\ODA` (the newest first), on Linux `/usr/bin` (its package's) and on
/// macOS the app bundle.
#[cfg(windows)]
fn oda_install_dirs() -> Vec<PathBuf> {
    let roots = ["ProgramFiles", "ProgramFiles(x86)"]
        .iter()
        .filter_map(std::env::var_os)
        .map(|p| PathBuf::from(p).join("ODA"));
    let mut dirs: Vec<PathBuf> = roots
        .filter_map(|root| std::fs::read_dir(root).ok())
        .flatten()
        .flatten()
        .map(|e| e.path())
        .filter(|p| {
            p.file_name()
                .is_some_and(|n| n.to_string_lossy().starts_with("ODAFileConverter"))
        })
        .collect();
    // By version, the numbers in the name: as text, 25.9 would come before 25.12.
    dirs.sort_by_key(|p| std::cmp::Reverse(version(&p.to_string_lossy())));
    dirs
}

/// See the Windows version.
#[cfg(target_os = "macos")]
fn oda_install_dirs() -> Vec<PathBuf> {
    vec![PathBuf::from(
        "/Applications/ODAFileConverter.app/Contents/MacOS",
    )]
}

/// See the Windows version.
#[cfg(not(any(windows, target_os = "macos")))]
fn oda_install_dirs() -> Vec<PathBuf> {
    vec![PathBuf::from("/usr/bin")]
}

/// The numbers in `name`, in order: `[25, 12, 0]` for "ODAFileConverter 25.12.0".
#[cfg(any(windows, test))]
fn version(name: &str) -> Vec<u64> {
    name.split(|c: char| !c.is_ascii_digit())
        .filter_map(|n| n.parse().ok())
        .collect()
}

/// Converts the DWG at `dwg` to the DXF `dxf` with `converter`: written to a folder of
/// its own next to `dxf`'s, then moved, so that a conversion that fails or is stopped
/// leaves no DXF behind. The converter is stopped once `progress` is canceled, or after
/// `limit`.
fn convert(
    converter: &Converter,
    dwg: &Path,
    dxf: &Path,
    progress: &Progress,
    limit: Duration,
) -> Result<(), String> {
    let dir = dxf.parent().ok_or("no folder")?;
    let work = dir.with_extension("part");
    std::fs::remove_dir_all(&work).ok();
    std::fs::create_dir_all(&work).map_err(|e| e.to_string())?;
    let result = convert_in(converter, dwg, &work, progress, limit).and_then(|out| {
        let text = std::fs::read(&out).map_err(|e| e.to_string())?;
        std::fs::write(&out, without_sections(&text, DROPPED_SECTIONS))
            .map_err(|e| e.to_string())?;
        std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
        std::fs::rename(&out, dxf).map_err(|e| e.to_string())
    });
    std::fs::remove_dir_all(&work).ok();
    result
}

/// Converts `dwg` into the empty folder `work`, returning the DXF written (see
/// [convert]).
fn convert_in(
    converter: &Converter,
    dwg: &Path,
    work: &Path,
    progress: &Progress,
    limit: Duration,
) -> Result<PathBuf, String> {
    let out = work.join("out.dxf");
    let cmd = match converter {
        Converter::LibreDwg(program) => {
            let mut cmd = Command::new(program);
            cmd.arg("-y").arg("-o").arg(&out).arg(dwg);
            cmd
        }
        Converter::Oda(program) => {
            // It converts a folder's files, those matching its filter: the DWG alone,
            // copied into a folder of its own, to a folder of its own.
            let input = work.join("in");
            let output = work.join("out");
            std::fs::create_dir_all(&input).map_err(|e| e.to_string())?;
            std::fs::create_dir_all(&output).map_err(|e| e.to_string())?;
            std::fs::copy(dwg, input.join("in.dwg")).map_err(|e| e.to_string())?;
            let mut cmd = Command::new(program);
            cmd.arg(&input)
                .arg(&output)
                .args([ODA_VERSION, "DXF", "0", "1", "in.dwg"]);
            return run(cmd, work, progress, limit)
                .map_err(String::from)
                .and_then(|()| written(output.join("in.dxf")));
        }
    };
    // dwg2dxf says what it couldn't read but still writes the rest, ending in an error
    // then: the DXF it wrote is what counts, unless it was stopped.
    match run(cmd, work, progress, limit) {
        Err(Stop::Stopped(e)) => Err(e),
        ran => written(out).map_err(|e| match ran {
            Err(Stop::Failed(f)) => f,
            _ => e,
        }),
    }
}

/// Why a converter's run failed.
enum Stop {
    /// It ended in an error: its status and the last line it wrote.
    Failed(String),
    /// It was stopped: canceled, or over its time limit.
    Stopped(String),
}

impl From<Stop> for String {
    fn from(stop: Stop) -> Self {
        match stop {
            Stop::Failed(e) | Stop::Stopped(e) => e,
        }
    }
}

/// Runs `cmd`, what it writes kept in `work` (a file, not a pipe, that it can't fill
/// and hang on) for the error it ends with. Killed once `progress` is canceled, or once
/// it has run for `limit`.
fn run(mut cmd: Command, work: &Path, progress: &Progress, limit: Duration) -> Result<(), Stop> {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        // No console window shown.
        cmd.creation_flags(0x0800_0000);
    }
    let failed = |e: std::io::Error| Stop::Failed(e.to_string());
    let log = work.join("converter.log");
    let file = std::fs::File::create(&log).map_err(failed)?;
    cmd.stdin(Stdio::null()).stdout(Stdio::null()).stderr(file);
    let mut child = cmd.spawn().map_err(failed)?;
    let started = Instant::now();
    let status = loop {
        let stop = match child.try_wait() {
            Ok(Some(status)) => break status,
            Ok(None) if progress.is_canceled() => Stop::Stopped("canceled".to_owned()),
            Ok(None) if started.elapsed() >= limit => {
                Stop::Stopped(tr!("DWG_CONVERSION_TIMED_OUT", s = limit.as_secs()))
            }
            Ok(None) => {
                std::thread::sleep(Duration::from_millis(50));
                continue;
            }
            Err(e) => failed(e),
        };
        child.kill().ok();
        child.wait().ok();
        return Err(stop);
    };
    if status.success() {
        return Ok(());
    }
    let text = std::fs::read(&log).unwrap_or_default();
    let text = String::from_utf8_lossy(&text);
    let last = text
        .lines()
        .rev()
        .find(|l| !l.trim().is_empty())
        .unwrap_or_default();
    Err(Stop::Failed(
        format!("{status} {}", last.trim()).trim().to_owned(),
    ))
}

/// The DXF `text` without its sections named `names`. Read as code/value line pairs,
/// so that a value that is a section's name isn't taken for one. A binary DXF is kept
/// as it is.
fn without_sections(text: &[u8], names: &[&[u8]]) -> Vec<u8> {
    if text.starts_with(b"AutoCAD Binary DXF") {
        return text.to_vec();
    }
    let lines: Vec<&[u8]> = text.split_inclusive(|&b| b == b'\n').collect();
    let trimmed = |i: usize| lines.get(i).map(|l| l.trim_ascii());
    let mut out = Vec::with_capacity(text.len());
    let mut skipping = false;
    let mut i = 0;
    while i < lines.len() {
        let pair = (trimmed(i), trimmed(i + 1));
        let is = |code: &[u8], value: &[u8]| pair == (Some(code), Some(value));
        if skipping {
            skipping = !is(b"0", b"ENDSEC");
        } else if is(b"0", b"SECTION")
            && trimmed(i + 2) == Some(b"2")
            && trimmed(i + 3).is_some_and(|n| names.contains(&n))
        {
            skipping = true;
        } else {
            out.extend_from_slice(lines[i]);
            if let Some(value) = lines.get(i + 1) {
                out.extend_from_slice(value);
            }
        }
        i += 2;
    }
    out
}

/// `path` when the converter wrote a whole DXF there (see [complete]).
fn written(path: PathBuf) -> Result<PathBuf, String> {
    match std::fs::read(&path) {
        Ok(text) if complete(&text) => Ok(path),
        _ => Err(tr!("DWG_NO_DXF_WRITTEN").into()),
    }
}

/// Whether the DXF `text` was written to its end, the `0`/`EOF` pair: a converter that
/// crashed or was stopped halfway leaves the start of one, which isn't kept in the cache.
fn complete(text: &[u8]) -> bool {
    if text.starts_with(b"AutoCAD Binary DXF") {
        return text.ends_with(b"EOF\0");
    }
    let mut lines = (text.split(|&b| b == b'\n'))
        .map(<[u8]>::trim_ascii)
        .filter(|l| !l.is_empty())
        .rev();
    lines.next() == Some(b"EOF") && lines.next() == Some(b"0")
}

/// Held by the tests that set the converter chosen or preferred, or depend on them:
/// those settings are the whole program's.
#[cfg(test)]
pub static SETTINGS_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

#[cfg(test)]
mod tests {
    use super::*;

    fn temp(name: &str) -> PathBuf {
        let dir = std::env::temp_dir()
            .join(format!("artwork-dwg-test-{}", std::process::id()))
            .join(name);
        std::fs::remove_dir_all(&dir).ok();
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[cfg(unix)]
    fn script(dir: &Path, name: &str, body: &str) -> PathBuf {
        use std::os::unix::fs::PermissionsExt;
        let p = dir.join(name);
        std::fs::write(&p, format!("#!/bin/sh\n{body}\n")).unwrap();
        std::fs::set_permissions(&p, std::fs::Permissions::from_mode(0o755)).unwrap();
        p
    }

    #[test]
    fn a_converter_is_told_by_its_name() {
        let dir = temp("chosen");
        let file = |name: &str| {
            let p = dir.join(name);
            std::fs::write(&p, "").unwrap();
            p
        };
        let libre = file("dwg2dxf");
        let libre_exe = file("DWG2DXF.exe");
        let oda = file("ODAFileConverter");
        let other = file("inkscape");
        assert_eq!(
            converter_at(&libre),
            Some(Converter::LibreDwg(libre.clone()))
        );
        assert_eq!(
            converter_at(&libre_exe),
            Some(Converter::LibreDwg(libre_exe))
        );
        assert_eq!(converter_at(&oda), Some(Converter::Oda(oda.clone())));
        assert_eq!(converter_at(&other), None);
        // Not there (any longer).
        assert_eq!(converter_at(&dir.join("dwg2dxf-gone")), None);
        // An app bundle stands for the program inside it.
        let bundle = dir.join("ODAFileConverter.app");
        let inside = bundle.join("Contents").join("MacOS");
        std::fs::create_dir_all(&inside).unwrap();
        let program = inside.join("ODAFileConverter");
        std::fs::write(&program, "").unwrap();
        assert_eq!(converter_at(&bundle), Some(Converter::Oda(program)));
        assert_eq!(Converter::Oda(oda.clone()).path(), oda.as_path());
        assert_eq!(
            Converter::LibreDwg(libre.clone()).name(),
            "LibreDWG dwg2dxf"
        );
        assert_eq!(Converter::Oda(oda.clone()).name(), "ODA File Converter");
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn the_converter_chosen_comes_before_the_one_installed() {
        let dir = temp("find_with");
        let chosen = dir.join("ODAFileConverter");
        std::fs::write(&chosen, "").unwrap();
        let installed = || Some(Converter::LibreDwg(PathBuf::from("/usr/bin/dwg2dxf")));
        assert_eq!(
            find_with(Some(&chosen), installed),
            Some(Converter::Oda(chosen.clone()))
        );
        // Not chosen, or no longer there: the one installed.
        assert_eq!(find_with(None, installed), installed());
        let gone = dir.join("dwg2dxf");
        assert_eq!(find_with(Some(&gone), installed), installed());
        assert_eq!(find_with(Some(&gone), || None), None);
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn the_converter_preferred_comes_first() {
        let libre = Converter::LibreDwg(PathBuf::from("/usr/bin/dwg2dxf"));
        let oda = Converter::Oda(PathBuf::from("/usr/bin/ODAFileConverter"));
        let both = || vec![libre.clone(), oda.clone()];
        assert_eq!(preferred_first(both(), None), both());
        assert_eq!(preferred_first(both(), Some("libredwg")), both());
        assert_eq!(
            preferred_first(both(), Some("oda")),
            vec![oda.clone(), libre.clone()]
        );
        // Preferred but not installed: the others in their order.
        assert_eq!(
            preferred_first(vec![libre.clone()], Some("oda")),
            vec![libre]
        );
        assert_eq!(oda.id(), "oda");
        let _settings = SETTINGS_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let before = preferred();
        set_preferred(Some("oda".to_owned()));
        assert_eq!(preferred().as_deref(), Some("oda"));
        set_preferred(before);
    }

    #[test]
    fn the_converter_chosen_is_kept() {
        let _settings = SETTINGS_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let before = chosen();
        set_chosen(Some(PathBuf::from("/opt/dwg2dxf")));
        assert_eq!(chosen(), Some(PathBuf::from("/opt/dwg2dxf")));
        set_chosen(before);
    }

    #[test]
    fn the_sections_dropped_are_left_out_whole() {
        let dxf = b"  0\r\nSECTION\r\n  2\r\nENTITIES\r\n  0\r\nLINE\r\n  1\r\nOBJECTS\r\n  0\r\nENDSEC\r\n\
  0\r\nSECTION\r\n  2\r\nOBJECTS\r\n  0\r\nVISUALSTYLE\r\n 74\r\n     0\r\n  0\r\nENDSEC\r\n\
  0\r\nSECTION\r\n  2\r\nTHUMBNAILIMAGE\r\n 90\r\n3\r\n  0\r\nENDSEC\r\n  0\r\nEOF\r\n";
        let kept = without_sections(dxf, DROPPED_SECTIONS);
        let expected = b"  0\r\nSECTION\r\n  2\r\nENTITIES\r\n  0\r\nLINE\r\n  1\r\nOBJECTS\r\n  0\r\nENDSEC\r\n  0\r\nEOF\r\n";
        assert_eq!(
            String::from_utf8_lossy(&kept),
            String::from_utf8_lossy(expected)
        );
        let binary = b"AutoCAD Binary DXF\r\n\x1a\0OBJECTS";
        assert_eq!(without_sections(binary, DROPPED_SECTIONS), binary.to_vec());
    }

    #[test]
    fn a_converted_dxf_is_named_after_its_dwg() {
        let cache = crate::cache_dir().unwrap().join("dwg");
        let converted = cache.join("0123abcd").join("R16 face.dxf");
        assert_eq!(converted_from(&converted).as_deref(), Some("R16 face.dwg"));
        // Anywhere else, a DXF is its own file: the copy in a template folder too.
        assert_eq!(
            converted_from(Path::new("templates/R16/R16 face.dxf")),
            None
        );
        assert_eq!(converted_from(&cache.join("R16.dxf")), None);
    }

    #[test]
    fn only_a_dxf_written_to_its_end_is_kept() {
        assert!(complete(b"  0\r\nSECTION\r\n  0\r\nEOF\r\n"));
        assert!(complete(b"0\nEOF\n\n"));
        assert!(!complete(
            b"  0\r\nSECTION\r\n  2\r\nENTITIES\r\n  0\r\nLINE\r\n"
        ));
        assert!(!complete(b""));
        assert!(!complete(b"EOF\n"));
        assert!(complete(b"AutoCAD Binary DXF\r\n\x1a\0\0\0EOF\0"));
        assert!(!complete(b"AutoCAD Binary DXF\r\n\x1a\0\0\0"));
    }

    #[test]
    fn the_newest_oda_converter_comes_first() {
        let mut names = [
            "ODAFileConverter 25.9.0",
            "ODAFileConverter 25.12.0",
            "ODAFileConverter 24.12.0",
        ];
        names.sort_by_key(|n| std::cmp::Reverse(version(n)));
        assert_eq!(names[0], "ODAFileConverter 25.12.0");
        assert_eq!(names[2], "ODAFileConverter 24.12.0");
    }

    #[test]
    fn a_dwg_is_known_by_its_extension() {
        assert!(is_dwg(Path::new("a/R16.DWG")));
        assert!(is_dwg(Path::new("panel.dwg")));
        assert!(!is_dwg(Path::new("panel.dxf")));
        assert!(!is_dwg(Path::new("dwg")));
    }

    /// The first of [all_in], as [find_installed] takes it.
    fn find_in(dirs: &[PathBuf], oda_dirs: &[PathBuf]) -> Option<Converter> {
        all_in(dirs, oda_dirs).into_iter().next()
    }

    #[test]
    fn dwg2dxf_is_preferred_to_the_oda_converter() {
        let dir = temp("find");
        let (a, b) = (dir.join("a"), dir.join("b"));
        std::fs::create_dir_all(&a).unwrap();
        std::fs::create_dir_all(&b).unwrap();
        let exe = |n: &str| format!("{n}{}", std::env::consts::EXE_SUFFIX);
        assert_eq!(
            find_in(std::slice::from_ref(&a), std::slice::from_ref(&b)),
            None
        );
        std::fs::write(b.join(exe("ODAFileConverter")), "").unwrap();
        let oda = Converter::Oda(b.join(exe("ODAFileConverter")));
        assert_eq!(
            find_in(std::slice::from_ref(&a), std::slice::from_ref(&b)),
            Some(oda.clone())
        );
        std::fs::write(a.join(exe("dwg2dxf")), "").unwrap();
        let libre = Converter::LibreDwg(a.join(exe("dwg2dxf")));
        let (a, b) = (std::slice::from_ref(&a), std::slice::from_ref(&b));
        assert_eq!(find_in(a, b), Some(libre.clone()));
        // Both listed, dwg2dxf first.
        assert_eq!(all_in(a, b), vec![libre, oda]);
    }

    #[cfg(unix)]
    #[test]
    fn dwg2dxf_writes_the_dxf_even_when_it_ends_in_an_error() {
        let dir = temp("libre");
        // Called as: dwg2dxf -y -o OUT IN
        let program = script(
            &dir,
            "dwg2dxf",
            "cp \"$4\" \"$3\"; echo 'some entity skipped' >&2; exit 1",
        );
        let dwg = dir.join("panel.dwg");
        std::fs::write(&dwg, "0\nEOF\n").unwrap();
        let dxf = dir.join("cache/abc/panel.dxf");
        convert(
            &Converter::LibreDwg(program),
            &dwg,
            &dxf,
            &Progress::default(),
            TIME_LIMIT,
        )
        .unwrap();
        assert_eq!(std::fs::read_to_string(&dxf).unwrap(), "0\nEOF\n");
        assert!(!dir.join("cache/abc.part").exists());
    }

    #[cfg(unix)]
    #[test]
    fn a_dxf_cut_short_by_a_crash_is_not_kept() {
        let dir = temp("crash");
        let program = script(
            &dir,
            "dwg2dxf",
            "printf '  0\\nSECTION\\n  2\\nENTITIES\\n' > \"$3\"; echo 'Segmentation fault' >&2; exit 139",
        );
        let dwg = dir.join("panel.dwg");
        std::fs::write(&dwg, "x").unwrap();
        let dxf = dir.join("cache/abc/panel.dxf");
        let err = convert(
            &Converter::LibreDwg(program),
            &dwg,
            &dxf,
            &Progress::default(),
            TIME_LIMIT,
        )
        .unwrap_err();
        assert!(err.contains("Segmentation fault"), "{err}");
        assert!(!dxf.exists());
    }

    #[cfg(unix)]
    #[test]
    fn a_converter_that_hangs_is_stopped_after_the_time_limit() {
        let dir = temp("hang");
        let program = script(&dir, "dwg2dxf", "exec sleep 30");
        let dwg = dir.join("panel.dwg");
        std::fs::write(&dwg, "x").unwrap();
        let dxf = dir.join("cache/abc/panel.dxf");
        let started = Instant::now();
        let limit = Duration::from_millis(200);
        let err = convert(
            &Converter::LibreDwg(program),
            &dwg,
            &dxf,
            &Progress::default(),
            limit,
        )
        .unwrap_err();
        assert!(started.elapsed() < Duration::from_secs(10));
        assert_eq!(err, tr!("DWG_CONVERSION_TIMED_OUT", s = 0));
        assert!(!dxf.exists());
    }

    #[cfg(unix)]
    #[test]
    fn a_canceled_conversion_stops_the_converter() {
        let dir = temp("cancel");
        let program = script(&dir, "dwg2dxf", "cp \"$4\" \"$3\"; exec sleep 30");
        let dwg = dir.join("panel.dwg");
        std::fs::write(&dwg, "0\nEOF\n").unwrap();
        let dxf = dir.join("cache/abc/panel.dxf");
        let progress = Progress::default();
        progress.cancel();
        let started = Instant::now();
        let converter = Converter::LibreDwg(program);
        assert!(convert(&converter, &dwg, &dxf, &progress, TIME_LIMIT).is_err());
        assert!(started.elapsed() < Duration::from_secs(10));
        assert!(!dxf.exists());
    }

    #[cfg(unix)]
    #[test]
    fn a_failed_conversion_says_why_and_leaves_no_dxf() {
        let dir = temp("fail");
        let program = script(&dir, "dwg2dxf", "echo 'ERROR 0x800' >&2; exit 2");
        let dwg = dir.join("panel.dwg");
        std::fs::write(&dwg, "x").unwrap();
        let dxf = dir.join("cache/abc/panel.dxf");
        let err = convert(
            &Converter::LibreDwg(program),
            &dwg,
            &dxf,
            &Progress::default(),
            TIME_LIMIT,
        )
        .unwrap_err();
        assert!(err.contains("ERROR 0x800"), "{err}");
        assert!(!dxf.exists());
        assert!(!dir.join("cache/abc.part").exists());
    }

    #[cfg(unix)]
    #[test]
    fn the_oda_converter_converts_a_folder_holding_the_dwg_alone() {
        let dir = temp("oda");
        // Called as: ODAFileConverter IN_DIR OUT_DIR VERSION DXF RECURSE AUDIT FILTER
        let body = r#"[ "$3 $4 $5 $6 $7" = "ACAD2018 DXF 0 1 in.dwg" ] || exit 3
cp "$1/$7" "$2/in.dxf""#;
        let program = script(&dir, "ODAFileConverter", body);
        let dwg = dir.join("R16 face.dwg");
        std::fs::write(&dwg, "drawing\n0\nEOF\n").unwrap();
        let dxf = dir.join("cache/abc/R16 face.dxf");
        convert(
            &Converter::Oda(program),
            &dwg,
            &dxf,
            &Progress::default(),
            TIME_LIMIT,
        )
        .unwrap();
        assert_eq!(std::fs::read_to_string(&dxf).unwrap(), "drawing\n0\nEOF\n");
    }
    #[test]
    fn a_dwg_that_cannot_be_read_says_so() {
        let dir = temp("unreadable");
        // A converter that would fail if it ran: the file is read first.
        let none = || Some(Converter::LibreDwg(dir.join("not-run")));
        let missing = to_dxf_with(&dir.join("missing.dwg"), &Progress::default(), none);
        assert!(missing.unwrap_err().contains("missing.dwg"));
        // Too large: its size is read, not its content (a sparse file).
        let big = dir.join("big.dwg");
        let f = std::fs::File::create(&big).unwrap();
        f.set_len(MAX_FILE_BYTES + 1).unwrap();
        let err = to_dxf_with(&big, &Progress::default(), none).unwrap_err();
        assert!(err.contains("too large"), "{err}");
    }

    #[test]
    fn a_dwg_without_a_converter_is_not_converted() {
        let dir = temp("no-converter");
        let dwg = dir.join("panel.dwg");
        std::fs::write(&dwg, "no converter").unwrap();
        let progress = Progress::default();
        let err = to_dxf_with(&dwg, &progress, || None).unwrap_err();
        assert_eq!(err, tr!("DWG_CONVERTER_MISSING"));
        assert_eq!(progress.get().1, tr!("DWG_CONVERTING"));
    }

    #[test]
    fn a_dwg_converted_before_is_not_converted_again() {
        let dir = temp("cached");
        let dwg = dir.join("R16 face.dwg");
        let content = "converted before";
        std::fs::write(&dwg, content).unwrap();
        let folder = crate::cache_dir().unwrap().join("dwg");
        // Converted before by dwg2dxf: a program that would fail if it ran.
        let libre = Converter::LibreDwg(dir.join("not-run"));
        let key = cache_key(content.as_bytes(), &libre);
        let dxf = folder.join(hash(&key)).join("R16 face.dxf");
        std::fs::create_dir_all(dxf.parent().unwrap()).unwrap();
        std::fs::write(&dxf, "0\nEOF\n").unwrap();
        let found = to_dxf_with(&dwg, &Progress::default(), || Some(libre.clone()));
        assert_eq!(found.unwrap(), dxf);
        // With no converter installed, it still opens.
        let found = to_dxf_with(&dwg, &Progress::default(), || None);
        assert_eq!(found.unwrap(), dxf);
        // The ODA File Converter makes a DXF of its own, not the one dwg2dxf made.
        let oda = Converter::Oda(dir.join("not-run"));
        let theirs = dxf_path(&dwg, &oda).unwrap();
        assert_ne!(theirs, dxf);
        assert_eq!(theirs.file_name(), dxf.file_name());
        assert!(to_dxf_with(&dwg, &Progress::default(), || Some(oda)).is_err());
    }

    #[test]
    fn the_converter_found_is_one_on_this_computer() {
        if let Some(Converter::LibreDwg(p) | Converter::Oda(p)) = find() {
            assert!(p.is_file());
        }
    }

    #[test]
    fn a_converter_that_cannot_be_started_says_why() {
        let dir = temp("no-program");
        let dwg = dir.join("panel.dwg");
        std::fs::write(&dwg, "cannot start").unwrap();
        let program = dir.join("missing-dwg2dxf");
        let err = to_dxf_with(&dwg, &Progress::default(), || {
            Some(Converter::LibreDwg(program))
        })
        .unwrap_err();
        assert!(err.contains("panel.dwg"), "{err}");
    }

    #[cfg(unix)]
    #[test]
    fn a_dwg_is_converted_once_into_the_cache() {
        let dir = temp("to-dxf");
        let program = script(&dir, "dwg2dxf", "cp \"$4\" \"$3\"");
        let dwg = dir.join("panel.dwg");
        std::fs::write(&dwg, "to the cache\n0\nEOF\n").unwrap();
        let converter = Some(Converter::LibreDwg(program));
        let dxf = to_dxf_with(&dwg, &Progress::default(), || converter).unwrap();
        assert_eq!(converted_from(&dxf).as_deref(), Some("panel.dwg"));
        assert_eq!(
            std::fs::read_to_string(&dxf).unwrap(),
            "to the cache\n0\nEOF\n"
        );
    }

    #[cfg(unix)]
    #[test]
    fn a_converter_that_writes_nothing_says_so() {
        let dir = temp("nothing");
        let program = script(&dir, "dwg2dxf", "exit 0");
        let dwg = dir.join("panel.dwg");
        std::fs::write(&dwg, "x").unwrap();
        let dxf = dir.join("cache/abc/panel.dxf");
        let err = convert(
            &Converter::LibreDwg(program),
            &dwg,
            &dxf,
            &Progress::default(),
            TIME_LIMIT,
        )
        .unwrap_err();
        assert_eq!(err, tr!("DWG_NO_DXF_WRITTEN"));
    }

    #[cfg(unix)]
    #[test]
    fn a_failed_oda_conversion_says_why() {
        let dir = temp("oda-fail");
        let program = script(&dir, "ODAFileConverter", "echo 'bad file' >&2; exit 1");
        let dwg = dir.join("panel.dwg");
        std::fs::write(&dwg, "x").unwrap();
        let dxf = dir.join("cache/abc/panel.dxf");
        let err = convert(
            &Converter::Oda(program),
            &dwg,
            &dxf,
            &Progress::default(),
            TIME_LIMIT,
        )
        .unwrap_err();
        assert!(err.contains("bad file"), "{err}");
        assert!(!dxf.exists());
    }
}
