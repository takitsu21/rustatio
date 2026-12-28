use std::fs::{self, File, TryLockError};
use std::io::{self, Cursor};
use std::path::{Path, PathBuf};
use std::sync::LazyLock;
use std::time::Duration;

use rustatio_core::config::AppConfig;

/// Name of the app inside the release ZIP. Users may rename their own copy.
const ARCHIVED_EXE: &str = "Rustatio.exe";

/// Name of the new executable until it replaces the current one.
const NEW_SUFFIX: &str = ".update-new";

/// Names for replaced executables. Another running copy can keep one of them locked.
/// They are deleted at startup, so they must not match backups made by the user.
const OLD_SUFFIXES: [&str; 3] = [".update-old", ".update-old2", ".update-old3"];

struct Portable {
    exe: PathBuf,
    data: PathBuf,
}

fn detect(exe: &Path) -> Option<PathBuf> {
    let dir = exe.parent()?;
    dir.join("portable.flag").is_file().then(|| dir.join("data"))
}

// Keep the same storage and updater mode for the entire process.
fn current() -> Option<&'static Portable> {
    static PORTABLE: LazyLock<Option<Portable>> = LazyLock::new(|| {
        if !cfg!(windows) {
            return None;
        }
        let exe = std::env::current_exe().ok()?;
        let data = detect(&exe)?;
        Some(Portable { exe, data })
    });
    PORTABLE.as_ref()
}

pub fn data_dir() -> Option<&'static Path> {
    current().map(|portable| portable.data.as_path())
}

pub fn exe() -> Option<&'static Path> {
    current().map(|portable| portable.exe.as_path())
}

/// Key of the portable build in `latest.json`, written by the release workflow.
pub fn update_target() -> String {
    format!("windows-{}-portable", std::env::consts::ARCH)
}

fn sibling(exe: &Path, suffix: &str) -> PathBuf {
    let mut name = exe.as_os_str().to_owned();
    name.push(suffix);
    name.into()
}

/// Replace the executable with the one from a verified release ZIP.
///
/// Windows cannot overwrite a running executable but can rename it, so the old one
/// is moved aside and removed by [`remove_old_exe`] after the restart.
pub fn install_update(exe: &Path, data: &Path, archive: &[u8]) -> io::Result<()> {
    // Several copies can run from the same folder. The lock is released when the file closes.
    let lock = File::create(data.join("update.lock"))?;
    lock.try_lock().map_err(|error| match error {
        TryLockError::WouldBlock => io::Error::other("another copy of Rustatio is updating"),
        TryLockError::Error(error) => error,
    })?;

    let new = sibling(exe, NEW_SUFFIX);
    let result = extract_exe(archive, &new).and_then(|()| swap(exe, &new));
    if result.is_err() {
        let _ = fs::remove_file(&new);
    }
    result
}

fn extract_exe(archive: &[u8], target: &Path) -> io::Result<()> {
    let mut archive = zip::ZipArchive::new(Cursor::new(archive))?;
    let mut entry = archive.by_name(ARCHIVED_EXE)?;
    let mut file = File::create(target)?;
    io::copy(&mut entry, &mut file)?;
    file.sync_all()
}

fn swap(exe: &Path, new: &Path) -> io::Result<()> {
    let old = free_old_path(exe)?;
    fs::rename(exe, &old)?;
    fs::rename(new, exe).inspect_err(|_| {
        if let Err(error) = fs::rename(&old, exe) {
            log::error!("Failed to restore {}: {error}", exe.display());
        }
    })
}

fn free_old_path(exe: &Path) -> io::Result<PathBuf> {
    OLD_SUFFIXES
        .iter()
        .map(|suffix| sibling(exe, suffix))
        .find(|old| remove_if_exists(old))
        .ok_or_else(|| io::Error::other("close the other running copies of Rustatio first"))
}

/// Whether nothing is left at `path`. Windows refuses to remove a running executable.
fn remove_if_exists(path: &Path) -> bool {
    match fs::remove_file(path) {
        Ok(()) => true,
        Err(error) => error.kind() == io::ErrorKind::NotFound,
    }
}

/// Remove the executables left by updates. The previous process may still be closing.
pub fn remove_old_exe(exe: &Path) {
    let mut old: Vec<_> = OLD_SUFFIXES.iter().map(|suffix| sibling(exe, suffix)).collect();
    for _ in 0..10 {
        old.retain(|path| !remove_if_exists(path));
        if old.is_empty() {
            return;
        }
        std::thread::sleep(Duration::from_secs(1));
    }
    log::warn!("Could not remove {old:?}, retrying at the next start");
}

pub fn config_path() -> PathBuf {
    data_dir().map_or_else(AppConfig::default_path, |dir| dir.join("config.toml"))
}

/// Refuse a read-only portable folder instead of silently losing settings on exit.
pub fn prepare_data_dir(dir: &Path) -> Result<(), String> {
    std::fs::create_dir_all(dir.join("WebView2"))
        .and_then(|()| std::fs::write(dir.join(".write-test"), b""))
        .and_then(|()| std::fs::remove_file(dir.join(".write-test")))
        .map_err(|error| {
            format!(
                "Portable storage at {} is not writable: {error}. Move Rustatio to a writable folder.",
                dir.display()
            )
        })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    fn release(name: &str, contents: &[u8]) -> Result<Vec<u8>, Box<dyn std::error::Error>> {
        let mut zip = zip::ZipWriter::new(Cursor::new(Vec::new()));
        zip.start_file(name, zip::write::SimpleFileOptions::default())?;
        zip.write_all(contents)?;
        zip.start_file("portable.flag", zip::write::SimpleFileOptions::default())?;
        Ok(zip.finish()?.into_inner())
    }

    fn file_names(dir: &Path) -> io::Result<Vec<String>> {
        let mut names = fs::read_dir(dir)?
            .map(|entry| Ok(entry?.file_name().to_string_lossy().into_owned()))
            .collect::<io::Result<Vec<_>>>()?;
        names.sort();
        Ok(names)
    }

    #[test]
    fn update_replaces_only_the_executable() -> Result<(), Box<dyn std::error::Error>> {
        let root = tempfile::tempdir()?;
        // The user may have renamed the app.
        let exe = root.path().join("My Rustatio.exe");
        fs::write(&exe, "old")?;
        fs::write(root.path().join("portable.flag"), "")?;
        let data = root.path().join("data");
        fs::create_dir(&data)?;
        fs::write(data.join("config.toml"), "settings")?;
        // A backup made by the user is not ours to delete.
        fs::write(root.path().join("My Rustatio.exe.old"), "backup")?;

        // A leftover from an earlier update must not block the next one.
        fs::write(sibling(&exe, OLD_SUFFIXES[0]), "older")?;
        install_update(&exe, &data, &release(ARCHIVED_EXE, b"new")?)?;
        assert_eq!(fs::read(&exe)?, b"new");
        assert_eq!(fs::read(sibling(&exe, OLD_SUFFIXES[0]))?, b"old");

        remove_old_exe(&exe);
        assert_eq!(
            file_names(root.path())?,
            ["My Rustatio.exe", "My Rustatio.exe.old", "data", "portable.flag"]
        );
        assert_eq!(fs::read(data.join("config.toml"))?, b"settings");
        Ok(())
    }

    #[test]
    fn update_works_while_another_copy_locks_the_old_executable()
    -> Result<(), Box<dyn std::error::Error>> {
        let root = tempfile::tempdir()?;
        let exe = root.path().join(ARCHIVED_EXE);
        let data = root.path().join("data");
        fs::create_dir(&data)?;
        fs::write(&exe, "old")?;

        // Like a running executable on Windows, a directory cannot be removed as a file.
        fs::create_dir(sibling(&exe, OLD_SUFFIXES[0]))?;
        install_update(&exe, &data, &release(ARCHIVED_EXE, b"new")?)?;
        assert_eq!(fs::read(&exe)?, b"new");
        assert_eq!(fs::read(sibling(&exe, OLD_SUFFIXES[1]))?, b"old");

        fs::remove_file(sibling(&exe, OLD_SUFFIXES[1]))?;
        fs::create_dir(sibling(&exe, OLD_SUFFIXES[1]))?;
        fs::create_dir(sibling(&exe, OLD_SUFFIXES[2]))?;
        assert!(install_update(&exe, &data, &release(ARCHIVED_EXE, b"newer")?).is_err());
        assert_eq!(fs::read(&exe)?, b"new");
        assert!(!sibling(&exe, NEW_SUFFIX).exists());
        Ok(())
    }

    #[test]
    fn failed_update_keeps_the_current_executable() -> Result<(), Box<dyn std::error::Error>> {
        let root = tempfile::tempdir()?;
        let exe = root.path().join(ARCHIVED_EXE);
        let data = root.path().join("data");
        fs::create_dir(&data)?;
        fs::write(&exe, "old")?;

        assert!(install_update(&exe, &data, b"not a zip").is_err());
        assert!(install_update(&exe, &data, &release("Other.exe", b"new")?).is_err());
        assert!(swap(&exe, &root.path().join("missing")).is_err());

        assert_eq!(fs::read(&exe)?, b"old");
        assert_eq!(file_names(root.path())?, [ARCHIVED_EXE, "data"]);
        Ok(())
    }

    #[test]
    fn only_one_copy_updates_at_a_time() -> Result<(), Box<dyn std::error::Error>> {
        let root = tempfile::tempdir()?;
        let exe = root.path().join(ARCHIVED_EXE);
        let data = root.path().join("data");
        fs::create_dir(&data)?;
        fs::write(&exe, "old")?;
        fs::write(sibling(&exe, NEW_SUFFIX), "extracted by the other copy")?;

        let other = File::create(data.join("update.lock"))?;
        other.lock()?;
        assert!(install_update(&exe, &data, &release(ARCHIVED_EXE, b"new")?).is_err());
        assert_eq!(fs::read(&exe)?, b"old");
        assert_eq!(fs::read(sibling(&exe, NEW_SUFFIX))?, b"extracted by the other copy");

        drop(other);
        install_update(&exe, &data, &release(ARCHIVED_EXE, b"new")?)?;
        assert_eq!(fs::read(&exe)?, b"new");
        Ok(())
    }

    #[test]
    fn prepares_writable_portable_data_dir() -> Result<(), Box<dyn std::error::Error>> {
        let root = tempfile::tempdir()?;
        let dir = root.path().join("data");
        prepare_data_dir(&dir).map_err(std::io::Error::other)?;
        assert!(dir.join("WebView2").is_dir());
        assert!(!dir.join(".write-test").exists());
        Ok(())
    }

    #[test]
    fn refuses_a_blocked_portable_data_path() -> Result<(), Box<dyn std::error::Error>> {
        let root = tempfile::tempdir()?;
        let dir = root.path().join("data");
        std::fs::write(&dir, "not a directory")?;
        let error = prepare_data_dir(&dir).expect_err("blocked path must be rejected");
        assert!(error.contains("not writable"), "{error}");
        Ok(())
    }

    #[test]
    fn config_moves_with_the_portable_folder() -> Result<(), Box<dyn std::error::Error>> {
        let root = tempfile::tempdir()?;
        let original = root.path().join("original");
        let moved = root.path().join("moved");
        std::fs::create_dir(&original)?;
        std::fs::write(original.join("portable.flag"), "")?;
        let path = |dir: &Path| {
            detect(&dir.join("Rustatio.exe")).expect("portable data directory").join("config.toml")
        };
        let mut config = AppConfig::load_or_default_at(&path(&original));
        config.ui.dark_mode = !config.ui.dark_mode;
        config.save(path(&original))?;
        std::fs::rename(original, &moved)?;
        assert_eq!(AppConfig::load_or_default_at(&path(&moved)).ui.dark_mode, config.ui.dark_mode);
        Ok(())
    }

    #[test]
    fn only_a_marker_file_beside_the_executable_enables_portable_storage() -> std::io::Result<()> {
        let folder = tempfile::tempdir()?;
        let dir = folder.path();
        let exe = dir.join("Rustatio.exe");
        let marker = dir.join("portable.flag");
        assert_eq!(detect(&exe), None);
        std::fs::create_dir(&marker)?;
        assert_eq!(detect(&exe), None);
        std::fs::remove_dir(&marker)?;
        std::fs::write(marker, "")?;
        assert_eq!(detect(&exe), Some(dir.join("data")));
        assert_eq!(detect(&dir.join("other/Rustatio.exe")), None);
        Ok(())
    }
}
