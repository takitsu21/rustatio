use serde::Serialize;
use std::time::Duration;
use tauri::ipc::Channel;
use tauri::{Manager, ResourceId, Webview};
use tauri_plugin_updater::Update;

use crate::portable;

const DOWNLOAD_TIMEOUT: Duration = Duration::from_secs(300);

/// Same events as the updater plugin, so the UI handles both the same way.
#[derive(Clone, Serialize)]
#[serde(tag = "event", content = "data")]
pub enum DownloadEvent {
    #[serde(rename_all = "camelCase")]
    Started {
        content_length: Option<u64>,
    },
    #[serde(rename_all = "camelCase")]
    Progress {
        chunk_length: usize,
    },
    Finished,
}

/// Install an update found by the updater plugin into the portable folder.
///
/// The plugin would run the downloaded executable as an installer.
/// The UI shows errors after "Update failed: ".
#[tauri::command]
pub async fn install_portable_update(
    webview: Webview,
    rid: ResourceId,
    on_event: Channel<DownloadEvent>,
) -> Result<(), String> {
    let (exe, data) = portable::exe()
        .zip(portable::data_dir())
        .ok_or("Rustatio is not running in portable mode")?;
    let mut update =
        webview.resources_table().get::<Update>(rid).map_err(|e| e.to_string())?.as_ref().clone();
    update.timeout = Some(DOWNLOAD_TIMEOUT);

    let mut started = false;
    // Also verifies the signature and the signed version.
    let archive = update
        .download(
            |chunk_length, content_length| {
                if !started {
                    started = true;
                    let _ = on_event.send(DownloadEvent::Started { content_length });
                }
                let _ = on_event.send(DownloadEvent::Progress { chunk_length });
            },
            || {
                let _ = on_event.send(DownloadEvent::Finished);
            },
        )
        .await
        .map_err(|e| format!("could not download the update: {e}"))?;

    tokio::task::spawn_blocking(move || portable::install_update(exe, data, &archive))
        .await
        .map_err(|e| e.to_string())?
        .map_err(|e| format!("could not replace {}: {e}", exe.display()))?;
    log::info!("Portable update {} installed", update.version);
    Ok(())
}
