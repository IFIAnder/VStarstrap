//! Capture-excluded live danmaku WebView and the reply input it opens.
//! The foreground pump owns visibility; both windows are created lazily and
//! stay alive until the pump exits.
use super::*;

pub(super) const BUILT: u32 = UPDATE + 30;
pub(super) const READY: u32 = UPDATE + 31;
pub(super) const DESTROYED: u32 = UPDATE + 32;
pub(super) const INPUT_BUILT: u32 = UPDATE + 33;
pub(super) const INPUT_READY: u32 = UPDATE + 34;
pub(super) const INPUT_DESTROYED: u32 = UPDATE + 35;
pub(super) const FAILED: u32 = UPDATE + 36;

const LABEL: &str = "danmaku";
const INPUT: &str = "danmaku-input";
const WIDTH: i32 = 340; // logical pixels, 96 DPI
const HEIGHT: i32 = 328;
const INPUT_WIDTH: i32 = 520;
const INPUT_HEIGHT: i32 = 72;
const GAP: i32 = 14;

/// "top-left" → (0, 0) … "bottom-right" → (100, 100); x is horizontal.
fn fractions(position: &str) -> (i32, i32) {
    let (vertical, horizontal) = position.split_once('-').unwrap_or(("middle", "right"));
    let x = match horizontal {
        "left" => 0,
        "right" => 100,
        _ => 50,
    };
    let y = match vertical {
        "top" => 0,
        "bottom" => 100,
        _ => 50,
    };
    (x, y)
}

pub(super) fn align(position: &str) -> &'static str {
    match fractions(position).0 {
        0 => "left",
        100 => "right",
        _ => "center",
    }
}

/// Anchor `width` × `height` logical pixels inside the Player client rect.
fn bounds(client: RECT, dpi: u32, position: &str, width: i32, height: i32) -> RECT {
    let px = |n: i32| (n * dpi.max(96) as i32 + 48) / 96;
    let w = px(width).min(client.right - client.left);
    let h = px(height).min(client.bottom - client.top);
    let gap = px(GAP);
    let (hx, vy) = fractions(position);
    let free_w = (client.right - client.left - w).max(0);
    let free_h = (client.bottom - client.top - h).max(0);
    let mut x = client.left + (free_w as i64 * hx as i64 / 100) as i32;
    let mut y = client.top + (free_h as i64 * vy as i64 / 100) as i32;
    if hx == 0 {
        x = (x + gap).min(client.right - w);
    } else if hx == 100 {
        x = (x - gap).max(client.left);
    }
    if vy == 0 {
        y = (y + gap).min(client.bottom - h);
    } else if vy == 100 {
        y = (y - gap).max(client.top);
    }
    RECT {
        left: x,
        top: y,
        right: x + w,
        bottom: y + h,
    }
}

fn build(
    app: AppHandle,
    label: &'static str,
    page: &'static str,
    width: i32,
    height: i32,
    built: u32,
    destroyed: u32,
    focusable: bool,
) {
    std::thread::spawn(move || {
        let window = tauri::WebviewWindowBuilder::new(
            &app,
            label,
            tauri::WebviewUrl::App(page.into()),
        )
        .title("")
        .inner_size(width as f64, height as f64)
        .transparent(true)
        .background_color(tauri::window::Color(0, 0, 0, 0))
        .decorations(false)
        .resizable(false)
        .maximizable(false)
        .minimizable(false)
        .shadow(false)
        .visible(false)
        .focused(false)
        .focusable(focusable)
        .always_on_top(true)
        .skip_taskbar(true)
        .disable_drag_drop_handler()
        .devtools(cfg!(debug_assertions))
        .build();
        let Ok(window) = window else {
            post(&app, built, 0);
            return;
        };
        let Ok(handle) = window.hwnd() else {
            let _ = window.destroy();
            post(&app, built, 0);
            return;
        };
        let id = handle.0 as usize;
        let owner = app.clone();
        window.on_window_event(move |e| {
            if matches!(e, tauri::WindowEvent::Destroyed) {
                post(&owner, destroyed, id);
            }
        });
        if !post(&app, built, id) {
            let _ = window.destroy();
        }
    });
}

/// Show the danmaku card on the GUI thread; re-asserts the capture exclusion
/// each time the window becomes visible again.
fn present(app: &AppHandle, hwnd: usize, player: Player, prefs: Preferences, theme: Value) {
    let owner = app.clone();
    let _ = app.run_on_main_thread(move || unsafe {
        let Some(window) = owner.get_webview_window(LABEL) else {
            return;
        };
        if !window.hwnd().is_ok_and(|h| h.0 as usize == hwnd) {
            return;
        }
        let state = owner.state::<Overlay>();
        if !state.ready.load(Ordering::Acquire) || *lock(&state.target) != Some(player) {
            let _ = window.hide();
            return;
        }
        let Some(client) = player.client_rect() else {
            return;
        };
        let h = hwnd as HWND;
        let dpi = GetDpiForWindow(player.window());
        let r = bounds(client, dpi, &prefs.danmaku_position, WIDTH, HEIGHT);
        if IsWindowVisible(h) == 0 {
            if !popup(h) {
                let _ = window.destroy();
                return;
            }
            let bits = WS_EX_LAYERED | WS_EX_TRANSPARENT | WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW;
            SetWindowLongW(
                h,
                GWL_EXSTYLE,
                (GetWindowLongW(h, GWL_EXSTYLE) as u32 | bits) as i32,
            );
            if GetWindowLongW(h, GWL_EXSTYLE) as u32 & bits != bits
                || SetLayeredWindowAttributes(h, 0, 255, LWA_ALPHA) == 0
            {
                let _ = window.destroy();
                return;
            }
            if SetWindowDisplayAffinity(h, WDA_EXCLUDEFROMCAPTURE) == 0 {
                let _ = window.hide();
                post(&owner, FAILED, 0);
                return;
            }
        }
        if SetWindowPos(
            h,
            HWND_TOPMOST,
            r.left,
            r.top,
            r.right - r.left,
            r.bottom - r.top,
            SWP_NOACTIVATE | SWP_SHOWWINDOW,
        ) == 0
        {
            let _ = window.hide();
            return;
        }
        let _ = window.emit_to(
            LABEL,
            "vstarstrap:danmaku-settings",
            json!({
                "theme": theme,
                "align": align(&prefs.danmaku_position),
                "position": &prefs.danmaku_position,
                "opacity": prefs.danmaku_opacity,
                "max": prefs.danmaku_max,
            }),
        );
    });
}

/// Show the reply input at the bottom of the Player client and focus it.
fn present_input(app: &AppHandle, hwnd: usize, player: Player, theme: Value) {
    let owner = app.clone();
    let _ = app.run_on_main_thread(move || unsafe {
        let Some(window) = owner.get_webview_window(INPUT) else {
            return;
        };
        if !window.hwnd().is_ok_and(|h| h.0 as usize == hwnd) {
            return;
        }
        let Some(client) = player.client_rect() else {
            return;
        };
        let h = hwnd as HWND;
        let dpi = GetDpiForWindow(player.window());
        let r = bounds(client, dpi, "bottom-center", INPUT_WIDTH, INPUT_HEIGHT);
        if IsWindowVisible(h) == 0 && !popup(h) {
            let _ = window.destroy();
            return;
        }
        if SetWindowPos(
            h,
            HWND_TOPMOST,
            r.left,
            r.top,
            r.right - r.left,
            r.bottom - r.top,
            SWP_NOACTIVATE | SWP_SHOWWINDOW,
        ) == 0
        {
            return;
        }
        let _ = window.emit_to(INPUT, "vstarstrap:danmaku-input", json!({ "theme": theme }));
        SetForegroundWindow(h);
        let _ = window.set_focus();
    });
}

#[derive(Default)]
pub(super) struct Presenter {
    display: usize,
    display_ready: bool,
    input: usize,
    input_ready: bool,
    building: bool,
    visible: bool,
    blocked: bool,
    want_input: bool,
    session: Option<Player>,
    last_rect: Option<(i32, i32, i32, i32)>,
    last_style: Option<String>,
}

impl Presenter {
    pub(super) fn owns_input(&self, hwnd: HWND) -> bool {
        self.input != 0 && hwnd == self.input as HWND
    }

    fn hide(&mut self, app: &AppHandle) {
        if !self.visible {
            return;
        }
        self.visible = false;
        self.last_rect = None;
        if let Some(window) = app.get_webview_window(LABEL) {
            let _ = window.hide();
        }
        let _ = app.emit_to(LABEL, "vstarstrap:danmaku-clear", ());
    }

    fn build_windows(&mut self, app: &AppHandle) {
        if self.building {
            return;
        }
        self.building = true;
        build(
            app.clone(),
            LABEL,
            "danmaku.html",
            WIDTH,
            HEIGHT,
            BUILT,
            DESTROYED,
            false,
        );
        build(
            app.clone(),
            INPUT,
            "danmaku-input.html",
            INPUT_WIDTH,
            INPUT_HEIGHT,
            INPUT_BUILT,
            INPUT_DESTROYED,
            true,
        );
    }

    pub(super) fn open_input(&mut self, app: &AppHandle, player: Player) {
        if self.input == 0 || !self.input_ready {
            self.build_windows(app);
            self.want_input = true;
            return;
        }
        self.want_input = false;
        let theme = lock(&app.state::<Overlay>().settings).theme.clone();
        present_input(app, self.input, player, theme);
    }

    pub(super) fn close_input(&mut self, app: &AppHandle) {
        self.want_input = false;
        if self.input != 0 {
            if let Some(window) = app.get_webview_window(INPUT) {
                let _ = window.hide();
            }
        }
        restore_game(app);
    }

    /// `show` is the pump's final decision: overlay enabled, RB-Linker live,
    /// danmaku enabled and the game (or the reply box) in front.
    pub(super) fn sync(
        &mut self,
        app: &AppHandle,
        target: Option<Player>,
        show: bool,
        prefs: &Preferences,
    ) {
        if self.session != target {
            self.hide(app);
            self.session = target;
        }
        if !show || self.blocked {
            self.hide(app);
            return;
        }
        let Some(player) = target else {
            return;
        };
        if self.display == 0 {
            self.build_windows(app);
            return;
        }
        if !self.display_ready {
            return;
        }
        if self.want_input && self.input_ready {
            self.want_input = false;
            let theme = lock(&app.state::<Overlay>().settings).theme.clone();
            present_input(app, self.input, player, theme);
        }
        let Some(client) = player.client_rect() else {
            self.hide(app);
            return;
        };
        let dpi = unsafe { GetDpiForWindow(player.window()) };
        let r = bounds(client, dpi, &prefs.danmaku_position, WIDTH, HEIGHT);
        let state = app.state::<Overlay>();
        let theme = lock(&state.settings).theme.clone();
        let style = format!(
            "{}|{}|{}|{}",
            prefs.danmaku_position,
            prefs.danmaku_opacity,
            prefs.danmaku_max,
            serde_json::to_string(&theme).unwrap_or_default()
        );
        let rect = (r.left, r.top, r.right, r.bottom);
        if self.visible
            && self.last_rect == Some(rect)
            && self.last_style.as_deref() == Some(style.as_str())
        {
            return;
        }
        self.visible = true;
        self.last_rect = Some(rect);
        self.last_style = Some(style);
        present(app, self.display, player, prefs.clone(), theme);
    }

    pub(super) fn handle(&mut self, app: &AppHandle, msg: &MSG) {
        let id = msg.wParam;
        match msg.message {
            BUILT if id == 0 => {
                self.building = false;
                crate::toast(app, "无法创建直播间弹幕窗口");
            }
            BUILT => {
                self.building = false;
                self.display = id;
            }
            READY if id == self.display => self.display_ready = true,
            DESTROYED if id == self.display => {
                self.display = 0;
                self.display_ready = false;
                self.visible = false;
                self.last_rect = None;
            }
            INPUT_BUILT if id == 0 => {
                self.building = false;
                crate::toast(app, "无法创建弹幕输入框");
            }
            INPUT_BUILT => {
                self.input = id;
            }
            INPUT_READY if id == self.input => {
                self.input_ready = true;
                if self.want_input {
                    if let Some(player) = *lock(&app.state::<Overlay>().target) {
                        self.open_input(app, player);
                    }
                }
            }
            INPUT_DESTROYED if id == self.input => {
                self.input = 0;
                self.input_ready = false;
                self.want_input = false;
            }
            FAILED => {
                self.blocked = true;
                self.visible = false;
                crate::toast(
                    app,
                    "系统无法从录屏中排除弹幕窗口，已隐藏直播间弹幕",
                );
            }
            _ => {}
        }
    }

    pub(super) fn dismiss(&mut self, app: &AppHandle) {
        for label in [LABEL, INPUT] {
            if let Some(window) = app.get_webview_window(label) {
                let _ = window.hide();
                let _ = window.destroy();
            }
        }
    }
}

pub(crate) fn signal(window: &WebviewWindow, signal: &str) -> Result<(), String> {
    let msg = match (window.label(), signal) {
        ("danmaku", "ready") => READY,
        ("danmaku-input", "ready") => INPUT_READY,
        _ => return Err("未知弹幕窗口事件".into()),
    };
    let hwnd = window.hwnd().map_err(|e| e.to_string())?.0 as usize;
    post(window.app_handle(), msg, hwnd)
        .then_some(())
        .ok_or_else(|| "弹幕窗口已退出".into())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rect(left: i32, top: i32, right: i32, bottom: i32) -> RECT {
        RECT {
            left,
            top,
            right,
            bottom,
        }
    }

    #[test]
    fn positions_anchor_inside_the_player_client() {
        let client = rect(0, 0, 1920, 1080);
        let right = bounds(client, 96, "middle-right", WIDTH, HEIGHT);
        assert_eq!((right.right, right.bottom - right.top), (1920 - GAP, HEIGHT));
        assert_eq!((right.top + right.bottom) / 2, 540);
        let top_left = bounds(client, 96, "top-left", WIDTH, HEIGHT);
        assert_eq!((top_left.left, top_left.top), (GAP, GAP));
        let bottom_center = bounds(client, 96, "bottom-center", WIDTH, HEIGHT);
        assert_eq!((bottom_center.left + bottom_center.right) / 2, 960);
        assert_eq!(bottom_center.bottom, 1080 - GAP);
    }

    #[test]
    fn a_small_client_clamps_instead_of_overflowing() {
        let client = rect(-300, 50, -100, 210);
        for position in super::super::DANMAKU_POSITIONS {
            let r = bounds(client, 96, position, WIDTH, HEIGHT);
            assert!(r.left >= client.left && r.top >= client.top);
            assert!(r.right <= client.right && r.bottom <= client.bottom);
        }
    }
}
