use axum::{middleware, routing::get, Router};
use std::net::SocketAddr;
use std::sync::Arc;
use std::time::Duration;
use tokio::signal;
use tokio::sync::{oneshot, OwnedRwLockWriteGuard, RwLock};
use tower_http::cors::{Any, CorsLayer};
use tower_http::trace::{MakeSpan, TraceLayer};
use tracing_subscriber::layer::SubscriberExt;
use utoipa::OpenApi;
use utoipa_swagger_ui::SwaggerUi;

use crate::api::{ApiDoc, ServerState};
use crate::services::{
    AppState, Scheduler, ServerPeerLookup, VpnPortSync, VpnPortSyncConfig, WatchConfig,
    WatchDisabledReason, WatchService,
};
use crate::util::BroadcastLayer;
use crate::{api, mcp, util};
use rustatio_core::PeerListenerService;

/// Logs only the request path, never the query string, so secrets passed as
/// `?token=` (SSE endpoints) are not written to access logs.
#[derive(Clone, Copy)]
struct PathOnlyMakeSpan;

impl<B> MakeSpan<B> for PathOnlyMakeSpan {
    fn make_span(&mut self, request: &axum::http::Request<B>) -> tracing::Span {
        tracing::debug_span!(
            "request",
            method = %request.method(),
            path = %request.uri().path(),
            version = ?request.version(),
        )
    }
}

pub async fn run() {
    tracing_log::LogTracer::init().expect("Failed to set logger");

    let data_dir = std::env::var("DATA_DIR").unwrap_or_else(|_| "/data".to_string());
    let state = AppState::new(&data_dir);

    let default_filter = "rustatio_server=info,rustatio_core=trace,log=trace,tower_http=info,hyper=info,reqwest=info";
    let subscriber = tracing_subscriber::registry()
        .with(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| default_filter.into()),
        )
        .with(BroadcastLayer::new(state.log_sender.clone()))
        .with(tracing_subscriber::fmt::layer());

    tracing::subscriber::set_global_default(subscriber).expect("Failed to set subscriber");

    let (_, mut pending) = state.restore().await;

    let catalog = Arc::clone(&state.catalog);
    tokio::spawn(async move {
        catalog.refresh(false).await;
    });

    let mut scheduler = Scheduler::new();

    let mut peer_listener = PeerListenerService::new();
    peer_listener.start(Arc::new(ServerPeerLookup { instances: Arc::clone(&state.instances) }));
    let peer_listener = Arc::new(tokio::sync::Mutex::new(peer_listener));
    let peer_listener_status = {
        let guard = peer_listener.lock().await;
        guard.subscribe()
    };
    let state_for_listener = state.clone();
    tokio::spawn(async move {
        let mut rx = peer_listener_status;
        loop {
            if rx.changed().await.is_err() {
                break;
            }
            let status = rx.borrow().clone();
            state_for_listener.set_peer_listener_status(status).await;
        }
    });
    state.attach_peer_listener(Arc::clone(&peer_listener)).await;

    let mut vpn_port_sync = VpnPortSync::new();
    let vpn_port_sync_config = VpnPortSyncConfig::from_env();

    let (mut watch_config, disabled_reason) = WatchConfig::from_env();

    if let Some(settings) = state.get_watch_settings_optional().await {
        watch_config.max_depth = settings.max_depth;
        watch_config.auto_start = settings.auto_start;
    }

    if let Some(reason) = &disabled_reason {
        match reason {
            WatchDisabledReason::ExplicitlyDisabled => {
                tracing::info!("Watch folder service disabled via WATCH_ENABLED=false");
            }
            WatchDisabledReason::DirectoryNotFound => {
                tracing::info!(
                    "Watch folder service disabled: directory '{}' not found. \
                    To enable, mount a volume to {} or set WATCH_ENABLED=true to auto-create it.",
                    watch_config.watch_dir.display(),
                    watch_config.watch_dir.display()
                );
            }
        }
    }

    let watch_service = WatchService::new(watch_config, state.clone());
    let watch_service = Arc::new(RwLock::new(watch_service));

    let port: u16 = std::env::var("PORT").ok().and_then(|p| p.parse().ok()).unwrap_or(8080);
    let cors = CorsLayer::new().allow_origin(Any).allow_methods(Any).allow_headers(Any);

    let mcp_config = mcp::config();
    let mcp_clients = mcp_config.map(|_| Arc::new(mcp::McpClients::default()));
    let server_state = ServerState {
        app: state.clone(),
        watch: Arc::clone(&watch_service),
        mcp: mcp_clients.clone(),
    };
    let mcp_state = server_state.clone();
    let (updates, mut restart) = crate::updates::start();
    let mut app = Router::new()
        .route("/health", get(|| async { "OK" }))
        .merge(
            SwaggerUi::new("/docs").url("/api-docs/openapi.json", ApiDoc::openapi()).config(
                utoipa_swagger_ui::Config::default()
                    .persist_authorization(true)
                    .try_it_out_enabled(true),
            ),
        )
        .nest("/api", api::public_router())
        .nest(
            "/api",
            api::router()
                .layer(middleware::from_fn_with_state(Arc::clone(&state.requests), admit))
                .merge(updates)
                .layer(middleware::from_fn(api::middleware::auth_middleware)),
        )
        .fallback(util::static_handler)
        .with_state(server_state);

    if let (Some(config), Some(clients)) = (mcp_config, mcp_clients) {
        app = app.merge(mcp::router(mcp_state, config, clients));
    }
    let app = app.layer(cors).layer(TraceLayer::new_for_http().make_span_with(PathOnlyMakeSpan));

    let addr = SocketAddr::from(([0, 0, 0, 0], port));
    tracing::info!("Rustatio server starting on http://{}", addr);
    tracing::info!("Web UI available at http://localhost:{}", port);
    tracing::info!("API documentation at http://localhost:{}/docs", port);
    tracing::info!("Data directory: {}", data_dir);

    if api::middleware::is_auth_enabled() {
        tracing::info!("Authentication enabled (AUTH_TOKEN is set)");
    } else {
        tracing::warn!("Authentication disabled - API is open to all. Set AUTH_TOKEN to enable.");
    }

    let (shutdown_tx, shutdown_rx) = oneshot::channel();
    let listener = tokio::net::TcpListener::bind(addr).await.expect("failed to bind TCP listener");
    let mut server = tokio::spawn(async move {
        axum::serve(listener, app)
            .with_graceful_shutdown(async {
                let _ = shutdown_rx.await;
            })
            .await
    });
    let mut stopped = true;
    let mut recovering = false;
    let (update, _exclusive) = loop {
        if stopped {
            scheduler.start(state.clone(), std::mem::take(&mut pending));
            vpn_port_sync.start(state.clone(), vpn_port_sync_config);
            let started = if recovering {
                watch_service.write().await.resume()
            } else {
                watch_service.write().await.start()
            };
            if let Err(error) = started {
                tracing::error!("Failed to start watch folder service: {error}");
            }
            stopped = false;
        }
        let update = tokio::select! {
            () = shutdown_signal() => None,
            Some(request) = restart.recv() => Some(request),
            result = &mut server => {
                tracing::error!("HTTP server stopped unexpectedly: {result:?}");
                std::process::exit(1);
            }
        };
        // Hold the exclusive guard through exec. SSE responses have already
        // returned from their handlers and do not hold request guards.
        let Some(exclusive) = drain(&state.requests, Duration::from_secs(40)).await else {
            tracing::error!("Timed out draining active requests");
            if let Some(request) = update {
                request.failed().await;
                // Services are still running.
                continue;
            }
            // Never snapshot while a handler may still be mutating state.
            // Leaving the last persisted snapshot intact is safer than saving
            // a concurrent mix of old and new instance state.
            tracing::error!("Aborting shutdown because active requests did not drain");
            std::process::exit(1);
        };
        tokio::join!(scheduler.shutdown(), vpn_port_sync.shutdown(), async {
            watch_service.write().await.stop().await;
        });
        if let Some(request) = update {
            if let Err(error) = state.save_state().await {
                tracing::error!("Update cancelled: failed to save state: {error}");
                pending = state.pending_restores().await;
                recovering = true;
                request.failed().await;
                stopped = true;
                continue;
            }
            break (Some(request.staged), exclusive);
        }
        break (None, exclusive);
    };
    let _ = shutdown_tx.send(());
    // Long-lived SSE clients may never close voluntarily.
    match tokio::time::timeout(std::time::Duration::from_secs(3), &mut server).await {
        Err(_) => {
            server.abort();
            if let Err(error) = server.await {
                if !error.is_cancelled() {
                    tracing::error!("HTTP shutdown failed: {error}");
                }
            }
        }
        Ok(Ok(Ok(()))) => {}
        Ok(result) => tracing::error!("HTTP shutdown failed: {result:?}"),
    }
    peer_listener.lock().await.shutdown().await;
    if update.is_some() {
        if tokio::time::timeout(Duration::from_secs(45), state.shutdown_all()).await.is_err() {
            tracing::warn!("Tracker shutdown deadline reached; continuing restart");
        }
    } else {
        state.shutdown_all().await;
        if let Err(error) = state.save_state().await {
            tracing::error!("Failed to save state on shutdown: {error}");
        }
    }
    #[cfg(unix)]
    if let Some(staged) = update {
        if let Err(error) = staged.restart() {
            tracing::error!("Failed to restart server: {error}");
            std::process::exit(1);
        }
    }

    tracing::info!("Server shutdown complete");
}

async fn drain(requests: &Arc<RwLock<()>>, grace: Duration) -> Option<OwnedRwLockWriteGuard<()>> {
    tokio::time::timeout(grace, Arc::clone(requests).write_owned()).await.ok()
}

async fn admit(
    axum::extract::State(requests): axum::extract::State<Arc<RwLock<()>>>,
    request: axum::extract::Request,
    next: middleware::Next,
) -> Result<axum::response::Response, axum::http::StatusCode> {
    let _guard = requests.try_read().map_err(|_| axum::http::StatusCode::SERVICE_UNAVAILABLE)?;
    Ok(next.run(request).await)
}

#[tokio::test]
async fn snapshot_excludes_requests_until_recovery() -> anyhow::Result<()> {
    use axum::{body::Body, http::StatusCode};
    use tower::ServiceExt;

    let gate = Arc::new(RwLock::new(()));
    let app = Router::new()
        .route("/", get(|| async { "ok" }))
        .layer(middleware::from_fn_with_state(Arc::clone(&gate), admit));
    let request = || app.clone().oneshot(axum::http::Request::new(Body::empty()));
    let snapshot = gate.write().await;
    assert_eq!(request().await?.status(), StatusCode::SERVICE_UNAVAILABLE);
    drop(snapshot);
    assert_eq!(request().await?.status(), StatusCode::OK);
    Ok(())
}

#[tokio::test]
async fn drain_times_out_until_active_readers_finish() {
    let gate = Arc::new(RwLock::new(()));
    let reader = gate.read().await;
    assert!(drain(&gate, Duration::from_millis(10)).await.is_none());
    drop(reader);
    assert!(drain(&gate, Duration::from_millis(100)).await.is_some());
}

async fn shutdown_signal() {
    let ctrl_c = async {
        signal::ctrl_c().await.expect("failed to install Ctrl+C handler");
    };

    #[cfg(unix)]
    let terminate = async {
        signal::unix::signal(signal::unix::SignalKind::terminate())
            .expect("failed to install signal handler")
            .recv()
            .await;
    };

    #[cfg(not(unix))]
    let terminate = std::future::pending::<()>();

    tokio::select! {
        () = ctrl_c => {},
        () = terminate => {},
    }

    tracing::info!("Shutdown signal received, stopping server...");
}
