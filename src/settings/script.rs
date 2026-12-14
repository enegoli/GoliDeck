//! Debug builds only: drives the settings window from a script and saves screenshots,
//! so the UI can be checked without anyone at the mouse:
//! `GoliDeck.exe --settings --ui-script steps.txt`.
//!
//! The window opens in the background, paints while hidden, and talks to no dock.
//! One step per line (coordinates in points of the window):
//! `wait 500`, `move x y`, `click x y`, `dclick x y`, `scroll dy`, `type text`,
//! `key Enter`, `size w h` (window size), `expect-scroll top|down` (main page),
//! `backdrop C:\bg.png` (test synthetic translucent backdrop), `backdrop off`,
//! `shot C:\out.png`, `quit`; `#` starts a comment.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use eframe::egui;
use egui::{Color32, ColorImage, Event, Modifiers, Pos2, PointerButton, Rect, TextureHandle, TextureOptions, pos2};

use windows::Win32::Foundation::GENERIC_READ;
use windows::Win32::Graphics::Imaging::WICDecodeMetadataCacheOnDemand;
use windows::core::HSTRING;

use crate::dock::gfx::Bitmap;
use crate::images::ImageLoader;

enum Step {
    Wait(u64),
    Move(f32, f32),
    Press,
    Release,
    Scroll(f32),
    ExpectScroll { at_top: bool },
    Text(String),
    Key(egui::Key),
    Backdrop(Option<String>),
    Shot(String),
    Size(f32, f32),
    Quit,
}

pub struct Script {
    steps: Vec<Step>,
    at: usize,
    resume: Instant,
    pos: Pos2,
    page_scroll_y: f32,
    /// Optional synthetic backdrop image for testing translucent rendering without desktop capture.
    backdrop: Option<(String, Option<TextureHandle>)>,
    /// A screenshot asked for in the next pass.
    shot: Option<String>,
    /// True until the screenshot that was asked for has been saved.
    saving: Arc<AtomicBool>,
}

impl Script {
    pub fn load(path: &str) -> Option<Script> {
        let text = std::fs::read_to_string(path).ok()?;
        let mut steps = Vec::new();
        for line in text.lines() {
            let line = line.trim();
            if line.is_empty() || line.starts_with('#') {
                continue;
            }
            let (cmd, rest) = line.split_once(' ').unwrap_or((line, ""));
            let n: Vec<f32> = rest.split_whitespace().filter_map(|s| s.parse().ok()).collect();
            let xy = || (n.first().copied().unwrap_or(0.0), n.get(1).copied().unwrap_or(0.0));
            match cmd {
                "wait" => steps.push(Step::Wait(n.first().copied().unwrap_or(500.0) as u64)),
                "move" => {
                    let (x, y) = xy();
                    steps.extend([Step::Move(x, y), Step::Wait(120)]);
                }
                "click" | "dclick" => {
                    let (x, y) = xy();
                    steps.extend([Step::Move(x, y), Step::Wait(80), Step::Press, Step::Wait(40), Step::Release]);
                    if cmd == "dclick" {
                        steps.extend([Step::Wait(40), Step::Press, Step::Wait(40), Step::Release]);
                    }
                    steps.push(Step::Wait(350));
                }
                "scroll" => steps.extend([Step::Scroll(n.first().copied().unwrap_or(-100.0)), Step::Wait(300)]),
                "expect-scroll" => steps.push(Step::ExpectScroll {
                    at_top: match rest.trim() {
                        "top" => true,
                        "down" => false,
                        _ => std::process::exit(2),
                    },
                }),
                "type" => steps.extend([Step::Text(rest.to_string()), Step::Wait(200)]),
                "key" => {
                    if let Some(k) = egui::Key::from_name(rest.trim()) {
                        steps.extend([Step::Key(k), Step::Wait(200)]);
                    }
                }
                "backdrop" => {
                    let arg = rest.trim();
                    let next = if arg.is_empty() || arg.eq_ignore_ascii_case("off") {
                        None
                    } else {
                        Some(arg.to_string())
                    };
                    steps.extend([Step::Backdrop(next), Step::Wait(150)]);
                }
                "shot" => steps.push(Step::Shot(rest.trim().to_string())),
                "size" => {
                    let (w, h) = xy();
                    steps.extend([Step::Size(w, h), Step::Wait(600)]);
                }
                "quit" => steps.push(Step::Quit),
                _ => {}
            }
        }
        Some(Script {
            steps,
            at: 0,
            resume: Instant::now() + Duration::from_millis(800),
            pos: Pos2::ZERO,
            page_scroll_y: 0.0,
            backdrop: None,
            shot: None,
            saving: Arc::new(AtomicBool::new(false)),
        })
    }

    /// Tiles the synthetic backdrop PNG behind the window when requested by the script.
    /// Returns true when the window should render in translucent glass mode over it.
    pub fn paint_backdrop(&mut self, ctx: &egui::Context) -> bool {
        let Some((path, tex_slot)) = &mut self.backdrop else {
            return false;
        };
        if tex_slot.is_none()
            && let Some(bmp) = load_png_exact(path)
        {
            let mut rgba = Vec::with_capacity((bmp.width * bmp.height * 4) as usize);
            for &p in bmp.pixels() {
                let a = (p >> 24) as u8;
                let (r, g, b) = if a > 0 && a < 255 {
                    let k = 255.0 / a as f32;
                    (
                        (((p >> 16) & 0xFF) as f32 * k).round().min(255.0) as u8,
                        (((p >> 8) & 0xFF) as f32 * k).round().min(255.0) as u8,
                        ((p & 0xFF) as f32 * k).round().min(255.0) as u8,
                    )
                } else {
                    (((p >> 16) & 0xFF) as u8, ((p >> 8) & 0xFF) as u8, (p & 0xFF) as u8)
                };
                rgba.extend_from_slice(&[r, g, b, a]);
            }
            let img = ColorImage::from_rgba_unmultiplied([bmp.width as usize, bmp.height as usize], &rgba);
            *tex_slot = Some(ctx.load_texture("script-backdrop", img, TextureOptions::LINEAR));
        }
        let Some(tex) = tex_slot.as_ref() else {
            return false;
        };
        let rect = ctx.content_rect();
        let painter = ctx.layer_painter(egui::LayerId::background());
        let sz = tex.resolution_vec2();
        if sz.x > 0.0 && sz.y > 0.0 {
            let mut y = rect.top();
            while y < rect.bottom() {
                let mut x = rect.left();
                while x < rect.right() {
                    let tile = Rect::from_min_size(pos2(x, y), sz);
                    painter.image(
                        tex.id(),
                        tile,
                        Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)),
                        Color32::WHITE,
                    );
                    x += sz.x;
                }
                y += sz.y;
            }
        }
        true
    }

    /// Keeps the hidden window painting (from `App::logic`, which runs even then).
    pub fn keep_alive(&self, ctx: &egui::Context) {
        ctx.send_viewport_cmd(egui::ViewportCommand::RequestPaintWhileHidden);
        ctx.request_repaint_after(Duration::from_millis(16));
    }

    /// Adds the input of the steps that are due (from `App::raw_input_hook`).
    pub fn feed(&mut self, ctx: &egui::Context, input: &mut egui::RawInput) {
        if self.saving.load(Ordering::SeqCst) || self.shot.is_some() {
            return;
        }
        while self.at < self.steps.len() && Instant::now() >= self.resume {
            let step = &self.steps[self.at];
            self.at += 1;
            let m = Modifiers::default();
            match step {
                Step::Wait(ms) => self.resume = Instant::now() + Duration::from_millis(*ms),
                Step::Move(x, y) => {
                    self.pos = Pos2::new(*x, *y);
                    input.events.push(Event::PointerMoved(self.pos));
                }
                Step::Press | Step::Release => {
                    let pressed = matches!(step, Step::Press);
                    input.events.push(Event::PointerButton { pos: self.pos, button: PointerButton::Primary, pressed, modifiers: m });
                    break; // one button change per pass
                }
                Step::Scroll(dy) => input.events.push(Event::MouseWheel {
                    unit: egui::MouseWheelUnit::Point,
                    delta: egui::vec2(0.0, *dy),
                    phase: egui::TouchPhase::Move,
                    source: egui::MouseWheelSource::Unknown,
                    modifiers: m,
                }),
                Step::ExpectScroll { at_top } => {
                    let y = self.page_scroll_y;
                    let ok = if *at_top { y <= 1.0 } else { y >= 50.0 };
                    if !ok {
                        crate::util::log(&format!("UI script step {}: unexpected scroll offset {y}", self.at));
                        std::process::exit(2);
                    }
                }
                Step::Text(t) => input.events.push(Event::Text(t.clone())),
                Step::Key(k) => {
                    for pressed in [true, false] {
                        input.events.push(Event::Key { key: *k, physical_key: None, pressed, repeat: false, modifiers: m });
                    }
                }
                Step::Backdrop(path) => {
                    self.backdrop = path.clone().map(|p| (p, None));
                }
                Step::Shot(path) => {
                    self.shot = Some(path.clone());
                    break;
                }
                Step::Size(w, h) => ctx.send_viewport_cmd(egui::ViewportCommand::InnerSize(egui::vec2(*w, *h))),
                Step::Quit => ctx.send_viewport_cmd(egui::ViewportCommand::Close),
            }
        }
    }

    /// Asks for a pending screenshot (at the end of a pass, so it shows that pass).
    pub fn after_pass(&mut self, ctx: &egui::Context, page_scroll_y: f32) {
        self.page_scroll_y = page_scroll_y;
        let Some(path) = self.shot.take() else { return };
        self.saving.store(true, Ordering::SeqCst);
        let saving = self.saving.clone();
        ctx.request_screenshot(move |img| {
            let [w, h] = img.resolution();
            let mut bgra = Vec::with_capacity(w * h * 4);
            for c in img.pixels() {
                bgra.extend_from_slice(&[c.b(), c.g(), c.r(), c.a()]);
            }
            if let Ok(loader) = crate::images::ImageLoader::new() {
                let _ = loader.save_png(&path, w as u32, h as u32, &bgra);
            }
            saving.store(false, Ordering::SeqCst);
        });
    }
}

fn load_png_exact(path: &str) -> Option<Bitmap> {
    let loader = ImageLoader::new().ok()?;
    unsafe {
        let dec = loader
            .wic
            .CreateDecoderFromFilename(
                &HSTRING::from(path),
                None,
                GENERIC_READ,
                WICDecodeMetadataCacheOnDemand,
            )
            .ok()?;
        let frame = dec.GetFrame(0).ok()?;
        Bitmap::from_wic(&frame.into())
    }
}
