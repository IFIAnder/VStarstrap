//! One blocking Win32 message pump owns both hotkey registration and the
//! out-of-context WinEvent subscriptions. No low-level input or render hooks.
mod drawer;
pub(super) mod danmaku;
pub(super) mod island;
mod slide;
#[cfg(all(test, feature = "custom-protocol"))]
mod smoke;
use super::*;
pub(super) use drawer::{from_menu, DISMISSED, READY};
use drawer::{Drawer, BUILT, DESTROYED, PRESENTED};
use std::{
    io,
    os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle},
    ptr::null_mut,
};
use windows_sys::Win32::{
    Foundation::{HWND, POINT, RECT, WAIT_OBJECT_0},
    Graphics::{Dwm::*, Gdi::*},
    System::Threading::*,
    UI::{
        Accessibility::*, HiDpi::GetDpiForWindow, Input::KeyboardAndMouse::*,
        WindowsAndMessaging::*,
    },
};

pub(super) const UPDATE: u32 = WM_APP + 20;
pub(super) const CLOSE: u32 = UPDATE + 1;
pub(super) const QUIT: u32 = UPDATE + 2;
pub(super) const LAYOUT: u32 = UPDATE + 14;
const FOREGROUND: u32 = UPDATE + 3;
const GAME_WINDOW: u32 = UPDATE + 4;
const MENU: i32 = 1;
const SAVE: i32 = 2;
const DM: i32 = 3;
// After a minimized player is restored, wait for the game to rebuild its
// presentation surface before any overlay attaches again.
const RESTORE_GRACE_MS: u32 = 700;
// A low-rate tick reconciles the overlay state with the live foreground window.
// WinEvent delivery can lag or miss a transition while the game is starting;
// without this tick a stale target would keep the HUD and hotkeys disabled.
const WATCH_TICK_MS: u32 = 1000;
// A restore timer that never fired must not keep the overlay disabled forever.
const RESTORE_STUCK_MS: u64 = 5000;

/// Appends one state-transition line to the overlay diagnostic log so a
/// "HUD/menu missing" report can be traced after the fact. Only transitions are
/// written, and the file is capped at a quarter megabyte.
fn diagnose(app: &AppHandle, line: &str) {
    use std::io::Write;
    let Ok(dir) = app.path().app_local_data_dir() else {
        return;
    };
    let path = dir.join("overlay.log");
    if std::fs::metadata(&path).is_ok_and(|m| m.len() > 256 * 1024) {
        let _ = std::fs::remove_file(&path);
    }
    if let Ok(mut file) = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(&path)
    {
        let _ = writeln!(
            file,
            "{} {line}",
            chrono::Local::now().format("%Y-%m-%d %H:%M:%S%.3f")
        );
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) struct Player {
    pub hwnd: usize,
    pub pid: u32,
}

impl Player {
    pub fn window(self) -> HWND {
        self.hwnd as HWND
    }
    fn identify(hwnd: HWND) -> Option<Self> {
        let mut pid = 0;
        // Only query the executable name. No VM access, remote threads or DLLs.
        unsafe {
            if hwnd.is_null()
                || IsWindowVisible(hwnd) == 0
                || GetWindowThreadProcessId(hwnd, &mut pid) == 0
            {
                return None;
            }
            #[cfg(all(test, feature = "custom-protocol"))]
            if pid == std::process::id() && smoke::is_fixture(hwnd) {
                return Some(Self {
                    hwnd: hwnd as usize,
                    pid,
                });
            }
            let handle = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
            if handle.is_null() {
                return None;
            }
            let handle = OwnedHandle::from_raw_handle(handle);
            let mut name = [0u16; 1024];
            let mut n = name.len() as u32;
            if QueryFullProcessImageNameW(handle.as_raw_handle(), 0, name.as_mut_ptr(), &mut n) == 0
            {
                return None;
            }
            let image = String::from_utf16_lossy(&name[..n as usize]);
            image
                .rsplit('\\')
                .next()?
                .eq_ignore_ascii_case(Target::Player.exe())
                .then_some(Self {
                    hwnd: hwnd as usize,
                    pid,
                })
        }
    }
    /// Finds the Player's visible top-level window for a process id.
    pub(super) fn player_from_pid(pid: u32) -> Option<Player> {
        struct Search {
            pid: u32,
            window: Option<HWND>,
        }
        unsafe extern "system" fn find(hwnd: HWND, data: isize) -> i32 {
            let search = &mut *(data as *mut Search);
            let mut owner = 0;
            GetWindowThreadProcessId(hwnd, &mut owner);
            if owner == search.pid && IsWindowVisible(hwnd) != 0 {
                search.window = Some(hwnd);
                return 0;
            }
            1
        }
        let mut search = Search { pid, window: None };
        unsafe { EnumWindows(Some(find), &mut search as *mut Search as isize) };
        Player::identify(search.window?)
    }
    pub fn valid(self) -> bool {
        Self::identify(self.window()) == Some(self)
    }
    pub fn foreground(self, app: &AppHandle) -> bool {
        let fg = unsafe { GetForegroundWindow() };
        fg == self.window()
            || app
                .get_webview_window("overlay")
                .is_some_and(|w| w.hwnd().is_ok_and(|h| h.0 == fg))
    }
    /// A minimized window is still "valid" for the foreground pump, but it
    /// produces no capture frames and must not hold an overlay session.
    pub fn minimized(self) -> bool {
        unsafe { IsIconic(self.window()) != 0 }
    }
    pub fn rect(self) -> Option<RECT> {
        let mut r = RECT::default();
        unsafe {
            (GetWindowRect(self.window(), &mut r) != 0 && IsIconic(self.window()) == 0).then_some(r)
        }
    }
    // Exclude the title bar and invisible resize borders. Keep signed screen
    // coordinates: the game may be on a monitor left of the primary display.
    pub fn client_rect(self) -> Option<RECT> {
        let mut r = RECT::default();
        let mut origin = POINT::default();
        let screen = self.screen()?.rcMonitor;
        unsafe {
            if IsIconic(self.window()) != 0
                || GetClientRect(self.window(), &mut r) == 0
                || ClientToScreen(self.window(), &mut origin) == 0
            {
                return None;
            }
        }
        r.left = origin.x.max(screen.left);
        r.top = origin.y.max(screen.top);
        r.right = (r.right + origin.x).min(screen.right);
        r.bottom = (r.bottom + origin.y).min(screen.bottom);
        (r.right > r.left && r.bottom > r.top).then_some(r)
    }
    pub fn monitor(self) -> usize {
        unsafe { MonitorFromWindow(self.window(), MONITOR_DEFAULTTONEAREST) as usize }
    }
    pub fn screen(self) -> Option<MONITORINFO> {
        let mut screen = MONITORINFO {
            cbSize: std::mem::size_of::<MONITORINFO>() as _,
            ..Default::default()
        };
        unsafe {
            let mon = MonitorFromWindow(self.window(), MONITOR_DEFAULTTONEAREST);
            (GetMonitorInfoW(mon, &mut screen) != 0).then_some(screen)
        }
    }
    pub fn fullscreen(self) -> bool {
        let Some(r) = self.rect() else { return false };
        self.screen().is_some_and(|s| {
            let m = s.rcMonitor;
            r.left <= m.left && r.top <= m.top && r.right >= m.right && r.bottom >= m.bottom
        })
    }
}

pub(super) fn menu_target(menu: &WebviewWindow) -> Result<Player, String> {
    let state = menu.state::<Overlay>();
    if menu.label() != "overlay"
        || !state.ready.load(Ordering::Acquire)
        || state.temporary_overlay()
        || !lock(&state.settings).prefs.enabled
        || menu.hwnd().map_err(|e| e.to_string())?.0 != unsafe { GetForegroundWindow() }
    {
        return Err("菜单不在前台".into());
    }
    let player = *lock(&state.target);
    player
        .filter(|p| p.valid())
        .ok_or("Roblox Player 已关闭".into())
}

pub(super) fn request_close(player: Player) -> Result<(), String> {
    // Only the confirmed window gets WM_CLOSE. Never terminate or close other instances.
    unsafe {
        let handle = OpenProcess(PROCESS_SYNCHRONIZE, 0, player.pid);
        if handle.is_null() {
            return Err("无法等待 Player 退出".into());
        }
        let handle = OwnedHandle::from_raw_handle(handle);
        if !player.valid() || PostMessageW(player.window(), WM_CLOSE, 0, 0) == 0 {
            return Err("无法确认或正常关闭 Player".into());
        }
        if WaitForSingleObject(handle.as_raw_handle(), 12_000) != WAIT_OBJECT_0 {
            return Err("Player 尚未退出，请在游戏中确认退出后再试".into());
        }
    }
    Ok(())
}

fn post(app: &AppHandle, message: u32, hwnd: usize) -> bool {
    let thread = app.state::<Overlay>().thread.load(Ordering::Acquire);
    thread != 0 && unsafe { PostThreadMessageW(thread, message, hwnd, 0) != 0 }
}

/// Gives the keyboard back to the game after the reply input closes.
pub(super) fn restore_game(app: &AppHandle) {
    let state = app.state::<Overlay>();
    let player = *lock(&state.target);
    if let Some(player) = player {
        unsafe {
            let foreground = GetForegroundWindow();
            let input = app
                .get_webview_window("danmaku-input")
                .and_then(|w| w.hwnd().ok())
                .map(|h| h.0 as HWND);
            if input == Some(foreground) || foreground.is_null() {
                SetForegroundWindow(player.window());
            }
        }
    }
}

pub(super) fn notify(app: &AppHandle, message: u32) {
    post(app, message, 0);
}

// Tao's undecorated top-level windows still carry WS_CAPTION, WS_SYSMENU and
// WS_EX_WINDOWEDGE. Its show()/set_ignore_cursor_events() rewrite both styles.
// Install a real borderless popup before its first native show, and don't let a
// second visibility/style pass put a classic non-client frame behind WebView2.
unsafe fn popup(hwnd: HWND) -> bool {
    let frame = WS_OVERLAPPEDWINDOW | WS_DLGFRAME | WS_BORDER;
    let edges = WS_EX_WINDOWEDGE
        | WS_EX_CLIENTEDGE
        | WS_EX_STATICEDGE
        | WS_EX_DLGMODALFRAME
        | WS_EX_APPWINDOW;
    let style = (GetWindowLongW(hwnd, GWL_STYLE) as u32 & !frame) | WS_POPUP | WS_CLIPCHILDREN;
    let ex = (GetWindowLongW(hwnd, GWL_EXSTYLE) as u32 & !edges) | WS_EX_TOOLWINDOW;
    // Never give the host a native title, even at startup.
    if GetWindowTextLengthW(hwnd) != 0 {
        SetWindowTextW(hwnd, windows_sys::core::w!(""));
    }
    SetWindowLongW(hwnd, GWL_STYLE, style as i32);
    SetWindowLongW(hwnd, GWL_EXSTYLE, ex as i32);
    for (attr, value) in [
        (DWMWA_TRANSITIONS_FORCEDISABLED, 1i32),
        (DWMWA_NCRENDERING_POLICY, DWMNCRP_DISABLED),
        (DWMWA_WINDOW_CORNER_PREFERENCE, DWMWCP_DONOTROUND),
    ] {
        DwmSetWindowAttribute(
            hwnd,
            attr as u32,
            (&value as *const i32).cast(),
            size_of::<i32>() as u32,
        );
    }
    SetWindowPos(
        hwnd,
        null_mut(),
        0,
        0,
        0,
        0,
        SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE | SWP_FRAMECHANGED,
    ) != 0
        && GetWindowTextLengthW(hwnd) == 0
        && GetWindowLongW(hwnd, GWL_STYLE) as u32 & frame == 0
        && GetWindowLongW(hwnd, GWL_EXSTYLE) as u32 & edges == 0
}

unsafe extern "system" fn event(
    _: HWINEVENTHOOK,
    kind: u32,
    hwnd: HWND,
    object: i32,
    child: i32,
    _: u32,
    _: u32,
) {
    if kind == EVENT_SYSTEM_FOREGROUND || (object == OBJID_WINDOW && child == 0) {
        let msg = if kind == EVENT_SYSTEM_FOREGROUND {
            FOREGROUND
        } else {
            GAME_WINDOW
        };
        PostThreadMessageW(GetCurrentThreadId(), msg, hwnd as usize, kind as isize);
    }
}

struct Hook(HWINEVENTHOOK);
impl Hook {
    fn new(kind: u32, pid: u32) -> Self {
        Self(unsafe {
            SetWinEventHook(
                kind,
                kind,
                null_mut(),
                Some(event),
                pid,
                0,
                WINEVENT_OUTOFCONTEXT,
            )
        })
    }
}
impl Drop for Hook {
    fn drop(&mut self) {
        if !self.0.is_null() {
            unsafe {
                UnhookWinEvent(self.0);
            }
        }
    }
}

// Retain failed registrations for the foreground interval. A 1 Hz replay
// update must not retry a contested chord or spam the user with notifications.
#[derive(Default)]
struct Keys {
    desired: Option<(String, Option<String>, Option<String>)>,
    menu: Option<String>,
    save: bool,
    danmaku: Option<String>,
}
impl Keys {
    fn register(id: i32, key: &str) -> bool {
        chord(key).is_ok_and(|(mods, vk)| unsafe {
            RegisterHotKey(null_mut(), id, mods | MOD_NOREPEAT, vk) != 0
        })
    }
    fn sync(
        &mut self,
        app: &AppHandle,
        desired: Option<&Preferences>,
        replay: bool,
        danmaku: bool,
    ) {
        let next = desired.map(|p| {
            (
                p.shortcut.clone(),
                replay.then(|| p.save_shortcut.clone()),
                (danmaku && p.danmaku_enabled).then(|| p.danmaku_shortcut.clone()),
            )
        });
        if self.desired == next {
            return;
        }
        if self.menu.take().is_some() {
            unsafe {
                UnregisterHotKey(null_mut(), MENU);
            }
        }
        if self.save {
            unsafe {
                UnregisterHotKey(null_mut(), SAVE);
            }
            self.save = false;
        }
        if self.danmaku.take().is_some() {
            unsafe {
                UnregisterHotKey(null_mut(), DM);
            }
        }
        self.desired = next;
        let mut warning = String::new();
        if let Some(p) = desired {
            if Self::register(MENU, &p.shortcut) {
                self.menu = Some(p.shortcut.clone());
            } else if p.shortcut == "Alt+F"
                && chord(&p.save_shortcut) != chord("Alt+Shift+F")
                && Self::register(MENU, "Alt+Shift+F")
            {
                self.menu = Some("Alt+Shift+F".into());
                warning = "Alt + F 已被占用，游戏内暂用 Alt + Shift + F。".into();
            } else {
                warning = format!("{} 无法注册，请更换菜单快捷键。", p.shortcut);
            }
            if replay {
                self.save = Self::register(SAVE, &p.save_shortcut);
                if !self.save {
                    warning.push_str(&format!(
                        "{} 已被占用，仍可在菜单中保存回放。",
                        p.save_shortcut
                    ));
                }
            }
            if danmaku && p.danmaku_enabled {
                if Self::register(DM, &p.danmaku_shortcut) {
                    self.danmaku = Some(p.danmaku_shortcut.clone());
                } else {
                    warning.push_str(&format!(
                        "{} 无法注册，弹幕回复快捷键暂不可用。",
                        p.danmaku_shortcut
                    ));
                }
            }
            let _ = app.emit_to("main", "vstarstrap:hotkey-status", &warning);
            if !warning.is_empty() {
                crate::toast(app, &warning);
            }
        }
        *lock(&app.state::<Overlay>().active_key) = self.menu.clone();
    }
}

#[derive(Default)]
struct PerfWatch {
    low_fps: u8,
    high_ping: u8,
    fps_sent: Option<std::time::Instant>,
    ping_sent: Option<std::time::Instant>,
}
impl PerfWatch {
    // Three consecutive seconds below the threshold avoid one-frame spikes;
    // a 30 second cooldown keeps the capsule from becoming a second HUD.
    const CONFIRM: u8 = 3;
    const COOLDOWN: std::time::Duration = std::time::Duration::from_secs(30);
    fn ready(last: Option<std::time::Instant>) -> bool {
        last.is_none_or(|sent| sent.elapsed() >= Self::COOLDOWN)
    }
    fn watch(&mut self, app: &AppHandle, room: Option<&Room>, prefs: &Preferences) {
        let now = chrono::Utc::now().timestamp_millis();
        let (fps, ping) = room.map(|r| r.metrics.values(now)).unwrap_or_default();
        match fps {
            Some(value) if value <= u16::from(prefs.perf_fps) => self.low_fps += 1,
            _ => self.low_fps = 0,
        }
        match ping {
            Some(value) if value >= prefs.perf_ping_ms => self.high_ping += 1,
            _ => self.high_ping = 0,
        }
        if self.low_fps >= Self::CONFIRM {
            self.low_fps = 0;
            if let Some(value) = fps.filter(|_| Self::ready(self.fps_sent)) {
                self.fps_sent = Some(std::time::Instant::now());
                island::push(
                    app,
                    None,
                    island::Notice::PerfFps {
                        value,
                        threshold: prefs.perf_fps,
                    },
                );
            }
        }
        if self.high_ping >= Self::CONFIRM {
            self.high_ping = 0;
            if let Some(value) = ping.filter(|_| Self::ready(self.ping_sent)) {
                self.ping_sent = Some(std::time::Instant::now());
                island::push(
                    app,
                    None,
                    island::Notice::PerfPing {
                        value,
                        threshold: prefs.perf_ping_ms,
                    },
                );
            }
        }
    }
}

fn sheet_bounds(client: RECT, dpi: u32, anchor: layout::Position) -> RECT {
    let scale = |v: i32| (v * dpi.max(96) as i32 + 48) / 96;
    let width = scale(384).min(client.right - client.left);
    let height = scale(688).min(client.bottom - client.top);
    let (x, y) = anchor.offset(
        client.right - client.left - width,
        client.bottom - client.top - height,
    );
    let left = client.left + x;
    let top = client.top + y;
    RECT {
        left,
        top,
        right: left + width,
        bottom: top + height,
    }
}

fn position(hwnd: HWND, player: Player, anchor: layout::Position) -> bool {
    let Some(client) = player.client_rect() else {
        return false;
    };
    unsafe {
        let r = sheet_bounds(client, GetDpiForWindow(player.window()), anchor);
        SetWindowPos(
            hwnd,
            HWND_TOPMOST,
            r.left,
            r.top,
            r.right - r.left,
            r.bottom - r.top,
            SWP_NOACTIVATE,
        ) != 0
    }
}

pub(super) fn start(app: AppHandle) {
    std::thread::spawn(move || unsafe {
        let mut drawer = Drawer::default();
        let mut island = island::Presenter::default();
        let state = app.state::<Overlay>();
        let mut msg = MSG::default();
        PeekMessageW(&mut msg, null_mut(), 0, 0, PM_NOREMOVE);
        let foreground = Hook::new(EVENT_SYSTEM_FOREGROUND, 0);
        if foreground.0.is_null() {
            crate::toast(
                &app,
                &format!("无法监听前台窗口：{}", io::Error::last_os_error()),
            );
            return;
        }
        state.thread.store(GetCurrentThreadId(), Ordering::Release);
        let mut settle = 0;
        let mut restoring = 0;
        let mut restoring_since: Option<std::time::Instant> = None;
        let mut was_minimized = false;
        let watch = SetTimer(null_mut(), 0, WATCH_TICK_MS, None);
        let mut last_state = String::new();
        let mut keys = Keys::default();
        let mut target = None;
        let mut hooks = Vec::new();
        let mut hud = hud::Hud::default();
        let mut danmaku = danmaku::Presenter::default();
        let mut perf = PerfWatch::default();
        notify(&app, UPDATE);
        while GetMessageW(&mut msg, null_mut(), 0, 0) > 0 {
            let mut perf_tick = false;
            match msg.message {
                QUIT => break,
                WM_TIMER if settle != 0 && msg.wParam == settle => {
                    KillTimer(null_mut(), settle);
                    settle = 0;
                }
                WM_TIMER if restoring != 0 && msg.wParam == restoring => {
                    KillTimer(null_mut(), restoring);
                    restoring = 0;
                    restoring_since = None;
                }
                // The watchdog falls through to the full reconciliation below.
                WM_TIMER if watch != 0 && msg.wParam == watch => (),
                WM_TIMER if island.timer(msg.wParam) => island.timeout(&app),
                // Fall through to the shared reconciliation, which runs the HUD
                // update and the low-FPS/high-ping watch once per second.
                WM_TIMER if hud.timer(msg.wParam) => perf_tick = true,
                GAME_WINDOW if !target.is_some_and(|p: Player| p.hwnd == msg.wParam) => continue,
                WM_TIMER if drawer.timer(msg.wParam) => {
                    // A short-lived animation clock is not a foreground poll.
                    drawer.handle(&app, &msg);
                    continue;
                }
                island::BUILT | island::READY | island::DONE | island::DESTROYED => {
                    island.handle(&app, &msg)
                }
                danmaku::BUILT | danmaku::READY | danmaku::DESTROYED | danmaku::INPUT_BUILT
                | danmaku::INPUT_READY | danmaku::INPUT_DESTROYED | danmaku::FAILED => {
                    danmaku.handle(&app, &msg)
                }
                FOREGROUND | UPDATE | LAYOUT | CLOSE | GAME_WINDOW | WM_HOTKEY | READY | BUILT
                | DESTROYED | DISMISSED | PRESENTED => (),
                _ => {
                    TranslateMessage(&msg);
                    DispatchMessageW(&msg);
                    continue;
                }
            }
            let mut prefs = lock(&state.settings).prefs.clone();
            prefs.enabled &= state.ready.load(Ordering::Acquire);
            // Safe launch: no overlay, status pill or hotkeys for this run.
            if state.safe.load(Ordering::Acquire) {
                prefs.enabled = false;
                prefs.hud = false;
            }
            // Session-only switches from the in-game menu.
            state.mask_temporary(&mut prefs);
            // At EVENT_SYSTEM_FOREGROUND delivery GetForegroundWindow can still
            // report the previous owner. Use the ordered event, and recheck
            // the live owner for every WM_HOTKEY and every IPC command.
            let live = GetForegroundWindow();
            let fg = if msg.message == FOREGROUND {
                msg.wParam as HWND
            } else {
                live
            };
            if msg.message == FOREGROUND && live != fg {
                // One delayed reconciliation if activation is still in flight.
                // Never schedule another on the timer path.
                if settle != 0 {
                    KillTimer(null_mut(), settle);
                }
                settle = SetTimer(null_mut(), 0, 75, None);
            }
            let in_menu = drawer.owns(fg);
            let in_reply = danmaku.owns_input(fg);
            let game = if in_menu || in_reply {
                None
            } else {
                Player::identify(fg)
            };
            let lost = target.is_some_and(|p| {
                !p.valid()
                    || (msg.message == GAME_WINDOW && msg.lParam as u32 == EVENT_OBJECT_DESTROY)
            });
            if lost || game.is_some() && game != target {
                drawer.discard(&app);
                state.capture.stop();
                hooks.clear();
                was_minimized = false;
                if restoring != 0 {
                    KillTimer(null_mut(), restoring);
                    restoring = 0;
                    restoring_since = None;
                }
                target = game;
                {
                    let mut current = lock(&state.target);
                    lock(&state.notices).clear();
                    *current = target;
                }
                if let Some(p) = target {
                    hooks.push(Hook::new(EVENT_OBJECT_DESTROY, p.pid));
                    hooks.push(Hook::new(EVENT_OBJECT_LOCATIONCHANGE, p.pid));
                }
                let _ = app.emit_to("overlay", "vstarstrap:overlay-update", ());
            }
            // A minimized player window renders nothing for WGC. Release the
            // capture session, HUD and menu while it is minimized, and let a
            // restored window settle before attaching again: an overlay
            // session that spans minimize/restore can leave a Vulkan game
            // white after it is restored.
            let minimized = target.is_some_and(|p: Player| p.minimized());
            if minimized {
                was_minimized = true;
                state.capture.suspend();
            } else if was_minimized {
                was_minimized = false;
                if restoring == 0 {
                    restoring = SetTimer(null_mut(), 0, RESTORE_GRACE_MS, None);
                    restoring_since = Some(std::time::Instant::now());
                }
            }
            // Defensive: a grace timer that never delivered its message must
            // not keep the overlay disabled for the rest of the session.
            if restoring != 0
                && restoring_since
                    .is_some_and(|at| at.elapsed() >= std::time::Duration::from_millis(RESTORE_STUCK_MS))
            {
                KillTimer(null_mut(), restoring);
                restoring = 0;
                restoring_since = None;
            }
            let settling = minimized || restoring != 0;
            let eligible = prefs.enabled
                && target.is_some()
                && !settling
                && (game.is_some() || in_menu || in_reply);
            // Never reserve a shortcut for a merely pending game activation.
            let bind = eligible
                && (fg == live
                    || (in_menu || in_reply) && target.is_some_and(|p| p.window() == live));
            let state_line = format!(
                "msg={:#06x} fg={:#x} live={:#x} target={:?} game={} menu={} reply={} min={} rest={} was={} elig={} bind={} enabled={} hud={} ready={}",
                msg.message,
                fg as usize,
                live as usize,
                target.map(|p| p.hwnd),
                game.is_some(),
                in_menu,
                in_reply,
                minimized,
                restoring != 0,
                was_minimized,
                eligible,
                bind,
                prefs.enabled,
                prefs.hud,
                state.ready.load(Ordering::Acquire),
            );
            if state_line != last_state {
                last_state = state_line.clone();
                diagnose(&app, &state_line);
            }
            // Start the ring on actual game activation, not on the first menu
            // interaction. Keep a window-only stream across Alt+Tab.
            state.capture.sync(&app, target, bind, &prefs);
            let status = state.capture.status_for(target);
            keys.sync(
                &app,
                bind.then_some(&prefs),
                status.replay,
                bind && state.linker_active.load(Ordering::Acquire),
            );
            let toggle = msg.message == WM_HOTKEY
                && msg.wParam == MENU as usize
                && keys.menu.is_some()
                && eligible
                && !in_reply;
            // A normal return to Player during the exit animation must not
            // truncate it. Switching outside the pair always disposes at once.
            if !eligible || (msg.message == FOREGROUND && !in_menu && drawer.interactive()) {
                drawer.discard(&app);
            }
            if toggle {
                if let Some(p) = target {
                    drawer.toggle(&app, p);
                }
            } else if msg.message == WM_HOTKEY
                && msg.wParam == SAVE as usize
                && keys.save
                && eligible
                && status.replay
            {
                if let Some(p) = target {
                    if let Err(e) = state.capture.command(&app, p, "save", &prefs) {
                        crate::toast(&app, &e);
                    }
                }
            } else if msg.message == WM_HOTKEY
                && msg.wParam == DM as usize
                && keys.danmaku.is_some()
                && eligible
            {
                if in_reply {
                    danmaku.close_input(&app);
                } else if let Some(p) = target {
                    danmaku.open_input(&app, p);
                }
            }
            drawer.handle(&app, &msg);
            hud.update(
                &app,
                target.filter(|_| {
                    eligible
                        && !in_menu
                        && !in_reply
                        && !drawer.active()
                        && (prefs.hud || status.monitor)
                }),
            );
            let show_danmaku = eligible
                && prefs.danmaku_enabled
                && state.linker_active.load(Ordering::Acquire)
                && (game.is_some() || in_reply);
            danmaku.sync(&app, target, show_danmaku, &prefs);
            if perf_tick && prefs.perf_alerts {
                let room = lock(&state.room).clone();
                perf.watch(
                    &app,
                    room.as_ref().filter(|r| target.is_some_and(|p| p.pid == r.pid)),
                    &prefs,
                );
            }
            island.sync(
                &app,
                target.filter(|_| prefs.enabled),
                bind && !in_reply,
                keys.menu.as_deref(),
                matches!(
                    msg.message,
                    GAME_WINDOW | LAYOUT | FOREGROUND | PRESENTED | DESTROYED
                ),
                &hud,
            );
        }
        if settle != 0 {
            KillTimer(null_mut(), settle);
        }
        if restoring != 0 {
            KillTimer(null_mut(), restoring);
        }
        if watch != 0 {
            KillTimer(null_mut(), watch);
        }
        island.dismiss(&app);
        drawer.discard(&app);
        danmaku.dismiss(&app);
        state.thread.store(0, Ordering::Release);
        keys.sync(&app, None, false, false);
    });
}

pub(super) fn monitor_allowed(app: &AppHandle, player: Player) -> bool {
    let state = app.state::<Overlay>();
    let prefs = state.effective_preferences();
    prefs.enabled && prefs.monitor_fallback && player.fullscreen() && player.foreground(app)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn drawer_fits_client_and_anchors_to_its_right_edge() {
        let small = RECT {
            left: -1400,
            top: -90,
            right: -1050,
            bottom: 400,
        };
        let sheet = sheet_bounds(small, 144, layout::Layout::default().menu);
        assert_eq!(
            (sheet.left, sheet.top, sheet.right, sheet.bottom),
            (-1400, -90, -1050, 400)
        );
        let large = RECT {
            left: -1920,
            top: 0,
            right: 0,
            bottom: 1080,
        };
        let sheet = sheet_bounds(large, 120, layout::Layout::default().menu);
        assert_eq!(
            (sheet.left, sheet.top, sheet.right, sheet.bottom),
            (-480, 110, 0, 970)
        );
        let left = sheet_bounds(large, 120, layout::Position { x: 0, y: 100 });
        assert_eq!((left.left, left.bottom), (-1920, 1080));
        let center = sheet_bounds(large, 120, layout::Position { x: 50, y: 50 });
        assert_eq!((center.left, center.top), (-1200, 110));
    }
}
