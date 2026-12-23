//! Imports a batch of torrents: skips duplicates, creates the instances, then starts them.

use super::error::ServiceError;
use super::lifecycle::InstanceLifecycle;
use super::persistence::InstanceSource;
use super::state::{AppState, InstanceBuildContext};
use rustatio_core::grid::GridImportSettings;
use rustatio_core::torrent::TorrentSummary;
use serde::Serialize;
use std::collections::HashSet;
use std::path::Path;
use std::time::Duration;

#[derive(Debug, Serialize)]
pub struct GridImportReport {
    pub imported: Vec<GridImportedInstance>,
    pub duplicates: Vec<String>,
    pub errors: Vec<String>,
}

#[derive(Debug, Serialize)]
pub struct GridImportedInstance {
    pub id: String,
    pub name: String,
    pub info_hash: String,
}

/// Torrents collected for one import, with the files already rejected.
#[derive(Default)]
pub struct GridImport {
    torrents: Vec<TorrentSummary>,
    seen_hashes: HashSet<[u8; 20]>,
    duplicates: Vec<String>,
    errors: Vec<String>,
}

impl GridImport {
    pub async fn from_folder(app: &AppState, path: &Path) -> std::io::Result<Self> {
        let mut import = Self::default();
        let mut entries = tokio::fs::read_dir(path).await?;
        loop {
            let file_path = match entries.next_entry().await {
                Ok(Some(entry)) => entry.path(),
                Ok(None) => break,
                Err(e) => {
                    import.add_error(format!("Failed to read a directory entry: {e}"));
                    continue;
                }
            };
            if file_path.extension().and_then(|e| e.to_str()) != Some("torrent") {
                continue;
            }
            let filename = file_path.file_name().unwrap_or_default().to_string_lossy().to_string();
            match tokio::fs::read(&file_path).await {
                Ok(bytes) => match TorrentSummary::from_bytes(&bytes) {
                    Ok(summary) => import.add(app, &filename, summary).await,
                    Err(e) => import.add_error(format!("{filename}: {e}")),
                },
                Err(e) => import.add_error(format!("{filename}: failed to read: {e}")),
            }
        }
        Ok(import)
    }

    pub async fn add(&mut self, app: &AppState, filename: &str, summary: TorrentSummary) {
        if !self.seen_hashes.insert(summary.info_hash) {
            self.duplicates.push(format!("{filename}: duplicate in import batch"));
        } else if app.find_instance_by_info_hash(&summary.info_hash).await.is_some() {
            self.duplicates.push(format!("{filename}: already imported"));
        } else {
            self.torrents.push(summary);
        }
    }

    pub fn add_error(&mut self, error: String) {
        self.errors.push(error);
    }

    /// True when no file was submitted at all, not even a duplicate or an invalid one.
    pub const fn is_empty(&self) -> bool {
        self.torrents.is_empty() && self.duplicates.is_empty() && self.errors.is_empty()
    }

    pub async fn run(mut self, app: &AppState, config: &GridImportSettings) -> GridImportReport {
        let imported = self.create_instances(app, config).await;
        if config.auto_start {
            self.start_instances(app, config, &imported).await;
        }
        GridImportReport { imported, duplicates: self.duplicates, errors: self.errors }
    }

    async fn create_instances(
        &mut self,
        app: &AppState,
        config: &GridImportSettings,
    ) -> Vec<GridImportedInstance> {
        let mut imported = Vec::new();
        for summary in std::mem::take(&mut self.torrents) {
            let id = app.next_instance_id();
            let faker_config = config.faker_config(&*app.settings.workflows.read().await);
            let context = InstanceBuildContext::new(
                &id,
                summary.to_info(),
                faker_config,
                InstanceSource::Manual,
            );
            let created =
                app.create_instance_with_tags(context, config.tags.clone(), config.auto_start);
            match created.await {
                Ok(()) => imported.push(GridImportedInstance {
                    id,
                    info_hash: hex::encode(summary.info_hash),
                    name: summary.name,
                }),
                Err(e @ ServiceError::Duplicate { .. }) => {
                    self.duplicates.push(format!("{}: {e}", summary.name));
                }
                Err(e) => self.errors.push(format!("{}: {e}", summary.name)),
            }
        }
        imported
    }

    async fn start_instances(
        &mut self,
        app: &AppState,
        config: &GridImportSettings,
        imported: &[GridImportedInstance],
    ) {
        let stagger = config.stagger_start_secs.filter(|secs| *secs > 0).map(Duration::from_secs);
        for (idx, inst) in imported.iter().enumerate() {
            if let Some(delay) = stagger.filter(|_| idx > 0) {
                tokio::time::sleep(delay).await;
            }
            if let Err(e) = app.start_instance(&inst.id).await {
                self.errors.push(format!("{}: failed to start: {e}", inst.name));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn torrent_bytes(name: &str) -> Vec<u8> {
        format!(
            "d8:announce23:http://tracker.example/4:infod6:lengthi100e4:name{}:{name}12:piece lengthi16384e6:pieces20:aaaaaaaaaaaaaaaaaaaaee",
            name.len()
        )
        .into_bytes()
    }

    #[test]
    fn is_empty_only_without_any_submitted_file() {
        assert!(GridImport::default().is_empty());

        let duplicates = vec!["sample.torrent: already imported".to_string()];
        assert!(!GridImport { duplicates, ..GridImport::default() }.is_empty());

        let errors = vec!["sample.torrent: invalid".to_string()];
        assert!(!GridImport { errors, ..GridImport::default() }.is_empty());
    }

    #[tokio::test]
    async fn folder_import_reports_each_file_once() -> anyhow::Result<()> {
        let temp = tempfile::tempdir()?;
        let app = AppState::new(&temp.path().to_string_lossy());
        let folder = temp.path().join("torrents");
        std::fs::create_dir(&folder)?;
        std::fs::write(folder.join("one.torrent"), torrent_bytes("one"))?;
        std::fs::write(folder.join("copy.torrent"), torrent_bytes("one"))?;
        std::fs::write(folder.join("two.torrent"), torrent_bytes("two"))?;
        std::fs::write(folder.join("broken.torrent"), b"nope")?;
        std::fs::write(folder.join("notes.txt"), b"ignored")?;

        let config =
            GridImportSettings { tags: vec!["linux".to_string()], ..GridImportSettings::default() };
        let report = GridImport::from_folder(&app, &folder).await?.run(&app, &config).await;

        let mut names: Vec<_> = report.imported.iter().map(|inst| inst.name.as_str()).collect();
        names.sort_unstable();
        assert_eq!(names, ["one", "two"]);
        assert_eq!(report.duplicates.len(), 1);
        assert!(report.duplicates[0].ends_with(": duplicate in import batch"));
        assert_eq!(report.errors.len(), 1);
        assert!(report.errors[0].starts_with("broken.torrent: "));

        let summaries = app.list_instance_summaries().await;
        assert_eq!(summaries.len(), 2);
        assert!(summaries.iter().all(|summary| summary.tags == ["linux"]));

        let again = GridImport::from_folder(&app, &folder).await?.run(&app, &config).await;
        assert!(again.imported.is_empty());
        assert_eq!(
            again.duplicates.iter().filter(|line| line.ends_with(": already imported")).count(),
            2
        );
        Ok(())
    }

    #[tokio::test]
    async fn torrent_added_after_collection_is_reported_as_duplicate() -> anyhow::Result<()> {
        let temp = tempfile::tempdir()?;
        let app = AppState::new(&temp.path().to_string_lossy());
        let summary = TorrentSummary::from_bytes(&torrent_bytes("one"))?;

        let mut import = GridImport::default();
        import.add(&app, "one.torrent", summary.clone()).await;
        app.create_idle_instance("existing", summary.to_info()).await?;
        let report = import.run(&app, &GridImportSettings::default()).await;

        assert_eq!(
            report.duplicates,
            ["one: Duplicate torrent skipped: already imported as instance existing"]
        );
        assert!(report.imported.is_empty());
        assert_eq!(report.errors, Vec::<String>::new());
        Ok(())
    }
}
