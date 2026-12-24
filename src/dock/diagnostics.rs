//! Offscreen rendering and fullscreen diagnostic CLI commands (`--render-test`,
//! `--stack-test`, `--fs-check`).

use windows::Win32::UI::WindowsAndMessaging::DestroyWindow;

use super::fullscreen;
use super::state::Dock;
use super::{create_window, init_process, register_class};
use crate::config::{ConfigFile, Edge};
use crate::monitors;

/// Renders the dock into a PNG without showing a window (self-test).
/// `hover` = position along the dock (0..1) to simulate the cursor, or None.
pub fn render_test(out: &str, hover: Option<f32>, edge: Option<Edge>) -> Result<(), String> {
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
    let px = dock.gfx.pixels().to_vec();
    dock.loader
        .save_png(
            out,
            dock.gfx.surf.width as u32,
            dock.gfx.surf.height as u32,
            &px,
        )
        .map_err(|e| e.to_string())?;
    unsafe {
        let _ = DestroyWindow(hwnd);
    }
    Ok(())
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
    dock.open_stack(idx);
    if dock.stack.is_none() {
        return Err(format!("item {idx} is not a stack"));
    }
    dock.show_stack_place(path, query)?;
    dock.render_stack();
    let px = dock.stack_surf.pixels().to_vec();
    dock.loader
        .save_png(
            out,
            dock.stack_surf.width as u32,
            dock.stack_surf.height as u32,
            &px,
        )
        .map_err(|e| e.to_string())?;
    unsafe {
        let _ = DestroyWindow(hwnd);
    }
    Ok(())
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
