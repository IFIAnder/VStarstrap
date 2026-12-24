//! A content-sized native status pill. It has no input surface, WebView or
//! hotkey affordance. FPS sampling can run before the first visible reading.
mod dxgi;
pub(super) mod frames;
pub(crate) use dxgi::stop_trace;
mod surface;
use super::{
    capture::Status, layout::Position, lock, native::Player, AppHandle, Manager, Overlay,
    Preferences, Room,
};
use chrono::Local;
use std::ptr::{null, null_mut};
use surface::{Palette, Surface};
use windows_sys::{
    core::w,
    Win32::{
        Foundation::*,
        System::LibraryLoader::GetModuleHandleW,
        UI::{HiDpi::GetDpiForWindow, WindowsAndMessaging::*},
    },
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Icon {
    Record,
    Replay,
    Saved,
    Screen,
    World,
    Fps,
    Ping,
    Clock,
    Play,
}

#[derive(PartialEq, Eq)]
struct Pill {
    items: Vec<(Icon, String)>,
    colors: Palette,
    opacity: u8,
    compact: bool,
    dpi: u32,
    anchor: Position,
    left: i32,
    available_height: i32,
    top: i32,
    available: i32,
}

fn duration(seconds: u64) -> String {
    let (m, s) = (seconds / 60, seconds % 60);
    if m >= 60 {
        format!("{}:{:02}:{s:02}", m / 60, m % 60)
    } else {
        format!("{m:02}:{s:02}")
    }
}

fn items(
    status: &Status,
    room: Option<&Room>,
    prefs: &Preferences,
    now: chrono::DateTime<Local>,
    presented_fps: Option<u16>,
) -> Vec<(Icon, String)> {
    use Icon::*;
    let mut items = Vec::new();
    let capture = prefs.hud && prefs.hud_capture;
    if capture && status.recording {
        items.push((
            Record,
            status
                .started
                .map(|t| duration(t.elapsed().as_secs()))
                .unwrap_or_else(|| crate::i18n::pick("准备录制", "準備錄製", "Preparing to record").into()),
        ));
    }
    // The explicit display-capture privacy warning is not a cosmetic HUD setting.
    if status.monitor && (status.recording || status.replay) {
        items.push((Screen, crate::i18n::pick("屏幕采集", "螢幕擷取", "Screen capture").into()));
    }
    if !prefs.hud {
        return items;
    }
    // Reserve room for live readings before optional labels on narrow windows.
    if prefs.hud_performance {
        let (fps, ping) = room
            .map(|r| r.metrics.values(now.timestamp_millis()))
            .unwrap_or_default();
        if let Some(fps) = presented_fps.or(fps) {
            items.push((Fps, format!("{fps} FPS")));
        }
        if let Some(ping) = ping {
            items.push((Ping, format!("{ping} ms")));
        } else if let Some(ms) = room.and_then(|r| r.metrics.connect_ms) {
            // A relay may drop ICMP entirely. Label this one-off value so
            // it cannot be mistaken for a frozen real-time Ping reading.
            items.push((Ping, format!("{} {ms} ms", crate::i18n::pick("建连", "連線", "Connect"))));
        }
    }
    if capture {
        if status.highlight.is_some_and(|t| t.elapsed().as_secs() < 3) {
            items.push((Saved, crate::i18n::pick("回放已保存", "回放已儲存", "Replay saved").into()));
        } else if status.replay && !status.pending && status.seconds > 0 {
            items.push((
                Replay,
                if status.saving {
                    crate::i18n::pick("保存中", "儲存中", "Saving")
                } else {
                    crate::i18n::pick("回放就绪", "回放就緒", "Replay ready")
                }
                .into(),
            ));
        }
    }
    if let Some(room) = room {
        if prefs.hud_region {
            let region = room.region.trim();
            if !region.is_empty() {
                let mut short: String = region
                    .chars()
                    .filter(|c| !c.is_control())
                    .take(22)
                    .collect();
                if region.chars().count() > 22 {
                    short.push('…');
                }
                items.push((World, short));
            }
            if room.started > 0 && room.started <= now.timestamp() {
                items.push((Play, duration((now.timestamp() - room.started) as u64)));
            }
        }
    }
    if prefs.hud_clock {
        items.push((Clock, now.format("%H:%M").to_string()));
    }
    items
}

#[derive(Default)]
pub(super) struct Hud {
    hwnd: HWND,
    tick: usize,
    last: Option<Pill>,
    frames: frames::Frames,
}

impl Hud {
    pub fn bounds(&self) -> Option<RECT> {
        let mut r = RECT::default();
        (!self.hwnd.is_null() && unsafe { GetWindowRect(self.hwnd, &mut r) } != 0).then_some(r)
    }
    pub fn timer(&self, id: usize) -> bool {
        self.tick != 0 && self.tick == id
    }
    fn dismiss(&mut self) {
        self.schedule(false);
        self.hide();
        self.frames = frames::Frames::default();
    }
    fn schedule(&mut self, timed: bool) {
        unsafe {
            if timed && self.tick == 0 {
                self.tick = SetTimer(null_mut(), 0, 1000, None);
            } else if !timed && self.tick != 0 {
                KillTimer(null_mut(), self.tick);
                self.tick = 0;
            }
        }
    }
    fn hide(&mut self) {
        unsafe {
            self.last = None;
            if !self.hwnd.is_null() {
                DestroyWindow(std::mem::replace(&mut self.hwnd, null_mut()));
            }
        }
    }
    fn create(&mut self, app: &AppHandle) -> bool {
        unsafe {
            let class = WNDCLASSW {
                lpfnWndProc: Some(DefWindowProcW),
                hInstance: GetModuleHandleW(null()),
                lpszClassName: w!("VStarstrapStatus"),
                ..Default::default()
            };
            RegisterClassW(&class);
            self.hwnd = CreateWindowExW(
                WS_EX_TOPMOST
                    | WS_EX_TOOLWINDOW
                    | WS_EX_NOACTIVATE
                    | WS_EX_LAYERED
                    | WS_EX_TRANSPARENT,
                class.lpszClassName,
                null(),
                WS_POPUP,
                0,
                0,
                1,
                1,
                null_mut(),
                null_mut(),
                class.hInstance,
                null(),
            );
            if self.hwnd.is_null() {
                return false;
            }
            if SetWindowDisplayAffinity(self.hwnd, WDA_EXCLUDEFROMCAPTURE) == 0 {
                crate::toast(app, "系统未能从录制中排除状态胶囊");
            }
            true
        }
    }
    pub fn update(&mut self, app: &AppHandle, player: Option<Player>) {
        let Some(p) = player.filter(|p| p.window() == unsafe { GetForegroundWindow() }) else {
            return self.dismiss();
        };
        let Some(r) = p.client_rect() else {
            return self.dismiss();
        };
        let state = app.state::<Overlay>();
        let status = state.capture.status_for(Some(p));
        let settings = lock(&state.settings).clone();
        let mut prefs = settings.prefs.clone();
        state.mask_temporary(&mut prefs);
        if !prefs.enabled || !p.valid() {
            return self.dismiss();
        }
        let colors = Palette::from_theme(&settings.theme);
        let performance = prefs.hud && prefs.hud_performance;
        let fps = if performance {
            self.frames.sample(p)
        } else {
            self.frames = frames::Frames::default();
            None
        };
        let parts = {
            let room = lock(&state.room);
            items(
                &status,
                room.as_ref()
                    .filter(|r| settings.tracking && r.pid == p.pid),
                &prefs,
                Local::now(),
                fps,
            )
        };
        let dpi = unsafe { GetDpiForWindow(p.window()) }.max(96);
        let inset = dpi as i32 / 6;
        let available = r.right - r.left - 2 * inset;
        if available < 5 * inset || r.bottom - r.top < 5 * inset {
            return self.dismiss();
        }
        self.schedule(
            performance
                || parts.iter().any(|(icon, _)| {
                    matches!(icon, Icon::Clock | Icon::Record | Icon::Saved | Icon::Play)
                }),
        );
        if parts.is_empty() {
            return self.hide();
        }
        let pill = Pill {
            opacity: prefs.hud_opacity,
            compact: prefs.hud_compact,
            items: parts,
            colors,
            dpi,
            anchor: lock(&state.layout).hud,
            left: r.left + inset,
            available_height: r.bottom - r.top - 2 * inset,
            top: r.top + inset,
            available,
        };
        if self.last.as_ref() == Some(&pill) || (self.hwnd.is_null() && !self.create(app)) {
            return;
        }
        let Some(bitmap) = Surface::paint(&pill) else {
            return self.dismiss();
        };
        // Shaping a cold font can take long enough for an Alt+Tab or a
        // player switch. Check again immediately before putting pixels up.
        if p.window() != unsafe { GetForegroundWindow() }
            || !p.valid()
            || !bitmap.present(self.hwnd, &pill)
        {
            return self.dismiss();
        }
        unsafe {
            if self.last.is_none() {
                ShowWindow(self.hwnd, SW_SHOWNOACTIVATE);
            }
        }
        self.last = Some(pill);
    }
}
impl Drop for Hud {
    fn drop(&mut self) {
        self.dismiss();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn dismiss_releases_the_native_window() {
        unsafe {
            let hwnd = CreateWindowExW(
                WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW,
                w!("STATIC"),
                null(),
                WS_POPUP,
                0,
                0,
                10,
                10,
                null_mut(),
                null_mut(),
                GetModuleHandleW(null()),
                null(),
            );
            assert!(!hwnd.is_null());
            let mut hud = Hud {
                hwnd,
                tick: 0,
                last: None,
                frames: Default::default(),
            };
            hud.dismiss();
            assert!(hud.hwnd.is_null());
            assert_eq!(IsWindow(hwnd), 0);
        }
    }
    #[test]
    fn combinations_are_live_and_never_invent_measurements() {
        use std::time::{Duration, Instant};
        use Icon::*;
        let mut prefs = Preferences {
            hud_clock: false,
            ..Default::default()
        };
        let now = Local::now();
        let mut status = Status::default();
        assert!(items(&status, None, &prefs, now, None).is_empty());
        assert_eq!(
            items(&status, None, &prefs, now, Some(144)),
            vec![(Fps, "144 FPS".into())]
        );
        let mut room = Room {
            pid: 5,
            title: "Game".into(),
            region: "东京".into(),
            place_id: "123".into(),
            job_id: String::new(),
            link: None,
            started: now.timestamp() - 84,
            metrics: Default::default(),
            server_ip: String::new(),
            restricted: false,
            reserved: false,
        };
        assert_eq!(
            items(&status, Some(&room), &prefs, now, None),
            vec![(World, "东京".into()), (Play, "01:24".into())]
        );
        room.metrics.connect_ms = Some(173);
        prefs.hud_region = false;
        assert_eq!(
            items(&status, Some(&room), &prefs, now, Some(144)),
            vec![(Fps, "144 FPS".into()), (Ping, "建连 173 ms".into())]
        );
        let stamp = now.to_rfc3339();
        assert!(room.metrics.observe(
            &format!("{stamp},0,6 [FLog::Stats] FPS: 119.9, Ping: 33 ms"),
            room.started,
            now.timestamp_millis()
        ));
        assert_eq!(
            items(&status, Some(&room), &prefs, now, None),
            vec![(Fps, "120 FPS".into()), (Ping, "33 ms".into())]
        );
        assert_eq!(
            items(
                &status,
                Some(&room),
                &prefs,
                now + chrono::Duration::seconds(6),
                None
            ),
            vec![(Ping, "建连 173 ms".into())]
        );
        prefs.hud_performance = false;
        assert!(items(&status, Some(&room), &prefs, now, None).is_empty());
        status.replay = true;
        status.seconds = 15;
        assert_eq!(
            items(&status, None, &prefs, now, None),
            vec![(Replay, "回放就绪".into())]
        );
        status.highlight = Some(Instant::now());
        assert_eq!(
            items(&status, None, &prefs, now, None),
            vec![(Saved, "回放已保存".into())]
        );
        status.highlight = Some(Instant::now() - Duration::from_secs(4));
        status.recording = true;
        status.started = Some(Instant::now() - Duration::from_secs(15));
        assert_eq!(
            items(&status, None, &prefs, now, None)[0],
            (Record, "00:15".into())
        );
        assert_eq!(duration(3603), "1:00:03");
        prefs.hud_capture = false;
        prefs.hud_region = false;
        prefs.hud_clock = true;
        assert_eq!(
            items(&status, Some(&room), &prefs, now, None),
            vec![(Clock, now.format("%H:%M").to_string())]
        );
        prefs.hud = false;
        assert!(items(&status, None, &prefs, now, None).is_empty());
        status.monitor = true;
        assert_eq!(items(&status, None, &prefs, now, None)[0].0, Screen);
    }
}
