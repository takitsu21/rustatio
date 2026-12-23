use std::path::{Path, PathBuf};
use std::sync::LazyLock;

use rustatio_core::config::AppConfig;

fn detect(exe: &Path) -> Option<PathBuf> {
    let dir = exe.parent()?;
    dir.join("portable.flag").is_file().then(|| dir.join("data"))
}

// Keep the same storage and updater mode for the entire process.
pub fn data_dir() -> Option<&'static Path> {
    static DATA: LazyLock<Option<PathBuf>> = LazyLock::new(|| {
        if cfg!(windows) {
            std::env::current_exe().ok().and_then(|exe| detect(&exe))
        } else {
            None
        }
    });
    DATA.as_deref()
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
