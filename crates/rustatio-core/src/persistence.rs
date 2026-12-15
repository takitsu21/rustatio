use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

static TEMP_COUNTER: AtomicU64 = AtomicU64::new(0);

/// Write bytes to `path` through a unique temporary file and rename.
///
/// Creates missing parent directories and syncs the temporary file before the
/// atomic replacement so readers never observe a partially written document.
pub fn write_atomic(path: &Path, bytes: &[u8]) -> io::Result<()> {
    if let Some(parent) = path.parent().filter(|parent| !parent.as_os_str().is_empty()) {
        fs::create_dir_all(parent)?;
    }

    let temp = temp_path(path);
    if let Err(error) = write_temp(&temp, bytes) {
        let _ = fs::remove_file(&temp);
        return Err(error);
    }
    if let Err(error) = fs::rename(&temp, path) {
        let _ = fs::remove_file(&temp);
        return Err(error);
    }
    Ok(())
}

/// Seconds since the Unix epoch, or `0` if the system clock is before the epoch.
pub fn now_timestamp() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default().as_secs()
}

/// Read a file, returning `None` when it does not exist.
pub fn read_optional(path: &Path) -> io::Result<Option<Vec<u8>>> {
    match fs::read(path) {
        Ok(bytes) => Ok(Some(bytes)),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(error),
    }
}

fn write_temp(path: &Path, bytes: &[u8]) -> io::Result<()> {
    let mut file = fs::File::create(path)?;
    file.write_all(bytes)?;
    file.sync_all()
}

fn temp_path(path: &Path) -> PathBuf {
    let seq = TEMP_COUNTER.fetch_add(1, Ordering::Relaxed);
    let mut name = path
        .file_name()
        .map_or_else(|| std::ffi::OsString::from("state"), std::ffi::OsStr::to_os_string);
    name.push(format!(".{}.{}.tmp", std::process::id(), seq));
    path.with_file_name(name)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn writes_replaces_and_leaves_no_temp_files() -> io::Result<()> {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("nested").join("state.json");

        write_atomic(&path, b"first")?;
        assert_eq!(read_optional(&path)?, Some(b"first".to_vec()));

        write_atomic(&path, b"second")?;
        assert_eq!(read_optional(&path)?, Some(b"second".to_vec()));

        let parent = path.parent().ok_or_else(|| io::Error::other("missing parent"))?;
        assert_eq!(fs::read_dir(parent)?.count(), 1);
        Ok(())
    }

    #[test]
    fn missing_file_reads_as_none() -> io::Result<()> {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("missing.json");

        assert_eq!(read_optional(&path)?, None);
        Ok(())
    }
}
