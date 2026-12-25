//! Opt-in desktop lens. Windows Composition rejects spatial transforms on
//! backdrop brushes. Read only the visible dock rectangle, in memory, with
//! the dock excluded to prevent feedback. Never used by offscreen rendering.

use windows::Win32::Foundation::{HWND, RECT};
use windows::Win32::UI::WindowsAndMessaging::{
    SetWindowDisplayAffinity, WDA_EXCLUDEFROMCAPTURE, WDA_NONE,
};

use crate::config::{BlurMode, Config, DockBackground};
use crate::dock::gfx::{Bitmap, BlurSample, Desktop, Surface, blend_px, color, fade_px, rectf};
use crate::dock::shapes::{bevel_bend, coverage};

#[cfg(all(test, feature = "live-os-tests"))]
mod live;

// Bound the DIB, retained frame and transient filter buffers independently of
// the global image-loading limit. Fall back rather than sample another monitor.
const MAX_PIXELS: i64 = 1_048_576;

fn fits(r: RECT, monitor: RECT) -> bool {
    let w = i64::from(r.right) - i64::from(r.left);
    let h = i64::from(r.bottom) - i64::from(r.top);
    w >= 4
        && h >= 4
        && w.checked_mul(h).is_some_and(|n| n <= MAX_PIXELS)
        && r.left >= monitor.left
        && r.top >= monitor.top
        && r.right <= monitor.right
        && r.bottom <= monitor.bottom
}

pub(crate) fn union(a: RECT, b: RECT) -> RECT {
    RECT {
        left: a.left.min(b.left),
        top: a.top.min(b.top),
        right: a.right.max(b.right),
        bottom: a.bottom.max(b.bottom),
    }
}

/// Share a single desktop read between the dock and all visible icon plates.
/// A zoomed plate may extend outside the dock. Never expand the dock lens itself.
#[derive(Clone, Copy, PartialEq)]
pub(crate) struct Capture {
    bounds: RECT,
    dock: Option<Pane>,
    icons: bool,
}

impl Capture {
    pub(crate) fn new(dock: Option<Pane>, icons: Option<RECT>, monitor: RECT) -> Option<Self> {
        if let Some(r) = icons {
            let bounds = dock.map_or(r, |p| union(p.bounds, r));
            if fits(bounds, monitor) {
                return Some(Self {
                    bounds,
                    dock,
                    icons: true,
                });
            }
        }
        Some(Self {
            bounds: dock?.bounds,
            dock,
            icons: false,
        })
    }
}

pub(crate) fn enabled(cfg: &Config) -> bool {
    cfg.glass.live_refraction
        && cfg.style.background_mode() == DockBackground::Glass
        && cfg.style.skin_opacity > 0
        && cfg.glass.tint_opacity < 100
        && cfg.glass.blur != BlurMode::None
        && !cfg.effects.lightweight
}

#[derive(Clone, Copy, PartialEq)]
pub(crate) struct Pane {
    bounds: RECT,
    radius: f32,
    blur: BlurMode,
    dark: bool,
}

impl Pane {
    pub(crate) fn new(
        bounds: RECT,
        monitor: RECT,
        radius: f32,
        blur: BlurMode,
        dark: bool,
    ) -> Option<Self> {
        if !fits(bounds, monitor) {
            return None;
        }
        let w = bounds.right - bounds.left;
        let h = bounds.bottom - bounds.top;
        Some(Self {
            bounds,
            radius: radius.clamp(0.0, w.min(h) as f32 * 0.5),
            blur,
            dark,
        })
    }

    fn filter(self, scene: Desktop<'_>) -> Bitmap {
        let w = (self.bounds.right - self.bounds.left) as u32;
        let h = (self.bounds.bottom - self.bounds.top) as u32;
        let mut image = Bitmap::from_fn(w, h, |x, y| {
            scene.pixel(self.bounds.left + x as i32, self.bounds.top + y as i32)
        });
        let (cx, cy) = (w as f32 * 0.5, h as f32 * 0.5);
        let band = (cx.min(cy) * 0.45).min(36.0);
        let radius = self.radius;
        let distance = |x: f32, y: f32| {
            let qx = (x - cx).abs() - (cx - radius);
            let qy = (y - cy).abs() - (cy - radius);
            let arc = (qx.max(0.0).powi(2) + qy.max(0.0).powi(2)).sqrt();
            (arc + qx.max(qy).min(0.0) - radius, qx, qy, arc)
        };
        let acrylic = self.blur == BlurMode::Acrylic;
        let frost = (band * if acrylic { 0.65 } else { 0.32 })
            .round()
            .clamp(2.0, 16.0);
        image.canvas().blur_under(
            &rectf(0.0, 0.0, w as f32, h as f32),
            frost as usize,
            |x, y| {
                let (d, qx, qy, arc) = distance(x, y);
                // Follow the normal of the circular corners and the nearest straight
                // edge elsewhere. Monotonic bevel displacement vanishes cleanly at the seam.
                let offset = if d <= -band || d >= 0.5 {
                    (0.0, 0.0)
                } else {
                    let (nx, ny) = if arc > 0.0 {
                        (qx.max(0.0) / arc, qy.max(0.0) / arc)
                    } else if qx > qy {
                        (1.0, 0.0)
                    } else {
                        (0.0, 1.0)
                    };
                    let bend = bevel_bend((-d).max(0.0), band, true);
                    (nx * bend.copysign(cx - x), ny * bend.copysign(cy - y))
                };
                BlurSample {
                    coverage: 1.0,
                    offset,
                    glint: 0.0,
                }
            },
        );
        let veil = if self.dark {
            color([22, 28, 42], 0.21)
        } else {
            color([240, 246, 255], 0.24)
        };
        for (y, row) in image.pixels_mut().chunks_exact_mut(w as usize).enumerate() {
            for (x, p) in row.iter_mut().enumerate() {
                if acrylic {
                    *p = blend_px(*p, veil);
                }
                if (x as f32 + 0.5 - cx).abs() > cx - radius
                    && (y as f32 + 0.5 - cy).abs() > cy - radius
                {
                    *p = fade_px(*p, coverage(distance(x as f32 + 0.5, y as f32 + 0.5).0));
                }
            }
        }
        image
    }
}

struct Frame {
    capture: Capture,
    source: Surface,
    previous: Vec<u8>,
    image: Option<Bitmap>,
}

impl Frame {
    fn refresh(&mut self) -> Option<bool> {
        let r = self.capture.bounds;
        self.source
            .ensure_size(r.right - r.left, r.bottom - r.top)
            .ok()?;
        if !self.source.read_backdrop(r.left, r.top) {
            return None;
        }
        let pixels = self.source.pixels();
        if pixels == self.previous {
            return Some(false);
        }
        self.previous.clear();
        self.previous.extend_from_slice(pixels);
        self.image = self
            .capture
            .dock
            .map(|p| p.filter(Desktop { bounds: r, pixels }));
        Some(true)
    }
}

#[derive(Default)]
pub(crate) struct LiveGlass {
    frame: Option<Frame>,
    excluded: bool,
    failed: bool,
}

impl LiveGlass {
    pub(crate) fn active(&self) -> bool {
        self.frame.is_some()
    }

    pub(crate) fn dock_active(&self) -> bool {
        self.frame
            .as_ref()
            .is_some_and(|f| f.capture.dock.is_some())
    }

    pub(crate) fn icons_active(&self) -> bool {
        self.frame.as_ref().is_some_and(|f| f.capture.icons)
    }

    /// The last image of the dock's part, whatever is captured by now.
    pub(in crate::dock) fn last_image(&self) -> Option<&Bitmap> {
        self.frame.as_ref()?.image.as_ref()
    }

    pub(in crate::dock) fn icon_scene(&self, x: i32, y: i32) -> Option<Desktop<'_>> {
        let f = self.frame.as_ref()?;
        if !f.capture.icons || f.previous.is_empty() {
            return None;
        }
        let r = f.capture.bounds;
        let bounds = RECT {
            left: r.left - x,
            right: r.right - x,
            top: r.top - y,
            bottom: r.bottom - y,
        };
        Some(Desktop {
            bounds,
            pixels: &f.previous,
        })
    }

    fn restore_capture(&mut self, hwnd: HWND) {
        if self.excluded && unsafe { SetWindowDisplayAffinity(hwnd, WDA_NONE) }.is_ok() {
            self.excluded = false;
        }
    }

    pub(crate) fn stop(&mut self, hwnd: HWND) {
        self.frame = None;
        self.failed = false;
        self.restore_capture(hwnd);
    }

    /// Stay on regular blur until visibility, layout or the option changes.
    pub(crate) fn fail(&mut self, hwnd: HWND) {
        self.stop(hwnd);
        self.failed = true;
    }

    /// Called by the dock's existing 50 ms timer. No extra thread or idle
    /// redraws: a stationary scene needs only the bounded copy and comparison.
    pub(crate) fn refresh(&mut self, hwnd: HWND) -> bool {
        let Some(frame) = &mut self.frame else {
            // Retry if Windows temporarily failed to restore screen sharing.
            self.restore_capture(hwnd);
            return false;
        };
        if let Some(changed) = frame.refresh() {
            return changed;
        }
        self.fail(hwnd);
        true // clear the stale image and restore the regular backdrop
    }

    pub(crate) fn prepare(&mut self, hwnd: HWND, capture: Option<Capture>) -> Option<&Bitmap> {
        let Some(capture) = capture else {
            self.stop(hwnd);
            return None;
        };
        if self.failed {
            return None;
        }
        if !self.excluded {
            // Older builds interpret EXCLUDEFROMCAPTURE as a black rectangle.
            if crate::util::windows_build() < 19041
                || unsafe { SetWindowDisplayAffinity(hwnd, WDA_EXCLUDEFROMCAPTURE) }.is_err()
            {
                self.failed = true;
                return None;
            }
            self.excluded = true;
        }
        if let Some(frame) = &mut self.frame {
            if frame.capture != capture {
                let ready = !frame.previous.is_empty();
                frame.capture = capture;
                frame.previous.clear();
                // Zoom and reordering change the rim even if the scene is static.
                if ready {
                    self.refresh(hwnd);
                }
            }
        } else {
            // Let DWM remove the dock and its old blur window before sampling.
            // The first image arrives on the next poll, not in this render.
            self.frame = Some(Frame {
                capture,
                source: Surface::new(),
                previous: Vec::new(),
                image: None,
            });
        }
        self.frame.as_ref()?.image.as_ref()
    }
}

#[cfg(test)]
mod tests {
    use std::path::Path;
    use std::time::Instant;

    use windows::Win32::Foundation::GENERIC_READ;
    use windows::Win32::Graphics::Imaging::WICDecodeMetadataCacheOnDemand;
    use windows::Win32::System::Com::COINIT_APARTMENTTHREADED;
    use windows::core::HSTRING;

    use super::*;
    use crate::config::{IconShape, IconStyle};
    use crate::dock::shapes::{self, GlassLook};
    use crate::images::ImageLoader;
    use crate::util::ComGuard;

    #[test]
    fn only_visible_glass_with_explicit_opt_in_is_sampled() {
        let mut cfg = Config::default();
        assert!(!enabled(&cfg));
        cfg.glass.live_refraction = true;
        assert!(enabled(&cfg));
        cfg.effects.lightweight = true;
        assert!(!enabled(&cfg));
        cfg.effects.lightweight = false;
        cfg.glass.blur = BlurMode::None;
        assert!(!enabled(&cfg));
        cfg.glass.blur = BlurMode::Acrylic;
        assert!(enabled(&cfg));
        cfg.glass.tint_opacity = 100;
        assert!(!enabled(&cfg));
        cfg.glass.tint_opacity = 20;
        cfg.style.skin_opacity = 0;
        assert!(!enabled(&cfg));
        cfg.style.skin_opacity = 100;
        for background in [DockBackground::Skin, DockBackground::None] {
            cfg.style.background = Some(background);
            assert!(!enabled(&cfg));
        }
    }

    #[test]
    fn sampling_stays_inside_one_monitor_and_within_budget() {
        let monitor = RECT {
            left: -3840,
            top: -50,
            right: 0,
            bottom: 2110,
        };
        let dock = RECT {
            left: -1200,
            top: -50,
            right: -800,
            bottom: 16,
        };
        let pane = |r| Pane::new(r, monitor, 12.0, BlurMode::Blur, false);
        assert!(pane(dock).is_some());
        assert!(pane(RECT { right: 1, ..dock }).is_none());
        assert!(pane(RECT { top: -51, ..dock }).is_none());
        assert!(
            pane(RECT {
                right: dock.left,
                ..dock
            })
            .is_none()
        );
        assert!(pane(monitor).is_none());
        assert!(
            pane(RECT {
                left: i32::MIN,
                right: i32::MAX,
                ..dock
            })
            .is_none()
        );
    }

    #[test]
    fn shared_capture_keeps_the_dock_crop_and_limits_icon_reads() {
        let monitor = RECT {
            left: -800,
            top: 0,
            right: 0,
            bottom: 640,
        };
        let bounds = RECT {
            left: -340,
            top: 540,
            right: -140,
            bottom: 640,
        };
        let icon = RECT {
            left: -300,
            top: 512,
            right: -190,
            bottom: 622,
        };
        let dock = Pane::new(bounds, monitor, 15.0, BlurMode::Blur, false);
        assert!(Capture::new(None, None, monitor).is_none());
        assert_eq!(
            Capture::new(None, Some(icon), monitor).unwrap().bounds,
            icon
        );
        let capture = Capture::new(dock, Some(icon), monitor).unwrap();
        assert!(capture.icons);
        assert_eq!(capture.bounds, RECT { top: 512, ..bounds });
        let mut data = Vec::new();
        for y in 0..128u8 {
            for _ in 0..200 {
                data.extend_from_slice(&[y, 0, 0, 0]);
            }
        }
        let bar = capture.dock.unwrap().filter(Desktop {
            bounds: capture.bounds,
            pixels: &data,
        });
        assert_eq!((bar.width, bar.height), (200, 100));
        assert_eq!(bar.pixels()[50 * 200 + 100] & 255, 78);
        let outside = RECT { right: 1, ..icon };
        assert!(Capture::new(None, Some(outside), monitor).is_none());
        let fallback = Capture::new(dock, Some(outside), monitor).unwrap();
        assert!(!fallback.icons);
        assert_eq!(fallback.bounds, bounds);
    }

    #[test]
    fn changing_background_bends_at_all_four_edges_and_keeps_the_center() {
        let bounds = RECT {
            left: 0,
            top: 0,
            right: 128,
            bottom: 64,
        };
        let pane = Pane::new(bounds, bounds, 16.0, BlurMode::Blur, false).unwrap();
        for reverse in [false, true] {
            let level = |v: u8| if reverse { 255 - v } else { v };
            let mut data = Vec::new();
            for y in 0..64 {
                for x in 0..128 {
                    data.extend_from_slice(&[0, level(y * 4), level(x * 2), 0]);
                }
            }
            let image = pane.filter(Desktop {
                bounds,
                pixels: &data,
            });
            let p = |x: usize, y: usize| image.pixels()[y * 128 + x];
            let red = |x| level((p(x, 32) >> 16) as u8);
            let green = |y| level((p(64, y) >> 8) as u8);
            assert_eq!(p(0, 0), 0);
            assert_eq!(p(64, 32) >> 24, 255);
            assert!(red(64).abs_diff(128) <= 1 && green(32).abs_diff(128) <= 1);
            assert!(red(1) > 20 && red(126) < 235);
            assert!(green(1) > 40 && green(62) < 215);
        }
    }

    #[test]
    fn dock_live_refraction_is_monotonic_without_foldover_and_preserves_flat_bg() {
        let bounds = RECT {
            left: 0,
            top: 0,
            right: 200,
            bottom: 64,
        };
        let pane = Pane::new(bounds, bounds, 20.0, BlurMode::Blur, false).unwrap();

        // Linear ramp along both axes: refracted brightness must never fold back.
        let mut ramp = Vec::with_capacity(200 * 64 * 4);
        for y in 0..64u32 {
            for x in 0..200u32 {
                ramp.extend_from_slice(&[0, (y * 4).min(255) as u8, ((x * 255) / 199) as u8, 0]);
            }
        }
        let img = pane.filter(Desktop {
            bounds,
            pixels: &ramp,
        });
        let p = |x: usize, y: usize| img.pixels()[y * 200 + x];
        let mut prev_g = (p(100, 0) >> 8) & 0xFF;
        for y in 1..64 {
            let g = (p(100, y) >> 8) & 0xFF;
            assert!(g + 1 >= prev_g, "vertical fold-over at y={y}: {g} < {prev_g}");
            prev_g = g;
        }
        let mut prev_r = (p(0, 32) >> 16) & 0xFF;
        for x in 1..200 {
            let r = (p(x, 32) >> 16) & 0xFF;
            assert!(r + 1 >= prev_r, "horizontal fold-over at x={x}: {r} < {prev_r}");
            prev_r = r;
        }

        // Flat solid backdrop stays uniform in Blur mode (no false rim darkening/color shift).
        let flat: Vec<u8> = [110u8, 150, 190, 0].repeat(200 * 64);
        let flat_img = pane.filter(Desktop {
            bounds,
            pixels: &flat,
        });
        let center = flat_img.pixels()[32 * 200 + 100];
        let top = flat_img.pixels()[200 + 100];
        assert_eq!(top, center, "flat background must remain uniform across the bevel");
    }

    #[test]
    #[ignore = "Manual synthetic glass rendering and benchmark comparison"]
    fn live_glass_eval_and_bench() {
        let _com = ComGuard::new(COINIT_APARTMENTTHREADED).unwrap();
        let loader = ImageLoader::new().unwrap();

        let load_bgra = |path: &Path| -> (u32, u32, Vec<u8>) {
            let bmp = unsafe {
                let dec = loader
                    .wic
                    .CreateDecoderFromFilename(
                        &HSTRING::from(path.to_str().unwrap()),
                        None,
                        GENERIC_READ,
                        WICDecodeMetadataCacheOnDemand,
                    )
                    .unwrap();
                let frame = dec.GetFrame(0).unwrap();
                Bitmap::from_wic(&frame.into()).unwrap()
            };
            let mut out = Vec::with_capacity((bmp.width * bmp.height * 4) as usize);
            for &p in bmp.pixels() {
                out.extend_from_slice(&[
                    (p & 0xFF) as u8,
                    ((p >> 8) & 0xFF) as u8,
                    ((p >> 16) & 0xFF) as u8,
                    (p >> 24) as u8,
                ]);
            }
            (bmp.width, bmp.height, out)
        };

        let save_bmp = |path: &Path, bmp: &Bitmap| {
            let mut out = Vec::with_capacity((bmp.width * bmp.height * 4) as usize);
            for &p in bmp.pixels() {
                out.extend_from_slice(&[
                    (p & 0xFF) as u8,
                    ((p >> 8) & 0xFF) as u8,
                    ((p >> 16) & 0xFF) as u8,
                    (p >> 24) as u8,
                ]);
            }
            loader
                .save_png(path.to_str().unwrap(), bmp.width, bmp.height, &out)
                .unwrap();
        };

        let compose_scene = |bg_w: u32,
                             bg_h: u32,
                             bg_bgra: &[u8],
                             dark: bool,
                             blur: BlurMode,
                             scale: f32,
                             with_icons: bool,
                             dock_bg: bool,
                             hover: Option<f32>|
         -> Bitmap {
            let bounds = RECT {
                left: 0,
                top: 0,
                right: bg_w as i32,
                bottom: bg_h as i32,
            };
            let scene = Desktop {
                bounds,
                pixels: bg_bgra,
            };
            let mut canvas_bmp =
                Bitmap::from_fn(bg_w, bg_h, |x, y| scene.pixel(x as i32, y as i32));

            let bar_w = (bg_w as f32 * 0.78).round() as i32;
            let bar_h = (64.0 * scale).round().min(bg_h as f32 - 24.0) as i32;
            let bar_l = (bg_w as i32 - bar_w) / 2;
            let bar_t = bg_h as i32 - bar_h - (16.0 * scale).round() as i32;
            let bar_rect = RECT {
                left: bar_l,
                top: bar_t,
                right: bar_l + bar_w,
                bottom: bar_t + bar_h,
            };
            let radius = (24.0 * scale).min(bar_h as f32 * 0.5);

            let mut cv = canvas_bmp.canvas();
            if dock_bg {
                let pane = Pane::new(bar_rect, bounds, radius, blur, dark).unwrap();
                let refracted = pane.filter(scene);
                let dst = rectf(
                    bar_l as f32,
                    bar_t as f32,
                    (bar_l + bar_w) as f32,
                    (bar_t + bar_h) as f32,
                );
                cv.draw_bitmap(&refracted, &dst, 1.0, None);

                let look = GlassLook {
                    tint: if dark { [28, 34, 48] } else { [242, 247, 255] },
                    custom_tint: false,
                    tint_alpha: 0.20,
                    highlight: 0.76,
                    border: 0.72,
                    shadow: 0.35,
                    dark,
                };
                let pad = (12.0 * scale).ceil() as u32;
                let glass =
                    shapes::glass_background(&look, bar_w as u32, bar_h as u32, radius, pad, scale);
                let gd = rectf(
                    bar_l as f32 - pad as f32,
                    bar_t as f32 - pad as f32,
                    (bar_l + bar_w) as f32 + pad as f32,
                    (bar_t + bar_h) as f32 + pad as f32,
                );
                cv.draw_bitmap(&glass, &gd, 1.0, None);
                if let Some(hx) = hover {
                    shapes::glass_glint(&mut cv, dst, radius, hx, scale, 0.76);
                }
            }

            if with_icons {
                let shapes_list = [
                    IconShape::Rounded,
                    IconShape::Squircle,
                    IconShape::Circle,
                    IconShape::Hexagon,
                    IconShape::Diamond,
                ];
                let icon_px = (52.0 * scale).round();
                let gap = (16.0 * scale).round();
                let total =
                    shapes_list.len() as f32 * icon_px + (shapes_list.len() - 1) as f32 * gap;
                let start_x = (bg_w as f32 - total) * 0.5;
                let top_y = bar_t as f32 + (bar_h as f32 - icon_px) * 0.5 - 4.0 * scale;

                let glyph = Bitmap::from_fn(48, 48, |x, y| {
                    let dx = x - 24.0;
                    let dy = y - 24.0;
                    let r = (dx * dx + dy * dy).sqrt();
                    if r < 14.0 && r > 7.5 {
                        color([255, 255, 255], 1.0)
                    } else if r <= 7.5 {
                        color([64, 168, 255], 1.0)
                    } else {
                        0
                    }
                });

                for (idx, &shape) in shapes_list.iter().enumerate() {
                    let left = start_x + idx as f32 * (icon_px + gap);
                    let dst = rectf(left, top_y, left + icon_px, top_y + icon_px);
                    let style = IconStyle {
                        shape,
                        bg_color: if dark { "#1E2430".into() } else { "#FFFFFF".into() },
                        bg_opacity: 26,
                        glass: true,
                        blur: true,
                        live_refraction: true,
                        shadow: true,
                        shadow_strength: 30,
                        padding: 18,
                        ..IconStyle::default()
                    };
                    let radius_px = (icon_px * 0.08).round().clamp(2.0, 14.0) as usize;
                    let glint = hover.map(|hx| (true, hx, 0.92));
                    let lens = shapes::plate_lens(&style, shapes::Plate::icon(&style, dst.left, dst.top, icon_px), true, glint);
                    cv.blur_plate(&dst, radius_px, Some(scene), lens);
                    let icon_bmp = shapes::compose_icon(Some(&glyph), &style, icon_px as u32, scale);
                    cv.draw_bitmap(&icon_bmp, &dst, 1.0, None);
                }
            }
            canvas_bmp
        };

        let fix_dir = std::env::var("LG_EVAL_FIX").ok();
        let out_dir = std::env::var("LG_EVAL_OUT").ok();

        let (gw, gh, gdata) = if let Some(ref fdir) = fix_dir {
            load_bgra(&Path::new(fdir).join("grid.png"))
        } else {
            let mut d = Vec::with_capacity(640 * 160 * 4);
            for y in 0..160u32 {
                for x in 0..640u32 {
                    let line = x % 16 == 0 || y % 16 == 0;
                    let c = if line { [85, 57, 36, 255] } else { [235, 220, 202, 255] };
                    d.extend_from_slice(&c);
                }
            }
            (640, 160, d)
        };

        if let (Some(fdir), Some(odir)) = (fix_dir.as_deref(), out_dir.as_deref()) {
            let fix = Path::new(fdir);
            let out = Path::new(odir);
            std::fs::create_dir_all(out).unwrap();
            for bg_name in ["grid", "bars-0", "bars-4", "light", "dark"] {
                let (w, h, data) = load_bgra(&fix.join(format!("{bg_name}.png")));
                for (dark, tname) in [(true, "dark"), (false, "light")] {
                    let bmp = compose_scene(w, h, &data, dark, BlurMode::Blur, 1.0, false, true, None);
                    save_bmp(&out.join(format!("live-dock-{bg_name}-{tname}-blur.png")), &bmp);

                    let bmp_acr = compose_scene(w, h, &data, dark, BlurMode::Acrylic, 1.0, false, true, None);
                    save_bmp(&out.join(format!("live-dock-{bg_name}-{tname}-acrylic.png")), &bmp_acr);

                    let bmp_both = compose_scene(
                        w,
                        h,
                        &data,
                        dark,
                        BlurMode::Blur,
                        1.0,
                        true,
                        true,
                        Some(w as f32 * 0.5),
                    );
                    save_bmp(&out.join(format!("live-both-{bg_name}-{tname}-hover.png")), &bmp_both);

                    let bmp_icons = compose_scene(
                        w,
                        h,
                        &data,
                        dark,
                        BlurMode::Blur,
                        1.0,
                        true,
                        false,
                        Some(w as f32 * 0.5),
                    );
                    save_bmp(&out.join(format!("live-iconsonly-{bg_name}-{tname}-hover.png")), &bmp_icons);
                }
            }

            let w2 = gw * 2;
            let h2 = gh * 2;
            let mut g2 = Vec::with_capacity((w2 * h2 * 4) as usize);
            for y in 0..h2 {
                for x in 0..w2 {
                    let i = (((y / 2) * gw + (x / 2)) * 4) as usize;
                    g2.extend_from_slice(&gdata[i..i + 4]);
                }
            }
            for (scale, sname) in [(1.5f32, "150"), (2.0f32, "200")] {
                let bmp = compose_scene(
                    w2,
                    h2,
                    &g2,
                    true,
                    BlurMode::Blur,
                    scale,
                    true,
                    true,
                    Some(w2 as f32 * 0.5),
                );
                save_bmp(&out.join(format!("live-both-grid-dark-dpi{sname}.png")), &bmp);
            }
        }

        let bounds = RECT {
            left: 0,
            top: 0,
            right: gw as i32,
            bottom: gh as i32,
        };
        let scene = Desktop {
            bounds,
            pixels: &gdata,
        };
        let bar_rect = RECT {
            left: 70,
            top: 76,
            right: 570,
            bottom: 140,
        };
        let pane_blur = Pane::new(bar_rect, bounds, 24.0, BlurMode::Blur, true).unwrap();
        let pane_acrylic = Pane::new(bar_rect, bounds, 24.0, BlurMode::Acrylic, true).unwrap();
        let look = GlassLook {
            tint: [28, 34, 48],
            custom_tint: false,
            tint_alpha: 0.20,
            highlight: 0.76,
            border: 0.72,
            shadow: 0.35,
            dark: true,
        };
        let style = IconStyle {
            shape: IconShape::Squircle,
            bg_color: "#FFFFFF".into(),
            bg_opacity: 26,
            glass: true,
            blur: true,
            live_refraction: true,
            shadow: true,
            ..IconStyle::default()
        };

        let run_bench = |label: &str, iters: usize, mut f: Box<dyn FnMut()>| {
            for _ in 0..8 {
                f();
            }
            let mut times = Vec::with_capacity(iters);
            for _ in 0..iters {
                let t0 = Instant::now();
                f();
                times.push(t0.elapsed().as_secs_f64() * 1000.0);
            }
            times.sort_by(|a, b| a.total_cmp(b));
            let mean = times.iter().sum::<f64>() / times.len() as f64;
            let p50 = times[times.len() / 2];
            let p95 = times[((times.len() as f64 * 0.95) as usize).min(times.len() - 1)];
            println!("BENCH {label}: mean={mean:.3} ms p50={p50:.3} ms p95={p95:.3} ms (n={iters})");
        };

        run_bench(
            "pane_filter_blur_500x64",
            120,
            Box::new(move || {
                let b = pane_blur.filter(scene);
                std::hint::black_box(b.pixels()[0]);
            }),
        );
        run_bench(
            "pane_filter_acrylic_500x64",
            120,
            Box::new(move || {
                let b = pane_acrylic.filter(scene);
                std::hint::black_box(b.pixels()[0]);
            }),
        );
        run_bench(
            "glass_background_176x64",
            120,
            Box::new(move || {
                let b = shapes::glass_background(&look, 176, 64, 24.0, 12, 1.0);
                std::hint::black_box(b.pixels()[0]);
            }),
        );
        let style_c = style.clone();
        run_bench(
            "live_5_icon_plates_52px",
            120,
            Box::new(move || {
                let mut buf = Bitmap::from_fn(640, 160, |_, _| 0);
                let mut cv = buf.canvas();
                for i in 0..5 {
                    let x = 140.0 + i as f32 * 68.0;
                    let dst = rectf(x, 60.0, x + 52.0, 112.0);
                    let lens = shapes::plate_lens(
                        &style_c,
                        shapes::Plate::icon(&style_c, dst.left, dst.top, 52.0),
                        true,
                        Some((true, 320.0, 0.92)),
                    );
                    cv.blur_plate(&dst, 4, Some(scene), lens);
                }
                std::hint::black_box(buf.pixels()[0]);
            }),
        );
        let style_i = style.clone();
        run_bench(
            "compose_icon_glass_96px",
            120,
            Box::new(move || {
                let b = shapes::compose_icon(None, &style_i, 96, 2.0);
                std::hint::black_box(b.pixels()[0]);
            }),
        );
    }
}
