//! Pictures shown in the settings window: item icons with their look applied (the same
//! drawing code as the dock, so the list is a live preview), file icons and icons of
//! the icon library. Each is made once and kept as a texture.

use std::collections::HashMap;

use eframe::egui;
use egui::TextureHandle;

use crate::config::{IconStyle, Item, ItemKind, StackPreview};
use crate::dock::gfx::Bitmap;
use crate::dock::shapes;
use crate::images::ImageLoader;

pub struct Thumbs {
    loader: Option<ImageLoader>,
    cache: HashMap<String, Option<TextureHandle>>,
}

pub(super) fn texture(ctx: &egui::Context, key: &str, bmp: &Bitmap) -> TextureHandle {
    let mut rgba = Vec::with_capacity(bmp.pixels().len() * 4);
    for p in bmp.pixels() {
        rgba.extend_from_slice(&[(p >> 16) as u8, (p >> 8) as u8, *p as u8, (p >> 24) as u8]);
    }
    let img = egui::ColorImage::from_rgba_premultiplied([bmp.width as usize, bmp.height as usize], &rgba);
    ctx.load_texture(key, img, egui::TextureOptions::LINEAR)
}

/// Pixel size for a picture shown `px` points large: sharp on high-DPI screens too
/// (rounded to steps of 8 so a slightly changed scale does not make new textures).
fn physical(ctx: &egui::Context, px: u32) -> u32 {
    let p = (px as f32 * ctx.pixels_per_point().max(1.0)).ceil() as u32;
    p.div_ceil(8).saturating_mul(8).clamp(px, 512)
}

impl Thumbs {
    pub fn new() -> Self {
        Thumbs { loader: ImageLoader::new().ok(), cache: HashMap::new() }
    }

    fn cached(&mut self, key: String, make: impl FnOnce(&Self) -> Option<Bitmap>, ctx: &egui::Context) -> Option<TextureHandle> {
        if let Some(t) = self.cache.get(&key) {
            return t.clone();
        }
        let tex = make(self).map(|b| texture(ctx, &key, &b));
        self.keep(key, tex.clone());
        tex
    }

    fn keep(&mut self, key: String, tex: Option<TextureHandle>) {
        if self.cache.len() > 800 {
            self.cache.clear();
        }
        self.cache.insert(key, tex);
    }

    /// Picture of a spec ("file.exe", "lib:lucide:house", "image.png", ...).
    fn picture(&self, specs: &[String], px: u32, color: &str) -> Option<Bitmap> {
        let loader = self.loader.as_ref()?;
        let src = loader.load_first(specs, px.max(32), color)?;
        let scaled = loader.scaled(&src, px).ok()?;
        Bitmap::from_wic(&windows::core::Interface::cast(&scaled).ok()?)
    }

    /// The icon of an item as the dock shows it (`common` = the dock's common look).
    pub fn item(&mut self, ctx: &egui::Context, item: &Item, common: &IconStyle, px: u32) -> Option<TextureHandle> {
        if item.kind.is_divider() {
            return None;
        }
        let px = physical(ctx, px);
        let style = item.style_or(common);
        let mini = item.kind == ItemKind::Group && item.preview == StackPreview::Mini;
        let children = if mini {
            item.children.iter().take(9).map(|c| {
                let color = &c.custom_image().unwrap_or(common).color;
                format!("{}|{}|{:?}|{}|{color}", c.icon, c.target, c.kind, c.widget.action)
            }).collect::<Vec<_>>().join(";")
        } else {
            String::new()
        };
        let what = if item.kind == ItemKind::Widget { &item.widget.action } else { &item.target };
        let key = format!("item|{:?}|{}|{}|{:?}|{:?}|{}|{}", item.kind, item.icon, what, item.preview, style, children, px);
        self.cached(
            key,
            |me| {
                let pic = if mini {
                    let small = (px as f32 * 0.34).round().max(8.0) as u32;
                    let pics: Vec<Bitmap> = item
                        .children
                        .iter()
                        .take(9)
                        .filter_map(|c| {
                            let color = &c.custom_image().unwrap_or(common).color;
                            me.picture(&ImageLoader::item_specs(c, false), small, color)
                        })
                        .collect();
                    Some(shapes::mini_preview(&pics, px, ctx.theme() == egui::Theme::Dark))
                } else {
                    let mut picture = item.clone();
                    if item.kind.is_container() && item.preview == StackPreview::Folder {
                        picture.icon = crate::images::STACK_ICON.into();
                    }
                    me.picture(&ImageLoader::item_specs(&picture, false), px, &style.color)
                };
                if style.is_plain() {
                    pic
                } else {
                    Some(shapes::compose_icon(pic.as_ref(), &style, px, (px as f32 / 48.0).max(0.5)))
                }
            },
            ctx,
        )
    }

    /// Icon of a file (an executable of the fullscreen list, a browser).
    pub fn file(&mut self, ctx: &egui::Context, path: &str, px: u32) -> Option<TextureHandle> {
        let px = physical(ctx, px);
        let key = format!("file|{path}|{px}");
        let specs = vec![path.to_string()];
        self.cached(key, |me| me.picture(&specs, px, ""), ctx)
    }

    /// Icon of the icon library (from its cache; None until it was downloaded).
    pub fn library(&mut self, ctx: &egui::Context, id: &str, px: u32, rgb: [u8; 3]) -> Option<TextureHandle> {
        let px = physical(ctx, px);
        let key = format!("lib|{id}|{px}|{rgb:?}");
        if let Some(t) = self.cache.get(&key) {
            return t.clone();
        }
        if !crate::iconlib::is_cached(id) {
            return None; // not stored: may come later
        }
        let svg = crate::iconlib::load_svg(id)?;
        let img = crate::vector::render_svg(&svg, px, Some(rgb))?;
        let tex = texture(ctx, &key, &Bitmap::from_rgba(img.width, img.height, img.pixels));
        self.keep(key, Some(tex.clone()));
        Some(tex)
    }

    /// Forgets the pictures whose key contains `part` (e.g. a URL whose icon was fetched).
    pub fn forget(&mut self, part: &str) {
        self.cache.retain(|k, _| !k.contains(part));
    }

    pub fn clear(&mut self) {
        self.cache.clear();
    }
}
