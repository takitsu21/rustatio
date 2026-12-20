use anyhow::{ensure, Result};
use semver::Version;
use serde::{Deserialize, Serialize};
use std::{env::consts::ARCH, path::Path, time::Duration};
use utoipa::ToSchema;

fn asset_name(arch: &str) -> String {
    format!("rustatio-server-{arch}-unknown-linux-musl.tar.gz")
}

const LATEST: &str = "https://api.github.com/repos/takitsu21/rustatio/releases/latest";
pub const CURRENT: &str = env!("CARGO_PKG_VERSION");

#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, ToSchema)]
#[serde(rename_all = "lowercase")]
pub enum Deployment {
    Docker,
    Standalone,
    Manual,
}

impl Deployment {
    pub fn current() -> Self {
        Self::detect(
            std::env::var_os("RUSTATIO_CONTAINER").is_some()
                || Path::new("/.dockerenv").exists()
                || Path::new("/run/.containerenv").exists(),
            cfg!(all(
                target_os = "linux",
                any(target_arch = "x86_64", target_arch = "aarch64"),
                target_env = "musl"
            )),
        )
    }

    pub const fn detect(container: bool, supported: bool) -> Self {
        if container {
            Self::Docker
        } else if supported {
            Self::Standalone
        } else {
            Self::Manual
        }
    }
}

#[derive(Deserialize)]
pub struct Release {
    pub tag_name: String,
    pub assets: Vec<Asset>,
}

#[derive(Deserialize)]
pub struct Asset {
    name: String,
    digest: Option<String>,
}

#[derive(Clone)]
pub struct Update {
    pub version: String,
    pub digest: Option<String>,
}

// scripts/set-version.sh replaces the workspace placeholder for release builds.
pub fn stamped(current: &str) -> bool {
    current != "0.1.0"
        && Version::parse(current).is_ok_and(|v| v.pre.is_empty() && v.build.is_empty())
}

pub fn select(release: &Release, current: &str, arch: &str) -> Result<Option<Update>> {
    if !stamped(current) {
        return Ok(None);
    }
    let version = release.tag_name.strip_prefix('v').unwrap_or(&release.tag_name);
    let parsed = Version::parse(version)?;
    if !parsed.pre.is_empty()
        || !parsed.build.is_empty()
        || !parsed.cmp_precedence(&Version::parse(current)?).is_gt()
    {
        return Ok(None);
    }
    let name = asset_name(arch);
    let digest = release
        .assets
        .iter()
        .find(|asset| asset.name == name)
        .and_then(|asset| asset.digest.as_deref()?.strip_prefix("sha256:"))
        .filter(|value| value.len() == 64 && value.bytes().all(|b| b.is_ascii_hexdigit()))
        .map(str::to_ascii_lowercase);
    Ok(Some(Update { version: version.into(), digest }))
}

fn client() -> Result<reqwest::Client> {
    Ok(reqwest::Client::builder().https_only(true).user_agent("rustatio-server").build()?)
}

pub async fn check() -> Result<Option<Update>> {
    let release = client()?
        .get(LATEST)
        .timeout(Duration::from_secs(15))
        .send()
        .await?
        .error_for_status()?
        .json()
        .await?;
    select(&release, CURRENT, ARCH)
}

pub async fn download(version: &str) -> Result<Vec<u8>> {
    let url = format!(
        "{}/releases/download/v{version}/{}",
        env!("CARGO_PKG_REPOSITORY"),
        asset_name(ARCH)
    );
    let mut response =
        client()?.get(url).timeout(Duration::from_secs(150)).send().await?.error_for_status()?;
    let mut bytes = Vec::new();
    while let Some(chunk) = response.chunk().await? {
        ensure!(bytes.len() + chunk.len() <= 128 * 1024 * 1024, "release exceeds size limit");
        bytes.extend_from_slice(&chunk);
    }
    Ok(bytes)
}
