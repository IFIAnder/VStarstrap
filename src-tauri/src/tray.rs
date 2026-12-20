//! System tray icon. VStarstrap stays resident in the tray by default while the
//! main window is hidden; the user can turn this off in 集成 → 托盘与好友通知.
use super::*;
use tauri::menu::{Menu, MenuItem, PredefinedMenuItem};
use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};

const TRAY_ID: &str = "vstarstrap";
const MENU_SHOW: &str = "tray-show";
const MENU_QUIT: &str = "tray-quit";

/// Whether the tray icon is enabled (on by default, even when the config was
/// written before the setting existed).
pub(crate) fn enabled(app: &AppHandle) -> bool {
    read_config(app)
        .ok()
        .and_then(|config| config["trayIcon"].as_bool())
        .unwrap_or(true)
}

/// Creates or removes the tray icon at runtime, keeping it in sync with the
/// `trayIcon` setting.
pub(crate) fn sync(app: &AppHandle, enabled: bool) -> Result<(), String> {
    if enabled {
        ensure(app)
    } else {
        if app.tray_by_id(TRAY_ID).is_some() {
            let _ = app.remove_tray_by_id(TRAY_ID);
        }
        Ok(())
    }
}

fn ensure(app: &AppHandle) -> Result<(), String> {
    if app.tray_by_id(TRAY_ID).is_some() {
        return Ok(());
    }
    let show = MenuItem::with_id(app, MENU_SHOW, "显示 VStarstrap.", true, None::<&str>)
        .map_err(|error| format!("无法创建托盘菜单：{error}"))?;
    let quit = MenuItem::with_id(app, MENU_QUIT, "退出 VStarstrap.", true, None::<&str>)
        .map_err(|error| format!("无法创建托盘菜单：{error}"))?;
    let separator = PredefinedMenuItem::separator(app)
        .map_err(|error| format!("无法创建托盘菜单：{error}"))?;
    let menu = Menu::with_items(app, &[&show, &separator, &quit])
        .map_err(|error| format!("无法创建托盘菜单：{error}"))?;
    let builder = TrayIconBuilder::with_id(TRAY_ID)
        .tooltip("VStarstrap.")
        .menu(&menu)
        .show_menu_on_left_click(false)
        .on_menu_event(|app, event| match event.id().as_ref() {
            MENU_SHOW => show_main(app),
            MENU_QUIT => app.exit(0),
            _ => {}
        })
        .on_tray_icon_event(|tray, event| {
            if let TrayIconEvent::Click {
                button: MouseButton::Left,
                button_state: MouseButtonState::Up,
                ..
            } = event
            {
                show_main(tray.app_handle());
            }
        });
    let builder = match app.default_window_icon() {
        Some(icon) => builder.icon(icon.clone()),
        None => builder,
    };
    builder
        .build(app)
        .map(|_| ())
        .map_err(|error| format!("无法创建托盘图标：{error}"))
}

/// Brings the main window back from the tray.
pub(crate) fn show_main(app: &AppHandle) {
    if let Some(window) = app.get_webview_window("main") {
        let _ = window.unminimize();
        let _ = window.show();
        let _ = window.set_focus();
    }
}
