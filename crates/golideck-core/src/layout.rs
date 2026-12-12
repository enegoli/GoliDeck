//! Pure layout math for the magnification ("fish-eye") effect.
//!
//! All coordinates are along the dock's main axis, in pixels.

use crate::config::ZoomEffect;

#[derive(Clone, Copy, Debug)]
pub struct ZoomParams {
    /// Base icon size in px.
    pub size: f32,
    /// Icon size at the peak of the magnification in px.
    pub zoom_size: f32,
    /// Number of icons affected.
    pub zoom_width: f32,
    pub effect: ZoomEffect,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Slot {
    /// Start position along the axis.
    pub start: f32,
    /// Length along the axis.
    pub len: f32,
    /// Magnification factor (1.0 = base size).
    pub scale: f32,
}

impl Slot {
    pub fn end(&self) -> f32 {
        self.start + self.len
    }
    pub fn center(&self) -> f32 {
        self.start + self.len * 0.5
    }
}

/// How far (in base icon sizes) the magnified point may drift from the cursor
/// so that the ends of the dock can stay still.
const CURSOR_TOLERANCE: f32 = 0.4;

/// Width of the fully magnified part of the plateau effect, in icon sizes from the cursor.
const PLATEAU_FLAT: f32 = 0.5;

fn radius(p: &ZoomParams) -> f32 {
    (p.zoom_width * 0.5 + 0.5).max(0.5)
}

/// Magnification weight (0..1) at `d` icon sizes away from the cursor.
pub fn falloff(d: f32, p: &ZoomParams) -> f32 {
    let radius = radius(p);
    match p.effect {
        ZoomEffect::None => 0.0,
        ZoomEffect::Bubble => {
            if d >= radius {
                0.0
            } else {
                ((std::f32::consts::PI * d / radius).cos() + 1.0) * 0.5
            }
        }
        ZoomEffect::Plateau => {
            if d <= PLATEAU_FLAT {
                1.0
            } else if d >= PLATEAU_FLAT + radius {
                0.0
            } else {
                ((std::f32::consts::PI * (d - PLATEAU_FLAT) / radius).cos() + 1.0) * 0.5
            }
        }
    }
}

/// Integral of the magnification weight from 0 to `a` (a >= 0), in icon sizes.
fn falloff_integral(a: f32, p: &ZoomParams) -> f32 {
    let r = radius(p);
    let pi = std::f32::consts::PI;
    let cos_part = |x: f32| (x + r / pi * (pi * x / r).sin()) * 0.5;
    match p.effect {
        ZoomEffect::None => 0.0,
        ZoomEffect::Bubble => cos_part(a.min(r)),
        ZoomEffect::Plateau => {
            if a <= PLATEAU_FLAT {
                a
            } else {
                PLATEAU_FLAT + cos_part((a - PLATEAU_FLAT).min(r))
            }
        }
    }
}

/// Computes slot positions from contiguous base lengths.
pub fn layout(
    bases: &[f32],
    start: f32,
    p: &ZoomParams,
    mouse: Option<f32>,
    amount: f32,
    anchor: f32,
) -> Vec<Slot> {
    let mut rest = Vec::with_capacity(bases.len());
    let mut x = start;
    for &b in bases {
        rest.push((x, b));
        x += b;
    }
    map_rest(&rest, (start, x), p, mouse, amount, anchor).0
}

/// Continuous monotonic mapping from rest coordinates to magnified coordinates along
/// the dock's main axis.
#[derive(Clone, Copy, Debug)]
pub struct AxisMap {
    params: ZoomParams,
    mouse: Option<f32>,
    k: f32,
    shift: f32,
}

impl AxisMap {
    pub fn new(
        window: (f32, f32),
        p: &ZoomParams,
        mouse: Option<f32>,
        amount: f32,
        anchor: f32,
    ) -> Self {
        let (r0, r1) = window;
        let peak = (p.zoom_size / p.size.max(1.0)).max(1.0) - 1.0;
        let (Some(m), true) = (
            mouse,
            amount > 0.0 && peak > 0.0 && p.effect != ZoomEffect::None,
        ) else {
            return Self {
                params: *p,
                mouse: None,
                k: 0.0,
                shift: 0.0,
            };
        };
        let size = p.size.max(1.0);
        let centered_avg = 2.0 * falloff_integral(0.5, p);
        let k = peak / centered_avg.max(0.1) * amount * size;
        let signed = |t: f32| t.signum() * falloff_integral(t.abs(), p);
        let e = |x: f32| k * signed((x - m) / size);

        let extra_visible = e(r1) - e(r0);
        let shift_stable = -extra_visible * anchor.clamp(0.0, 1.0) - e(r0);
        let mc = m.clamp(r0, r1);
        let shift_cursor = -e(mc);
        let tolerance = p.size * CURSOR_TOLERANCE * amount;
        let shift = shift_stable.clamp(shift_cursor - tolerance, shift_cursor + tolerance);
        Self {
            params: *p,
            mouse: Some(m),
            k,
            shift,
        }
    }

    pub fn map(&self, x: f32) -> f32 {
        let Some(m) = self.mouse else { return x };
        let size = self.params.size.max(1.0);
        let t = (x - m) / size;
        x + self.k * t.signum() * falloff_integral(t.abs(), &self.params) + self.shift
    }

    pub fn map_span(&self, a: f32, b: f32) -> (f32, f32) {
        (self.map(a), self.map(b))
    }

    pub fn map_slot(&self, s: f32, l: f32) -> Slot {
        if self.mouse.is_none() {
            return Slot {
                start: s,
                len: l,
                scale: 1.0,
            };
        }
        let a = self.map(s);
        let len = (self.map(s + l) - a).max(0.0);
        let scale = if l > 1e-3 {
            len / l
        } else {
            self.map(s + 0.5) - self.map(s - 0.5)
        };
        Slot {
            start: a,
            len,
            scale,
        }
    }
}

/// Magnifies slots given by their rest position `(start, length)`.
pub fn map_rest(
    rest: &[(f32, f32)],
    window: (f32, f32),
    p: &ZoomParams,
    mouse: Option<f32>,
    amount: f32,
    anchor: f32,
) -> (Vec<Slot>, (f32, f32)) {
    let axis = AxisMap::new(window, p, mouse, amount, anchor);
    let slots = rest.iter().map(|&(s, l)| axis.map_slot(s, l)).collect();
    (slots, axis.map_span(window.0, window.1))
}

/// Index of the slot containing `pos`, if any.
pub fn hit(slots: &[Slot], pos: f32) -> Option<usize> {
    slots.iter().position(|s| pos >= s.start && pos < s.end())
}

/// Insertion index (`0..=len`) for a drop at `pos`.
pub fn insertion_index(slots: &[Slot], pos: f32) -> usize {
    slots
        .iter()
        .position(|s| pos < s.center())
        .unwrap_or(slots.len())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn params() -> ZoomParams {
        ZoomParams {
            size: 48.0,
            zoom_size: 96.0,
            zoom_width: 4.0,
            effect: ZoomEffect::Bubble,
        }
    }

    fn zoomed_pos(rest: &[Slot], zoomed: &[Slot], m: f32) -> f32 {
        let i = hit(rest, m).unwrap();
        let t = (m - rest[i].start) / rest[i].len;
        zoomed[i].start + t * zoomed[i].len
    }

    #[test]
    fn rest_layout_is_contiguous() {
        let s = layout(&[48.0, 24.0, 48.0], 100.0, &params(), None, 0.0, 0.5);
        assert_eq!(s[0].start, 100.0);
        assert_eq!(s[1].start, 148.0);
        assert_eq!(s[2].start, 172.0);
        assert!(s.iter().all(|x| x.scale == 1.0));
    }

    #[test]
    fn cursor_point_stays_close() {
        let p = params();
        let bases = vec![48.0; 10];
        let rest = layout(&bases, 100.0, &p, None, 0.0, 0.5);
        for anchor in [0.0, 0.5, 1.0] {
            let mut m = 100.0;
            while m < 580.0 {
                let s = layout(&bases, 100.0, &p, Some(m), 1.0, anchor);
                let drift = (zoomed_pos(&rest, &s, m) - m).abs();
                assert!(
                    drift <= p.size * CURSOR_TOLERANCE + 1.0,
                    "drift {drift} at m={m} anchor={anchor}"
                );
                m += 3.7;
            }
        }
    }

    #[test]
    fn ends_stay_still_while_moving_across() {
        let p = params();
        let bases = vec![48.0; 20];
        let first = layout(&bases, 0.0, &p, Some(48.0 * 6.0), 1.0, 0.5);
        let (a0, a1) = (first[0].start, first[19].end());
        let mut m = 48.0 * 6.0;
        while m < 48.0 * 14.0 {
            let s = layout(&bases, 0.0, &p, Some(m), 1.0, 0.5);
            assert!((s[0].start - a0).abs() < 0.01);
            assert!((s[19].end() - a1).abs() < 0.01);
            m += 1.3;
        }
    }

    #[test]
    fn peak_scale_under_cursor() {
        let bases = vec![48.0; 10];
        let s = layout(&bases, 0.0, &params(), Some(48.0 * 4.5), 1.0, 0.5);
        assert!((s[4].scale - 2.0).abs() < 1e-3);
        assert!(s[0].scale < 1.01);
        assert!(s[3].scale > 1.0 && s[3].scale < 2.0);
    }

    #[test]
    fn continuous_at_ends() {
        let bases = vec![48.0; 5];
        let p = params();
        let a = layout(&bases, 0.0, &p, Some(-0.001), 1.0, 0.5);
        let b = layout(&bases, 0.0, &p, Some(0.001), 1.0, 0.5);
        assert!((a[0].start - b[0].start).abs() < 0.1);
        let a = layout(&bases, 0.0, &p, Some(240.0 - 0.001), 1.0, 0.5);
        let b = layout(&bases, 0.0, &p, Some(240.001), 1.0, 0.5);
        assert!((a[4].end() - b[4].end()).abs() < 0.1);
    }

    #[test]
    fn insertion() {
        let s = layout(&[48.0, 48.0], 0.0, &params(), None, 0.0, 0.5);
        assert_eq!(insertion_index(&s, 10.0), 0);
        assert_eq!(insertion_index(&s, 30.0), 1);
        assert_eq!(insertion_index(&s, 90.0), 2);
    }

    #[test]
    fn ends_stay_still_with_separators() {
        let p = ZoomParams {
            size: 48.0,
            zoom_size: 98.0,
            zoom_width: 4.0,
            effect: ZoomEffect::Bubble,
        };
        let bases: Vec<f32> = "IIIIISIIIISIIISIIIIIIIIII"
            .chars()
            .map(|c| if c == 'S' { 24.0 } else { 48.0 })
            .collect();
        let total: f32 = bases.iter().sum();
        let (mut lo0, mut hi0, mut lo1, mut hi1) = (f32::MAX, f32::MIN, f32::MAX, f32::MIN);
        let mut m = 48.0 * 3.0;
        while m < total - 48.0 * 3.0 {
            let s = layout(&bases, 0.0, &p, Some(m), 1.0, 0.5);
            let (a, b) = (s[0].start, s.last().unwrap().end());
            lo0 = lo0.min(a);
            hi0 = hi0.max(a);
            lo1 = lo1.min(b);
            hi1 = hi1.max(b);
            m += 1.0;
        }
        assert!(hi0 - lo0 < 0.01);
        assert!(hi1 - lo1 < 0.01);
    }

    #[test]
    fn cursor_point_fixed_in_the_middle() {
        let p = ZoomParams {
            size: 48.0,
            zoom_size: 98.0,
            zoom_width: 4.0,
            effect: ZoomEffect::Bubble,
        };
        let bases: Vec<f32> = "IIIIISIIIISIIISIIIIIIIIII"
            .chars()
            .map(|c| if c == 'S' { 24.0 } else { 48.0 })
            .collect();
        let rest = layout(&bases, 0.0, &p, None, 0.0, 0.5);
        let total: f32 = bases.iter().sum();
        let mut max_drift = 0.0f32;
        let mut m = 48.0 * 3.0;
        while m < total - 48.0 * 3.0 {
            let s = layout(&bases, 0.0, &p, Some(m), 1.0, 0.5);
            let drift = (zoomed_pos(&rest, &s, m) - m).abs();
            max_drift = max_drift.max(drift);
            m += 0.7;
        }
        assert!(max_drift < 1.0, "drift {max_drift}");
    }

    #[test]
    fn slots_follow_cursor_smoothly() {
        let p = ZoomParams {
            size: 48.0,
            zoom_size: 98.0,
            zoom_width: 4.0,
            effect: ZoomEffect::Plateau,
        };
        let bases: Vec<f32> = "IIISIIIIIISII"
            .chars()
            .map(|c| if c == 'S' { 24.0 } else { 48.0 })
            .collect();
        let total: f32 = bases.iter().sum();
        let mut prev = layout(&bases, 0.0, &p, Some(-60.0), 1.0, 0.3);
        let mut m = -60.0;
        while m < total + 60.0 {
            m += 0.5;
            let s = layout(&bases, 0.0, &p, Some(m), 1.0, 0.3);
            for (a, b) in prev.iter().zip(s.iter()) {
                assert!((a.start - b.start).abs() < 1.0 && (a.len - b.len).abs() < 1.0);
            }
            prev = s;
        }
    }

    #[test]
    fn window_ends_stay_still_while_scrolled() {
        let p = params();
        let bases = [48.0; 20];
        let view = (1000.0, 1000.0 + 8.0 * 48.0);
        let start = view.0 - 5.5 * 48.0;
        let rest: Vec<(f32, f32)> = bases
            .iter()
            .enumerate()
            .map(|(i, &b)| (start + i as f32 * b, b))
            .collect();
        let (_, first) = map_rest(&rest, view, &p, Some(view.0 + 48.0 * 3.0), 1.0, 0.5);
        let mut m = view.0 + 48.0 * 3.0;
        while m < view.1 - 48.0 * 3.0 {
            let (slots, w) = map_rest(&rest, view, &p, Some(m), 1.0, 0.5);
            assert!((w.0 - first.0).abs() < 0.01 && (w.1 - first.1).abs() < 0.01);
            for pair in slots.windows(2) {
                assert!((pair[0].end() - pair[1].start).abs() < 0.01);
            }
            m += 1.1;
        }
        let (_, w) = map_rest(&rest, view, &p, None, 0.0, 0.5);
        assert_eq!(w, view);
    }

    #[test]
    fn same_as_contiguous_layout() {
        let p = params();
        let bases: Vec<f32> = "IIISIIII"
            .chars()
            .map(|c| if c == 'S' { 24.0 } else { 48.0 })
            .collect();
        let a = layout(&bases, 10.0, &p, Some(150.0), 0.7, 0.3);
        let mut rest = Vec::new();
        let mut x = 10.0;
        for &b in &bases {
            rest.push((x, b));
            x += b;
        }
        let (b, _) = map_rest(&rest, (10.0, x), &p, Some(150.0), 0.7, 0.3);
        for (s, t) in a.iter().zip(b.iter()) {
            assert!((s.start - t.start).abs() < 1e-3 && (s.len - t.len).abs() < 1e-3);
        }
        let (z, _) = map_rest(&[(150.0, 0.0)], (10.0, x), &p, Some(150.0), 1.0, 0.3);
        assert!(z[0].len == 0.0 && z[0].scale > 1.5);
    }

    #[test]
    fn integral_matches_falloff() {
        for effect in [ZoomEffect::Bubble, ZoomEffect::Plateau] {
            let p = ZoomParams {
                size: 48.0,
                zoom_size: 96.0,
                zoom_width: 3.0,
                effect,
            };
            let mut sum = 0.0f32;
            let step = 0.001;
            let mut x = 0.0f32;
            while x < 4.0 {
                sum += falloff(x + step * 0.5, &p) * step;
                x += step;
                assert!((sum - falloff_integral(x, &p)).abs() < 2e-3);
            }
        }
    }

    #[test]
    fn axis_map_preserves_section_ordering_and_spans() {
        let p = params();
        let window = (100.0, 580.0);
        let axis = AxisMap::new(window, &p, Some(340.0), 1.0, 0.5);
        let (a0, a1) = axis.map_span(100.0, 580.0);
        let (b0, b1) = axis.map_span(196.0, 224.0);
        let (c0, c1) = axis.map_span(224.0, 456.0);
        let (n0, n1) = axis.map_span(456.0, 484.0);
        assert!(a0 < b0 && b0 < b1);
        assert!((b1 - c0).abs() < 1e-4);
        assert!(c0 < c1);
        assert!((c1 - n0).abs() < 1e-4);
        assert!(n0 < n1 && n1 < a1);
    }
}
