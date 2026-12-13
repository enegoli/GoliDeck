//! Opt-in desktop lens. Windows Composition rejects spatial transforms on
//! backdrop brushes. Read only the visible dock rectangle, in memory, with
//! the dock excluded to prevent feedback. Never used by offscreen rendering.

use windows::Win32::Foundation::{HWND, RECT};
use windows::Win32::UI::WindowsAndMessaging::{
    SetWindowDisplayAffinity, WDA_EXCLUDEFROMCAPTURE, WDA_NONE,
};

use crate::config::{BlurMode, Config, DockBackground};
use crate::dock::gfx::{Bitmap, BlurSample, Desktop, Surface, blend_px, color, fade_px, rectf};
use crate::dock::shapes::coverage;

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
        let band = (cx.min(cy) * 0.42).min(36.0);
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
                // edge elsewhere. Displacement and its derivative vanish at the seam.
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
                    let bend = band * 1.35 * (1.0 + d.min(0.0) / band).powi(2);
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
    use super::*;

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
}
