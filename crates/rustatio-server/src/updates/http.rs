use super::{
    binary,
    release::{self, Update, CURRENT},
    Deployment,
};
use crate::api::{
    common::{ApiError, ApiSuccess, EmptyData},
    ServerState,
};
use axum::{
    extract::State,
    http::{HeaderMap, StatusCode},
    response::{IntoResponse, Response},
    routing::get,
    Json, Router,
};
use serde::{Deserialize, Serialize};
use std::{sync::Arc, time::Duration};
use tokio::sync::{mpsc, Mutex};
use utoipa::ToSchema;

#[cfg(test)]
#[path = "http_tests.rs"]
mod tests;

const CHECK_INTERVAL: Duration = Duration::from_hours(6);
const RETRY_INTERVAL: Duration = Duration::from_mins(5);

const fn refresh_delay(failed: bool) -> Duration {
    if failed {
        RETRY_INTERVAL
    } else {
        CHECK_INTERVAL
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "lowercase")]
pub enum Phase {
    Checking,
    Idle,
    Downloading,
    Verifying,
    Restarting,
    Failed,
}

struct Cache {
    update: Option<Update>,
    writable: bool,
    phase: Phase,
}

#[derive(Clone)]
pub struct Service {
    current: &'static str,
    deployment: Deployment,
    cache: Arc<Mutex<Cache>>,
    restart: mpsc::Sender<Restart>,
}

pub struct Restart {
    pub staged: binary::Staged,
    cache: Arc<Mutex<Cache>>,
}

impl Restart {
    pub async fn failed(self) {
        self.cache.lock().await.phase = Phase::Failed;
    }
}

#[derive(Serialize, ToSchema)]
pub struct Status {
    current: &'static str,
    latest: Option<String>,
    deployment: Deployment,
    installable: bool,
    phase: Phase,
}

#[derive(Deserialize, ToSchema)]
pub struct Install {
    version: String,
}

pub fn start() -> (Router<ServerState>, mpsc::Receiver<Restart>) {
    let (restart, receiver) = mpsc::channel(1);
    let phase = if release::stamped(CURRENT) { Phase::Checking } else { Phase::Idle };
    let service = Service {
        current: CURRENT,
        deployment: Deployment::current(),
        cache: Arc::new(Mutex::new(Cache { update: None, phase, writable: false })),
        restart,
    };
    if phase == Phase::Checking {
        tokio::spawn(refresh(Arc::clone(&service.cache), service.deployment));
    }
    (Router::new().route("/updates", get(status).post(install)).with_state(service), receiver)
}

async fn refresh(cache: Arc<Mutex<Cache>>, deployment: Deployment) {
    loop {
        let result = release::check().await;
        let failed = result.is_err();
        let writable = deployment == Deployment::Standalone
            && binary::prepare()
                .inspect_err(|error| {
                    tracing::warn!("Server requires manual updates: {error}");
                })
                .is_ok();
        let mut state = cache.lock().await;
        if matches!(state.phase, Phase::Checking | Phase::Idle | Phase::Failed) {
            state.writable = writable;
            match result {
                Ok(update) => state.update = update,
                Err(error) => tracing::warn!("Server update check failed: {error}"),
            }
            if state.phase == Phase::Checking {
                state.phase = Phase::Idle;
            }
        }
        drop(state);
        tokio::time::sleep(refresh_delay(failed)).await;
    }
}

#[utoipa::path(get, path = "/updates", tag = "updates", security(("bearer_auth" = [])),
    responses((status = 200, description = "Server release and installation status", body = ApiSuccess<Status>)))]
pub async fn status(State(service): State<Service>) -> Response {
    let cache = service.cache.lock().await;
    let update = cache.update.as_ref().filter(|_| release::stamped(service.current));
    ApiSuccess::response(Status {
        current: service.current,
        latest: update.map(|u| u.version.clone()),
        deployment: service.deployment,
        installable: service.deployment == Deployment::Standalone
            && cache.writable
            && update.is_some_and(|u| u.digest.is_some()),
        phase: cache.phase,
    })
}

// The general API allows CORS. Reject cross-origin browser requests for this action.
fn same_origin(headers: &HeaderMap) -> bool {
    if let Some(site) = headers.get("sec-fetch-site") {
        return site == "same-origin";
    }
    headers.get("origin").is_none_or(|origin| {
        origin.to_str().ok().and_then(|s| s.split_once("://")).is_some_and(|(scheme, host)| {
            matches!(scheme, "http" | "https") && headers.get("host").is_some_and(|h| h == host)
        })
    })
}

#[utoipa::path(post, path = "/updates", tag = "updates", security(("bearer_auth" = [])),
    request_body = Install, responses(
        (status = 202, description = "Installation started", body = ApiSuccess<EmptyData>),
        (status = 403, description = "Cross-origin request or unsupported deployment", body = ApiError),
        (status = 409, description = "Version unavailable or installation in progress", body = ApiError)))]
pub async fn install(
    State(service): State<Service>,
    headers: HeaderMap,
    Json(request): Json<Install>,
) -> Response {
    if !release::stamped(service.current)
        || service.deployment != Deployment::Standalone
        || !same_origin(&headers)
    {
        return ApiError::response(StatusCode::FORBIDDEN, "Installation unavailable");
    }
    let mut cache = service.cache.lock().await;
    if !cache.writable {
        return ApiError::response(StatusCode::FORBIDDEN, "Manual update required");
    }
    let Some(update) = cache.update.clone().filter(|u| {
        matches!(cache.phase, Phase::Idle | Phase::Failed)
            && u.version == request.version
            && u.digest.is_some()
    }) else {
        return ApiError::response(
            StatusCode::CONFLICT,
            "Update unavailable or already in progress",
        );
    };
    cache.phase = Phase::Downloading;
    drop(cache);
    tokio::spawn(async move {
        if let Err(error) = stage(&service, update).await {
            tracing::error!("Server update failed: {error}");
            service.cache.lock().await.phase = Phase::Failed;
        }
    });
    (StatusCode::ACCEPTED, Json(ApiSuccess::new(EmptyData {}))).into_response()
}

async fn stage(service: &Service, update: Update) -> anyhow::Result<()> {
    let path = binary::prepare()?;
    let bytes = release::download(&update.version).await?;
    service.cache.lock().await.phase = Phase::Verifying;
    let digest = update.digest.ok_or_else(|| anyhow::anyhow!("missing release digest"))?;
    let staged =
        tokio::task::spawn_blocking(move || binary::stage(&path, &bytes, &digest, &update.version))
            .await??;
    service.cache.lock().await.phase = Phase::Restarting;
    service.restart.send(Restart { staged, cache: Arc::clone(&service.cache) }).await?;
    Ok(())
}
