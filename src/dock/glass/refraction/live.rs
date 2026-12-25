//! Explicit Windows test: disposable, non-activating windows, no user config.

use std::path::Path;

use windows::Win32::Foundation::POINT;
use windows::Win32::Graphics::Dwm::DwmFlush;
use windows::Win32::System::Com::COINIT_APARTMENTTHREADED;
use windows::Win32::UI::HiDpi::{
    DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, SetThreadDpiAwarenessContext,
};
use windows::Win32::UI::WindowsAndMessaging::{
    DestroyWindow, DispatchMessageW, GetWindowDisplayAffinity, GetWindowRect, HWND_TOPMOST, MSG,
    PM_REMOVE, PeekMessageW, SWP_NOACTIVATE, SWP_SHOWWINDOW, SetWindowPos, WS_EX_LAYERED,
};

use super::*;
use crate::config::{Edge, IconShape, IconStyle, Item, ItemKind, tests::file_at};
use crate::dock::Dock;
use crate::dock::glass::Backdrop;
use crate::util::ComGuard;

const BOUNDS: RECT = RECT {
    left: 512,
    top: 384,
    right: 768,
    bottom: 512,
};

struct Swatch(HWND, Surface);

impl Drop for Swatch {
    fn drop(&mut self) {
        unsafe {
            let _ = DestroyWindow(self.0);
        }
    }
}

impl Swatch {
    fn show(&mut self, red: impl Fn(u8) -> u8) {
        let surface = &mut self.1;
        surface.ensure_size(256, 128).unwrap();
        for y in 0..128 {
            let row = rectf(0.0, y as f32, 256.0, y as f32 + 1.0);
            surface.canvas().fill_rect(&row, [red(y), 180, 90], 1.0);
        }
        surface
            .present_alpha(
                self.0,
                POINT {
                    x: BOUNDS.left,
                    y: BOUNDS.top,
                },
                None,
                255,
            )
            .unwrap();
    }

    fn new(red: impl Fn(u8) -> u8) -> Self {
        let mut swatch = Self(
            Backdrop::new().create_window(WS_EX_LAYERED).unwrap(),
            Surface::new(),
        );
        unsafe {
            SetWindowPos(
                swatch.0,
                Some(HWND_TOPMOST),
                BOUNDS.left,
                BOUNDS.top,
                256,
                128,
                SWP_NOACTIVATE | SWP_SHOWWINDOW,
            )
            .unwrap();
            let mut actual = RECT::default();
            GetWindowRect(swatch.0, &mut actual).unwrap();
            assert_eq!(actual, BOUNDS);
        }
        swatch.show(red);
        swatch
    }
}

#[test]
#[ignore = "shows stacked test swatches on an interactive Windows 10 2004+ desktop"]
fn live_lens_excludes_itself_tracks_the_background_and_stops() {
    unsafe {
        SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
    }
    let _com = ComGuard::new(COINIT_APARTMENTTHREADED).unwrap();
    let settle = || {
        for _ in 0..32 {
            unsafe {
                let mut msg = MSG::default();
                while PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE).as_bool() {
                    DispatchMessageW(&msg);
                }
                DwmFlush().unwrap();
            }
        }
    };
    // Keep a base window open: the first window can be occluded at startup.
    let _underlay = Swatch::new(|_| 64);
    settle();
    let mut background = Swatch::new(|y| 2 * y);
    settle();
    let mut probe = Surface::new();
    probe.ensure_size(256, 128).unwrap();
    let center = 4 * (64 * 256 + 128) + 2;
    assert!(probe.read_backdrop(BOUNDS.left, BOUNDS.top));
    assert!(
        probe.pixels()[center].abs_diff(128) < 4,
        "test gradient not visible"
    );
    let dock = Swatch::new(|_| 64);
    settle();
    assert!(probe.read_backdrop(BOUNDS.left, BOUNDS.top));
    assert!(
        probe.pixels()[center].abs_diff(64) < 4,
        "overlay not present"
    );
    // Exercise the real renderer on this window, without starting hotkeys,
    // timers or other normal dock services. Constrain it to the swatches.
    let mut cfg = Config::default();
    cfg.items.clear();
    cfg.glass.live_refraction = true;
    cfg.glass.blur = BlurMode::Blur;
    let mut bar = Dock::new(dock.0, cfg, file_at(Path::new("")), true).unwrap();
    let g = &mut bar.geom;
    g.edge = Edge::Bottom;
    (g.x, g.y, g.w, g.h) = (BOUNDS.left, BOUNDS.top, 256, 128);
    (g.along_len, g.thick, g.bg_thick) = (256.0, 128.0, 128.0);
    (g.size, g.zoom_size, g.scale, g.edge_offset) = (96.0, 96.0, 1.0, 0.0);
    g.out = [32.0, 16.0, 32.0, 16.0];
    bar.monitor.as_mut().unwrap().bounds = BOUNDS;
    bar.gfx.ensure_size(256, 128).unwrap();
    bar.window_visible = true;
    bar.reveal = 1.0;
    bar.reveal_state = true;
    bar.render();
    assert!(
        !bar.live_glass.active(),
        "offscreen must not read the desktop"
    );
    let plain = bar.gfx.pixels().to_vec();
    bar.offscreen = false;
    bar.full_present = true;
    bar.render();
    assert!(bar.live_glass.active());
    settle();
    assert!(bar.live_glass.refresh(dock.0));
    bar.render();
    let red = 4 * (32 * 256 + 128) + 2;
    let displayed = bar.gfx.pixels()[red];
    let sample = |live: &LiveGlass| {
        let image = live.frame.as_ref().unwrap().image.as_ref().unwrap();
        let x = image.width as usize / 2;
        [3, 64, 124].map(|y| (image.pixels()[y * image.width as usize + x] >> 16) & 255)
    };
    let first = sample(&bar.live_glass);
    assert!(
        first[0] > 32
            && first[0] < 100
            && first[1].abs_diff(128) < 4
            && first[2] > 155
            && first[2] < 225
    );
    assert!(
        !bar.live_glass.refresh(dock.0),
        "static scene should not trigger a redraw"
    );
    background.show(|y| 255 - 2 * y);
    settle();
    assert!(bar.live_glass.refresh(dock.0));
    bar.render();
    assert!(bar.gfx.pixels()[red].abs_diff(displayed) > 50);
    let next = sample(&bar.live_glass);
    for (a, b) in first.into_iter().zip(next) {
        assert!((a + b).abs_diff(255) <= 2);
    }
    bar.live_glass.fail(dock.0);
    bar.render();
    assert!(!bar.live_glass.active() && bar.gfx.pixels() == plain);
    bar.schedule_relayout();
    bar.render();
    assert!(!bar.live_glass.active());
    bar.layout_pending = false;
    bar.render();
    assert!(bar.live_glass.active());
    bar.cfg.glass.live_refraction = false;
    bar.render();
    assert!(!bar.live_glass.active() && bar.gfx.pixels() == plain);
    assert!(!bar.live_glass.refresh(dock.0));
    // An icon alone can opt in, without turning on the dock's glass or blur.
    bar.cfg.style.background = Some(DockBackground::None);
    bar.cfg.glass.blur = BlurMode::None;
    bar.cfg.icon_style = IconStyle {
        shape: IconShape::Circle,
        opacity: 0, // inspect the plate, not the glyph
        live_refraction: true,
        ..Default::default()
    };
    bar.cfg.items.push(Item {
        kind: ItemKind::Quit,
        ..Default::default()
    });
    bar.ids.push(1);
    bar.view = bar.cfg.deck_view(&bar.deck, true);
    bar.reload_icons();
    bar.render();
    assert!(bar.live_glass.icons_active() && !bar.live_glass.dock_active());
    settle();
    assert!(bar.live_glass.refresh(dock.0));
    bar.render();
    let plate = bar.gfx.pixels()[red];
    let corner = 4 * (20 * 256 + 84) + 3;
    assert!(bar.gfx.pixels()[corner] <= 1);
    assert!(bar.gfx.pixels()[red + 1] > 250);
    background.show(|y| 2 * y);
    settle();
    assert!(bar.live_glass.refresh(dock.0));
    bar.render();
    assert!(bar.gfx.pixels()[red].abs_diff(plate) > 45);
    assert!(!bar.live_glass.refresh(dock.0));
    let rim = 4 * (18 * 256 + 128) + 2;
    let unlit = bar.gfx.pixels()[rim];
    bar.cfg.glass.highlight = 0;
    bar.hovering = true;
    bar.mouse_along = 128.0;
    bar.render();
    assert!(bar.gfx.pixels()[rim] > unlit, "icon glint is independent of the bar");
    bar.hovering = false;
    bar.cfg.effects.lightweight = true;
    bar.render();
    assert!(!bar.live_glass.active());
    assert!(bar.gfx.pixels()[red + 1] < 200, "stale desktop in lightweight mode");
    bar.cfg.effects.lightweight = false;
    bar.cfg.items[0].style = Some(IconStyle {
        live_refraction: false,
        ..bar.cfg.icon_style.clone()
    });
    bar.render();
    assert!(!bar.live_glass.active());
    assert!(bar.gfx.pixels()[red + 1] < 200, "stale desktop after item override");
    bar.cfg.items[0].style = None;
    bar.render();
    assert!(bar.live_glass.icons_active());
    // The top of the icon projects above the bar. Both must follow the
    // background, while the bar's corners and vertical origin stay put.
    bar.cfg.style.background = Some(DockBackground::Glass);
    bar.cfg.glass.live_refraction = true;
    bar.cfg.glass.blur = BlurMode::Blur;
    bar.geom.bg_thick = 80.0;
    bar.render();
    settle();
    assert!(bar.live_glass.refresh(dock.0));
    bar.render();
    assert!(bar.live_glass.icons_active() && bar.live_glass.dock_active());
    let frame = bar.live_glass.frame.as_ref().unwrap();
    assert_eq!(frame.capture.bounds.top, BOUNDS.top + 16);
    assert_eq!(frame.capture.dock.unwrap().bounds.top, BOUNDS.top + 48);
    assert_eq!(frame.image.as_ref().unwrap().height, 80);
    let dock_red = 4 * (90 * 256 + 66) + 2;
    let previous = [red, dock_red].map(|i| bar.gfx.pixels()[i]);
    background.show(|y| 255 - 2 * y);
    settle();
    assert!(bar.live_glass.refresh(dock.0));
    bar.render();
    for (i, old) in [red, dock_red].into_iter().zip(previous) {
        assert!(bar.gfx.pixels()[i].abs_diff(old) > 30);
    }
    bar.cfg.icon_style.live_refraction = false;
    bar.render();
    assert!(!bar.live_glass.icons_active() && bar.live_glass.dock_active());
    bar.cfg.glass.live_refraction = false;
    bar.render();
    assert!(!bar.live_glass.active());
    let mut affinity = u32::MAX;
    unsafe { GetWindowDisplayAffinity(dock.0, &mut affinity).unwrap() };
    assert_eq!(affinity, WDA_NONE.0);
}
