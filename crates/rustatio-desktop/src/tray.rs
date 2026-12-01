use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use tauri::{Emitter, Manager};

#[cfg(not(any(target_os = "android", target_os = "ios")))]
pub fn install(app: &tauri::App, should_exit: &Arc<AtomicBool>) -> tauri::Result<()> {
    use tauri::menu::{Menu, MenuItem};
    use tauri::tray::TrayIconBuilder;

    let show_item = MenuItem::with_id(app, "tray-show", "Show/Hide", true, None::<&str>)?;
    let quit_item = MenuItem::with_id(app, "tray-quit", "Quit", true, None::<&str>)?;
    let menu = Menu::with_items(app, &[&show_item, &quit_item])?;
    let menu_state = Arc::clone(should_exit);

    let Some(icon) = app.default_window_icon().cloned() else {
        return Ok(());
    };

    TrayIconBuilder::with_id("main-tray")
        .menu(&menu)
        .show_menu_on_left_click(false)
        .on_menu_event(move |app, event| {
            handle_tray_menu_event(app, event.id().as_ref(), &menu_state);
        })
        .on_tray_icon_event(|tray, event| {
            handle_tray_icon_event(tray.app_handle(), &event);
        })
        .icon(icon)
        .tooltip("Rustatio")
        .build(app)?;

    Ok(())
}

#[cfg(any(target_os = "android", target_os = "ios"))]
pub fn install(_app: &mut tauri::App, _should_exit: Arc<AtomicBool>) -> tauri::Result<()> {
    Ok(())
}

#[cfg(not(any(target_os = "android", target_os = "ios")))]
pub fn show_exit_prompt(app: &tauri::AppHandle, prompt_open: &Arc<AtomicBool>) {
    if prompt_open.compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire).is_err() {
        return;
    }

    if let Some(window) = app.get_webview_window("main") {
        ensure_window_interactive(&window);
        let _ = window.emit("app-close-requested", ());
        let _ = window.show();
        let _ = window.unminimize();
        let _ = window.set_focus();
    } else {
        prompt_open.store(false, Ordering::Relaxed);
    }
}

#[cfg(any(target_os = "android", target_os = "ios"))]
pub fn show_exit_prompt(_app: &tauri::AppHandle, _prompt_open: &Arc<AtomicBool>) {}

#[cfg(not(any(target_os = "android", target_os = "ios")))]
fn toggle_main_window(app: &tauri::AppHandle) {
    let Some(window) = app.get_webview_window("main") else {
        return;
    };

    let is_visible = window.is_visible().unwrap_or(true);
    if is_visible {
        let _ = window.hide();
    } else {
        let _ = window.show();
        let _ = window.unminimize();
        ensure_window_interactive(&window);
        let _ = window.set_focus();
    }
}

#[cfg(not(any(target_os = "android", target_os = "ios")))]
fn ensure_window_interactive(window: &tauri::WebviewWindow) {
    let _ = window.set_enabled(true);
    let _ = window.set_closable(true);
}

#[cfg(not(any(target_os = "android", target_os = "ios")))]
fn handle_tray_menu_event(app: &tauri::AppHandle, id: &str, should_exit: &AtomicBool) {
    match id {
        "tray-show" => toggle_main_window(app),
        "tray-quit" => {
            should_exit.store(true, Ordering::Relaxed);
            app.exit(0);
        }
        _ => {}
    }
}

#[cfg(not(any(target_os = "android", target_os = "ios")))]
fn handle_tray_icon_event(app: &tauri::AppHandle, event: &tauri::tray::TrayIconEvent) {
    if let tauri::tray::TrayIconEvent::Click {
        button: tauri::tray::MouseButton::Left,
        button_state: tauri::tray::MouseButtonState::Up,
        ..
    } = event
    {
        toggle_main_window(app);
    }
}
