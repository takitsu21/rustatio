use anyhow::{bail, ensure, Context, Result};
use flate2::read::GzDecoder;
use sha2::{Digest, Sha256};
use std::{
    fs,
    io::{self, Read},
    path::{Path, PathBuf},
    process::{Command, Stdio},
    time::{Duration, Instant},
};

const VERSION_TIMEOUT: Duration = Duration::from_secs(15);

pub struct Staged {
    path: PathBuf,
    dir: tempfile::TempDir,
}

fn directory(path: &Path) -> Result<tempfile::TempDir> {
    Ok(tempfile::tempdir_in(path.parent().context("missing binary directory")?)?)
}

pub fn prepare() -> Result<PathBuf> {
    let path = std::env::current_exe()?;
    probe(&path)?;
    Ok(path)
}

pub(super) fn probe(path: &Path) -> Result<()> {
    let dir = directory(path)?;
    fs::hard_link(path, dir.path().join("old"))?;
    dir.close()?;
    Ok(())
}

pub fn stage(path: &Path, bytes: &[u8], digest: &str, version: &str) -> Result<Staged> {
    ensure!(hex::encode(Sha256::digest(bytes)) == digest, "release checksum mismatch");
    let dir = directory(path)?;
    let candidate = dir.path().join("new");
    let mut archive = tar::Archive::new(GzDecoder::new(bytes));
    for entry in archive.entries()? {
        let mut entry = entry?;
        if entry.path()?.as_ref() != Path::new("rustatio-server") {
            continue;
        }
        ensure!(
            entry.header().entry_type().is_file() && entry.size() <= 256 * 1024 * 1024,
            "invalid binary"
        );
        let mut file = fs::File::create_new(&candidate)?;
        ensure!(io::copy(&mut entry, &mut file)? == entry.size(), "incomplete binary");
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            file.set_permissions(fs::Permissions::from_mode(
                fs::metadata(path)?.permissions().mode() & 0o777,
            ))?;
        }
        file.sync_all()?;
        break;
    }
    verify_version(&candidate, version, VERSION_TIMEOUT)?;
    fs::hard_link(path, dir.path().join("old"))?;
    Ok(Staged { path: path.into(), dir })
}

pub(super) fn verify_version(path: &Path, version: &str, timeout: Duration) -> Result<()> {
    let mut child =
        Command::new(path).arg("--version").stdout(Stdio::piped()).stderr(Stdio::null()).spawn()?;
    let deadline = Instant::now() + timeout;
    let status = loop {
        if let Some(status) = child.try_wait()? {
            break status;
        }
        if Instant::now() >= deadline {
            let _ = child.kill();
            let _ = child.wait();
            bail!("server version check timed out");
        }
        std::thread::sleep(Duration::from_millis(20));
    };
    let mut stdout = String::new();
    if let Some(mut pipe) = child.stdout.take() {
        pipe.read_to_string(&mut stdout)?;
    }
    ensure!(
        status.success() && stdout.trim() == format!("rustatio-server {version}"),
        "unexpected server version"
    );
    Ok(())
}

impl Staged {
    fn backup(&self) -> PathBuf {
        let mut name = self.path.as_os_str().to_owned();
        name.push(".previous");
        name.into()
    }

    pub fn replace(&self) -> Result<()> {
        fs::rename(self.dir.path().join("old"), self.backup())?;
        fs::rename(self.dir.path().join("new"), &self.path)?;
        Ok(())
    }

    #[cfg(unix)]
    pub fn restart(self) -> Result<()> {
        use std::os::unix::process::CommandExt;
        let replaced =
            self.replace().map_err(|e| tracing::error!("Replacement failed: {e}")).is_ok();
        let backup = self.backup();
        let path = self.path.clone();
        drop(self);
        let exec = || Command::new(&path).args(std::env::args_os().skip(1)).exec();
        let error = exec();
        if replaced {
            tracing::error!("Restart failed: {error}; restoring previous binary");
            fs::rename(backup, &path)?;
            return Err(exec().into());
        }
        Err(error.into())
    }
}
