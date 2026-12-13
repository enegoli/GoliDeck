//! Web page items: the page title and the site icon, fetched once from the site itself
//! (no third-party favicon service) and kept in `cache\favicons`, so showing the dock
//! never touches the network.

use std::path::PathBuf;
use std::time::{Duration, Instant, SystemTime};

use windows::Win32::Globalization::{MULTI_BYTE_TO_WIDE_CHAR_FLAGS, MultiByteToWideChar};

use crate::images::ImageLoader;
use golideck_core::fs_util::write_atomic;
use golideck_core::security::url::parse_http_url;
pub use golideck_core::html::host_of;
use golideck_core::html::{
    base_href, charset_in, code_page, head_part, icon_links, manifest_link, page_title,
    sizes_value,
};

/// Retry a site whose icon could not be fetched after this long.
const RETRY_AFTER: Duration = Duration::from_secs(24 * 3600);
const PAGE_LIMIT: usize = 2 << 20;
const ICON_LIMIT: usize = 1 << 20;
const FETCH_TIMEOUT: Duration = Duration::from_secs(8);
const ICON_RESERVE: Duration = Duration::from_secs(2);

/// What was found out about a page.
#[derive(Debug, Clone, Default)]
pub struct PageInfo {
    pub url: String,
    pub title: Option<String>,
    pub icon: Option<PathBuf>,
}

fn cache_dir() -> PathBuf {
    crate::paths::cache_dir().join("favicons")
}

fn cache_file(url: &str, ext: &str) -> Option<PathBuf> {
    Some(cache_dir().join(format!("{}.{ext}", crate::util::safe_file_name(&host_of(url)?))))
}

/// The cached icon of a site, if it was fetched before.
pub fn cached_icon(url: &str) -> Option<PathBuf> {
    cache_file(url, "png").filter(|p| p.is_file())
}

/// True if the icon of a site is neither cached nor recently failed to download.
pub fn needs_fetch(url: &str) -> bool {
    if host_of(url).is_none() || cached_icon(url).is_some() {
        return false;
    }
    match cache_file(url, "none")
        .and_then(|p| std::fs::metadata(p).ok())
        .and_then(|m| m.modified().ok())
    {
        Some(t) => SystemTime::now().duration_since(t).map(|d| d > RETRY_AFTER).unwrap_or(true),
        None => true,
    }
}

/// Removes the cached icon of a site so it is fetched again.
pub fn forget(url: &str) {
    for ext in ["png", "none"] {
        if let Some(p) = cache_file(url, ext) {
            let _ = std::fs::remove_file(p);
        }
    }
}

fn allowed_resource(parent: &str, resource: &str) -> bool {
    match (parse_http_url(parent), parse_http_url(resource)) {
        (Some(page), Some(child)) => !page.secure || child.secure,
        _ => false,
    }
}

/// Page and manifest share an earlier cutoff. Icons can use all unused time,
/// including the reserve, without extending the overall network deadline.
fn fetch_deadlines(start: Instant) -> (Instant, Instant) {
    let deadline = start + FETCH_TIMEOUT;
    (deadline - ICON_RESERVE, deadline)
}

/// Fetches the page title and icon (blocking: call on a worker thread with COM initialized).
pub fn fetch(url: &str, loader: &ImageLoader) -> PageInfo {
    let (metadata_deadline, icon_deadline) = fetch_deadlines(Instant::now());
    let mut info = PageInfo { url: url.to_string(), ..Default::default() };
    let mut candidates: Vec<(i32, String)> = Vec::new();
    let mut page_url = url.to_string();
    match crate::net::get(
        url,
        "text/html,application/xhtml+xml;q=0.9,*/*;q=0.5",
        PAGE_LIMIT,
        metadata_deadline,
    ) {
        Ok(r) if (200..300).contains(&r.status) => {
            page_url = r.final_url.clone();
            if r.content_type.to_ascii_lowercase().contains("html") || r.content_type.is_empty() {
                let text = decode_text(&r.body, &r.content_type);
                let head = head_part(&text);
                info.title = page_title(head);
                let base = base_href(head)
                    .and_then(|b| crate::net::join_url(&page_url, &b))
                    .unwrap_or_else(|| page_url.clone());
                candidates = icon_links(head, &base);
                if let Some(m) = manifest_link(head, &base)
                    && allowed_resource(&page_url, &m)
                {
                    candidates.extend(manifest_icons(&m, metadata_deadline));
                }
            }
        }
        Ok(r) => crate::util::log(&format!("page fetch: HTTP {}", r.status)),
        Err(_) => crate::util::log("page fetch failed"),
    }
    if let Some(fav) = crate::net::join_url(&page_url, "/favicon.ico") {
        candidates.push((20, fav));
    }
    candidates.retain(|(_, src)| allowed_resource(&page_url, src));
    candidates.sort_by_key(|a| std::cmp::Reverse(a.0));
    candidates.dedup_by(|a, b| a.1 == b.1);
    // An abort during decoding must leave the same retry delay as a normal failure.
    let Some(marker) = cache_file(url, "none") else { return info };
    if write_atomic(&marker, b"").is_err() {
        return info;
    }
    for (_, icon_url) in candidates.iter().take(5) {
        if let Some(path) = download_icon(icon_url, url, loader, icon_deadline) {
            info.icon = Some(path);
            break;
        }
    }
    info
}

/// Downloads one icon candidate and stores it as PNG (at most 256 px).
fn download_icon(icon_url: &str, page_url: &str, loader: &ImageLoader, deadline: Instant) -> Option<PathBuf> {
    let r = crate::net::get(icon_url, "image/*,*/*;q=0.5", ICON_LIMIT, deadline).ok()?;
    if !(200..300).contains(&r.status) || r.body.is_empty() {
        return None;
    }
    let ct = r.content_type.to_ascii_lowercase();
    let is_svg = ct.contains("svg") || r.body.windows(4).take(512).any(|w| w == b"<svg");
    let src = if is_svg {
        let text = String::from_utf8_lossy(&r.body);
        loader.from_svg(&text, 256, None).ok()?
    } else {
        loader.load_bytes(&r.body).ok()?
    };
    let (w, h) = ImageLoader::size(&src);
    if w < 8 || h < 8 {
        return None;
    }
    let side = w.max(h).min(256);
    let scaled = loader.scaled(&src, side).ok()?;
    let (sw, sh) = ImageLoader::size(&windows::core::Interface::cast(&scaled).ok()?);
    let mut px = vec![0u8; crate::util::image_bytes(sw, sh)?];
    unsafe { scaled.CopyPixels(std::ptr::null(), sw * 4, &mut px).ok()? };
    let path = cache_file(page_url, "png")?;
    static TMP_SEQ: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
    let seq = TMP_SEQ.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let tmp = path.with_extension(format!("png.{}.{seq}.tmp", std::process::id()));
    if loader.save_png(&tmp.to_string_lossy(), sw, sh, &px).is_err() {
        let _ = std::fs::remove_file(&tmp);
        return None;
    }
    if std::fs::rename(&tmp, &path).is_err() {
        let _ = std::fs::remove_file(&tmp);
        return None;
    }
    if let Some(p) = cache_file(page_url, "none") {
        let _ = std::fs::remove_file(p);
    }
    Some(path)
}

/// Fetches pages one after another on a worker thread; `done` is called for each.
pub fn spawn_fetch(urls: Vec<String>, done: impl Fn(PageInfo) + Send + 'static) {
    if urls.is_empty() {
        return;
    }
    let r = std::thread::Builder::new().name("golideck-web".into()).spawn(move || {
        unsafe {
            let _ = windows::Win32::System::Com::CoInitializeEx(
                None,
                windows::Win32::System::Com::COINIT_MULTITHREADED,
            );
        }
        let Ok(loader) = ImageLoader::new() else { return };
        for url in urls {
            done(fetch(&url, &loader));
        }
    });
    if let Err(e) = r {
        crate::util::log(&format!("web thread: {e}"));
    }
}

/// Decodes a page using the charset from the header or a `<meta>` tag.
fn decode_text(body: &[u8], content_type: &str) -> String {
    if body.starts_with(&[0xEF, 0xBB, 0xBF]) {
        return String::from_utf8_lossy(&body[3..]).into_owned();
    }
    let sniff = String::from_utf8_lossy(&body[..body.len().min(4096)]);
    let cp = charset_in(content_type)
        .or_else(|| {
            let l = sniff.to_ascii_lowercase();
            let i = l.find("<meta")?;
            charset_in(&sniff[i..])
        })
        .and_then(|c| code_page(&c))
        .unwrap_or(65001);
    if cp == 65001 {
        return String::from_utf8_lossy(body).into_owned();
    }
    unsafe {
        let n = MultiByteToWideChar(cp, MULTI_BYTE_TO_WIDE_CHAR_FLAGS(0), body, None);
        if n <= 0 {
            return String::from_utf8_lossy(body).into_owned();
        }
        let mut buf = vec![0u16; n as usize];
        MultiByteToWideChar(cp, MULTI_BYTE_TO_WIDE_CHAR_FLAGS(0), body, Some(&mut buf));
        String::from_utf16_lossy(&buf)
    }
}

/// Icons listed in a web app manifest.
fn manifest_icons(url: &str, deadline: Instant) -> Vec<(i32, String)> {
    let Ok(r) = crate::net::get(
        url,
        "application/manifest+json,application/json,*/*;q=0.5",
        256 * 1024,
        deadline,
    ) else {
        return Vec::new();
    };
    let Some(j) = crate::json::parse(&String::from_utf8_lossy(&r.body)) else {
        return Vec::new();
    };
    j.get("icons")
        .map(|icons| {
            icons
                .as_array()
                .iter()
                .filter_map(|i| {
                    let src = crate::net::join_url(&r.final_url, i.get("src")?.as_str()?)?;
                    if !allowed_resource(&r.final_url, &src) {
                        return None;
                    }
                    let size = i
                        .get("sizes")
                        .and_then(|s| s.as_str())
                        .map(sizes_value)
                        .unwrap_or(0);
                    // Prefer sizes close to 256: huge maskable icons have a lot of padding.
                    Some((if size > 256 { 256 - (size - 256) / 8 } else { size }, src))
                })
                .collect()
        })
        .unwrap_or_default()
}

#[cfg(test)]
mod resource_tests {
    use super::{Duration, Instant, allowed_resource, fetch_deadlines};

    #[test]
    fn slow_metadata_leaves_time_for_icons_within_the_original_deadline() {
        let start = Instant::now();
        let (metadata, icons) = fetch_deadlines(start);
        assert_eq!(icons - start, Duration::from_secs(8));
        assert_eq!(icons - metadata, Duration::from_secs(2));
    }

    #[test]
    fn resources_cannot_downgrade_their_parent() {
        let secure = "https://example.org/";
        let plain = "http://example.org/";
        assert!(!allowed_resource(secure, plain));
        assert!(allowed_resource(secure, secure));
        assert!(allowed_resource(plain, secure));
        assert!(allowed_resource(plain, plain));
    }
}

#[cfg(all(test, feature = "live-os-tests"))]
mod tests {
    use super::*;

    #[test]
    #[ignore = "invokes Win32 MultiByteToWideChar"]
    fn charsets_win32_decode() {
        // "テスト" in Shift_JIS.
        let sjis = [0x83, 0x65, 0x83, 0x58, 0x83, 0x67];
        assert_eq!(decode_text(&sjis, "text/html; charset=shift_jis"), "テスト");
    }
}
