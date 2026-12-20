//! Bottom-right desktop notification shown when a Roblox friend comes online
//! while the user is not in a game. The window is created hidden at startup
//! and only becomes visible while there is something to say.
use super::*;
use std::collections::VecDeque;
use std::sync::atomic::AtomicBool;
use std::time::Instant;

const LABEL: &str = "notice";
const WIDTH: f64 = 372.0;
const HEIGHT: f64 = 112.0;
const MAX_QUEUE: usize = 12;
// The page normally reports done after its own dwell (about 5.5s). These
// fallbacks hide the toast even if the page's timers are throttled because
// its window sat hidden for a long time, or the page failed to report back.
const MAX_SHOW: Duration = Duration::from_millis(9000);
const WATCHDOG_TICK: Duration = Duration::from_millis(250);

static READY: AtomicBool = AtomicBool::new(false);
static SHOWING: AtomicBool = AtomicBool::new(false);
static WATCHDOG: AtomicBool = AtomicBool::new(false);
static SHOWN_AT: Mutex<Option<Instant>> = Mutex::new(None);
static QUEUE: Mutex<VecDeque<Value>> = Mutex::new(VecDeque::new());

pub(crate) fn build(app: &AppHandle) -> Result<(), String> {
    if app.get_webview_window(LABEL).is_some() {
        return Ok(());
    }
    tauri::WebviewWindowBuilder::new(app, LABEL, tauri::WebviewUrl::App("notice.html".into()))
        .title("")
        .inner_size(WIDTH, HEIGHT)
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
        .build()
        .map(|_| ())
        .map_err(|error| format!("无法创建桌面通知窗口：{error}"))
}

pub(crate) fn toast(app: &AppHandle, payload: Value) {
    {
        let mut queue = lock(&QUEUE);
        if queue.len() >= MAX_QUEUE {
            return;
        }
        queue.push_back(payload);
    }
    pump(app);
}

fn pump(app: &AppHandle) {
    if !READY.load(Ordering::Acquire) {
        return;
    }
    if SHOWING.swap(true, Ordering::AcqRel) {
        return;
    }
    let next = lock(&QUEUE).pop_front();
    let Some(payload) = next else {
        SHOWING.store(false, Ordering::Release);
        return;
    };
    let Some(window) = app.get_webview_window(LABEL) else {
        SHOWING.store(false, Ordering::Release);
        return;
    };
    place(&window);
    let _ = window.show();
    *lock(&SHOWN_AT) = Some(Instant::now());
    if window.emit("vstarstrap:notice", payload).is_err() {
        SHOWING.store(false, Ordering::Release);
        *lock(&SHOWN_AT) = None;
    }
}

fn place(window: &tauri::WebviewWindow) {
    let Ok(Some(monitor)) = window.primary_monitor() else {
        return;
    };
    let area = monitor.work_area();
    let scale = monitor.scale_factor();
    let fallback_w = (WIDTH * scale).round() as i32;
    let fallback_h = (HEIGHT * scale).round() as i32;
    let size = window.outer_size().ok();
    let width = size.as_ref().map(|s| s.width as i32).unwrap_or(fallback_w);
    let height = size.as_ref().map(|s| s.height as i32).unwrap_or(fallback_h);
    let margin = (16.0 * scale).round() as i32;
    let x = area.position.x + area.size.width as i32 - width - margin;
    let y = area.position.y + area.size.height as i32 - height - margin;
    let _ = window.set_position(tauri::PhysicalPosition::new(x, y));
}

/// Called by the notification page once it is listening for payloads.
pub(crate) fn ready(app: &AppHandle) -> Result<(), String> {
    READY.store(true, Ordering::Release);
    if !WATCHDOG.swap(true, Ordering::AcqRel) {
        let owner = app.clone();
        thread::spawn(move || loop {
            thread::sleep(WATCHDOG_TICK);
            let stale = lock(&SHOWN_AT).is_some_and(|at| at.elapsed() >= MAX_SHOW);
            if stale {
                let _ = done(&owner);
            }
        });
    }
    pump(app);
    Ok(())
}

/// Called by the notification page after it finished its dwell animation.
pub(crate) fn done(app: &AppHandle) -> Result<(), String> {
    *lock(&SHOWN_AT) = None;
    if let Some(window) = app.get_webview_window(LABEL) {
        let _ = window.hide();
    }
    SHOWING.store(false, Ordering::Release);
    pump(app);
    Ok(())
}
