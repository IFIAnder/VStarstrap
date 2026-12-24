//! External companion windows. IPC never accepts a process id, HWND, executable or join URI.
use crate::{activity, lock, Target};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::sync::{
    atomic::{AtomicBool, AtomicU32, Ordering},
    Mutex,
};
use tauri::{AppHandle, Emitter, Manager, WebviewWindow};

#[cfg(windows)]
mod audio;
#[cfg(windows)]
mod capture;
/// Shared FFmpeg lookup for other tool modules (audio conversion, ...).
#[cfg(windows)]
pub(crate) fn ffmpeg_executable() -> Result<std::path::PathBuf, String> {
    capture::ffmpeg_executable()
}
#[cfg(windows)]
mod hud;
#[cfg(windows)]
pub(crate) use hud::stop_trace;
pub(crate) mod layout;
mod metrics;
pub(crate) use metrics::Metrics;
#[cfg(windows)]
mod latency;
#[cfg(windows)]
pub(crate) use latency::ServerPing;
#[cfg(windows)]
mod native;

/// Samples the Player's presentation rate from the WDDM counters.
#[cfg(windows)]
#[derive(Default)]
pub(crate) struct PresentFps(hud::frames::Frames);

#[cfg(windows)]
impl PresentFps {
    pub(crate) fn sample(&mut self, pid: u32) -> Option<u16> {
        let player = native::Player::player_from_pid(pid)?;
        self.0.sample(player)
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(default, rename_all = "camelCase")]
pub(crate) struct Preferences {
    enabled: bool,
    shortcut: String,
    save_shortcut: String,
    auto_replay: bool,
    /// Replay window in seconds: one of [`REPLAY_SECONDS`], 120 by default.
    replay_seconds: u16,
    hud: bool,
    hud_region: bool,
    hud_performance: bool,
    hud_clock: bool,
    hud_capture: bool,
    hud_opacity: u8,
    hud_compact: bool,
    monitor_fallback: bool,
    /// Live danmaku from the linked Bilibili room, drawn by a capture-excluded
    /// WebView only while the game is in front.
    danmaku_enabled: bool,
    danmaku_shortcut: String,
    danmaku_position: String,
    danmaku_opacity: u8,
    danmaku_max: u8,
    /// Low-FPS / high-ping capsule warnings.
    perf_alerts: bool,
    perf_ping_ms: u16,
    perf_fps: u8,
}
/// Replay lengths offered by the launcher. Kept in sync with the appearance
/// settings panel; the default is two minutes.
pub(crate) const REPLAY_SECONDS: [u16; 7] = [30, 60, 90, 120, 180, 300, 600];
impl Default for Preferences {
    fn default() -> Self {
        Self {
            enabled: true,
            shortcut: "Alt+F".into(),
            save_shortcut: "Alt+Shift+S".into(),
            auto_replay: true,
            replay_seconds: 120,
            hud: true,
            hud_region: true,
            hud_performance: true,
            hud_clock: true,
            hud_capture: true,
            hud_opacity: 90,
            hud_compact: false,
            monitor_fallback: false,
            danmaku_enabled: true,
            danmaku_shortcut: "Alt+J".into(),
            danmaku_position: "middle-right".into(),
            danmaku_opacity: 55,
            danmaku_max: 5,
            perf_alerts: true,
            perf_ping_ms: 150,
            perf_fps: 30,
        }
    }
}

pub(crate) const DANMAKU_POSITIONS: [&str; 9] = [
    "top-left",
    "top-center",
    "top-right",
    "middle-left",
    "middle-center",
    "middle-right",
    "bottom-left",
    "bottom-center",
    "bottom-right",
];

// These bits are the MOD_* constants accepted by RegisterHotKey. No unmodified
// keys, Windows shortcuts, or reserved F12; Escape belongs to the menu only.
fn chord(text: &str) -> Result<(u32, u32), String> {
    let invalid = || "请使用 Ctrl、Alt 或 Shift 搭配字母、数字或 F1–F11".to_owned();
    let (mods, key) = text.rsplit_once('+').ok_or_else(invalid)?;
    let mut bits = 0;
    for m in mods.split('+') {
        let bit = match m {
            "Alt" => 1,
            "Ctrl" => 2,
            "Shift" => 4,
            _ => return Err(invalid()),
        };
        if bits & bit != 0 {
            return Err(invalid());
        }
        bits |= bit;
    }
    let vk = match key.as_bytes() {
        [b @ (b'A'..=b'Z' | b'0'..=b'9')] => u32::from(*b),
        _ => {
            0x6f + key
                .strip_prefix('F')
                .and_then(|s| s.parse::<u32>().ok())
                .filter(|n| (1..=11).contains(n))
                .ok_or_else(invalid)?
        }
    };
    if bits == 1 && vk == 0x73 {
        return Err("Alt+F4 已用于关闭窗口".into());
    }
    Ok((bits, vk))
}
impl Preferences {
    pub fn validate(&self) -> Result<(), String> {
        if self.hud_opacity > 100 {
            return Err("胶囊背景不透明度应为 0–100%".into());
        }
        if !REPLAY_SECONDS.contains(&self.replay_seconds) {
            return Err("回放时长只能选择 30、60、90、120、180、300 或 600 秒".into());
        }
        let menu = chord(&self.shortcut)?;
        let save = chord(&self.save_shortcut)?;
        let danmaku = chord(&self.danmaku_shortcut)?;
        if menu == save {
            return Err("菜单和回放不能使用相同的快捷键".into());
        }
        if danmaku == menu || danmaku == save {
            return Err("弹幕回复不能和菜单或回放使用相同的快捷键".into());
        }
        if self.danmaku_opacity > 100 {
            return Err("弹幕背景不透明度应为 0–100%".into());
        }
        if !matches!(self.danmaku_max, 3 | 5 | 10) {
            return Err("弹幕数量只能选择 3、5 或 10 条".into());
        }
        if !DANMAKU_POSITIONS.contains(&self.danmaku_position.as_str()) {
            return Err("弹幕显示位置无效".into());
        }
        if !(40..=2000).contains(&self.perf_ping_ms) {
            return Err("高延迟阈值应在 40–2000 ms 内".into());
        }
        if !(10..=120).contains(&self.perf_fps) {
            return Err("低帧率阈值应在 10–120 FPS 内".into());
        }
        Ok(())
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Room {
    #[serde(skip)]
    pub pid: u32,
    pub title: String,
    pub region: String,
    pub started: i64,
    #[serde(skip)]
    pub metrics: Metrics,
    pub place_id: String,
    pub job_id: String,
    pub link: Option<String>,
    /// Server relay address, used for the location hint and the server sheet.
    pub server_ip: String,
    /// Joined through a private-server or reserved-server flow.
    pub restricted: bool,
    /// Teleported into a reserved server rather than a private server.
    pub reserved: bool,
}

impl Room {
    fn uri(&self, rematch: bool) -> String {
        if rematch {
            return format!("roblox://experiences/start?placeId={}", self.place_id);
        }
        format!(
            "roblox://experiences/start?placeId={}&gameInstanceId={}",
            self.place_id, self.job_id
        )
    }
    fn matches(&self, job: Option<&str>, ids: &[u32]) -> bool {
        self.link.is_some() && Some(self.job_id.as_str()) == job && ids == [self.pid]
    }
}

#[derive(Default, Clone)]
struct Settings {
    prefs: Preferences,
    theme: Value,
    tracking: bool,
    rpc: bool,
    rpc_available: bool,
}

#[derive(Default)]
pub(crate) struct Overlay {
    settings: Mutex<Settings>,
    layout: Mutex<layout::Layout>,
    room: Mutex<Option<Room>>,
    #[cfg(windows)]
    target: Mutex<Option<native::Player>>,
    #[cfg(windows)]
    capture: capture::Recorder,
    #[cfg(windows)]
    notices: Mutex<std::collections::VecDeque<native::island::Notice>>,
    thread: AtomicU32,
    ready: AtomicBool,
    /// Set for one launch: the overlay and status pill stay off until the
    /// launcher starts the next game normally.
    safe: AtomicBool,
    /// RB-Linker is running and can deliver live danmaku.
    linker_active: AtomicBool,
    /// Session-only switches from the in-game menu: temporarily disable the
    /// overlay or the status pill without touching the saved configuration.
    temp_overlay: AtomicBool,
    temp_hud: AtomicBool,
    active_key: Mutex<Option<String>>,
}

impl Overlay {
    /// Applies the session-only temporary switches to a set of preferences.
    pub(crate) fn mask_temporary(&self, prefs: &mut Preferences) {
        if self.temp_overlay.load(Ordering::Acquire) {
            prefs.enabled = false;
        }
        if self.temp_hud.load(Ordering::Acquire) {
            prefs.hud = false;
        }
    }

    /// The preferences in effect, including the temporary switches.
    pub(crate) fn effective_preferences(&self) -> Preferences {
        let mut prefs = lock(&self.settings).prefs.clone();
        self.mask_temporary(&mut prefs);
        prefs
    }

    /// Whether the overlay is temporarily disabled for this run.
    pub(crate) fn temporary_overlay(&self) -> bool {
        self.temp_overlay.load(Ordering::Acquire)
    }
}

/// Safe launch: hides the overlay and the status pill for this run without
/// touching the saved preferences. The pump masks the effective preferences.
pub(crate) fn set_safe_session(app: &AppHandle, safe: bool) {
    #[cfg(windows)]
    {
        let state = app.state::<Overlay>();
        state.safe.store(safe, Ordering::Release);
        if safe {
            state.capture.stop();
        }
        native::notify(app, native::UPDATE);
    }
    #[cfg(not(windows))]
    let _ = (app, safe);
}

#[cfg(windows)]
pub(crate) fn capture_busy(app: &AppHandle) -> bool {
    let status = app.state::<Overlay>().capture.status();
    status.recording || status.saving || status.pending
}

/// RB-Linker reports whether it can deliver live danmaku.
pub(crate) fn set_linker_active(app: &AppHandle, active: bool) {
    let state = app.state::<Overlay>();
    if state.linker_active.swap(active, Ordering::AcqRel) != active {
        #[cfg(windows)]
        native::notify(app, native::UPDATE);
    }
}

#[tauri::command]
pub(crate) fn danmaku_signal(window: WebviewWindow, signal: String) -> Result<(), String> {
    if window.label() != "danmaku" && window.label() != "danmaku-input" {
        return Err("仅弹幕窗口可执行此操作".into());
    }
    #[cfg(windows)]
    {
        native::danmaku::signal(&window, &signal)
    }
    #[cfg(not(windows))]
    {
        let _ = signal;
        Err("仅支持 Windows".into())
    }
}

#[tauri::command]
pub(crate) fn danmaku_input_close(app: AppHandle, window: WebviewWindow) -> Result<(), String> {
    if window.label() != "danmaku-input" {
        return Err("仅弹幕输入框可执行此操作".into());
    }
    let _ = window.hide();
    #[cfg(windows)]
    native::restore_game(&app);
    #[cfg(not(windows))]
    let _ = &app;
    Ok(())
}

pub(crate) fn setup(app: &mut tauri::App) -> tauri::Result<()> {
    #[cfg(windows)]
    {
        let handle = app.handle().clone();
        app.get_webview_window("main")
            .unwrap()
            .on_window_event(move |event| {
                if let tauri::WindowEvent::Destroyed = event {
                    handle
                        .state::<Overlay>()
                        .ready
                        .store(false, Ordering::Release);
                    native::notify(&handle, native::QUIT);
                    if handle.try_state::<crate::linker::Linker>().is_some() {
                        crate::linker::shutdown(handle.clone());
                    }
                    let app = handle.clone();
                    std::thread::spawn(move || {
                        app.state::<Overlay>().capture.shutdown();
                    });
                }
            });
        layout::restore(app.handle());
        native::start(app.handle().clone());
    }
    Ok(())
}

pub(crate) fn linker_event(app: &AppHandle, event: &rb_linker::models::LinkerEvent) {
    #[cfg(windows)]
    native::island::enqueue(app, event);
}

#[tauri::command]
pub(crate) fn island_signal(window: WebviewWindow, signal: String) -> Result<(), String> {
    #[cfg(windows)]
    if window.label() == "island" {
        return native::island::signal(&window, &signal);
    }
    Err("仅游戏提示窗可执行此操作".into())
}

pub(crate) fn tracking(app: &AppHandle, config: &Value) {
    let state = app.state::<Overlay>();
    let mut settings = lock(&state.settings);
    let old_rpc = settings.rpc;
    settings.tracking = crate::enabled(config, "activityTracking");
    settings.rpc = crate::enabled(config, "discordRpc");
    settings.rpc_available = crate::valid_discord_id(
        config["integrations"]["discordAppId"]
            .as_str()
            .unwrap_or_default(),
    );
    if !settings.tracking {
        *lock(&state.room) = None;
        #[cfg(windows)]
        lock(&state.notices).retain_mut(|notice| notice.refresh_room(None));
    }
    let rpc = settings.rpc;
    drop(settings);
    #[cfg(windows)]
    if old_rpc != rpc {
        native::island::push(app, None, native::island::Notice::Discord { enabled: rpc });
    }
    changed(app);
}

pub(crate) fn joined(app: &AppHandle, pid: u32, job: &str) {
    #[cfg(windows)]
    {
        let state = app.state::<Overlay>();
        let player = *lock(&state.target);
        let Some(player) = player.filter(|p| p.pid == pid) else {
            return;
        };
        let current = lock(&state.room).clone();
        if let Some(room) = current.filter(|r| r.pid == pid && r.job_id == job) {
            native::island::push(
                app,
                Some(player),
                native::island::Notice::Joined {
                    title: room.title,
                    region: room.region,
                },
            );
        }
    }
}

/// Shows the in-game banner for a friend coming online. Returns false when the
/// overlay cannot present it right now (disabled or Player is not in front), so
/// the caller can fall back to the desktop notification.
pub(crate) fn friend_online(app: &AppHandle, name: &str, detail: &str, game: bool) -> bool {
    #[cfg(windows)]
    {
        native::island::try_push(
            app,
            None,
            native::island::Notice::FriendOnline {
                name: name.to_owned(),
                detail: detail.to_owned(),
                game,
            },
        )
    }
    #[cfg(not(windows))]
    {
        let _ = (app, name, detail, game);
        false
    }
}

pub(crate) fn room(app: &AppHandle, next: Option<Room>) {
    let state = app.state::<Overlay>();
    let settings = lock(&state.settings);
    let mut current = lock(&state.room);
    if *current == next || !settings.tracking {
        return;
    }
    #[cfg(windows)]
    {
        let same_room = next.as_ref().filter(|new| {
            current
                .as_ref()
                .is_some_and(|old| (old.pid, &old.job_id) == (new.pid, &new.job_id))
        });
        lock(&state.notices).retain_mut(|notice| notice.refresh_room(same_room));
    }
    *current = next;
    drop(current);
    drop(settings);
    changed(app);
}

// Measurements are not serialized into the drawer or recent games. Avoid
// fetching a new snapshot and resetting in-flight controls on every sample.
pub(crate) fn update_metrics(app: &AppHandle, pid: u32, job: &str, metrics: Metrics) {
    let state = app.state::<Overlay>();
    let mut current = lock(&state.room);
    if let Some(room) = current
        .as_mut()
        .filter(|r| r.pid == pid && r.job_id == job && r.metrics != metrics)
    {
        room.metrics = metrics;
        drop(current);
        #[cfg(windows)]
        native::notify(app, native::UPDATE);
    }
}

fn changed(app: &AppHandle) {
    #[cfg(windows)]
    native::notify(app, native::UPDATE);
    let _ = app.emit_to("overlay", "vstarstrap:overlay-update", ());
}

#[tauri::command]
pub(crate) fn configure_overlay(
    window: WebviewWindow,
    prefs: Preferences,
    theme: Value,
) -> Result<(), String> {
    if window.label() != "main" {
        return Err("仅主窗口可以更改设置".into());
    }
    prefs.validate()?;
    let app = window.app_handle();
    let state = app.state::<Overlay>();
    {
        let mut current = lock(&state.settings);
        current.prefs = prefs.clone();
        current.theme = theme.clone();
    }
    #[cfg(windows)]
    {
        state.ready.store(true, Ordering::Release);
        if !prefs.enabled {
            state.capture.stop();
        }
    }
    let _ = app.emit_to("island", "vstarstrap:overlay-theme", theme);
    changed(app);
    Ok(())
}

#[tauri::command]
pub(crate) fn overlay_snapshot(window: WebviewWindow) -> Result<Value, String> {
    let app = window.app_handle();
    let state = app.state::<Overlay>();
    let settings = lock(&state.settings).clone();
    let mut data = json!({
        "prefs":settings.prefs, "theme":settings.theme, "tracking":settings.tracking,
        "layout": *lock(&state.layout),
        "rpc":settings.rpc, "rpcAvailable":settings.rpc_available,
        "temp": {
            "overlay": state.temp_overlay.load(Ordering::Acquire),
            "hud": state.temp_hud.load(Ordering::Acquire),
        }
    });
    #[cfg(windows)]
    {
        if let Some(key) = lock(&state.active_key).as_ref() {
            data["prefs"]["shortcut"] = json!(key);
        }
        let target = *lock(&state.target);
        if settings.tracking {
            let room = lock(&state.room);
            let visible = room.as_ref().filter(|r| target.is_some_and(|p| r.pid == p.pid));
            data["room"] = match visible {
                Some(room) => {
                    // The drawer shows live readings, while the stored Room keeps
                    // measurements out of equality checks and recent history.
                    let (fps, ping) = room.metrics.values(chrono::Utc::now().timestamp_millis());
                    let mut value = json!(room);
                    value["pingMs"] = json!(ping);
                    value["fps"] = json!(fps);
                    value["connectMs"] = json!(room.metrics.connect_ms);
                    value
                }
                None => Value::Null,
            };
        }
        data["capture"] = json!(state.capture.status_for(target));
    }
    Ok(data)
}

#[tauri::command]
pub(crate) async fn overlay_audio(
    window: WebviewWindow,
    volume: Option<u8>,
    muted: Option<bool>,
) -> Result<Value, String> {
    #[cfg(windows)]
    {
        let player = native::menu_target(&window)?;
        tauri::async_runtime::spawn_blocking(move || audio::session(player.pid, volume, muted))
            .await
            .map_err(|e| e.to_string())?
    }
    #[cfg(not(windows))]
    Err("仅支持 Windows".into())
}

#[tauri::command]
pub(crate) async fn overlay_room_icon(window: WebviewWindow) -> Option<String> {
    #[cfg(windows)]
    {
        // Resolve only the menu's own room. No arbitrary place, path or URL via IPC.
        let player = native::menu_target(&window).ok()?;
        let state = window.state::<Overlay>();
        let room = lock(&state.room).clone().filter(|r| r.pid == player.pid)?;
        let icon = activity::recent_game_icon(room.place_id.clone()).await?;
        if native::menu_target(&window).ok()? == player
            && lock(&state.room).as_ref().is_some_and(|r| {
                r.pid == player.pid && r.job_id == room.job_id && r.place_id == room.place_id
            })
        {
            return Some(icon);
        }
    }
    None
}

/// Session-only switches from the in-game menu. The saved configuration is not
/// touched; both switches return to off when VStarstrap starts again.
#[tauri::command]
pub(crate) fn overlay_temp(
    window: WebviewWindow,
    overlay: Option<bool>,
    hud: Option<bool>,
) -> Result<(), String> {
    if window.label() != "overlay" && window.label() != "main" {
        return Err("仅叠加层可以更改此设置".into());
    }
    let app = window.app_handle();
    let state = app.state::<Overlay>();
    if let Some(value) = overlay {
        state.temp_overlay.store(value, Ordering::Release);
    }
    if let Some(value) = hud {
        state.temp_hud.store(value, Ordering::Release);
    }
    #[cfg(windows)]
    {
        if state.temp_overlay.load(Ordering::Acquire) {
            state.capture.stop();
        }
        native::notify(app, native::UPDATE);
    }
    changed(app);
    Ok(())
}

#[tauri::command]
pub(crate) async fn overlay_action(
    window: WebviewWindow,
    action: String,
    job: Option<String>,
) -> Result<(), String> {
    #[cfg(windows)]
    {
        let app = window.app_handle();
        if action == "stop" && window.label() == "main" {
            app.state::<Overlay>().capture.pause();
            return Ok(());
        }
        if window.label() == "overlay" {
            let message = match action.as_str() {
                "ready" => Some(native::READY),
                "close" => Some(native::CLOSE),
                "dismissed" => Some(native::DISMISSED),
                _ => None,
            };
            if let Some(message) = message {
                return native::from_menu(&window, message);
            }
        }
        let player = native::menu_target(&window)?;
        let state = app.state::<Overlay>();
        let prefs = lock(&state.settings).clone();
        match action.as_str() {
            "rpc" => {
                if !prefs.tracking || !prefs.rpc_available {
                    return Err("请先在集成中启用活动追踪并填写 Discord Application ID".into());
                }
                app.emit_to("main", "vstarstrap:overlay-rpc", !prefs.rpc)
                    .map_err(|e| e.to_string())
            }
            "rejoin" | "rematch" => {
                let room = current_room(app, job.as_deref())?;
                if room.pid != player.pid {
                    return Err("游戏窗口已变化".into());
                }
                native::from_menu(&window, native::CLOSE)?;
                app.emit_to(
                    "main",
                    "vstarstrap:rejoin",
                    json!({"job":room.job_id,"rematch":action == "rematch"}),
                )
                .map_err(|e| e.to_string())
            }
            "replay" => app
                .emit_to("main", "vstarstrap:overlay-replay", !prefs.prefs.auto_replay)
                .map_err(|e| e.to_string()),
            "screenshot" | "media" => {
                let app = app.clone();
                tauri::async_runtime::spawn_blocking(move || {
                    capture::media(&app, player, action == "screenshot")
                })
                .await
                .map_err(|e| e.to_string())?
            }
            "record" | "save" => state.capture.command(app, player, &action, &prefs.prefs),
            _ => Err("未知菜单操作".into()),
        }
    }
    #[cfg(not(windows))]
    Err("仅支持 Windows".into())
}

fn current_room(app: &AppHandle, expected: Option<&str>) -> Result<Room, String> {
    let state = app.state::<Overlay>();
    let room = lock(&state.room)
        .clone()
        .ok_or("未识别到房间，请检查活动追踪")?;
    if !room.matches(expected, &activity::running(Target::Player.exe())?) {
        return Err("房间已变化、非公开或正在多开，未关闭游戏".into());
    }
    Ok(room)
}

pub(crate) fn reconnect(app: &AppHandle, job: &str, rematch: bool) -> Result<String, String> {
    #[cfg(windows)]
    {
        let room = current_room(app, Some(job))?;
        let state = app.state::<Overlay>();
        let player = lock(&state.target)
            .filter(|p| p.pid == room.pid)
            .ok_or("无法确认当前 Player 窗口")?;
        crate::progress(
            app,
            2,
            if rematch {
                "正在重新匹配"
            } else {
                "正在重连原房间"
            },
            "正在等待 Roblox Player 正常退出",
        )?;
        crate::ensure_not_cancelled(app)?;
        native::request_close(player)?;
        Ok(room.uri(rematch))
    }
    #[cfg(not(windows))]
    Err("仅支持 Windows".into())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn migration_preserves_region_preference_and_new_hud_opt_out() {
        let legacy =
            crate::normalize_config(json!({"overlay":{"hud":false,"autoReplay":false}})).unwrap();
        let prefs = &legacy["overlay"];
        assert_eq!(prefs["hud"], true);
        assert_eq!(prefs["hudRegion"], false);
        assert_eq!(prefs["autoReplay"], false);
        assert_eq!(prefs["hudCapture"], true);
        let mut custom = legacy;
        custom["overlay"]["hud"] = json!(false);
        custom["overlay"]["hudOpacity"] = json!(0);
        custom["overlay"]["hudCompact"] = json!(true);
        assert_eq!(
            crate::normalize_config(custom.clone()).unwrap()["overlay"],
            custom["overlay"]
        );
    }

    #[test]
    fn existing_overlay_settings_get_auto_replay_unless_disabled() {
        let legacy: Preferences = serde_json::from_value(json!({"shortcut":"Ctrl+F"})).unwrap();
        assert!(legacy.auto_replay);
        assert!(
            legacy.hud
                && legacy.hud_clock
                && legacy.hud_capture
                && legacy.hud_region
                && legacy.hud_performance
        );
        assert!(Preferences {
            hud_opacity: 101,
            ..legacy.clone()
        }
        .validate()
        .is_err());
        assert_eq!(json!(legacy)["hudOpacity"], 90);
        assert_eq!(legacy.shortcut, "Ctrl+F");
        let off: Preferences = serde_json::from_value(json!({"autoReplay":false})).unwrap();
        assert!(!off.auto_replay);
        assert_eq!(json!(off)["autoReplay"], false);
    }
    #[test]
    fn reconnect_only_targets_the_confirmed_public_instance() {
        let job = "00000000-1111-2222-3333-444444444444";
        let mut room = Room {
            pid: 42,
            title: String::new(),
            region: String::new(),
            started: 0,
            metrics: Metrics::default(),
            place_id: "123".into(),
            job_id: job.into(),
            link: Some(crate::discord::join_url("123", job)),
            server_ip: String::new(),
            restricted: false,
            reserved: false,
        };
        assert_eq!(
            room.uri(false),
            format!("roblox://experiences/start?placeId=123&gameInstanceId={job}")
        );
        assert_eq!(room.uri(true), "roblox://experiences/start?placeId=123");
        assert!(room.matches(Some(job), &[42]));
        assert!(!room.matches(Some("stale"), &[42]));
        assert!(!room.matches(Some(job), &[43]));
        assert!(!room.matches(Some(job), &[42, 43]));
        room.link = None;
        assert!(!room.matches(Some(job), &[42]));
        assert!(json!(room).get("pid").is_none());
    }
    #[test]
    fn shortcuts_are_scoped_chords() {
        assert_eq!(chord("Alt+F"), Ok((1, 70)));
        assert_eq!(chord("Ctrl+Shift+F11"), Ok((6, 122)));
        for s in [
            "F",
            "Alt+Alt+F",
            "Alt+F4",
            "Alt+F12",
            "Win+D",
            "Ctrl+;",
            "Alt+É",
            "Ctrl+F0",
        ] {
            assert!(chord(s).is_err());
        }
        let p = Preferences {
            shortcut: "Shift+Alt+S".into(),
            ..Default::default()
        };
        assert!(p.validate().is_err());
    }
}
