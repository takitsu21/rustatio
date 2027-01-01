use axum::{
    Json, Router,
    extract::{DefaultBodyLimit, Multipart, Path, State},
    http::StatusCode,
    response::Response,
    routing::{get, post, put},
};
use rustatio_core::faker::{FakerConfig, PresetSettings};
use rustatio_core::grid::{GridImportSettings, InstanceSummary};
use rustatio_core::proxy_pool::ProxyTarget;
use serde::{Deserialize, Serialize};
use tokio::task::JoinSet;

use crate::api::{
    ServerState,
    common::{ApiError, ApiSuccess, TorrentFieldError, read_torrent_field},
};
use crate::services::error::ServiceError;
use crate::services::grid_import::GridImport;
use crate::services::lifecycle::InstanceLifecycle;
use crate::services::state::AppState;

#[derive(Deserialize)]
pub struct GridIdsRequest {
    pub ids: Vec<String>,
}

#[derive(Deserialize)]
pub struct GridDeleteRequest {
    pub ids: Vec<String>,
    /// Also delete the `.torrent` files of watch-folder instances.
    #[serde(default)]
    pub delete_files: bool,
}

#[derive(Deserialize)]
pub struct GridTagRequest {
    pub ids: Vec<String>,
    #[serde(default)]
    pub add_tags: Vec<String>,
    #[serde(default)]
    pub remove_tags: Vec<String>,
}

#[derive(Deserialize)]
pub struct GridProxyRequest {
    pub ids: Vec<String>,
    pub proxy: ProxyTarget,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GridUpdateConfigRequest {
    pub ids: Vec<String>,
    pub config: PresetSettings,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GridImportFolderRequest {
    pub path: String,
    #[serde(default)]
    pub config: GridImportSettings,
}

#[derive(Deserialize)]
pub struct GridBulkUpdateConfigEntry {
    pub id: String,
    pub config: FakerConfig,
}

#[derive(Serialize)]
pub struct GridActionResponse {
    pub succeeded: Vec<String>,
    pub failed: Vec<GridActionError>,
}

#[derive(Serialize)]
pub struct GridActionError {
    pub id: String,
    pub error: String,
}

fn named_error((id, error): (String, ServiceError)) -> GridActionError {
    let error = error.message_for(&id);
    GridActionError { id, error }
}

fn is_torrent_upload_field(name: Option<&str>, file_name: Option<&str>) -> bool {
    if matches!(name, Some("config")) {
        return false;
    }

    matches!(name, Some("files" | "file")) || file_name.is_some()
}

pub async fn grid_import(State(state): State<ServerState>, mut multipart: Multipart) -> Response {
    let mut config = GridImportSettings::default();
    let mut import = GridImport::default();

    loop {
        match multipart.next_field().await {
            Ok(Some(field)) => match field.name() {
                Some("config") => match field.text().await {
                    Ok(text) => match serde_json::from_str::<GridImportSettings>(&text) {
                        Ok(c) => config = c,
                        Err(e) => {
                            return ApiError::response(
                                StatusCode::BAD_REQUEST,
                                format!("Invalid config JSON: {e}"),
                            );
                        }
                    },
                    Err(e) => {
                        return ApiError::response(
                            StatusCode::BAD_REQUEST,
                            format!("Failed to read config field: {e}"),
                        );
                    }
                },
                name if is_torrent_upload_field(name, field.file_name()) => {
                    let filename = field.file_name().unwrap_or("unknown").to_string();
                    match read_torrent_field(field).await {
                        Ok(summary) => import.add(&state.app, &filename, summary).await,
                        Err(TorrentFieldError::Read(e)) => {
                            import.add_error(format!("{filename}: failed to read: {e}"));
                        }
                        Err(TorrentFieldError::Parse(e)) => {
                            import.add_error(format!("{filename}: {e}"));
                        }
                    }
                }
                _ => {}
            },
            Ok(None) => break,
            Err(e) => {
                import.add_error(format!("Multipart parse error: {e}"));
                break;
            }
        }
    }

    if import.is_empty() {
        return ApiError::response(StatusCode::BAD_REQUEST, "No torrent files provided");
    }

    ApiSuccess::response(import.run(&state.app, &config).await)
}

pub async fn grid_import_folder(
    State(state): State<ServerState>,
    Json(request): Json<GridImportFolderRequest>,
) -> Response {
    let path = std::path::Path::new(&request.path);
    if !path.is_dir() {
        return ApiError::response(
            StatusCode::BAD_REQUEST,
            format!("Directory not found: {}", request.path),
        );
    }

    match GridImport::from_folder(&state.app, path).await {
        Ok(import) => ApiSuccess::response(import.run(&state.app, &request.config).await),
        Err(e) => ApiError::response(
            StatusCode::INTERNAL_SERVER_ERROR,
            format!("Failed to read directory: {e}"),
        ),
    }
}

pub async fn grid_start(
    State(state): State<ServerState>,
    Json(request): Json<GridIdsRequest>,
) -> Response {
    spawn_grid_action(state, request.ids, GridAction::Start);
    ApiSuccess::response(GridActionResponse { succeeded: Vec::new(), failed: Vec::new() })
}

pub async fn grid_stop(
    State(state): State<ServerState>,
    Json(request): Json<GridIdsRequest>,
) -> Response {
    spawn_grid_action(state, request.ids, GridAction::Stop);
    ApiSuccess::response(GridActionResponse { succeeded: Vec::new(), failed: Vec::new() })
}

pub async fn grid_pause(
    State(state): State<ServerState>,
    Json(request): Json<GridIdsRequest>,
) -> Response {
    let (succeeded, failed) = grid_action_concurrent(&state, request.ids, GridAction::Pause).await;
    ApiSuccess::response(GridActionResponse { succeeded, failed })
}

pub async fn grid_resume(
    State(state): State<ServerState>,
    Json(request): Json<GridIdsRequest>,
) -> Response {
    let (succeeded, failed) = grid_action_concurrent(&state, request.ids, GridAction::Resume).await;
    ApiSuccess::response(GridActionResponse { succeeded, failed })
}

pub async fn grid_delete(
    State(state): State<ServerState>,
    Json(request): Json<GridDeleteRequest>,
) -> Response {
    let (ids, mut failed) = if request.delete_files {
        state.delete_watch_files(request.ids).await
    } else {
        (request.ids, Vec::new())
    };
    let (deleted, not_deleted) = state.delete_instances(&ids, true).await;
    failed.extend(not_deleted);
    let succeeded = deleted.into_iter().map(|item| item.id).collect();
    let failed = failed.into_iter().map(named_error).collect();
    ApiSuccess::response(GridActionResponse { succeeded, failed })
}

pub async fn grid_update_config(
    State(state): State<ServerState>,
    Json(request): Json<GridUpdateConfigRequest>,
) -> Response {
    let faker_config: FakerConfig = request.config.into();
    let entries: Vec<_> = {
        let instances = state.app.instances.read().await;
        request
            .ids
            .into_iter()
            .map(|id| {
                let mut config = faker_config.clone();
                if let Some(instance) = instances.get(&id) {
                    config.workflow.clone_from(&instance.config.workflow);
                }
                (id, config)
            })
            .collect()
    };
    let (succeeded, failed_pairs) = state.app.bulk_update_configs(entries).await;
    let failed = failed_pairs
        .into_iter()
        .map(|(id, error)| GridActionError { id, error: error.to_string() })
        .collect();
    ApiSuccess::response(GridActionResponse { succeeded, failed })
}

pub async fn grid_tag(
    State(state): State<ServerState>,
    Json(request): Json<GridTagRequest>,
) -> Response {
    match state.app.grid_update_tags(&request.ids, &request.add_tags, &request.remove_tags).await {
        Ok(count) => ApiSuccess::response(serde_json::json!({ "updated": count })),
        Err(e) => ApiError::response(StatusCode::INTERNAL_SERVER_ERROR, e),
    }
}

pub async fn grid_proxy(
    State(state): State<ServerState>,
    Json(request): Json<GridProxyRequest>,
) -> Response {
    match state.app.assign_proxy(&request.ids, &request.proxy).await {
        Ok(count) => ApiSuccess::response(serde_json::json!({ "updated": count })),
        Err(e @ ServiceError::Persistence(_)) => {
            ApiError::response(StatusCode::INTERNAL_SERVER_ERROR, e)
        }
        Err(e) => ApiError::response(StatusCode::BAD_REQUEST, e),
    }
}

pub async fn list_summaries(State(state): State<ServerState>) -> Response {
    let summaries: Vec<InstanceSummary> = state.app.list_instance_summaries().await;
    ApiSuccess::response(summaries)
}

#[derive(Deserialize)]
pub struct SetTagsRequest {
    pub tags: Vec<String>,
}

pub async fn set_instance_tags(
    State(state): State<ServerState>,
    Path(id): Path<String>,
    Json(request): Json<SetTagsRequest>,
) -> Response {
    match state.app.update_instance_tags(&id, request.tags).await {
        Ok(()) => ApiSuccess::response(serde_json::json!({ "id": id })),
        Err(e) => ApiError::response(StatusCode::NOT_FOUND, e),
    }
}

pub async fn grid_bulk_update_configs(
    State(state): State<ServerState>,
    Json(entries): Json<Vec<GridBulkUpdateConfigEntry>>,
) -> Response {
    let pairs: Vec<(String, FakerConfig)> = entries.into_iter().map(|e| (e.id, e.config)).collect();
    let (succeeded, failed_pairs) = state.app.bulk_update_configs(pairs).await;

    let failed = failed_pairs.into_iter().map(named_error).collect();

    ApiSuccess::response(GridActionResponse { succeeded, failed })
}

#[derive(Clone, Copy)]
enum GridAction {
    Start,
    Stop,
    Pause,
    Resume,
}

impl GridAction {
    const fn label(self) -> &'static str {
        match self {
            Self::Start => "grid_start",
            Self::Stop => "grid_stop",
            Self::Pause => "grid_pause",
            Self::Resume => "grid_resume",
        }
    }

    async fn run(self, app: &AppState, id: &str) -> Result<(), ServiceError> {
        match self {
            Self::Start => app.start_instance(id).await,
            Self::Stop => app.stop_instance(id).await.map(|_| ()),
            Self::Pause => app.pause_instance(id).await,
            Self::Resume => app.resume_instance(id).await,
        }
    }
}

fn spawn_grid_action(state: ServerState, ids: Vec<String>, action: GridAction) {
    tokio::spawn(async move {
        for id in &ids {
            let _guard = state.app.requests.read().await;
            if let Err(e) = action.run(&state.app, id).await {
                tracing::warn!("Background {} failed for {}: {}", action.label(), id, e);
            }
        }
    });
}

async fn grid_action_concurrent(
    state: &ServerState,
    ids: Vec<String>,
    action: GridAction,
) -> (Vec<String>, Vec<GridActionError>) {
    let mut set = JoinSet::new();

    for id in ids {
        let state = state.clone();
        set.spawn(async move {
            let result = action.run(&state.app, &id).await;
            (id, result)
        });
    }

    let mut succeeded = Vec::new();
    let mut failed = Vec::new();

    while let Some(join_result) = set.join_next().await {
        match join_result {
            Ok((id, Ok(()))) => succeeded.push(id),
            Ok((id, Err(e))) => failed.push(GridActionError { id, error: e.to_string() }),
            Err(e) => {
                tracing::warn!("Grid action task panicked: {}", e);
            }
        }
    }

    (succeeded, failed)
}

pub fn router() -> Router<ServerState> {
    Router::new()
        .route("/grid/import", post(grid_import))
        .layer(DefaultBodyLimit::max(512 * 1024 * 1024))
        .route("/grid/import-folder", post(grid_import_folder))
        .route("/grid/start", post(grid_start))
        .route("/grid/stop", post(grid_stop))
        .route("/grid/pause", post(grid_pause))
        .route("/grid/resume", post(grid_resume))
        .route("/grid/delete", post(grid_delete))
        .route("/grid/update-config", post(grid_update_config))
        .route("/grid/bulk-update-configs", post(grid_bulk_update_configs))
        .route("/grid/tag", post(grid_tag))
        .route("/grid/proxy", post(grid_proxy))
        .route("/instances/summary", get(list_summaries))
        .route("/instances/{id}/tags", put(set_instance_tags))
}

#[cfg(test)]
mod tests {
    use super::is_torrent_upload_field;

    #[test]
    fn torrent_upload_field_accepts_known_names() {
        assert!(is_torrent_upload_field(Some("file"), None));
        assert!(is_torrent_upload_field(Some("files"), None));
    }

    #[test]
    fn torrent_upload_field_accepts_named_file_parts() {
        assert!(is_torrent_upload_field(Some("upload"), Some("sample.torrent")));
        assert!(is_torrent_upload_field(None, Some("sample.torrent")));
    }

    #[test]
    fn torrent_upload_field_skips_config_and_empty_parts() {
        assert!(!is_torrent_upload_field(Some("config"), None));
        assert!(!is_torrent_upload_field(Some("unknown"), None));
        assert!(!is_torrent_upload_field(None, None));
    }
}
