//! WebView transparency isn't a window mask: with some Windows compositors
//! the uncovered part of a protected WebView is painted white. Keep the host
//! fixed, move the full-size WebView, and give USER32 exactly its visible area.
use super::*;
use std::time::{Duration, Instant};
use tauri::window::Color;

pub(super) fn background(theme: &Value) -> Color {
    // Also set the controller's pre-paint color, not just the DOM background.
    let rgb = theme["hud"]["surface"]
        .as_str()
        .and_then(|s| s.strip_prefix('#'))
        .filter(|s| s.len() == 6)
        .and_then(|s| u32::from_str_radix(s, 16).ok())
        .unwrap_or(if theme["scheme"] == "light" {
            0xfdf3ff
        } else {
            0x170529
        });
    Color((rgb >> 16) as u8, (rgb >> 8) as u8, rgb as u8, 255)
}

// Move the clipping shape with the WebView, extending only the edge that
// touches the game border. A floating panel has four rounded corners.
unsafe fn mask(width: i32, height: i32, x: i32, dpi: u32, anchor: u8) -> HRGN {
    let clip = CreateRectRgn(x.max(0), 0, width + x.min(0), height);
    if clip.is_null() || x.abs() == width {
        return clip;
    }
    let radius = ((32 * dpi.max(96) as i32 + 48) / 96)
        .min(width / 2)
        .min(height / 2);
    if radius == 0 {
        return clip;
    }
    let rounded = CreateRoundRectRgn(
        x - if anchor == 0 { 2 * radius } else { 0 },
        0,
        x + width + if anchor == 100 { 2 * radius } else { 0 } + 1,
        height + 1,
        2 * radius,
        2 * radius,
    );
    let ok = !rounded.is_null() && CombineRgn(clip, clip, rounded, RGN_AND) != RGN_ERROR;
    if !rounded.is_null() {
        DeleteObject(rounded);
    }
    if !ok {
        DeleteObject(clip);
        return null_mut();
    }
    clip
}

// Called on the owning UI thread. Both changes use the same physical pixel
// offset, so there is no second CSS animation or per-frame IPC to drift behind.
pub(super) unsafe fn apply(menu: &WebviewWindow, hwnd: HWND, progress: f64, anchor: u8) -> bool {
    let mut client = RECT::default();
    if GetClientRect(hwnd, &mut client) == 0 || client.right <= 0 || client.bottom <= 0 {
        return false;
    }
    let x = ((1. - progress.clamp(0., 1.)) * f64::from(client.right)).round() as i32;
    let x = if anchor < 50 { -x } else { x };
    let clip = mask(
        client.right,
        client.bottom,
        x,
        GetDpiForWindow(hwnd),
        anchor,
    );
    if clip.is_null() {
        return false;
    }
    if SetWindowRgn(hwnd, clip, 1) == 0 {
        DeleteObject(clip);
        return false;
    }
    // SetWindowRgn takes ownership on success. Never resize the WebView here:
    // that would reflow labels and buttons at every animation frame.
    menu.as_ref()
        .set_position(tauri::PhysicalPosition::new(x, 0))
        .is_ok()
}

pub(super) fn enabled() -> bool {
    let mut enabled = 1i32;
    unsafe {
        SystemParametersInfoW(
            SPI_GETCLIENTAREAANIMATION,
            0,
            (&mut enabled as *mut i32).cast(),
            0,
        );
    }
    enabled != 0
}

pub(super) struct Slide {
    start: Instant,
    duration: Duration,
    from: f64,
    opening: bool,
}
impl Slide {
    pub fn new(from: f64, opening: bool, expressive: bool) -> Self {
        let ms = match (opening, expressive) {
            (true, true) => 310.,
            (true, false) => 220.,
            (false, true) => 180.,
            (false, false) => 155.,
        };
        let distance = if opening { 1. - from } else { from };
        Self {
            start: Instant::now(),
            duration: Duration::from_secs_f64(ms * distance / 1000.),
            from,
            opening,
        }
    }
    pub fn sample(&self) -> (f64, bool) {
        self.at(self.start.elapsed())
    }
    fn at(&self, elapsed: Duration) -> (f64, bool) {
        if elapsed >= self.duration {
            return (if self.opening { 1. } else { 0. }, true);
        }
        let t = elapsed.as_secs_f64() / self.duration.as_secs_f64();
        let progress = if self.opening {
            1. - (1. - self.from) * (1. - t).powi(4)
        } else {
            self.from * (1. - t * t)
        };
        (progress, false)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn window_region_excludes_revealed_game_and_both_left_corners() {
        for dpi in [96, 120, 144, 192] {
            let w = 384 * dpi / 96;
            let h = 688 * dpi / 96;
            for x in [0, 1, w / 3, w - 5, w - 1, w] {
                unsafe {
                    let region = mask(w, h, x, dpi as u32, 100);
                    assert!(!region.is_null());
                    let mut bounds = RECT::default();
                    let kind = GetRgnBox(region, &mut bounds);
                    if x == w {
                        assert_eq!(kind, NULLREGION);
                    } else {
                        assert_eq!((bounds.left, bounds.right), (x, w));
                        assert_eq!(PtInRegion(region, x - 1, h / 2), 0);
                        assert_eq!(PtInRegion(region, x, 0), 0);
                        assert_eq!(PtInRegion(region, x, h - 1), 0);
                        assert_ne!(PtInRegion(region, x, h / 2), 0);
                        assert_ne!(PtInRegion(region, w - 1, h / 2), 0);
                        if x == 0 {
                            assert_ne!(PtInRegion(region, w - 1, 0), 0);
                        }
                    }
                    DeleteObject(region);
                }
            }
        }
    }
    #[test]
    fn left_docked_and_floating_masks_exclude_hidden_surface() {
        unsafe {
            for x in [-384, -317, -40, 0] {
                let shape = mask(384, 688, x, 96, 0);
                assert!(!shape.is_null());
                assert_eq!(PtInRegion(shape, 384 + x, 340), 0);
                if x > -384 {
                    assert_ne!(PtInRegion(shape, 0, 0), 0);
                    assert_eq!(PtInRegion(shape, 383 + x, 0), 0);
                    assert_ne!(PtInRegion(shape, 383 + x, 340), 0);
                }
                DeleteObject(shape);
            }
            let floating = mask(384, 688, 0, 144, 50);
            for (x, y) in [(0, 0), (383, 0), (0, 687), (383, 687)] {
                assert_eq!(PtInRegion(floating, x, y), 0);
            }
            assert_ne!(PtInRegion(floating, 192, 344), 0);
            DeleteObject(floating);
        }
    }
    #[test]
    fn direction_change_has_no_jump() {
        let open = Slide::new(0., true, true);
        let (middle, done) = open.at(Duration::from_millis(56));
        assert!(!done && 0. < middle && middle < 1.);
        let close = Slide::new(middle, false, true);
        assert_eq!(close.at(Duration::ZERO), (middle, false));
        assert_eq!(close.at(Duration::from_millis(180)), (0., true));
        assert_eq!(open.at(Duration::from_millis(310)), (1., true));
    }
}
