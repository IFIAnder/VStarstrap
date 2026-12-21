//! System tray icon. VStarstrap stays resident in the tray by default while the
//! main window is hidden; the user can turn this off in 集成 → 托盘与好友通知.
//!
//! The tray menu offers quick actions without opening the main window: launch
//! Player / Studio, rejoin a recent game, and open the friends window.
use super::*;
use tauri::menu::{Menu, MenuItem, PredefinedMenuItem, Submenu};
use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};

const TRAY_ID: &str = "vstarstrap";
const MENU_SHOW: &str = "tray-show";
const MENU_LAUNCH_PLAYER: &str = "tray-launch-player";
const MENU_LAUNCH_STUDIO: &str = "tray-launch-studio";
const MENU_FRIENDS: &str = "tray-friends";
const MENU_QUIT: &str = "tray-quit";
/// Recent game entries use `tray-recent:<placeId>` as their id.
const MENU_RECENT: &str = "tray-recent:";
const RECENT_LIMIT: usize = 8;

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

fn menu_error(error: tauri::Error) -> String {
    format!("无法创建托盘菜单：{error}")
}

/// Rebuilds the tray menu in place (recent games change while the app runs).
pub(crate) fn refresh(app: &AppHandle) {
    if app.tray_by_id(TRAY_ID).is_none() {
        return;
    }
    let Ok(menu) = build_menu(app) else { return };
    if let Some(tray) = app.tray_by_id(TRAY_ID) {
        let _ = tray.set_menu(Some(menu));
    }
}

fn recent_menu(app: &AppHandle) -> Result<Submenu<tauri::Wry>, String> {
    let config = read_config(app).unwrap_or_else(|_| json!({}));
    let games = recent_games_from_config(&config);
    let mut items: Vec<MenuItem<tauri::Wry>> = Vec::new();
    for game in games.iter().take(RECENT_LIMIT) {
        let title: String = game.title.chars().take(36).collect();
        let label = if title.trim().is_empty() { format!("{} {}", crate::i18n::pick("游戏", "遊戲", "Game"), game.id) } else { title };
        items.push(
            MenuItem::with_id(app, format!("{MENU_RECENT}{}", game.id), label, true, None::<&str>)
                .map_err(menu_error)?,
        );
    }
    if items.is_empty() {
        items.push(
            MenuItem::with_id(app, format!("{MENU_RECENT}none"), crate::i18n::pick("暂无最近游戏", "暫無最近遊戲", "No recent games"), false, None::<&str>)
                .map_err(menu_error)?,
        );
    }
    let refs: Vec<&dyn tauri::menu::IsMenuItem<tauri::Wry>> =
        items.iter().map(|item| item as &dyn tauri::menu::IsMenuItem<tauri::Wry>).collect();
    Submenu::with_items(app, crate::i18n::pick("最近游戏", "最近遊戲", "Recent games"), true, &refs).map_err(menu_error)
}

fn build_menu(app: &AppHandle) -> Result<Menu<tauri::Wry>, String> {
    let show = MenuItem::with_id(app, MENU_SHOW, crate::i18n::pick("显示 VStarstrap.", "顯示 VStarstrap.", "Show VStarstrap."), true, None::<&str>).map_err(menu_error)?;
    let launch_player =
        MenuItem::with_id(app, MENU_LAUNCH_PLAYER, crate::i18n::pick("启动 Roblox Player", "啟動 Roblox Player", "Launch Roblox Player"), true, None::<&str>).map_err(menu_error)?;
    let launch_studio =
        MenuItem::with_id(app, MENU_LAUNCH_STUDIO, crate::i18n::pick("启动 Roblox Studio", "啟動 Roblox Studio", "Launch Roblox Studio"), true, None::<&str>).map_err(menu_error)?;
    let friends = MenuItem::with_id(app, MENU_FRIENDS, crate::i18n::pick("打开好友列表", "開啟好友列表", "Open friends list"), true, None::<&str>).map_err(menu_error)?;
    let top_separator = PredefinedMenuItem::separator(app).map_err(menu_error)?;
    let bottom_separator = PredefinedMenuItem::separator(app).map_err(menu_error)?;
    let quit = MenuItem::with_id(app, MENU_QUIT, crate::i18n::pick("退出 VStarstrap.", "退出 VStarstrap.", "Quit VStarstrap."), true, None::<&str>).map_err(menu_error)?;
    let recent = recent_menu(app)?;
    let items: [&dyn tauri::menu::IsMenuItem<tauri::Wry>; 8] = [
        &show,
        &top_separator,
        &launch_player,
        &launch_studio,
        &friends,
        &recent,
        &bottom_separator,
        &quit,
    ];
    Menu::with_items(app, &items).map_err(menu_error)
}

fn handle_menu(app: &AppHandle, id: &str) {
    match id {
        MENU_SHOW => show_main(app),
        MENU_LAUNCH_PLAYER => {
            if let Err(error) = tray_launch(app, "player", None) {
                toast(app, &error);
            }
        }
        MENU_LAUNCH_STUDIO => {
            if let Err(error) = tray_launch(app, "studio", None) {
                toast(app, &error);
            }
        }
        MENU_FRIENDS => open_friends(app),
        MENU_QUIT => app.exit(0),
        other => {
            if let Some(place) = other.strip_prefix(MENU_RECENT) {
                if place == "none" {
                    return;
                }
                let place = place.to_owned();
                if let Err(error) = tray_launch(app, "player", Some(place)) {
                    toast(app, &error);
                }
            }
        }
    }
}

fn ensure(app: &AppHandle) -> Result<(), String> {
    if app.tray_by_id(TRAY_ID).is_some() {
        return Ok(());
    }
    let menu = build_menu(app)?;
    let builder = TrayIconBuilder::with_id(TRAY_ID)
        .tooltip("VStarstrap.")
        .menu(&menu)
        .show_menu_on_left_click(false)
        .on_menu_event(|app, event| handle_menu(app, event.id().as_ref()))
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

/// Starts Player or Studio from the tray menu. The launch window lives in the
/// main window, so the window is brought up first and told that a launch is
/// starting; the backend then runs the same launch pipeline as the home page.
fn tray_launch(app: &AppHandle, mode: &str, place: Option<String>) -> Result<(), String> {
    let config = read_config(app)?;
    let state = app.state::<RuntimeState>();
    lock(&state.launch).begin()?;
    if let Some(window) = app.get_webview_window("main") {
        let _ = window.unminimize();
        let _ = window.show();
        let _ = window.set_focus();
    }
    let _ = app.emit("vstarstrap:launch-requested", json!({"mode": mode, "tray": true}));
    let result = crate::start_launch(
        app.clone(),
        LaunchRequest {
            mode: mode.to_owned(),
            config,
            game_id: place,
            rejoin_job: None,
            rematch: false,
            from_protocol: false,
            job_id: None,
            access_code: None,
            safe: false,
        },
    );
    if result.is_err() {
        *lock(&state.launch) = Phase::Idle;
    }
    result
}

/// Opens the friends window from the tray. Creating a WebView2 window must not
/// happen on the main thread (see `open_friends_window`), so use a worker.
fn open_friends(app: &AppHandle) {
    let handle = app.clone();
    let _ = thread::spawn(move || {
        if let Err(error) = crate::open_friends_window_now(&handle) {
            toast(&handle, &error);
        }
    });
}

/// Brings the main window back from the tray.
pub(crate) fn show_main(app: &AppHandle) {
    if let Some(window) = app.get_webview_window("main") {
        let _ = window.unminimize();
        let _ = window.show();
        let _ = window.set_focus();
    }
}
