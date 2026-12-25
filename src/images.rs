//! Loading icons/images through WIC and the Windows shell.
//!
//! Everything is converted to 32bpp premultiplied BGRA.

use windows::Win32::Foundation::{GENERIC_READ, S_OK, SIZE};
use windows::Win32::Graphics::Gdi::{DeleteObject, HPALETTE};
use windows::Win32::Graphics::Imaging::{
    GUID_ContainerFormatPng, GUID_WICPixelFormat32bppPBGRA, IWICBitmap, IWICBitmapSource,
    IWICImagingFactory, WICBitmapCacheOnLoad, WICBitmapDitherTypeNone, WICBitmapEncoderNoCache,
    WICBitmapInterpolationModeHighQualityCubic, WICBitmapPaletteTypeCustom,
    WICBitmapUsePremultipliedAlpha, WICDecodeMetadataCacheOnDemand, WICDecodeMetadataCacheOnLoad, WICRect,
    CLSID_WICImagingFactory,
};
use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, CoCreateInstance};
use windows::Win32::UI::Shell::{
    BHID_SFUIObject, GIL_FORSHELL, GIL_NOTFILENAME, GIL_PERCLASS, IExtractIconW, IShellItem, IShellItemImageFactory,
    SHCreateItemFromParsingName, SHDefExtractIconW, SIIGBF_BIGGERSIZEOK, SIIGBF_ICONONLY,
};
use windows::Win32::UI::WindowsAndMessaging::{DestroyIcon, HICON};
use windows::core::{GUID, HSTRING, Interface, Result};

use crate::config::{Item, ItemKind};

/// Shell parsing name of the Recycle Bin.
pub const RECYCLE_BIN: &str = "::{645FF040-5081-101B-9F08-00AA002F954E}";
/// Default picture of a stack or group: a folder.
pub const STACK_ICON: &str = r"%SystemRoot%\System32\imageres.dll?-3";
/// Fallback picture of a file whose own icon cannot be found.
const GENERIC_FILE: &str = r"%SystemRoot%\System32\shell32.dll?0";
/// Fallback picture of a program.
const GENERIC_PROGRAM: &str = r"%SystemRoot%\System32\imageres.dll?-15";
/// Default picture of a key combination: a screen and a keyboard.
const KEYS_ICON: &str = r"%SystemRoot%\System32\shell32.dll?173";
/// Fallback picture of a web page: a globe.
const GLOBE_ICON: &str = r"%SystemRoot%\System32\shell32.dll?13";

pub(crate) const IMAGE_EXTS: [&str; 8] = ["png", "ico", "jpg", "jpeg", "bmp", "gif", "tif", "tiff"];

fn err(msg: &str) -> windows::core::Error {
    windows::core::Error::new(windows::core::HRESULT(-2147467259), msg)
}

pub struct ImageLoader {
    pub wic: IWICImagingFactory,
}

/// Frames looked at to find the largest picture in a file.
const MAX_FRAMES: u32 = 256;

/// Where the shell finds the icon of an object.
struct IconPlace {
    handler: IExtractIconW,
    file: String,
    index: i32,
    flags: u32,
}

impl IconPlace {
    fn of(parsing_name: &str) -> Option<Self> {
        unsafe {
            let item: IShellItem = SHCreateItemFromParsingName(&HSTRING::from(parsing_name), None).ok()?;
            let handler: IExtractIconW = item.BindToHandler(None, &BHID_SFUIObject).ok()?;
            let mut buf = [0u16; 1024];
            let (mut index, mut flags) = (0i32, 0u32);
            handler.GetIconLocation(GIL_FORSHELL, &mut buf, &mut index, &mut flags).ok()?;
            Some(Self { handler, file: crate::util::from_wide(&buf), index, flags })
        }
    }

    /// The object itself asks for an icon on another computer. An icon that belongs to
    /// the file type was set up on this one and may be anywhere.
    fn remote(&self) -> bool {
        self.flags & GIL_PERCLASS == 0 && remote_icon(&crate::util::expand_env(&self.file))
    }
}

/// `.url` files name their icon as a `file:` address.
fn remote_icon(file: &str) -> bool {
    match file.get(..7) {
        Some(scheme) if scheme.eq_ignore_ascii_case("file://") => match file[7..].strip_prefix('/') {
            Some(path) => path.starts_with(['/', '\\']) || crate::shortcuts::remote_path(path),
            None => true,
        },
        _ => crate::shortcuts::remote_path(file),
    }
}

pub use golideck_core::vector::Rgba;

impl ImageLoader {
    pub fn new() -> Result<Self> {
        let wic = unsafe { CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER)? };
        Ok(Self { wic })
    }

    pub fn with_factory(wic: IWICImagingFactory) -> Self {
        Self { wic }
    }

    /// Image sources tried, in order, for an item that has no explicit icon (or whose
    /// icon cannot be loaded). The last ones are generic fallbacks.
    pub fn default_specs(item: &Item) -> Vec<String> {
        let target = item.target.trim();
        match item.kind {
            ItemKind::RecycleBin => vec![format!("shell:{RECYCLE_BIN}")],
            ItemKind::Settings => vec!["%SystemRoot%\\System32\\imageres.dll?-114".into()],
            ItemKind::Quit => vec!["%SystemRoot%\\System32\\shell32.dll?27".into()],
            ItemKind::Separator | ItemKind::ScrollBoundary => Vec::new(),
            ItemKind::Shortcut if item.web_url().is_some() => Self::web_specs(item),
            ItemKind::Shortcut if item.literal_target => {
                vec![format!("shell-literal:{target}"), GENERIC_FILE.into()]
            }
            // Plain specs resolve relative to the data directory before the
            // shell sees them. A shell: spec would use the process directory.
            ItemKind::Shortcut if target.strip_prefix("shortcuts\\").is_some_and(|name| {
                (name.ends_with(".lnk") || name.ends_with(".url"))
                    && golideck_core::security::path::is_safe_single_name(name)
            }) => vec![target.into(), GENERIC_FILE.into()],
            ItemKind::Shortcut if !target.is_empty() => {
                vec![format!("shell:{target}"), GENERIC_FILE.into()]
            }
            ItemKind::Shortcut => vec![GENERIC_FILE.into()],
            ItemKind::Web => Self::web_specs(item),
            ItemKind::Command => {
                let mut v: Vec<String> = crate::resolve::command_icon(target).into_iter().collect();
                v.push(GENERIC_PROGRAM.into());
                v
            }
            ItemKind::Keys => vec![KEYS_ICON.into(), GENERIC_PROGRAM.into()],
            ItemKind::Widget => vec![crate::widget_icons::spec(&item.widget)],
            ItemKind::Stack => vec![format!("shell:{target}"), STACK_ICON.into()],
            ItemKind::Group => vec![STACK_ICON.into()],
        }
    }

    /// Web page: the cached site icon, else the browser's icon, else a globe.
    fn web_specs(item: &Item) -> Vec<String> {
        let mut v = Vec::new();
        if let Some(url) = item.web_url()
            && let Some(p) = crate::web::cached_icon(url) {
                v.push(p.to_string_lossy().to_string());
            }
        let browser = crate::util::expand_env(item.browser.trim());
        if !browser.is_empty() {
            v.push(format!("shell:{browser}"));
        } else if let Some(spec) = crate::resolve::protocol_icon("https") {
            v.push(spec);
        }
        v.push(GLOBE_ICON.into());
        v
    }

    /// Image sources for an item: its own icon, then the defaults.
    pub fn item_specs(item: &Item, alt: bool) -> Vec<String> {
        let mut specs = Vec::new();
        if alt && !item.icon2.trim().is_empty() {
            specs.push(item.icon2.clone());
        }
        if !item.icon.trim().is_empty() {
            specs.push(item.icon.clone());
        }
        specs.extend(Self::default_specs(item));
        specs
    }

    /// Loads the first image that works. `color` is the color of vector icons from the
    /// icon library ("" = white).
    pub fn load_first(&self, specs: &[String], px: u32, color: &str) -> Option<IWICBitmapSource> {
        for spec in specs {
            match self.load_spec_colored(spec, px, color) {
                Ok(src) => return Some(src),
                Err(e) => crate::util::log(&format!("icon load failed: HRESULT {:#x}", e.code().0)),
            }
        }
        None
    }

    /// `load_spec` with a color for icons from the icon library.
    pub fn load_spec_colored(&self, spec: &str, px: u32, color: &str) -> Result<IWICBitmapSource> {
        let spec = spec.trim();
        if let Some(key) = spec.strip_prefix(crate::widget_icons::PREFIX) {
            // White is what icons have until a color is chosen.
            let color = crate::config::try_parse_color(color).filter(|rgb| *rgb != [255; 3]);
            return self.from_svg(&crate::widget_icons::svg(key, color.is_none()), px, color);
        }
        if let Some(id) = spec.strip_prefix("lib:") {
            let rgb = crate::config::try_parse_color(color).unwrap_or([255, 255, 255]);
            let svg = crate::iconlib::load_svg(id).ok_or_else(|| err("icon not in the cache"))?;
            return self.from_svg(&svg, px, Some(rgb));
        }
        self.load_spec(spec, px)
    }

    /// Rasterizes SVG source text into an image of `px` x `px` (keeping its aspect ratio).
    #[allow(clippy::wrong_self_convention)]
    pub fn from_svg(&self, svg: &str, px: u32, color: Option<[u8; 3]>) -> Result<IWICBitmapSource> {
        let px = px.clamp(16, 1024);
        let img = crate::vector::render_svg(svg, px, color).ok_or_else(|| err("unsupported SVG"))?;
        self.from_rgba(&img)
    }

    /// Wraps premultiplied RGBA pixels as a WIC image (BGRA).
    #[allow(clippy::wrong_self_convention)]
    pub fn from_rgba(&self, img: &Rgba) -> Result<IWICBitmapSource> {
        let mut bgra = img.pixels.clone();
        for p in bgra.as_chunks_mut::<4>().0 {
            p.swap(0, 2);
        }
        unsafe {
            let bmp = self.wic.CreateBitmapFromMemory(img.width, img.height, &GUID_WICPixelFormat32bppPBGRA, img.width * 4, &bgra)?;
            bmp.cast()
        }
    }

    /// Loads an image from a spec:
    /// * `shell:<parsing name>` – icon of a file/folder/shell object
    /// * `file.exe?N`            – icon resource (N >= 0 index, N < 0 resource id)
    /// * `image.png` etc.        – image file
    /// * anything else           – icon of that file via the shell
    pub fn load_spec(&self, spec: &str, px: u32) -> Result<IWICBitmapSource> {
        let spec = spec.trim();
        if let Some(name) = spec.strip_prefix("shell-literal:") {
            return self.load_shell(name, px);
        }
        if crate::resolve::is_apps_folder(spec) {
            let name = crate::util::expand_env(spec);
            return self.load_shell(&name, px);
        }
        if let Some(name) = spec.strip_prefix("shell:") {
            let name = crate::util::expand_env(name.trim());
            return self.load_shell(&name, px);
        }
        let (path_part, index) = match spec.rsplit_once('?') {
            Some((p, i)) => (p, i.trim().parse::<i32>().ok()),
            None => (spec, None),
        };
        let path = crate::paths::resolve(path_part);
        let path_str = path.to_string_lossy().to_string();
        if let Some(i) = index {
            if let Ok(src) = self.load_resource_icon(&path_str, i, px) {
                return Ok(src);
            }
            return self.load_shell(&path_str, px);
        }
        let ext = path.extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default();
        if ext == "svg" {
            let meta = std::fs::metadata(&path).map_err(|e| err(&e.to_string()))?;
            if meta.len() > 2 << 20 {
                return Err(err("SVG file too large"));
            }
            let text = std::fs::read_to_string(&path).map_err(|e| err(&e.to_string()))?;
            return self.from_svg(&text, px.max(64), None);
        }
        if IMAGE_EXTS.contains(&ext.as_str()) {
            self.load_file(&path_str)
        } else {
            self.load_shell(&path_str, px)
        }
    }

    /// Decodes an image held in memory (PNG, ICO, JPEG, GIF, BMP ...), largest frame first.
    pub fn load_bytes(&self, bytes: &[u8]) -> Result<IWICBitmapSource> {
        unsafe {
            let stream = self.wic.CreateStream()?;
            stream.InitializeFromMemory(bytes)?;
            let dec = self.wic.CreateDecoderFromStream(&stream, std::ptr::null(), WICDecodeMetadataCacheOnLoad)?;
            // Decode now: the stream only borrows `bytes`.
            let src = self.decode_best(&dec)?;
            self.wic.CreateBitmapFromSource(&src, WICBitmapCacheOnLoad)?.cast()
        }
    }

    pub fn size(src: &IWICBitmapSource) -> (u32, u32) {
        Self::size_of(src)
    }

    pub fn load_file(&self, path: &str) -> Result<IWICBitmapSource> {
        unsafe {
            let dec = self.wic.CreateDecoderFromFilename(
                &HSTRING::from(path),
                None,
                GENERIC_READ,
                WICDecodeMetadataCacheOnDemand,
            )?;
            self.decode_best(&dec)
        }
    }

    fn decode_best(&self, dec: &windows::Win32::Graphics::Imaging::IWICBitmapDecoder) -> Result<IWICBitmapSource> {
        unsafe {
            let n = dec.GetFrameCount()?.clamp(1, MAX_FRAMES);
            // ICO files contain several sizes: take the largest.
            let mut best = dec.GetFrame(0)?;
            if n > 1 {
                let mut best_area = 0u64;
                for i in 0..n {
                    let f = dec.GetFrame(i)?;
                    let (mut w, mut h) = (0, 0);
                    f.GetSize(&mut w, &mut h)?;
                    let area = w as u64 * h as u64;
                    if area > best_area {
                        best_area = area;
                        best = f;
                    }
                }
            }
            // Limit the original frame: downscaling can itself decode the entire source.
            let src: IWICBitmapSource = best.cast()?;
            let (mut w, mut h) = (0, 0);
            src.GetSize(&mut w, &mut h)?;
            if crate::util::image_bytes(w, h).is_none() {
                return Err(err("invalid source image dimensions"));
            }
            if w.max(h) > 512 {
                let s = 512.0 / w.max(h) as f32;
                let scaler = self.wic.CreateBitmapScaler()?;
                let (nw, nh) = (((w as f32 * s).round() as u32).max(1), ((h as f32 * s).round() as u32).max(1));
                scaler.Initialize(&src, nw, nh, WICBitmapInterpolationModeHighQualityCubic)?;
                return self.to_pbgra(&scaler.cast()?);
            }
            self.to_pbgra(&src)
        }
    }

    pub fn load_resource_icon(&self, path: &str, index: i32, px: u32) -> Result<IWICBitmapSource> {
        unsafe {
            let mut hicon = HICON::default();
            let size = px.clamp(16, 256);
            let hr = SHDefExtractIconW(&HSTRING::from(path), index, 0, Some(&mut hicon), None, size | (16 << 16));
            if hr != S_OK || hicon.is_invalid() {
                return Err(err("icon not found"));
            }
            let bmp = self.wic.CreateBitmapFromHICON(hicon);
            let _ = DestroyIcon(hicon);
            let src = self.to_pbgra(&bmp?.cast()?)?;
            self.trim(src)
        }
    }

    pub fn load_shell(&self, parsing_name: &str, px: u32) -> Result<IWICBitmapSource> {
        if crate::shortcuts::remote_path(parsing_name) {
            return Err(err("remote shell icon"));
        }
        let canonical = crate::resolve::apps_folder_target(parsing_name);
        let parsing_name = canonical.as_deref().unwrap_or(parsing_name);
        // A .lnk shortcut: the icon it sets (or its target's), at full resolution.
        if parsing_name.to_ascii_lowercase().ends_with(".lnk")
            && let Some((path, index)) = crate::resolve::shortcut_icon(parsing_name) {
                if crate::shortcuts::remote_path(&path) {
                    return Err(err("remote shortcut icon"));
                }
                let src = match index {
                    Some(i) if !path.to_ascii_lowercase().ends_with(".lnk") => self.load_resource_icon(&path, i, px.max(64)),
                    _ if !path.to_ascii_lowercase().ends_with(".lnk") => self.load_shell(&path, px),
                    _ => Err(err("shortcut to a shortcut")),
                };
                if let Ok(src) = src {
                    return Ok(src);
                }
            }
        // An icon on a share would hand that computer this user's sign-in. Windows refuses
        // most of them by default, but not in every version.
        let place = if crate::resolve::is_apps_folder(parsing_name) { None } else { IconPlace::of(parsing_name) };
        if place.as_ref().is_some_and(IconPlace::remote) {
            return Err(err("remote shell icon"));
        }
        // Large icons are extracted from where they live: the shell's image factory
        // would put every icon larger than 48 px into the per-process "jumbo" image
        // list (256 x 256 each), which is never freed. Apps of the Applications folder
        // (Store / MSIX apps) have no icon file: their pictures come from the package,
        // and only the image factory gives them at full size.
        if px > 48
            && let Some(src) = place.and_then(|p| self.load_shell_direct(&p, parsing_name)) {
                return Ok(src);
            }
        unsafe {
            let factory: IShellItemImageFactory = SHCreateItemFromParsingName(&HSTRING::from(parsing_name), None)?;
            let size = px.clamp(16, 256) as i32;
            let size = if size > 48 { 256 } else { size };
            let hbmp = factory
                .GetImage(SIZE { cx: size, cy: size }, SIIGBF_ICONONLY | SIIGBF_BIGGERSIZEOK)
                .or_else(|_| factory.GetImage(SIZE { cx: size, cy: size }, SIIGBF_BIGGERSIZEOK))?;
            let bmp = self.wic.CreateBitmapFromHBITMAP(hbmp, HPALETTE::default(), WICBitmapUsePremultipliedAlpha);
            let _ = DeleteObject(hbmp.into());
            let src = self.to_pbgra(&bmp?.cast()?)?;
            self.trim(src)
        }
    }

    /// The 256 px icon of a shell object, through its icon handler (`IExtractIcon`).
    fn load_shell_direct(&self, place: &IconPlace, parsing_name: &str) -> Option<IWICBitmapSource> {
        if place.flags & GIL_NOTFILENAME == 0 && !place.file.is_empty() {
            return self.load_resource_icon(&crate::util::expand_env(&place.file), place.index, 256).ok();
        }
        unsafe {
            // The handler makes the icon itself.
            let mut hicon = HICON::default();
            let file = HSTRING::from(&place.file);
            let extracted = place.handler.Extract(&file, place.index as u32, Some(&mut hicon), None, 256 | (16 << 16));
            if extracted.is_err() || hicon.is_invalid() {
                // The handler of programs gives up when the largest icon is 48 px or less.
                // The image factory would put that icon in the middle of a framed picture.
                let program = parsing_name.to_ascii_lowercase().ends_with(".exe");
                return if program { self.load_resource_icon(parsing_name, 0, 256).ok() } else { None };
            }
            let bmp = self.wic.CreateBitmapFromHICON(hicon);
            let _ = DestroyIcon(hicon);
            let src = self.to_pbgra(&bmp.ok()?.cast().ok()?).ok()?;
            self.trim(src).ok()
        }
    }

    fn to_pbgra(&self, src: &IWICBitmapSource) -> Result<IWICBitmapSource> {
        unsafe {
            if src.GetPixelFormat()? == GUID_WICPixelFormat32bppPBGRA {
                return Ok(src.clone());
            }
            let conv = self.wic.CreateFormatConverter()?;
            conv.Initialize(
                src,
                &GUID_WICPixelFormat32bppPBGRA,
                WICBitmapDitherTypeNone,
                None,
                0.0,
                WICBitmapPaletteTypeCustom,
            )?;
            conv.cast()
        }
    }

    fn size_of(src: &IWICBitmapSource) -> (u32, u32) {
        let (mut w, mut h) = (0, 0);
        let _ = unsafe { src.GetSize(&mut w, &mut h) };
        (w, h)
    }

    fn copy_pixels(src: &IWICBitmapSource) -> Result<(u32, u32, Vec<u8>)> {
        let (w, h) = Self::size_of(src);
        let Some(len) = crate::util::image_bytes(w, h) else {
            return Err(windows::core::Error::new(windows::core::HRESULT(-2147024809), "image too large"));
        };
        let mut buf = vec![0u8; len];
        unsafe { src.CopyPixels(std::ptr::null(), w * 4, &mut buf)? };
        Ok((w, h, buf))
    }

    /// Shell icons for programs without large icons come back as a small icon centered in a
    /// big transparent frame. Crop such frames so the icon fills the dock slot.
    fn trim(&self, src: IWICBitmapSource) -> Result<IWICBitmapSource> {
        let (w, h, px) = Self::copy_pixels(&src)?;
        if w < 16 || h < 16 {
            return Ok(src);
        }
        let (mut x0, mut y0, mut x1, mut y1) = (w, h, 0u32, 0u32);
        for y in 0..h {
            for x in 0..w {
                if px[((y * w + x) * 4 + 3) as usize] > 8 {
                    x0 = x0.min(x);
                    y0 = y0.min(y);
                    x1 = x1.max(x + 1);
                    y1 = y1.max(y + 1);
                }
            }
        }
        if x1 <= x0 || y1 <= y0 {
            return Ok(src);
        }
        let bw = x1 - x0;
        let bh = y1 - y0;
        if bw as f32 > w as f32 * 0.6 || bh as f32 > h as f32 * 0.6 {
            return Ok(src);
        }
        // Square crop around the content with a small margin.
        let side = (bw.max(bh) as f32 * 1.06).ceil() as u32;
        let side = side.min(w).min(h);
        let cx = (x0 + x1) / 2;
        let cy = (y0 + y1) / 2;
        let left = cx.saturating_sub(side / 2).min(w - side);
        let top = cy.saturating_sub(side / 2).min(h - side);
        unsafe {
            let bmp = self.wic.CreateBitmapFromMemory(w, h, &GUID_WICPixelFormat32bppPBGRA, w * 4, &px)?;
            let cropped = self.wic.CreateBitmapFromSourceRect(&bmp, left, top, side, side)?;
            cropped.cast()
        }
    }

    /// Scales an image to fit into `px` x `px` (keeping the aspect ratio) and materializes it.
    pub fn scaled(&self, src: &IWICBitmapSource, px: u32) -> Result<IWICBitmap> {
        let (w, h) = Self::size_of(src);
        let px = px.max(1);
        let s = px as f32 / w.max(h).max(1) as f32;
        let nw = ((w as f32 * s).round() as u32).max(1);
        let nh = ((h as f32 * s).round() as u32).max(1);
        unsafe {
            if nw == w && nh == h {
                return self.wic.CreateBitmapFromSource(src, WICBitmapCacheOnLoad);
            }
            let scaler = self.wic.CreateBitmapScaler()?;
            scaler.Initialize(src, nw, nh, WICBitmapInterpolationModeHighQualityCubic)?;
            self.wic.CreateBitmapFromSource(&scaler, WICBitmapCacheOnLoad)
        }
    }

    /// Saves premultiplied BGRA pixels as PNG (used by the render self-test).
    pub fn save_png(&self, path: &str, w: u32, h: u32, bgra: &[u8]) -> Result<()> {
        unsafe {
            let bmp = self.wic.CreateBitmapFromMemory(w, h, &GUID_WICPixelFormat32bppPBGRA, w * 4, bgra)?;
            let stream = self.wic.CreateStream()?;
            stream.InitializeFromFilename(&HSTRING::from(path), GENERIC_READ.0 | 0x40000000)?;
            let enc = self.wic.CreateEncoder(&GUID_ContainerFormatPng, std::ptr::null())?;
            enc.Initialize(&stream, WICBitmapEncoderNoCache)?;
            let mut frame = None;
            let mut bag = None;
            enc.CreateNewFrame(&mut frame, &mut bag)?;
            let frame = frame.unwrap();
            frame.Initialize(bag.as_ref())?;
            frame.SetSize(w, h)?;
            let mut fmt: GUID = windows::Win32::Graphics::Imaging::GUID_WICPixelFormat32bppBGRA;
            frame.SetPixelFormat(&mut fmt)?;
            let rect = WICRect { X: 0, Y: 0, Width: w as i32, Height: h as i32 };
            // Convert to straight alpha for the file.
            let conv = self.wic.CreateFormatConverter()?;
            conv.Initialize(&bmp, &fmt, WICBitmapDitherTypeNone, None, 0.0, WICBitmapPaletteTypeCustom)?;
            frame.WriteSource(&conv, &rect)?;
            frame.Commit()?;
            enc.Commit()?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod location_tests {
    use super::remote_icon;

    #[test]
    fn recognizes_icons_on_other_computers() {
        for file in [
            r"\\server\share\a.ico",
            r"\\?\UNC\server\share\a.ico",
            "//server/share/a.ico",
            "file://server/share/a.ico",
            "FILE://server/share/a.ico",
            "file:////server/share/a.ico",
            r"file:///\server\share\a.ico",
        ] {
            assert!(remote_icon(file), "{file}");
        }
        for file in ["", "%1", "あ", "shell32.dll", "https://example.com/a.ico"] {
            assert!(!remote_icon(file), "{file}");
        }
    }
}

#[cfg(all(test, feature = "live-os-tests"))]
mod tests {
    use super::*;
    use golideck_core::security::cmd::MAX_IMAGE_SIDE;
    use windows::Win32::System::Com::{COINIT_APARTMENTTHREADED, CoInitializeEx, CoUninitialize};

    #[test]
    #[ignore = "requires Windows COM/WIC"]
    fn checks_source_dimensions_before_downscaling() {
        // A single row or column of 32-bit BMP pixels keeps the fixture small.
        let bmp = |w: u32, h: u32| {
            let len = 54 + w * h * 4;
            let mut bytes = vec![0u8; len as usize];
            bytes[..2].copy_from_slice(b"BM");
            bytes[2..6].copy_from_slice(&len.to_le_bytes());
            bytes[10] = 54;
            bytes[14] = 40;
            bytes[18..22].copy_from_slice(&w.to_le_bytes());
            bytes[22..26].copy_from_slice(&h.to_le_bytes());
            bytes[26] = 1;
            bytes[28] = 32;
            bytes
        };
        unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED).ok().unwrap() };
        {
            let loader = ImageLoader::new().expect("WIC factory");
            let src = loader.load_bytes(&bmp(MAX_IMAGE_SIDE, 1)).unwrap();
            assert_eq!(ImageLoader::size(&src), (512, 1));
            for (w, h) in [(MAX_IMAGE_SIDE + 1, 1), (1, MAX_IMAGE_SIDE + 1)] {
                let error = loader.load_bytes(&bmp(w, h)).unwrap_err();
                assert_eq!(error.message(), "invalid source image dimensions");
            }
        }
        unsafe { CoUninitialize() };
    }

    /// Reads only where the icon is said to be. Nothing connects to the share.
    #[test]
    #[ignore = "reads temporary Windows Shell links without opening them"]
    fn an_icon_on_a_share_is_never_requested() {
        let dir = std::env::temp_dir().join(format!("golideck-remote-icon-{}", std::process::id()));
        std::fs::create_dir(&dir).unwrap();
        let link = |name: &str, icon: &str| {
            let path = dir.join(name);
            let text = format!("[InternetShortcut]\r\nURL=steam://run/1\r\nIconFile={icon}\r\nIconIndex=0\r\n");
            std::fs::write(&path, text).unwrap();
            path.to_string_lossy().to_string()
        };
        let remote = link("remote.url", r"\\127.0.0.1\golideck-missing$\a.ico");
        let local = link("local.url", &crate::util::expand_env(r"%SystemRoot%\System32\shell32.dll"));
        unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED).ok().unwrap() };
        {
            let loader = ImageLoader::new().expect("WIC factory");
            for px in [32, 96] {
                let error = loader.load_shell(&remote, px).unwrap_err();
                assert_eq!(error.message(), "remote shell icon", "{px} px");
                assert!(loader.load_shell(&local, px).is_ok(), "{px} px");
            }
        }
        unsafe { CoUninitialize() };
        std::fs::remove_dir_all(dir).unwrap();
    }

    /// The width of the solid part of a picture as a share of the whole, and the share of
    /// the pixels along its edges that are faint (the frame the shell draws).
    fn solid_width_and_frame(src: &IWICBitmapSource) -> (f32, f32) {
        let (w, h, px) = ImageLoader::copy_pixels(src).unwrap();
        let alpha = |x: u32, y: u32| px[((y * w + x) * 4 + 3) as usize];
        let solid = |x: &u32| (0..h).any(|y| alpha(*x, y) > 200);
        let left = (0..w).find(solid).unwrap_or(0);
        let right = (0..w).rev().find(solid).map_or(0, |x| x + 1);
        let edge: Vec<u8> = (0..h)
            .flat_map(|y| (0..w).map(move |x| (x, y)))
            .filter(|&(x, y)| x == 0 || y == 0 || x + 1 == w || y + 1 == h)
            .map(|(x, y)| alpha(x, y))
            .collect();
        let faint = edge.iter().filter(|a| (9..=120).contains(*a)).count();
        (right.saturating_sub(left) as f32 / w as f32, faint as f32 / edge.len() as f32)
    }

    /// dxdiag has no icon larger than 48 px. The shell's image factory centers such an icon
    /// in a 256 px picture and draws a faint frame around it.
    #[test]
    #[ignore = "reads the icon of a Windows program without starting it"]
    fn a_program_with_only_small_icons_fills_its_slot() {
        unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED).ok().unwrap() };
        {
            let loader = ImageLoader::new().expect("WIC factory");
            let exe = crate::util::expand_env(r"%SystemRoot%\System32\dxdiag.exe");
            for px in [49, 96, 256] {
                let src = loader.load_shell(&exe, px).unwrap();
                let (solid, frame) = solid_width_and_frame(&src);
                println!("{px} px: {:?}, solid {solid:.2}, frame {frame:.2}", ImageLoader::size(&src));
                assert!(solid > 0.7, "{px} px: the icon covers only {solid:.2} of the slot");
                assert!(frame < 0.5, "{px} px: there is a frame around the icon");
            }
            // A program without any icon still gets the generic one.
            let exe = crate::util::expand_env(r"%SystemRoot%\System32\where.exe");
            let (solid, _) = solid_width_and_frame(&loader.load_shell(&exe, 96).unwrap());
            assert!(solid > 0.7, "the generic icon covers only {solid:.2} of the slot");
        }
        unsafe { CoUninitialize() };
    }

    #[test]
    #[ignore = "requires live Windows Shell AppsFolder and COM/WIC"]
    fn loads_apps_folder_icon() {
        unsafe {
            let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        }
        let loader = ImageLoader::new().expect("WIC factory");
        let target = "shell:AppsFolder\\windows.immersivecontrolpanel_cw5n1h2txyewy!microsoft.windows.immersivecontrolpanel";
        let direct = loader.load_spec(target, 96).expect("direct shell:AppsFolder icon");
        let (w1, h1) = ImageLoader::size(&direct);
        assert!(w1 > 0 && h1 > 0);

        let wrapped = loader.load_spec(&format!("shell:{target}"), 96).expect("wrapped shell:shell:AppsFolder icon");
        let (w2, h2) = ImageLoader::size(&wrapped);
        assert!(w2 > 0 && h2 > 0);
        unsafe {
            CoUninitialize();
        }
    }
}
