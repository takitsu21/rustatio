use rustatio_core::config::AppConfig;
use rustatio_core::peer_listener::{PeerListenerService, PeerListenerStatus};
use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use tauri::{Manager, RunEvent, WindowEvent};
use tokio::sync::RwLock;

use crate::commands;
use crate::mcp;
use crate::persistence;
use crate::portable;
use crate::restore;
use crate::scheduler;
use crate::state::AppState;
use crate::tray;
use crate::watch;

pub fn run() {
    env_logger::Builder::from_env(env_logger::Env::default().default_filter_or("info")).init();

    if let Some(dir) = portable::data_dir() {
        if let Err(error) = portable::prepare_data_dir(dir) {
            log::error!("{error}");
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
                .env("RUSTATIO_ERROR", &error)
                .status();
            return;
        }
    }

    log::info!("Starting Rustatio v{} (Multi-Instance)", env!("CARGO_PKG_VERSION"));

    let config = AppConfig::load_or_default_at(&portable::config_path());

    let saved_state = persistence::load_state();
    let next_id = saved_state.next_instance_id.max(1);
    let saved_instances_map = saved_state.instances;
    let saved_default_config = saved_state.default_config.clone();
    let saved_default_preset = saved_state.default_preset;
    let saved_custom_presets = saved_state.custom_presets;
    let saved_watch_settings = saved_state.watch_settings;
    let saved_proxy_settings = saved_state.proxy_settings;
    let saved_mcp_settings = saved_state.mcp;

    // Keep references for exit handler
    let fakers_for_exit = Arc::new(RwLock::new(HashMap::new()));
    let next_id_for_exit = Arc::new(RwLock::new(next_id));

    let should_exit = Arc::new(AtomicBool::new(false));
    let close_prompt_open = Arc::new(AtomicBool::new(false));

    // Only keep the saved proxy settings when the client builds: invalid
    // settings must not be reported as active while traffic bypasses them.
    let mut initial_http_client = rustatio_core::proxy::build_client(None).unwrap_or_default();
    let mut initial_proxy_settings = None;

    if let Some(settings) = saved_proxy_settings {
        match rustatio_core::proxy::build_client(Some(&settings)) {
            Ok(client) => {
                initial_http_client = client;
                initial_proxy_settings = Some(settings);
            }
            Err(err) => log::warn!("Ignoring invalid saved proxy settings: {err}"),
        }
    }

    let http_client = Arc::new(RwLock::new(initial_http_client));
    let app_state = AppState {
        fakers: Arc::clone(&fakers_for_exit),
        catalog: Arc::new(rustatio_core::torrent::CatalogService::new_with_client(
            portable::data_dir()
                .map_or_else(rustatio_core::torrent::CatalogService::default_cache_path, |dir| {
                    dir.join("client-versions.json")
                }),
            None,
            Arc::clone(&http_client),
        )),
        next_instance_id: Arc::clone(&next_id_for_exit),
        config: Arc::new(RwLock::new(config)),
        http_client,
        proxy_settings: Arc::new(RwLock::new(initial_proxy_settings)),
        watch: Arc::new(RwLock::new(None)),
        default_config: Arc::new(RwLock::new(saved_default_config)),
        default_preset: Arc::new(RwLock::new(saved_default_preset)),
        custom_presets: Arc::new(RwLock::new(saved_custom_presets)),
        workflows: Arc::new(RwLock::new(saved_state.workflows)),
        watch_settings: Arc::new(RwLock::new(saved_watch_settings)),
        mcp_settings: Arc::new(RwLock::new(saved_mcp_settings)),
        should_exit: Arc::clone(&should_exit),
        close_prompt_open: Arc::clone(&close_prompt_open),
        peer_listener: Arc::new(RwLock::new(None)),
        save_lock: Arc::default(),
        peer_listener_status: Arc::new(RwLock::new(PeerListenerStatus::default())),
    };

    let should_exit_for_tray = Arc::clone(&should_exit);

    let mut context = tauri::generate_context!();
    let mut builder = tauri::Builder::default();
    if portable::data_dir().is_some() {
        // Absolute WebView2 profile paths require the window builder.
        context.config_mut().app.windows[0].create = false;
    } else {
        builder = builder.plugin(tauri_plugin_updater::Builder::new().build());
    }

    let app = builder
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_process::init())
        .plugin(tauri_plugin_shell::init())
        .plugin(tauri_plugin_os::init())
        .plugin(tauri_plugin_http::init())
        .plugin(mcp::plugin())
        .manage(app_state)
        .invoke_handler(tauri::generate_handler![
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
            commands::get_proxy_settings,
            commands::set_proxy_settings,
            commands::test_proxy,
            commands::write_file,
            commands::set_log_level,
            commands::detect_linux_package_type,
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
        ])
        .setup(move |app| {
            if let Some(dir) = portable::data_dir() {
                tauri::WebviewWindowBuilder::from_config(app, &app.config().app.windows[0])?
                    .data_directory(dir.join("WebView2"))
                    .initialization_script("window.__RUSTATIO_PORTABLE__ = true;")
                    .build()?;
            }
            rustatio_core::logger::init_logger(app.handle().clone());

            tray::install(app, &should_exit_for_tray)?;

            let app_handle = app.handle().clone();
            let state: tauri::State<'_, AppState> = app.state();
            let state_inner = state.inner().clone();
            let peer_lookup =
                restore::DesktopPeerLookup { fakers: Arc::clone(&state_inner.fakers) };
            let peer_listener_store = Arc::clone(&state_inner.peer_listener_status);
            let peer_listener_rx = {
                let state_ref = &state_inner;
                tauri::async_runtime::block_on(async {
                    let mut peer_listener = PeerListenerService::new();
                    peer_listener.start(Arc::new(peer_lookup));
                    let status_rx = peer_listener.subscribe();
                    let peer_listener = Arc::new(tokio::sync::Mutex::new(peer_listener));
                    state_ref.attach_peer_listener(Arc::clone(&peer_listener)).await;
                    status_rx
                })
            };
            tauri::async_runtime::spawn(async move {
                let mut rx = peer_listener_rx;
                while rx.changed().await.is_ok() {
                    let status = rx.borrow().clone();
                    *peer_listener_store.write().await = status;
                }
            });

            let catalog = Arc::clone(&state_inner.catalog);
            tauri::async_runtime::spawn(async move {
                catalog.refresh(false).await;
            });

            let saved_instances = saved_instances_map;
            let watch_settings =
                state_inner.watch_settings.try_read().ok().and_then(|guard| guard.clone());
            let default_config = Arc::clone(&state_inner.default_config);
            let watch_state = Arc::clone(&state_inner.watch);
            let watch_auto_start = watch_settings.clone().unwrap_or_default().auto_start;

            let scheduler_state = state_inner.clone();
            tauri::async_runtime::spawn(async move {
                restore::restore_saved_instances(
                    app_handle.clone(),
                    state_inner.clone(),
                    saved_instances,
                    watch_auto_start,
                )
                .await;

                let mut watch =
                    watch::build_watch_service(state_inner, default_config, watch_settings);
                if let Err(e) = watch.start() {
                    log::error!("Failed to start watch service: {e}");
                }
                let mut watch_guard = watch_state.write().await;
                *watch_guard = Some(watch);
                drop(watch_guard);

                mcp::autostart(app_handle.clone()).await;

                // Start after the watch service is installed so scheduled
                // watch-folder deletions can update its loaded hashes.
                scheduler::spawn(scheduler_state, app_handle);
            });

            // Periodic auto-save every 30 seconds
            let state_for_save: tauri::State<'_, AppState> = app.state();
            let state_for_save = state_for_save.inner().clone();

            tauri::async_runtime::spawn(async move {
                loop {
                    tokio::time::sleep(std::time::Duration::from_secs(30)).await;

                    let _ = tokio::task::spawn_blocking({
                        let state = state_for_save.clone();
                        move || restore::save_state_blocking(state)
                    })
                    .await;
                }
            });

            Ok(())
        })
        .on_window_event({
            let should_exit = Arc::clone(&should_exit);
            let close_prompt_open = Arc::clone(&close_prompt_open);
            move |window, event| {
                if let WindowEvent::CloseRequested { api, .. } = event {
                    if should_exit.load(Ordering::Relaxed) {
                        return;
                    }

                    api.prevent_close();
                    tray::show_exit_prompt(window.app_handle(), &close_prompt_open);
                }
            }
        })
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
