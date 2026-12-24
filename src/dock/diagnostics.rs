//! Offscreen rendering and fullscreen diagnostic CLI commands (`--render-test`,
//! `--stack-test`, `--fs-check`).

use windows::Win32::Foundation::HWND;
use windows::Win32::UI::WindowsAndMessaging::DestroyWindow;

use super::fullscreen;
use super::gfx::Surface;
use super::state::Dock;
use super::{create_window, init_process, register_class};
use crate::config::{ConfigFile, Edge};
use crate::monitors;

/// The configured dock at rest, drawn offscreen only, with its hidden window.
struct Offscreen {
    dock: Dock,
    hwnd: HWND,
}

impl Offscreen {
    fn new(edge: Option<Edge>) -> Result<Self, String> {
        init_process();
        let mut file = ConfigFile::new();
        let mut cfg = file.load(false)
            .map_err(|e| e.to_string())?
            .unwrap_or_default();
        if let Some(e) = edge {
            cfg.position.edge = e;
        }
        register_class().map_err(|e| e.to_string())?;
        let hwnd = create_window(false).map_err(|e| e.to_string())?;
        let mut dock = Dock::new(hwnd, cfg, file, true).map_err(|e| e.to_string())?;
        dock.reveal = 1.0;
        dock.reveal_state = true;
        dock.window_visible = true;
        dock.layout = dock.compute_layout();
        Ok(Self { dock, hwnd })
    }

    fn save(&self, out: &str, surface: &Surface) -> Result<(), String> {
        let (w, h) = (surface.width as u32, surface.height as u32);
        let saved = self.dock.loader.save_png(out, w, h, surface.pixels());
        saved.map_err(|e| e.to_string())
    }
}

impl Drop for Offscreen {
    fn drop(&mut self) {
        unsafe {
            let _ = DestroyWindow(self.hwnd);
        }
    }
}

/// Renders the dock into a PNG without showing a window (self-test).
/// `hover` = position along the dock (0..1) to simulate the cursor, or None.
pub fn render_test(out: &str, hover: Option<f32>, edge: Option<Edge>) -> Result<(), String> {
    let mut test = Offscreen::new(edge)?;
    let dock = &mut test.dock;
    if let Some(h) = hover {
        let l = dock.layout.clone();
        let a = l.bg_a0
            + dock.geom.out[0]
            + (l.bg_a1 - l.bg_a0 - dock.geom.out[0] - dock.geom.out[2]) * h;
        dock.mouse_along = a;
        dock.hovering = true;
        dock.zoom = 1.0;
    }
    dock.render();
    test.save(out, &test.dock.gfx.surf)
}

/// Renders the popup of the stack item `idx` into a PNG (self-test). `path` = names of
/// subfolders to go through, `query` = text in the search field.
pub fn stack_test(
    out: &str,
    idx: usize,
    edge: Option<Edge>,
    path: &[&str],
    query: Option<&str>,
) -> Result<(), String> {
    let mut test = Offscreen::new(edge)?;
    let dock = &mut test.dock;
    dock.open_stack(idx);
    if dock.stack.is_none() {
        return Err(format!("item {idx} is not a stack"));
    }
    dock.show_stack_place(path, query)?;
    dock.render_stack();
    test.save(out, &test.dock.stack_surf)
}

/// Writes the fullscreen detection result for every monitor into a text file.
pub fn fs_check(out: &str) -> Result<(), String> {
    init_process();
    let cfg = crate::config::load_config()
        .ok()
        .flatten()
        .unwrap_or_default();
    let mut lines = Vec::new();
    for (i, m) in monitors::enumerate().iter().enumerate() {
        lines.push(format!(
            "{} dpi={} bounds={:?}",
            m.describe(i),
            m.dpi,
            m.bounds
        ));
        let mut trace = Vec::new();
        let f = fullscreen::check(
            m.handle,
            m.bounds,
            &cfg.behavior.fullscreen_ignore,
            Some(&mut trace),
        );
        lines.extend(trace);
        lines.push(format!(
            "  => {:?}",
            f.map(|f| (f.class, f.exe, f.fullscreen))
        ));
    }
    std::fs::write(out, lines.join("\r\n")).map_err(|e| e.to_string())
}
