//! The hotkey thread owns the lifecycle, not the WebView. A new menu is built
//! only after a Player hotkey. No parked window, WebView or surface between uses.
use super::*;

pub(in crate::overlay) const READY: u32 = UPDATE + 5;
pub(in crate::overlay) const DISMISSED: u32 = UPDATE + 6;
pub(super) const BUILT: u32 = UPDATE + 7;
pub(super) const DESTROYED: u32 = UPDATE + 8;
pub(super) const PRESENTED: u32 = UPDATE + 9;

// Derive the sender from the invoking WebView, never a JS-provided handle.
pub(in crate::overlay) fn from_menu(menu: &WebviewWindow, message: u32) -> Result<(), String> {
    let id = menu.hwnd().map_err(|e| e.to_string())?.0 as usize;
    if menu.label() == "overlay" && post(menu.app_handle(), message, id) {
        Ok(())
    } else {
        Err("游戏内菜单已退出".into())
    }
}

fn build(app: AppHandle) {
    // WebView2 creation must not block WinEvent delivery or a synchronous IPC.
    std::thread::spawn(move || {
        let background = slide::background(&lock(&app.state::<Overlay>().settings).theme);
        let result = tauri::WebviewWindowBuilder::new(
            &app,
            "overlay",
            tauri::WebviewUrl::App("overlay.html".into()),
        )
        .title("")
        .inner_size(384., 688.)
        .transparent(false)
        .background_color(background)
        .decorations(false)
        .resizable(false)
        .maximizable(false)
        .minimizable(false)
        .shadow(false)
        .visible(false)
        .focused(false)
        .always_on_top(true)
        .skip_taskbar(true)
        .disable_drag_drop_handler()
        .devtools(cfg!(debug_assertions))
        .build();
        let window = match result {
            Ok(window) => window,
            Err(e) => {
                crate::toast(&app, &format!("创建游戏内菜单失败：{e}"));
                post(&app, BUILT, 0);
                return;
            }
        };
        let Ok(hwnd) = window.hwnd() else {
            let _ = window.destroy();
            post(&app, BUILT, 0);
            return;
        };
        let id = hwnd.0 as usize;
        let handle = app.clone();
        window.on_window_event(move |event| match event {
            tauri::WindowEvent::CloseRequested { api, .. } => {
                api.prevent_close();
                post(&handle, CLOSE, id);
            }
            tauri::WindowEvent::Destroyed => {
                post(&handle, DESTROYED, id);
            }
            _ => (),
        });
        if !app.state::<Overlay>().ready.load(Ordering::Acquire) || !post(&app, BUILT, id) {
            let _ = window.destroy();
        }
    });
}

fn present(menu: WebviewWindow, player: Player, anchor: layout::Position) -> tauri::Result<()> {
    let app = menu.app_handle().clone();
    menu.clone().run_on_main_thread(move || unsafe {
        let Ok(handle) = menu.hwnd() else { return };
        let hwnd = handle.0;
        let state = app.state::<Overlay>();
        if !state.ready.load(Ordering::Acquire)
            || state.temporary_overlay()
            || !lock(&state.settings).prefs.enabled
            || !player.valid()
            || GetForegroundWindow() != player.window()
            || !popup(hwnd)
            || !position(hwnd, player, anchor)
            || !slide::apply(&menu, hwnd, 0., anchor.x)
        {
            post(&app, DISMISSED, hwnd as usize);
            return;
        }
        if SetWindowDisplayAffinity(hwnd, WDA_EXCLUDEFROMCAPTURE) == 0 {
            crate::toast(&app, "系统未能排除菜单窗口，录屏可能包含菜单");
        }
        if GetForegroundWindow() != player.window() {
            post(&app, DISMISSED, hwnd as usize);
            return;
        }
        ShowWindow(hwnd, SW_SHOWNOACTIVATE);
        // Player normally belongs to another UI thread; its foreground
        // notification can arrive slightly after a successful activation.
        if SetForegroundWindow(hwnd) == 0 && GetForegroundWindow() != hwnd {
            post(&app, DISMISSED, hwnd as usize);
            return;
        }
        let _ = menu.as_ref().set_focus();
        if menu
            .emit_to("overlay", "vstarstrap:overlay-open", ())
            .is_err()
            || !post(&app, PRESENTED, hwnd as usize)
        {
            post(&app, DISMISSED, hwnd as usize);
        }
    })
}

#[derive(Default, Debug, PartialEq, Eq)]
enum Phase {
    #[default]
    Absent,
    Loading,
    Open,
    Exiting,
    Destroying,
}

#[derive(Default)]
pub(super) struct Drawer {
    phase: Phase,
    // Kept separately from the actual window for cancel/reopen during startup
    // or teardown. Never reuse an HWND after the Destroyed event.
    wanted: Option<Player>,
    hwnd: usize,
    ready: usize,
    timeout: usize,
    progress: f64,
    // Freeze the current placement through the exit. A saved change applies
    // on the next opening, never underneath the mouse during Save.
    anchor: layout::Position,
    slide: Option<slide::Slide>,
}
impl Drawer {
    pub fn owns(&self, hwnd: HWND) -> bool {
        self.hwnd != 0 && self.hwnd == hwnd as usize
    }
    pub fn active(&self) -> bool {
        self.phase != Phase::Absent
    }
    pub fn interactive(&self) -> bool {
        self.phase == Phase::Open
    }
    pub fn timer(&self, id: usize) -> bool {
        self.timeout != 0 && self.timeout == id
    }
    fn arm(&mut self, ms: u32) {
        unsafe {
            if self.timeout != 0 {
                KillTimer(null_mut(), self.timeout);
            }
            self.timeout = if ms == 0 {
                0
            } else {
                SetTimer(null_mut(), 0, ms, None)
            };
        }
    }
    fn animate(&mut self, app: &AppHandle, opening: bool) {
        if slide::enabled() && (opening || self.progress > 0.) {
            let expressive =
                lock(&app.state::<Overlay>().settings).theme["expressiveMotion"] != false;
            self.slide = Some(slide::Slide::new(self.progress, opening, expressive));
            self.arm(USER_TIMER_MINIMUM);
            if self.timeout != 0 {
                return;
            }
        }
        // Reduced motion or timer allocation failure: commit the endpoint.
        self.slide = None;
        self.tick(app);
    }
    fn tick(&mut self, app: &AppHandle) {
        let (progress, done) = self
            .slide
            .as_ref()
            .map(slide::Slide::sample)
            .unwrap_or((if self.interactive() { 1. } else { 0. }, true));
        self.progress = progress;
        if done {
            self.arm(0);
            self.slide = None;
            if self.phase == Phase::Exiting {
                return self.dispose(app);
            }
        }
        self.frame(app, None);
    }
    fn frame(&self, app: &AppHandle, resize: Option<Player>) {
        let id = self.hwnd;
        let progress = self.progress;
        let anchor = self.anchor;
        let Some(menu) = app.get_webview_window("overlay") else {
            return;
        };
        let _ = app.run_on_main_thread(move || unsafe {
            let Ok(handle) = menu.hwnd() else { return };
            if handle.0 as usize != id {
                return;
            }
            if resize.is_some_and(|p| !position(handle.0, p, anchor))
                || !slide::apply(&menu, handle.0, progress, anchor.x)
            {
                post(menu.app_handle(), DISMISSED, id);
            }
        });
    }
    fn start(&mut self, app: &AppHandle) {
        self.progress = 0.;
        self.phase = Phase::Loading;
        self.arm(6000);
        build(app.clone());
    }
    pub fn toggle(&mut self, app: &AppHandle, player: Player) {
        if self.wanted.is_some() {
            self.close(app);
        } else {
            self.wanted = Some(player);
            if !self.active() {
                self.start(app);
            } else if self.phase == Phase::Loading {
                self.arm(6000);
            }
        }
    }
    fn close(&mut self, app: &AppHandle) {
        let player = self.wanted.take();
        if !self.interactive() {
            if self.phase == Phase::Loading {
                self.dispose(app);
            }
            return;
        }
        self.phase = Phase::Exiting;
        let _ = app.emit_to("overlay", "vstarstrap:overlay-close", ());
        if let Some(p) = player.filter(|p| p.valid()) {
            let id = self.hwnd;
            let _ = app.run_on_main_thread(move || unsafe {
                if GetForegroundWindow() as usize == id && p.valid() {
                    SetForegroundWindow(p.window());
                }
            });
        }
        self.animate(app, false);
    }
    pub fn discard(&mut self, app: &AppHandle) {
        self.wanted = None;
        self.dispose(app);
    }
    fn dispose(&mut self, app: &AppHandle) {
        self.arm(0);
        self.slide = None;
        if self.hwnd == 0 || self.phase == Phase::Destroying {
            return;
        }
        self.phase = Phase::Destroying;
        if let Some(menu) = app.get_webview_window("overlay") {
            let id = self.hwnd;
            let _ = app.run_on_main_thread(move || {
                if let Ok(handle) = menu.hwnd() {
                    if handle.0 as usize != id {
                        return;
                    }
                    unsafe {
                        ShowWindow(handle.0, SW_HIDE);
                    }
                }
                let _ = menu.destroy();
            });
        }
    }
    pub fn handle(&mut self, app: &AppHandle, msg: &MSG) {
        let id = msg.wParam;
        match msg.message {
            BUILT if self.phase == Phase::Loading => {
                if id == 0 {
                    self.arm(0);
                    *self = Self::default();
                    return;
                }
                self.hwnd = id;
                if self.wanted.is_none() {
                    self.dispose(app);
                    return;
                }
            }
            READY if self.phase == Phase::Loading => self.ready = id,
            PRESENTED if id == self.hwnd && self.interactive() => self.animate(app, true),
            CLOSE if id == self.hwnd && self.interactive() => self.close(app),
            DISMISSED if self.phase == Phase::Loading && (id == self.hwnd || self.hwnd == 0) => {
                self.discard(app);
            }
            DISMISSED if id == self.hwnd => {
                if self.phase == Phase::Exiting {
                    self.dispose(app);
                } else if self.interactive() {
                    self.discard(app);
                }
            }
            DESTROYED if id == self.hwnd => {
                let reopen = self.phase == Phase::Destroying && self.wanted.is_some();
                self.arm(0);
                self.hwnd = 0;
                self.ready = 0;
                self.phase = Phase::Absent;
                if reopen {
                    self.start(app);
                } else {
                    self.wanted = None;
                }
            }
            WM_TIMER if self.timer(id) && self.phase == Phase::Loading => {
                crate::toast(app, "游戏内菜单加载超时，请重试");
                self.discard(app);
            }
            WM_TIMER if self.timer(id) => self.tick(app),
            GAME_WINDOW if self.interactive() => self.frame(app, self.wanted),
            _ => (),
        }
        // WebView2 may deliver its first IPC before the builder returns.
        if self.phase == Phase::Loading && self.hwnd != 0 && self.ready == self.hwnd {
            self.arm(0);
            if let (Some(p), Some(menu)) = (self.wanted, app.get_webview_window("overlay")) {
                self.phase = Phase::Open;
                self.anchor = lock(&app.state::<Overlay>().layout).menu;
                if present(menu, p, self.anchor).is_ok() {
                    return;
                }
            }
            self.discard(app);
        }
    }
}
