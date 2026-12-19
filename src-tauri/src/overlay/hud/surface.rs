//! DirectWrite shapes and measures each run, Direct2D draws the entire pill
//! into a premultiplied BGRA surface. GDI is only the transport to USER32.
use super::{Icon, Pill};
use std::ptr::null_mut;
use windows::{
    core::w,
    Win32::Graphics::{
        Direct2D::{Common::*, *},
        DirectWrite::*,
        Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM,
    },
};
use windows_numerics::Vector2;
use windows_sys::Win32::{Foundation::*, Graphics::Gdi::*, UI::WindowsAndMessaging::*};
#[derive(PartialEq, Eq)]
pub(super) struct Palette {
    surface: u32,
    text: u32,
    accent: u32,
    error: u32,
    on_error: u32,
}
impl Palette {
    pub fn from_theme(theme: &serde_json::Value) -> Self {
        let color = |role: &str, fallback| {
            theme["hud"][role]
                .as_str()
                .and_then(|s| s.strip_prefix('#'))
                .filter(|s| s.len() == 6)
                .and_then(|s| u32::from_str_radix(s, 16).ok())
                .unwrap_or(fallback)
        };
        Self {
            surface: color("surface-container-high", 0x2c1344),
            text: color("on-surface", 0xf2deff),
            accent: color("primary", 0xbb9eff),
            error: color("error", 0xff6e84),
            on_error: color("on-error", 0x490013),
        }
    }
}

pub(super) struct Surface {
    dc: HDC,
    bitmap: HBITMAP,
    size: SIZE,
    #[cfg(test)]
    pixels: *mut u32,
}
impl Drop for Surface {
    fn drop(&mut self) {
        unsafe {
            DeleteDC(self.dc);
            if !self.bitmap.is_null() {
                DeleteObject(self.bitmap);
            }
        }
    }
}

fn color(rgb: u32, a: f32) -> D2D1_COLOR_F {
    let component = |shift: u32| ((rgb >> shift) & 255) as f32 / 255.;
    D2D1_COLOR_F {
        r: component(16),
        g: component(8),
        b: component(0),
        a,
    }
}
fn capsule(x: f32, y: f32, width: f32, height: f32) -> D2D1_ROUNDED_RECT {
    D2D1_ROUNDED_RECT {
        rect: D2D_RECT_F {
            left: x,
            top: y,
            right: x + width,
            bottom: y + height,
        },
        radiusX: height / 2.,
        radiusY: height / 2.,
    }
}

// Icons share a 20-unit optical box, not a symbol font's baseline or fallback.
fn symbol(
    dc: &ID2D1DCRenderTarget,
    kind: Icon,
    x: f32,
    y: f32,
    size: f32,
    ink: &ID2D1SolidColorBrush,
    stroke: &ID2D1StrokeStyle,
) {
    let k = size / 20.;
    let point = |a: f32, b: f32| Vector2 {
        X: x + a * k,
        Y: y + b * k,
    };
    let ellipse = |a: f32, b: f32| D2D1_ELLIPSE {
        point: point(0., 0.),
        radiusX: a * k,
        radiusY: b * k,
    };
    let line = |a, b, c, d| unsafe { dc.DrawLine(point(a, b), point(c, d), ink, 1.85 * k, stroke) };
    unsafe {
        match kind {
            Icon::Record => dc.FillEllipse(&ellipse(5.5, 5.5), ink),
            Icon::Saved => {
                line(-7., 0., -2., 5.);
                line(-2., 5., 7., -5.);
            }
            Icon::World => {
                dc.DrawEllipse(&ellipse(7.5, 7.5), ink, 1.75 * k, None);
                dc.DrawEllipse(&ellipse(3.4, 7.5), ink, 1.45 * k, None);
                line(-7.3, 0., 7.3, 0.);
            }
            Icon::Clock | Icon::Replay => {
                dc.DrawEllipse(&ellipse(7.5, 7.5), ink, 1.75 * k, None);
                line(0., -4., 0., 0.);
                line(0., 0., 3.4, 2.2);
                if kind == Icon::Replay {
                    line(-7.8, -7.3, -7.8, -3.);
                    line(-7.8, -3., -3.5, -3.);
                }
            }
            Icon::Ping => {
                for (i, h) in [5., 8.5, 12., 15.5].into_iter().enumerate() {
                    dc.FillRoundedRectangle(
                        &D2D1_ROUNDED_RECT {
                            rect: D2D_RECT_F {
                                left: x + (i as f32 * 4.6 - 8.3) * k,
                                right: x + (i as f32 * 4.6 - 5.5) * k,
                                top: y + (7.5 - h) * k,
                                bottom: y + 7.5 * k,
                            },
                            radiusX: k,
                            radiusY: k,
                        },
                        ink,
                    );
                }
            }
            Icon::Fps => {
                line(-8., 0., -5., 0.);
                line(-5., 0., -2.5, -7.);
                line(-2.5, -7., 2.5, 7.);
                line(2.5, 7., 5., 0.);
                line(5., 0., 8., 0.);
            }
            Icon::Screen => {
                dc.DrawRoundedRectangle(
                    &D2D1_ROUNDED_RECT {
                        rect: D2D_RECT_F {
                            left: x - 8. * k,
                            top: y - 7. * k,
                            right: x + 8. * k,
                            bottom: y + 4.5 * k,
                        },
                        radiusX: 2. * k,
                        radiusY: 2. * k,
                    },
                    ink,
                    1.75 * k,
                    None,
                );
                line(0., 4.5, 0., 7.);
                line(-4., 7., 4., 7.);
            }
            Icon::Play => {
                line(-5., -7., -5., 7.);
                line(-5., -7., 7., 0.);
                line(-5., 7., 7., 0.);
            }
        }
    }
}

impl Surface {
    fn allocate(width: i32, height: i32) -> Option<Self> {
        unsafe {
            let dc = CreateCompatibleDC(null_mut());
            if dc.is_null() {
                return None;
            }
            let mut surface = Self {
                dc,
                bitmap: null_mut(),
                size: SIZE {
                    cx: width,
                    cy: height,
                },
                #[cfg(test)]
                pixels: null_mut(),
            };
            let info = BITMAPINFO {
                bmiHeader: BITMAPINFOHEADER {
                    biSize: size_of::<BITMAPINFOHEADER>() as u32,
                    biWidth: width,
                    biHeight: -height,
                    biPlanes: 1,
                    biBitCount: 32,
                    biCompression: BI_RGB,
                    ..Default::default()
                },
                ..Default::default()
            };
            let mut bits = null_mut();
            surface.bitmap = CreateDIBSection(dc, &info, DIB_RGB_COLORS, &mut bits, null_mut(), 0);
            if surface.bitmap.is_null()
                || bits.is_null()
                || SelectObject(dc, surface.bitmap).is_null()
            {
                return None;
            }
            #[cfg(test)]
            {
                surface.pixels = bits.cast();
            }
            Some(surface)
        }
    }
    pub fn paint(pill: &Pill) -> Option<Self> {
        let scale = pill.dpi as f32 / 96.;
        let dp = |standard: f32, compact: f32| {
            ((if pill.compact { compact } else { standard }) * scale).round()
        };
        let height = dp(40., 32.);
        let pad = dp(14., 10.);
        let gap = dp(18., 12.);
        let icon = dp(20., 16.);
        let advance = icon + dp(6., 4.);
        let inset = dp(4., 3.);
        let c = &pill.colors;
        if height > pill.available_height as f32 {
            return None;
        }
        unsafe {
            let write: IDWriteFactory = DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED).ok()?;
            let format = write
                .CreateTextFormat(
                    w!("Segoe UI"),
                    None,
                    DWRITE_FONT_WEIGHT_SEMI_BOLD,
                    DWRITE_FONT_STYLE_NORMAL,
                    DWRITE_FONT_STRETCH_NORMAL,
                    dp(14., 12.),
                    w!("zh-CN"),
                )
                .ok()?;
            format.SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP).ok()?;
            format
                .SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_CENTER)
                .ok()?;
            let digits = write.CreateTypography().ok()?;
            digits
                .AddFontFeature(DWRITE_FONT_FEATURE {
                    nameTag: DWRITE_FONT_FEATURE_TAG_TABULAR_FIGURES,
                    parameter: 1,
                })
                .ok()?;
            let mut layout = Vec::new();
            let mut right = 0.;
            for (kind, text) in &pill.items {
                let wide: Vec<_> = text.encode_utf16().collect();
                let run = write.CreateTextLayout(&wide, &format, 4096., height).ok()?;
                run.SetTypography(
                    &digits,
                    DWRITE_TEXT_RANGE {
                        startPosition: 0,
                        length: wide.len() as u32,
                    },
                )
                .ok()?;
                let mut bounds = DWRITE_TEXT_METRICS::default();
                run.GetMetrics(&mut bounds).ok()?;
                // Paragraph centering aligns line boxes, not the ink of CJK,
                // Latin and digit runs. Center the actual glyphs on the icons.
                let ink = run.GetOverhangMetrics().ok()?;
                let y = (ink.top - ink.bottom) * 0.5;
                let active = *kind == Icon::Record;
                let start = if active {
                    inset
                } else if layout.is_empty() {
                    pad
                } else {
                    right + gap
                };
                let icon_left = start + if active { dp(6., 5.) } else { 0. };
                let label = icon_left + advance;
                // Reserve three tabular digits so fluctuating 99/100 readings
                // don't shift every subsequent segment or the anchored pill.
                let min_width = match kind {
                    Icon::Fps => dp(52., 45.),
                    Icon::Ping => dp(48., 42.),
                    _ => 0.,
                };
                let end = label
                    + bounds.width.ceil().max(min_width)
                    + if active { dp(11., 8.) } else { 0. };
                let outer = if active { inset } else { pad };
                // Drop whole segments on narrow clients, not half a number or unit.
                if end + outer > pill.available as f32 {
                    continue;
                }
                layout.push((*kind, icon_left, label, run, end, outer, y));
                right = end;
            }
            let width = right + layout.last()?.5;
            let surface = Self::allocate(width as i32, height as i32)?;
            let factory: ID2D1Factory =
                D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED, None).ok()?;
            let stroke = factory
                .CreateStrokeStyle(
                    &D2D1_STROKE_STYLE_PROPERTIES {
                        startCap: D2D1_CAP_STYLE_ROUND,
                        endCap: D2D1_CAP_STYLE_ROUND,
                        lineJoin: D2D1_LINE_JOIN_ROUND,
                        miterLimit: 1.,
                        ..Default::default()
                    },
                    None,
                )
                .ok()?;
            let target = factory
                .CreateDCRenderTarget(&D2D1_RENDER_TARGET_PROPERTIES {
                    pixelFormat: D2D1_PIXEL_FORMAT {
                        format: DXGI_FORMAT_B8G8R8A8_UNORM,
                        alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED,
                    },
                    dpiX: 96.,
                    dpiY: 96.,
                    ..Default::default()
                })
                .ok()?;
            target
                .BindDC(
                    windows::Win32::Graphics::Gdi::HDC(surface.dc),
                    &windows::Win32::Foundation::RECT {
                        left: 0,
                        top: 0,
                        right: width as i32,
                        bottom: height as i32,
                    },
                )
                .ok()?;
            target.SetTextAntialiasMode(D2D1_TEXT_ANTIALIAS_MODE_GRAYSCALE);
            let brush = |rgb, a| target.CreateSolidColorBrush(&color(rgb, a), None).ok();
            let bg = brush(c.surface, pill.opacity as f32 / 100.)?;
            let fg = brush(c.text, 1.)?;
            let accent = brush(c.accent, 1.)?;
            let rec = brush(c.error, 1.)?;
            let on_rec = brush(c.on_error, 1.)?;
            target.BeginDraw();
            target.Clear(Some(&color(0, 0.)));
            target.FillRoundedRectangle(&capsule(0., 0., width, height), &bg);
            for (kind, x, label, run, end, _, y) in layout {
                let (glyph, text) = if kind == Icon::Record {
                    target.FillRoundedRectangle(
                        &capsule(inset, inset, end - inset, height - 2. * inset),
                        &rec,
                    );
                    (&on_rec, &on_rec)
                } else {
                    (&accent, &fg)
                };
                symbol(
                    &target,
                    kind,
                    x + icon / 2.,
                    height / 2.,
                    icon,
                    glyph,
                    &stroke,
                );
                target.DrawTextLayout(
                    Vector2 { X: label, Y: y },
                    &run,
                    text,
                    D2D1_DRAW_TEXT_OPTIONS_NO_SNAP,
                );
            }
            target.EndDraw(None, None).ok()?;
            GdiFlush();
            Some(surface)
        }
    }
    pub fn present(&self, hwnd: HWND, pill: &Pill) -> bool {
        let (x, y) = pill.anchor.offset(
            pill.available - self.size.cx,
            pill.available_height - self.size.cy,
        );
        let dst = POINT {
            x: pill.left + x,
            y: pill.top + y,
        };
        let blend = BLENDFUNCTION {
            BlendOp: AC_SRC_OVER as _,
            BlendFlags: 0,
            SourceConstantAlpha: 255,
            AlphaFormat: AC_SRC_ALPHA as _,
        };
        unsafe {
            UpdateLayeredWindow(
                hwnd,
                null_mut(),
                &dst,
                &self.size,
                self.dc,
                &POINT::default(),
                0,
                &blend,
                ULW_ALPHA,
            ) != 0
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use Icon::*;

    #[test]
    fn icons_and_ink_share_the_pill_center_across_dpi_and_font_fallback() {
        for (dpi, compact) in [(96, false), (120, true), (144, false), (192, true)] {
            let mut pill = Pill {
                items: vec![],
                colors: Palette::from_theme(&serde_json::Value::Null),
                dpi,
                compact,
                opacity: 0,
                available: 1000,
                left: 0,
                anchor: crate::overlay::layout::Layout::default().hud,
                available_height: 500,
                top: 0,
            };
            for (icon, label) in [
                (World, "新加坡"),
                (Replay, "回放就绪"),
                (Play, "01:24"),
                (Fps, "143 FPS"),
                (Ping, "36 ms"),
                (Ping, "建连 173 ms"),
                (Clock, "18:26"),
                (Screen, "屏幕采集"),
                (Saved, "回放已保存"),
            ] {
                pill.items = vec![(icon, label.to_owned())];
                let bitmap = Surface::paint(&pill).unwrap();
                let SIZE { cx, cy } = bitmap.size;
                let split = ((if compact { 28. } else { 37. }) * dpi as f32 / 96.).round() as i32;
                for (start, end) in [(0, split), (split, cx)] {
                    let mut rows = (0..cy).filter(|&y| {
                        (start..end).any(|x| unsafe {
                            *bitmap.pixels.add((y * cx + x) as usize) >> 24 > 70
                        })
                    });
                    let top = rows.next().unwrap();
                    let bottom = rows.next_back().unwrap();
                    assert!(
                        (top + bottom + 1 - cy).abs() <= 2,
                        "{icon:?} dpi={dpi} x={start}..{end} ink={top}..{bottom} height={cy}"
                    );
                }
            }
            let mut width = |n| {
                pill.items = vec![(Fps, format!("{n} FPS")), (Ping, format!("{n} ms"))];
                Surface::paint(&pill).unwrap().size.cx
            };
            assert_eq!(width(99), width(100));
        }
    }

    #[test]
    fn renders_measured_native_pills() {
        let dark = serde_json::json!({"hud":{"surface-container-high":"#00232E", "on-surface":"#C7EBFC", "primary":"#C5F3FF", "error":"#FF716C", "on-error":"#490006"}});
        let light = serde_json::json!({"hud":{"surface-container-high":"#f2e7ff", "on-surface":"#342348", "primary":"#755799"}});
        for (name, theme, dpi, compact, opacity, items) in [
            (
                "region",
                &dark,
                96,
                false,
                90,
                vec![(World, "新加坡"), (Play, "00:12"), (Clock, "18:20")],
            ),
            (
                "record",
                &dark,
                96,
                false,
                85,
                vec![
                    (Record, "01:24"),
                    (Fps, "143 FPS"),
                    (Ping, "36 ms"),
                    (Replay, "回放就绪"),
                    (World, "Singapore"),
                    (Play, "12:38"),
                    (Clock, "21:06"),
                ],
            ),
            (
                "connection",
                &dark,
                120,
                true,
                90,
                vec![
                    (Fps, "143 FPS"),
                    (Ping, "建连 173 ms"),
                    (World, "东京"),
                    (Play, "00:32"),
                ],
            ),
            (
                "compact",
                &light,
                144,
                true,
                65,
                vec![
                    (Replay, "回放就绪"),
                    (Screen, "屏幕采集"),
                    (World, "东京"),
                    (Clock, "13:22"),
                ],
            ),
            (
                "saved",
                &light,
                120,
                false,
                100,
                vec![(Saved, "回放已保存")],
            ),
            ("clear", &light, 192, true, 0, vec![(Clock, "08:16")]),
        ] {
            let pill = Pill {
                items: items.into_iter().map(|(i, s)| (i, s.into())).collect(),
                colors: Palette::from_theme(theme),
                dpi,
                compact,
                opacity,
                available: 750,
                left: 80,
                anchor: crate::overlay::layout::Layout::default().hud,
                available_height: 500,
                top: 16,
            };
            let bitmap = Surface::paint(&pill).unwrap();
            let SIZE { cx, cy } = bitmap.size;
            let pixels = unsafe { std::slice::from_raw_parts(bitmap.pixels, (cx * cy) as usize) };
            assert!(cx > cy && cx <= pill.available);
            assert_eq!(cy, (if compact { 32 } else { 40 }) * dpi as i32 / 96);
            assert_eq!(pixels[0], 0);
            assert!(
                (pixels[(cx * 2 + cx / 2) as usize] >> 24).abs_diff(u32::from(opacity) * 255 / 100)
                    <= 1
            );
            assert!(pixels.iter().any(|p| p >> 24 == 255));
            assert!(pixels.iter().any(|p| (1..255).contains(&(p >> 24))));
            for pixel in pixels {
                assert!(pixel.to_le_bytes()[..3]
                    .iter()
                    .all(|&v| u32::from(v) <= pixel >> 24));
            }
            if let Some(dir) = std::env::var_os("VSTARSTRAP_TEST_VIDEO") {
                std::fs::write(
                    std::path::Path::new(&dir).join(format!("hud-{name}-{cx}x{cy}.bgra")),
                    pixels
                        .iter()
                        .flat_map(|p| p.to_le_bytes())
                        .collect::<Vec<_>>(),
                )
                .unwrap();
            }
        }
    }
}
