use super::{release, release::Release, Deployment};
use std::error::Error;

#[test]
fn installation_requires_a_linkable_executable() -> anyhow::Result<()> {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("server");
    assert!(super::binary::probe(&path).is_err());
    std::fs::write(&path, "original")?;
    super::binary::probe(&path)?;
    assert_eq!(std::fs::read_dir(dir.path())?.count(), 1);
    Ok(())
}

#[test]
fn development_builds_never_offer_releases() -> anyhow::Result<()> {
    let release = Release { tag_name: "v3.0.0".into(), assets: vec![] };
    for current in ["0.1.0", "2.9.0-dev", "2.9.0+local"] {
        assert!(release::select(&release, current, "x86_64")?.is_none());
    }
    Ok(())
}

#[test]
fn only_newer_stable_versions_are_offered() -> Result<(), Box<dyn Error>> {
    let select = |tag: &str| {
        release::select(&Release { tag_name: tag.into(), assets: vec![] }, "2.9.0", "x86_64")
    };
    assert!(select("v2.10.0")?.is_some());
    for tag in ["v2.8.0", "v2.9.0", "v2.10.0+build", "v3.0.0-beta.1", "v2.9.0+build"] {
        assert!(select(tag)?.is_none());
    }
    assert!(matches!(select("../other"), Err(e) if e.is::<semver::Error>()));
    Ok(())
}

#[test]
fn only_the_official_musl_archive_can_supply_the_digest() -> anyhow::Result<()> {
    let amd64 = "a".repeat(64);
    let arm64 = "b".repeat(64);
    let release = serde_json::from_value(serde_json::json!({
        "tag_name":"v2.10.0",
        "assets":[
            {"name":"other.tar.gz","digest": format!("sha256:{}", "c".repeat(64))},
            {"name":"rustatio-server-x86_64-unknown-linux-musl.tar.gz","digest":format!("sha256:{amd64}")},
            {"name":"rustatio-server-aarch64-unknown-linux-musl.tar.gz","digest":format!("sha256:{arm64}")}
        ]
    }))?;
    for (arch, expected) in [("x86_64", Some(amd64)), ("aarch64", Some(arm64)), ("arm", None)] {
        let digest = release::select(&release, "2.9.0", arch)?.and_then(|u| u.digest);
        assert_eq!(digest, expected, "architecture: {arch}");
    }
    Ok(())
}

#[test]
fn containers_never_allow_install_even_on_musl() {
    assert_eq!(Deployment::detect(true, true), Deployment::Docker);
    assert_eq!(Deployment::detect(false, true), Deployment::Standalone);
    assert_eq!(Deployment::detect(false, false), Deployment::Manual);
}

#[cfg(unix)]
fn archive(data: &[u8]) -> anyhow::Result<(Vec<u8>, String)> {
    use flate2::{write::GzEncoder, Compression};
    use sha2::{Digest, Sha256};
    let mut archive = tar::Builder::new(GzEncoder::new(Vec::new(), Compression::fast()));
    let mut header = tar::Header::new_gnu();
    header.set_size(data.len() as u64);
    header.set_mode(0o755);
    archive.append_data(&mut header, "rustatio-server", data)?;
    let bytes = archive.into_inner()?.finish()?;
    let digest = hex::encode(Sha256::digest(&bytes));
    Ok((bytes, digest))
}

#[cfg(unix)]
#[test]
fn installation_verifies_archive_and_retains_previous_binary() -> anyhow::Result<()> {
    use super::binary;
    use std::{fs, os::unix::fs::PermissionsExt};
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("custom-name");
    fs::write(&path, "old")?;
    fs::set_permissions(&path, fs::Permissions::from_mode(0o755))?;
    let data = b"#!/bin/sh\necho 'rustatio-server 2.10.0'\n";
    let (bytes, digest) = archive(data)?;
    assert!(
        matches!(binary::stage(&path, &bytes, "bad", "2.10.0"), Err(e) if e.to_string().contains("checksum"))
    );
    assert!(
        matches!(binary::stage(&path, &bytes, &digest, "2.11.0"), Err(e) if e.to_string().contains("version"))
    );
    let staged = binary::stage(&path, &bytes, &digest, "2.10.0")?;
    assert_eq!(fs::read(&path)?, b"old");
    staged.replace()?;
    assert_eq!(fs::read(&path)?, data);
    assert_eq!(fs::read(dir.path().join("custom-name.previous"))?, b"old");
    Ok(())
}

#[cfg(unix)]
#[test]
fn version_probe_times_out_and_kills_a_stuck_binary() -> anyhow::Result<()> {
    use std::{fs, os::unix::fs::PermissionsExt};
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("stuck");
    fs::write(&path, "#!/bin/sh\nexec sleep 30\n")?;
    fs::set_permissions(&path, fs::Permissions::from_mode(0o755))?;
    let started = std::time::Instant::now();
    let result =
        super::binary::verify_version(&path, "2.10.0", std::time::Duration::from_millis(200));
    assert!(matches!(&result, Err(error) if error.to_string().contains("timed out")));
    assert!(started.elapsed() < std::time::Duration::from_secs(5));
    Ok(())
}

#[cfg(unix)]
#[test]
fn restart_preserves_arguments_and_environment() -> anyhow::Result<()> {
    use std::{env, fs, os::unix::fs::PermissionsExt, process::Command};
    const CHILD: &str = "RUSTATIO_RESTART_TEST";
    const TEST: &str = "updates::tests::restart_preserves_arguments_and_environment";
    if env::var_os(CHILD).is_some() {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("server");
        fs::write(&path, "old")?;
        fs::set_permissions(&path, fs::Permissions::from_mode(0o755))?;
        let (bytes, digest) = archive(
            br#"#!/bin/sh
if [ "$1" = "--version" ]; then echo "rustatio-server 2.10.0"; exit 0; fi
echo "$RUSTATIO_RESTART_TEST $1 $2"
"#,
        )?;
        return super::binary::stage(&path, &bytes, &digest, "2.10.0")?.restart();
    }
    let dir = tempfile::tempdir()?;
    let output = Command::new(env::current_exe()?)
        .env(CHILD, "inherited")
        .env("TMPDIR", dir.path())
        .args(["--exact", TEST])
        .output()?;
    assert!(output.status.success());
    assert!(String::from_utf8(output.stdout)?.contains(&format!("inherited --exact {TEST}")));
    Ok(())
}
