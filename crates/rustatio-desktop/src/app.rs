use rustatio_core::config::AppConfig;
use rustatio_core::peer_listener::PeerListenerService;
use rustatio_core::proxy;
use rustatio_core::torrent::CatalogService;
use std::collections::HashMap;
use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::Duration;
use tauri::ipc::Invoke;
use tauri::{App, AppHandle, Manager, RunEvent, Window, WindowEvent};
use tokio::sync::{Mutex, RwLock};

use crate::commands;
use crate::mcp;
use crate::peer_port::PeerPort;
use crate::persistence;
use crate::persistence::{PersistedInstance, PersistedState};
use crate::portable;
use crate::restore;
use crate::scheduler;
use crate::settings::Settings;
use crate::state::AppState;
use crate::tray;
use crate::watch;

const AUTO_SAVE_INTERVAL: Duration = Duration::from_secs(30);

pub fn run() {
    env_logger::Builder::from_env(env_logger::Env::default().default_filter_or("info")).init();

    if let Some(dir) = portable::data_dir()
        && let Err(error) = portable::prepare_data_dir(dir)
    {
        log::error!("{error}");
        show_startup_error(&error);
        return;
    }
    if let Some(exe) = portable::exe() {
        std::thread::spawn(move || portable::remove_old_exe(exe));
    }

    log::info!("Starting Rustatio v{} (Multi-Instance)", env!("CARGO_PKG_VERSION"));

    let config = AppConfig::load_or_default_at(&portable::config_path());
    let mut saved = persistence::load_state();
    let saved_instances = std::mem::take(&mut saved.instances);
    let state = initial_state(config, &saved);

    let mut context = tauri::generate_context!();
    let mut updater = tauri_plugin_updater::Builder::new();
    if portable::data_dir().is_some() {
        // Absolute WebView2 profile paths require the window builder.
        context.config_mut().app.windows[0].create = false;
        updater = updater.target(portable::update_target());
    }

    let app = tauri::Builder::default()
        .plugin(updater.build())
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_process::init())
        .plugin(tauri_plugin_shell::init())
        .plugin(tauri_plugin_os::init())
        .plugin(tauri_plugin_http::init())
        .plugin(mcp::plugin())
        .manage(state)
        .invoke_handler(command_handler())
        .setup(move |app| setup(app, saved_instances))
        .on_window_event(ask_before_closing)
        .build(context)
        .expect("error while building tauri application");

    app.run(move |app_handle, event| {
        if matches!(event, RunEvent::Exit) {
            log::info!("Application exiting, saving final state...");
            let state = app_handle.state::<AppState>();
            restore::save_state_sync(state.inner());
        }
    });
}

/// Show an error before any window exists. Only portable Windows builds need it.
fn show_startup_error(error: &str) {
    // Pass the message as data: PowerShell also treats curly quotes in paths as delimiters.
    let _ = std::process::Command::new("powershell.exe")
        .args([
            "-NoProfile",
            "-NonInteractive",
            "-WindowStyle",
            "Hidden",
            "-Command",
            "Add-Type -AssemblyName PresentationFramework; [System.Windows.MessageBox]::Show($env:RUSTATIO_ERROR, 'Rustatio') | Out-Null",
        ])
        .env("RUSTATIO_ERROR", error)
        .status();
}

fn initial_state(config: AppConfig, saved: &PersistedState) -> AppState {
    let client = saved
        .proxy_settings
        .as_ref()
        .map_or_else(|| proxy::build_client(None).unwrap_or_default(), proxy::restore_client);

    let http_client = Arc::new(RwLock::new(client));
    let versions_path = portable::data_dir()
        .map_or_else(CatalogService::default_cache_path, |dir| dir.join("client-versions.json"));

    AppState {
        fakers: Arc::default(),
        catalog: Arc::new(CatalogService::new_with_client(
            versions_path,
            None,
            Arc::clone(&http_client),
        )),
        next_instance_id: Arc::new(RwLock::new(saved.next_instance_id.max(1))),
        config: Arc::new(RwLock::new(config)),
        http_client,
        settings: Settings::from_saved(saved),
        watch: Arc::default(),
        should_exit: Arc::default(),
        close_prompt_open: Arc::default(),
        peer_port: PeerPort::default(),
        save_lock: Arc::default(),
    }
}

fn command_handler() -> impl Fn(Invoke) -> bool + Send + Sync + 'static {
    tauri::generate_handler![
        commands::create_instance,
        commands::delete_instance,
        commands::list_instances,
        commands::load_torrent,
        commands::load_instance_torrent,
        commands::get_instance_torrent,
        commands::get_instance_summary,
        commands::update_instance_config,
        commands::get_config,
        commands::update_config,
        commands::start_faker,
        commands::stop_faker,
        commands::update_faker,
        commands::update_stats_only,
        commands::get_stats,
        commands::scrape_tracker,
        commands::pause_faker,
        commands::resume_faker,
        commands::recover_tracker_faker,
        commands::get_client_types,
        commands::get_client_infos,
        commands::refresh_client_infos,
        commands::get_network_status,
        commands::lookup_public_ip,
        commands::get_proxy_settings,
        commands::set_proxy_settings,
        commands::test_proxy,
        commands::get_proxies,
        commands::set_proxies,
        commands::write_file,
        commands::set_log_level,
        commands::detect_linux_package_type,
        commands::install_portable_update,
        commands::grid_import_folder,
        commands::grid_import_files,
        commands::grid_start,
        commands::grid_stop,
        commands::grid_pause,
        commands::grid_resume,
        commands::grid_delete,
        commands::grid_update_config,
        commands::bulk_update_configs,
        commands::grid_tag,
        commands::grid_proxy,
        commands::set_instance_tags,
        commands::list_summaries,
        commands::get_watch_status,
        commands::list_watch_files,
        commands::delete_watch_file,
        commands::reload_watch_file,
        commands::reload_all_watch_files,
        commands::get_watch_config,
        commands::set_watch_config,
        commands::get_mcp_status,
        commands::set_mcp_enabled,
        commands::set_mcp_read_only,
        commands::get_mcp_connection_configs,
        commands::rotate_mcp_token,
        commands::respond_mcp_access,
        commands::get_default_config,
        commands::set_default_config,
        commands::clear_default_config,
        commands::list_custom_presets,
        commands::get_workflows,
        commands::save_workflows,
        commands::upsert_custom_preset,
        commands::delete_custom_preset,
        commands::get_default_preset,
        commands::set_default_preset,
        commands::clear_default_preset,
        commands::close_to_tray,
        commands::quit_app,
        commands::cancel_close_prompt,
    ]
}

fn setup(
    app: &App,
    saved_instances: HashMap<u32, PersistedInstance>,
) -> Result<(), Box<dyn std::error::Error>> {
    if let Some(dir) = portable::data_dir() {
        tauri::WebviewWindowBuilder::from_config(app, &app.config().app.windows[0])?
            .data_directory(dir.join("WebView2"))
            .initialization_script("window.__RUSTATIO_PORTABLE__ = true;")
            .build()?;
    }
    rustatio_core::logger::init_logger(app.handle().clone());

    let state = app.state::<AppState>().inner().clone();
    tray::install(app, &state.should_exit)?;
    start_peer_listener(&state);

    let catalog = Arc::clone(&state.catalog);
    tauri::async_runtime::spawn(async move {
        catalog.refresh(false).await;
    });
    tauri::async_runtime::spawn(start_services(
        app.handle().clone(),
        state.clone(),
        saved_instances,
    ));
    tauri::async_runtime::spawn(save_periodically(state));
    Ok(())
}

fn start_peer_listener(state: &AppState) {
    let mut status = tauri::async_runtime::block_on(async {
        let mut listener = PeerListenerService::new();
        listener.start(Arc::new(restore::DesktopPeerLookup { fakers: Arc::clone(&state.fakers) }));
        let status = listener.subscribe();
        state.attach_peer_listener(Arc::new(Mutex::new(listener))).await;
        status
    });

    let state = state.clone();
    tauri::async_runtime::spawn(async move {
        while status.changed().await.is_ok() {
            let current = status.borrow().clone();
            state.set_peer_listener_status(current).await;
        }
    });
}

/// Restore the saved instances, then start what depends on them.
async fn start_services(
    app: AppHandle,
    state: AppState,
    saved_instances: HashMap<u32, PersistedInstance>,
) {
    let watch_settings = state.settings.watch.read().await.clone();
    let auto_start = watch_settings.clone().unwrap_or_default().auto_start;
    restore::restore_saved_instances(app.clone(), state.clone(), saved_instances, auto_start).await;

    let default_config = Arc::clone(&state.settings.default_config);
    let mut watch = watch::build_watch_service(state.clone(), default_config, watch_settings);
    if let Err(e) = watch.start() {
        log::error!("Failed to start watch service: {e}");
    }
    *state.watch.write().await = Some(watch);

    mcp::autostart(app.clone()).await;

    // Start after the watch service is installed so scheduled
    // watch-folder deletions can update its loaded hashes.
    scheduler::spawn(state, app);
}

async fn save_periodically(state: AppState) {
    loop {
        tokio::time::sleep(AUTO_SAVE_INTERVAL).await;
        let state = state.clone();
        let _ = tokio::task::spawn_blocking(move || restore::save_state_blocking(state)).await;
    }
}

fn ask_before_closing(window: &Window, event: &WindowEvent) {
    let WindowEvent::CloseRequested { api, .. } = event else { return };
    let state = window.state::<AppState>();
    if state.should_exit.load(Ordering::Relaxed) {
        return;
    }

    api.prevent_close();
    tray::show_exit_prompt(window.app_handle(), &state.close_prompt_open);
}

#[cfg(test)]
mod tests {
    use super::*;
    use rustatio_core::proxy::ProxySettings;

    #[tokio::test]
    async fn an_unusable_saved_default_proxy_is_kept_and_blocks_traffic()
    -> Result<(), Box<dyn std::error::Error>> {
        let settings = ProxySettings {
            enabled: true,
            url: "ftp://proxy:21".to_string(),
            ..ProxySettings::default()
        };
        let saved =
            PersistedState { proxy_settings: Some(settings.clone()), ..PersistedState::new() };
        let state = initial_state(AppConfig::default(), &saved);

        assert_eq!(state.proxy_settings().await, settings);
        assert!(state.client_for(None).await?.uses_proxy(), "it would connect directly");
        Ok(())
    }
}
