//! Bottom-right desktop notification stack shown when a Roblox friend comes
//! online while the user is not in a game. The window is created hidden at
//! startup, sits on the bottom-right edge of the launcher window (or of the
//! monitor when the launcher is hidden) and only becomes visible while there
//! is something to say. The page stacks toasts Steam-style and removes each on
//! its own timer; Rust keeps the window alive and guards against a stuck page.
use super::*;
use std::collections::VecDeque;
use std::sync::atomic::AtomicBool;
use std::time::Instant;

const LABEL: &str = "notice";
const WIDTH: f64 = 296.0;
const HEIGHT: f64 = 232.0;
const MAX_QUEUE: usize = 12;
const WATCHDOG_TICK: Duration = Duration::from_millis(250);
// The page clears its whole stack within about seven seconds of the last
// payload. Past this, the page is considered stuck and the window is hidden
// with a clear signal so the next toast starts from an empty stack.
const STALL: Duration = Duration::from_secs(12);

static READY: AtomicBool = AtomicBool::new(false);
static WATCHDOG: AtomicBool = AtomicBool::new(false);
static QUEUE: Mutex<VecDeque<Value>> = Mutex::new(VecDeque::new());
static LAST_SHOWN: Mutex<Option<Instant>> = Mutex::new(None);

pub(crate) fn build(app: &AppHandle) -> Result<(), String> {
    if app.get_webview_window(LABEL).is_some() {
        return Ok(());
    }
    let window = tauri::WebviewWindowBuilder::new(app, LABEL, tauri::WebviewUrl::App("notice.html".into()))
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
        .map_err(|error| format!("无法创建桌面通知窗口：{error}"))?;
    // The transparent area above the stack is larger than the cards; never let
    // it swallow clicks meant for the game or the desktop.
    let _ = window.set_ignore_cursor_events(true);
    Ok(())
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
    let pending: Vec<Value> = {
        let mut queue = lock(&QUEUE);
        queue.drain(..).collect()
    };
    if pending.is_empty() {
        return;
    }
    let Some(window) = app.get_webview_window(LABEL) else {
        return;
    };
    if !window.is_visible().unwrap_or(false) {
        place(app, &window);
        let _ = window.show();
    }
    *lock(&LAST_SHOWN) = Some(Instant::now());
    for payload in pending {
        if window.emit("vstarstrap:notice", payload).is_err() {
            // The page went away; hide instead of showing an empty window.
            let _ = window.hide();
            *lock(&LAST_SHOWN) = None;
            return;
        }
    }
}

fn place(app: &AppHandle, window: &tauri::WebviewWindow) {
    let Ok(size) = window.outer_size() else {
        return;
    };
    let cards = size.width as i32;
    let height = size.height as i32;
    let main = app
        .get_webview_window("main")
        .filter(|main| main.is_visible().unwrap_or(false) && !main.is_minimized().unwrap_or(false));
    // Anchor to the launcher window so toasts rise from its bottom edge; fall
    // back to the monitor's work area when the launcher is hidden.
    let (area, x, y) = if let Some(main) = &main {
        let (Ok(pos), Ok(outer), Ok(Some(monitor))) =
            (main.outer_position(), main.outer_size(), main.current_monitor())
        else {
            return;
        };
        let margin = (12.0 * monitor.scale_factor()).round() as i32;
        let area = *monitor.work_area();
        (
            area,
            pos.x + outer.width as i32 - cards - margin,
            pos.y + outer.height as i32 - height - margin,
        )
    } else {
        let Ok(Some(monitor)) = window.primary_monitor() else {
            return;
        };
        let area = *monitor.work_area();
        let margin = (16.0 * monitor.scale_factor()).round() as i32;
        (
            area,
            area.position.x + area.size.width as i32 - cards - margin,
            area.position.y + area.size.height as i32 - height - margin,
        )
    };
    let max_x = area.position.x + area.size.width as i32 - cards;
    let max_y = area.position.y + area.size.height as i32 - height;
    let x = x.clamp(area.position.x, max_x.max(area.position.x));
    let y = y.clamp(area.position.y, max_y.max(area.position.y));
    let _ = window.set_position(tauri::PhysicalPosition::new(x, y));
}

/// Called by the notification page once it is listening for payloads.
pub(crate) fn ready(app: &AppHandle) -> Result<(), String> {
    READY.store(true, Ordering::Release);
    if !WATCHDOG.swap(true, Ordering::AcqRel) {
        let owner = app.clone();
        thread::spawn(move || loop {
            thread::sleep(WATCHDOG_TICK);
            let stalled = {
                let Some(window) = owner.get_webview_window(LABEL) else {
                    return;
                };
                let visible = window.is_visible().unwrap_or(false);
                visible && lock(&LAST_SHOWN).is_some_and(|at| at.elapsed() >= STALL)
            };
            if stalled {
                if let Some(window) = owner.get_webview_window(LABEL) {
                    let _ = window.emit("vstarstrap:notice-clear", ());
                    let _ = window.hide();
                }
                *lock(&LAST_SHOWN) = None;
            }
        });
    }
    pump(app);
    Ok(())
}

/// Called by the notification page once its stack is empty.
pub(crate) fn done(app: &AppHandle) -> Result<(), String> {
    *lock(&LAST_SHOWN) = None;
    if let Some(window) = app.get_webview_window(LABEL) {
        let _ = window.hide();
    }
    Ok(())
}
