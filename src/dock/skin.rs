//! Dock background skins.
//!
//! The skin format is compatible with RocketDock skins: a folder that contains
//! `Background.ini` (+ image) and optionally `Separator.ini` (+ image).
//!
//! ```ini
//! [Background]
//! Image        = bg.png
//! LeftMargin   = 8          ; 9-slice borders inside the image
//! TopMargin    = 8
//! RightMargin  = 8
//! BottomMargin = 8
//! Outside-LeftMargin   = 20 ; how far the background extends beyond the icons
//! Outside-TopMargin    = 13
//! Outside-RightMargin  = 23
//! Outside-BottomMargin = 14
//! ```
//!
//! Skins are authored for a dock at the bottom of the screen and are rotated
//! or mirrored for the other edges.

use std::path::Path;

use windows::Win32::Graphics::Imaging::IWICBitmap;

use crate::config::{DockBackground, StyleConfig};
use crate::images::ImageLoader;

pub struct NineSlice {
    pub image: IWICBitmap,
    /// left, top, right, bottom (source pixels)
    pub margins: [f32; 4],
}

pub struct SeparatorImage {
    pub image: IWICBitmap,
    pub width: f32,
    /// top, bottom (source pixels)
    pub margins: [f32; 2],
}

pub struct Skin {
    /// None = built-in procedural style.
    pub background: Option<NineSlice>,
    pub separator: Option<SeparatorImage>,
    /// left, top (far from edge), right, bottom (screen-edge side), at 100% scale.
    pub outside: [f32; 4],
}

impl Skin {
    pub fn builtin() -> Self {
        Skin { background: None, separator: None, outside: [10.0, 8.0, 10.0, 8.0] }
    }

    pub fn load_for(loader: &ImageLoader, style: &StyleConfig) -> Skin {
        if style.background_mode() == DockBackground::Skin {
            Self::load(loader, &style.skin)
        } else {
            Self::builtin()
        }
    }

    pub fn load(loader: &ImageLoader, name: &str) -> Skin {
        let Some(dir) = crate::paths::find_skin_dir(name) else {
            return Skin::builtin();
        };
        match Self::load_dir(loader, &dir) {
            Some(s) => s,
            None => {
                crate::util::log(&format!("failed to load skin '{name}'"));
                Skin::builtin()
            }
        }
    }

    /// Loads a skin folder. A broken skin (missing or unreadable files, nonsense numbers)
    /// gives None or sane values, never a crash: skin folders are edited by hand.
    fn load_dir(loader: &ImageLoader, dir: &Path) -> Option<Skin> {
        let ini = crate::rdimport::read_ini_file(&dir.join("background.ini"));
        let bg = ini.get("background")?;
        let num = |k: &str, lo: f32, hi: f32| ini_number(bg.get(k)).clamp(lo, hi);
        let image_name = safe_relative(bg.get("image")?)?;
        let src = loader.load_file(&dir.join(image_name).to_string_lossy()).ok()?;
        let image = unsafe { loader.wic.CreateBitmapFromSource(&src, windows::Win32::Graphics::Imaging::WICBitmapCacheOnLoad).ok()? };
        let (mut iw, mut ih) = (0u32, 0u32);
        unsafe { image.GetSize(&mut iw, &mut ih).ok()? };
        if iw == 0 || ih == 0 {
            return None;
        }
        let (iw, ih) = (iw as f32, ih as f32);
        // 9-slice borders must fit into the image.
        let mut margins = [
            num("leftmargin", 0.0, iw),
            num("topmargin", 0.0, ih),
            num("rightmargin", 0.0, iw),
            num("bottommargin", 0.0, ih),
        ];
        if margins[0] + margins[2] > iw {
            margins[0] = (iw * 0.5).floor();
            margins[2] = margins[0];
        }
        if margins[1] + margins[3] > ih {
            margins[1] = (ih * 0.5).floor();
            margins[3] = margins[1];
        }
        let background = NineSlice { image, margins };
        let outside = [
            num("outside-leftmargin", -64.0, 200.0),
            num("outside-topmargin", -64.0, 200.0),
            num("outside-rightmargin", -64.0, 200.0),
            num("outside-bottommargin", -64.0, 200.0),
        ];

        let separator = (|| {
            let ini = crate::rdimport::read_ini_file(&dir.join("separator.ini"));
            let sec = ini.get("separator")?;
            let src = loader.load_file(&dir.join(safe_relative(sec.get("image")?)?).to_string_lossy()).ok()?;
            let image = unsafe { loader.wic.CreateBitmapFromSource(&src, windows::Win32::Graphics::Imaging::WICBitmapCacheOnLoad).ok()? };
            let (mut w, mut h) = (0u32, 0u32);
            unsafe { image.GetSize(&mut w, &mut h).ok()? };
            if w == 0 || h == 0 {
                return None;
            }
            let hf = h as f32;
            let mut m = [ini_number(sec.get("topmargin")).clamp(0.0, hf), ini_number(sec.get("bottommargin")).clamp(0.0, hf)];
            if m[0] + m[1] > hf {
                m = [(hf * 0.5).floor(); 2];
            }
            Some(SeparatorImage { image, width: w as f32, margins: m })
        })();

        Some(Skin { background: Some(background), separator, outside })
    }
}

/// A number from a skin ini; anything that is not a finite number counts as 0.
fn ini_number(v: Option<&String>) -> f32 {
    v.and_then(|v| v.trim().parse::<f32>().ok()).filter(|x| x.is_finite()).unwrap_or(0.0)
}

/// An image name from a skin ini, which must stay inside the skin folder.
fn safe_relative(name: &str) -> Option<&str> {
    let name = name.trim();
    golideck_core::security::path::safe_relative(Path::new("."), name).map(|_| name)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ini_values() {
        assert_eq!(ini_number(Some(&" 12 ".to_string())), 12.0);
        assert_eq!(ini_number(Some(&"NaN".to_string())), 0.0);
        assert_eq!(ini_number(Some(&"inf".to_string())), 0.0);
        assert_eq!(ini_number(Some(&"x".to_string())), 0.0);
        assert_eq!(safe_relative("bg.png"), Some("bg.png"));
        assert_eq!(safe_relative("..\\..\\x.png"), None);
        assert_eq!(safe_relative("C:\\x.png"), None);
    }
}
