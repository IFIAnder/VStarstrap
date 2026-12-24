//! A short-lived, input-transparent notification WebView. The foreground pump
//! serializes delivery; no JS listener or drawer needs to exist at event time.
use super::*;
use rb_linker::models::LinkerEvent;

pub(super) const BUILT: u32 = UPDATE + 10;
pub(super) const READY: u32 = UPDATE + 11;
pub(super) const DONE: u32 = UPDATE + 12;
pub(super) const DESTROYED: u32 = UPDATE + 13;
const LABEL: &str = "island";
const WIDTH: i32 = 480; // 420 dp stage plus horizontal spring overshoot
const HEIGHT: i32 = 96; // 18 dp offset, 60 dp pill and landing travel

#[derive(Debug, Serialize, PartialEq)]
#[serde(tag = "type", rename_all = "snake_case")]
pub(in crate::overlay) enum Notice {
    Ready { shortcut: String },
    Joined { title: String, region: String },
    RecordingStarted { monitor: bool },
    RecordingStopped { seconds: u64, saved: bool },
    ReplaySaved { seconds: u16 },
    ScreenshotSaved,
    Discord { enabled: bool },
    FriendRequestSent { username: String },
    FriendRequestReceived { username: String },
    FriendRequestAccepted { username: String },
    /// A Roblox friend came online (or started playing) while Player is in front.
    FriendOnline { name: String, detail: String, game: bool },
    /// Performance warning after several consecutive low-FPS readings.
    PerfFps { value: u16, threshold: u8 },
    /// Performance warning after several consecutive high-ping readings.
    PerfPing { value: u16, threshold: u16 },
}

impl Notice {
    // A join may still be queued behind the shortcut hint when the title
    // resolves or Player teleports. Never announce the previous server.
    pub(in crate::overlay) fn refresh_room(&mut self, same_room: Option<&Room>) -> bool {
        if let Self::Joined { title, region } = self {
            let Some(room) = same_room else {
                return false;
            };
            title.clone_from(&room.title);
            region.clone_from(&room.region);
        }
        true
    }

    fn from_event(event: &LinkerEvent) -> Option<Self> {
        use LinkerEvent::*;
        let name = |s: &str| s.chars().take(64).collect();
        Some(match event {
            FriendRequestSent {
                roblox_username, ..
            } => Self::FriendRequestSent {
                username: name(roblox_username),
            },
            FriendRequestReceived {
                roblox_username, ..
            } => Self::FriendRequestReceived {
                username: name(roblox_username),
            },
            FriendRequestAccepted {
                roblox_username, ..
            } => Self::FriendRequestAccepted {
                username: name(roblox_username),
            },
            FriendRequestFailed { .. } | FriendRequestExists { .. } => return None,
            // Live danmaku is rendered by its own capture-excluded window.
            Danmaku { .. } => return None,
        })
    }
}

pub(in crate::overlay) fn enqueue(app: &AppHandle, event: &LinkerEvent) {
    let Some(notice) = Notice::from_event(event) else {
        return;
    };
    push(app, None, notice);
}

pub(in crate::overlay) fn push(app: &AppHandle, source: Option<Player>, notice: Notice) {
    let _ = try_push(app, source, notice);
}

/// Like [`push`], but reports whether the notice was queued so callers can
/// fall back to another surface when the game banner cannot be shown.
pub(in crate::overlay) fn try_push(app: &AppHandle, source: Option<Player>, notice: Notice) -> bool {
    let state = app.state::<Overlay>();
    if !state.ready.load(Ordering::Acquire)
        || state.temporary_overlay()
        || !lock(&state.settings).prefs.enabled
    {
        return false;
    }
    let Some(target) = *lock(&state.target) else {
        return false;
    };
    if source.is_some_and(|p| p != target) || !target.valid() {
        return false;
    }
    if !target.foreground(app) {
        return false;
    }
    // Never replay notifications collected on the desktop when the user
    // returns to Player. The main window receives all events independently.
    let player = lock(&state.target);
    if *player != Some(target) {
        return false;
    }
    let mut queue = lock(&state.notices);
    if queue.len() >= 256 {
        return false;
    }
    queue.push_back(notice);
    drop(queue);
    drop(player);
    notify(app, UPDATE);
    true
}

pub(in crate::overlay) fn signal(window: &WebviewWindow, signal: &str) -> Result<(), String> {
    let msg = match signal {
        "ready" => READY,
        "done" => DONE,
        _ => return Err("未知提示窗事件".into()),
    };
    let hwnd = window.hwnd().map_err(|e| e.to_string())?.0;
    post(window.app_handle(), msg, hwnd as usize)
        .then_some(())
        .ok_or_else(|| "提示窗已退出".into())
}

fn build(app: AppHandle) {
    std::thread::spawn(move || {
        let window = tauri::WebviewWindowBuilder::new(
            &app,
            LABEL,
            tauri::WebviewUrl::App("island.html".into()),
        )
        .title("")
        .inner_size(WIDTH as f64, HEIGHT as f64)
        .transparent(true)
        .background_color(tauri::window::Color(0, 0, 0, 0))
        .decorations(false)
        .resizable(false)
        .maximizable(false)
        .minimizable(false)
        .shadow(false)
        .visible(false)
        .focused(false)
        .focusable(false)
        .always_on_top(true)
        .skip_taskbar(true)
        .disable_drag_drop_handler()
        .devtools(cfg!(debug_assertions))
        .build();
        let Ok(window) = window else {
            post(&app, BUILT, 0);
            return;
        };
        let Ok(handle) = window.hwnd() else {
            let _ = window.destroy();
            post(&app, BUILT, 0);
            return;
        };
        let id = handle.0 as usize;
        let owner = app.clone();
        window.on_window_event(move |e| {
            if matches!(e, tauri::WindowEvent::Destroyed) {
                post(&owner, DESTROYED, id);
            }
        });
        if !app.state::<Overlay>().ready.load(Ordering::Acquire) || !post(&app, BUILT, id) {
            let _ = window.destroy();
        }
    });
}

fn bounds(rect: RECT, dpi: u32, anchor: layout::Position) -> RECT {
    let px = |n: i32| (n * dpi.max(96) as i32 + 48) / 96;
    let width = px(WIDTH).min(rect.right - rect.left);
    let height = px(HEIGHT).min(rect.bottom - rect.top);
    let (x, y) = anchor.offset(
        rect.right - rect.left - width,
        rect.bottom - rect.top - height,
    );
    let left = rect.left + x;
    let top = rect.top + y;
    RECT {
        left,
        top,
        right: left + width,
        bottom: top + height,
    }
}

// Keep the persistent controls stationary. If the island would cover them,
// choose the closest free side without moving outside the Player client.
fn avoid(client: RECT, r: RECT, other: RECT) -> RECT {
    if r.right <= other.left
        || r.left >= other.right
        || r.bottom <= other.top
        || r.top >= other.bottom
    {
        return r;
    }
    let w = r.right - r.left;
    let h = r.bottom - r.top;
    [
        (r.left, other.bottom),
        (r.left, other.top - h),
        (other.left - w, r.top),
        (other.right, r.top),
    ]
    .into_iter()
    .filter(|&(x, y)| {
        x >= client.left && y >= client.top && x + w <= client.right && y + h <= client.bottom
    })
    .min_by_key(|&(x, y)| x.abs_diff(r.left) + y.abs_diff(r.top))
    .map_or(r, |(left, top)| RECT {
        left,
        top,
        right: left + w,
        bottom: top + h,
    })
}

// Run all HWND changes on the GUI thread. Do not let a late WebView build
// put a notification over another application, even for one frame.
fn present(app: &AppHandle, id: usize, player: Player, notice: Option<Notice>, hud: Option<RECT>) {
    let owner = app.clone();
    let _ = app.run_on_main_thread(move || unsafe {
        let Some(window) = owner.get_webview_window(LABEL) else {
            return;
        };
        let hwnd = id as HWND;
        if !window.hwnd().is_ok_and(|h| h.0 == hwnd) {
            return;
        }
        let fg = GetForegroundWindow();
        let in_drawer = owner
            .get_webview_window("overlay")
            .is_some_and(|w| w.hwnd().is_ok_and(|h| h.0 == fg));
        let state = owner.state::<Overlay>();
        let Some(client) = player.client_rect().filter(|_| {
            (fg == player.window() || in_drawer)
                && player.valid()
                && !state.temporary_overlay()
                && lock(&state.settings).prefs.enabled
                && *lock(&state.target) == Some(player)
        }) else {
            let _ = window.destroy();
            return;
        };
        let anchor = lock(&state.layout).island;
        let mut r = bounds(client, GetDpiForWindow(player.window()), anchor);
        let mut menu = RECT::default();
        if in_drawer && GetWindowRect(fg, &mut menu) != 0 {
            r = avoid(client, r, menu);
        } else if let Some(hud) = hud {
            r = avoid(client, r, hud);
        }
        if IsWindowVisible(hwnd) == 0 {
            if !popup(hwnd) {
                let _ = window.destroy();
                return;
            }
            // Same hit-test flags as Tao's ignore_cursor_events, without its
            // second non-client style pass. No activation, including first show.
            let bits = WS_EX_LAYERED | WS_EX_TRANSPARENT | WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW;
            SetWindowLongW(
                hwnd,
                GWL_EXSTYLE,
                (GetWindowLongW(hwnd, GWL_EXSTYLE) as u32 | bits) as i32,
            );
            if GetWindowLongW(hwnd, GWL_EXSTYLE) as u32 & bits != bits
                || SetLayeredWindowAttributes(hwnd, 0, 255, LWA_ALPHA) == 0
            {
                let _ = window.destroy();
                return;
            }
            if SetWindowDisplayAffinity(hwnd, WDA_EXCLUDEFROMCAPTURE) == 0 {
                crate::toast(&owner, "系统未能从录屏中排除游戏提示窗");
            }
        }
        if SetWindowPos(
            hwnd,
            HWND_TOPMOST,
            r.left,
            r.top,
            r.right - r.left,
            r.bottom - r.top,
            SWP_NOACTIVATE | SWP_SHOWWINDOW,
        ) == 0
        {
            let _ = window.destroy();
            return;
        }
        if let Some(notice) = notice {
            let theme = lock(&state.settings).theme.clone();
            if window
                .emit_to(
                    LABEL,
                    "vstarstrap:island",
                    json!({"theme":theme, "notice":notice, "fromBottom":anchor.y > 50}),
                )
                .is_err()
            {
                let _ = window.destroy();
            }
        }
    });
}

#[derive(Default, PartialEq)]
enum Phase {
    #[default]
    Absent,
    Loading,
    Idle,
    Showing,
    Closing,
}

#[derive(Default)]
pub(super) struct Presenter {
    session: Option<Player>,
    greeted: bool,
    phase: Phase,
    hwnd: usize,
    ready: usize,
    timer: usize,
}

impl Presenter {
    pub fn timer(&self, id: usize) -> bool {
        self.timer != 0 && self.timer == id
    }
    fn arm(&mut self, ms: u32) {
        unsafe {
            if self.timer != 0 {
                KillTimer(null_mut(), self.timer);
            }
            self.timer = if ms == 0 {
                0
            } else {
                SetTimer(null_mut(), 0, ms, None)
            };
        }
    }
    pub fn timeout(&mut self, app: &AppHandle) {
        // Watchdog for a failed page load or crashed renderer, not an animation clock.
        self.arm(0);
        if self.phase == Phase::Loading {
            self.greeted = true;
            lock(&app.state::<Overlay>().notices).clear();
            crate::toast(app, "游戏提示窗加载超时");
        }
        self.dismiss(app);
    }
    pub fn dismiss(&mut self, app: &AppHandle) {
        if self.phase == Phase::Absent || self.phase == Phase::Closing {
            return;
        }
        self.arm(0);
        self.phase = Phase::Closing;
        if let Some(window) = app.get_webview_window(LABEL) {
            if self.hwnd != 0 {
                let _ = window.hide();
                let _ = window.destroy();
            }
        }
    }
    pub fn handle(&mut self, app: &AppHandle, msg: &MSG) {
        let id = msg.wParam;
        match msg.message {
            BUILT if id == 0 => {
                self.arm(0);
                self.phase = Phase::Absent;
                self.greeted = true;
                lock(&app.state::<Overlay>().notices).clear();
                crate::toast(app, "无法创建游戏提示窗");
            }
            BUILT => {
                self.hwnd = id;
                if self.phase == Phase::Closing {
                    if let Some(window) = app.get_webview_window(LABEL) {
                        let _ = window.destroy();
                    }
                }
            }
            READY if self.phase == Phase::Loading => self.ready = id,
            DONE if self.hwnd == id && self.phase == Phase::Showing => {
                self.arm(0);
                self.phase = Phase::Idle;
            }
            DESTROYED if self.hwnd == id => {
                self.arm(0);
                self.hwnd = 0;
                self.ready = 0;
                self.phase = Phase::Absent;
            }
            _ => (),
        }
        // The page can finish registering its listener before build() returns.
        if self.phase == Phase::Loading && self.hwnd != 0 && self.ready == self.hwnd {
            self.arm(0);
            self.phase = Phase::Idle;
        }
    }
    pub fn sync(
        &mut self,
        app: &AppHandle,
        target: Option<Player>,
        foreground: bool,
        key: Option<&str>,
        moved: bool,
        hud: &hud::Hud,
    ) {
        let state = app.state::<Overlay>();
        if self.session != target {
            self.dismiss(app);
            self.session = target;
            self.greeted = false;
        }
        let Some(player) = target else {
            lock(&state.notices).clear();
            return;
        };
        if !foreground {
            lock(&state.notices).clear();
            return self.dismiss(app);
        }
        if self.phase == Phase::Showing {
            if moved {
                present(app, self.hwnd, player, None, hud.bounds());
            }
            return;
        }
        if matches!(self.phase, Phase::Closing | Phase::Loading) {
            return;
        }
        let greeting = key.filter(|_| !self.greeted);
        if greeting.is_none() && lock(&state.notices).is_empty() {
            return self.dismiss(app);
        }
        if self.phase == Phase::Absent {
            self.phase = Phase::Loading;
            self.arm(10000);
            build(app.clone());
            return;
        }
        let notice = if let Some(shortcut) = greeting {
            self.greeted = true;
            Some(Notice::Ready {
                shortcut: shortcut.into(),
            })
        } else {
            lock(&state.notices).pop_front()
        };
        // A leave or tracking opt-out can invalidate the last queued join
        // between the initial empty check and dequeue.
        let Some(notice) = notice else {
            return self.dismiss(app);
        };
        self.phase = Phase::Showing;
        self.arm(12000);
        present(app, self.hwnd, player, Some(notice), hud.bounds());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pending_join_refreshes_without_leaking_session_ids() {
        let room = Room {
            pid: 24,
            job_id: "private".into(),
            place_id: "123".into(),
            link: None,
            started: 100,
            metrics: Metrics::default(),
            title: "Game".into(),
            region: "东京".into(),
            server_ip: String::new(),
            restricted: false,
            reserved: false,
        };
        let mut pending = Notice::Joined {
            title: String::new(),
            region: String::new(),
        };
        assert!(pending.refresh_room(Some(&room)));
        assert_eq!(
            json!(pending),
            json!({"type":"joined","title":"Game","region":"东京"})
        );
        assert!(!pending.refresh_room(None));
        assert!(Notice::ScreenshotSaved.refresh_room(None));
    }

    #[test]
    fn media_and_discord_events_match_the_island_contract() {
        for (notice, expected) in [
            (
                Notice::RecordingStarted { monitor: false },
                json!({"type":"recording_started","monitor":false}),
            ),
            (
                Notice::RecordingStopped {
                    seconds: 84,
                    saved: true,
                },
                json!({"type":"recording_stopped","seconds":84,"saved":true}),
            ),
            (
                Notice::ReplaySaved { seconds: 29 },
                json!({"type":"replay_saved","seconds":29}),
            ),
            (Notice::ScreenshotSaved, json!({"type":"screenshot_saved"})),
            (
                Notice::Discord { enabled: false },
                json!({"type":"discord","enabled":false}),
            ),
        ] {
            assert_eq!(json!(notice), expected);
        }
    }

    #[test]
    fn island_yields_to_hud_and_drawer_inside_the_client() {
        let client = RECT {
            left: -960,
            top: -50,
            right: 0,
            bottom: 670,
        };
        let r = bounds(client, 96, layout::Layout::default().island);
        let hud = RECT {
            left: -660,
            top: -34,
            right: -16,
            bottom: 6,
        };
        let shifted = avoid(client, r, hud);
        assert_eq!((shifted.left, shifted.top), (r.left, hud.bottom));
        let menu = super::super::sheet_bounds(client, 96, layout::Layout::default().menu);
        let shifted = avoid(client, r, menu);
        assert_eq!((shifted.right, shifted.top), (menu.left, r.top));
        assert!(shifted.left >= client.left && shifted.bottom <= client.bottom);
    }

    #[test]
    fn notice_never_says_sent_for_an_existing_or_failed_request() {
        let parse = |kind: &str| {
            serde_json::from_value::<LinkerEvent>(json!({
            "type":kind, "roblox_id":1, "roblox_username":"RealName", "bili_username":"NotForIsland",
            "created_at":"2026-01-01", "reason":"failed", "roblox_input":"Test",
        })).unwrap()
        };
        for kind in ["friend_request_exists", "friend_request_failed"] {
            assert_eq!(Notice::from_event(&parse(kind)), None);
        }
        for kind in [
            "friend_request_sent",
            "friend_request_received",
            "friend_request_accepted",
        ] {
            assert_eq!(
                json!(Notice::from_event(&parse(kind))),
                json!({"type":kind,"username":"RealName"})
            );
        }
    }

    #[test]
    fn small_on_negative_origin_and_high_dpi() {
        for dpi in [96, 120, 144, 192] {
            let rect = RECT {
                left: -1920,
                top: -119,
                right: -31,
                bottom: 950,
            };
            let bottom = bounds(rect, dpi, layout::Position { x: 0, y: 100 });
            assert_eq!((bottom.left, bottom.bottom), (rect.left, rect.bottom));
            let r = bounds(rect, dpi, layout::Layout::default().island);
            assert!((r.left + r.right - rect.left - rect.right).abs() <= 1);
            assert_eq!(r.top, rect.top);
            assert_eq!(r.bottom - r.top, dpi as i32);
            assert_eq!(r.right - r.left, dpi as i32 * 5);
        }
    }
}
