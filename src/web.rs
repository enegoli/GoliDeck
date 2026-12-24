//! Web page items: titles belong to individual URLs, icons are shared by host.
//! Both are fetched from the site itself, never as part of drawing the dock.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant, SystemTime};

use windows::Win32::Globalization::{MULTI_BYTE_TO_WIDE_CHAR_FLAGS, MultiByteToWideChar};
use windows::Win32::System::Com::COINIT_MULTITHREADED;

use crate::config::Item;
use crate::images::ImageLoader;
use crate::net::Response;
use crate::util::ComGuard;
use golideck_core::fs_util::write_atomic;
pub use golideck_core::html::host_of;
use golideck_core::html::{
    MAX_ICON_LINKS, base_href, charset_in, code_page, head_part, icon_links, manifest_link,
    page_title, sizes_value,
};
use golideck_core::security::cmd::hash64;
use golideck_core::security::url::parse_http_url;

/// Failed titles and icons have independent retry windows.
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
    pub manual: bool,
}

fn cache_dir() -> PathBuf {
    crate::paths::cache_dir().join("favicons")
}

fn icon_path(dir: &Path, url: &str) -> Option<PathBuf> {
    Some(dir.join(format!(
        "{}.png",
        crate::util::safe_file_name(&host_of(url)?)
    )))
}

fn title_marker(dir: &Path, url: &str) -> PathBuf {
    // Never put the URL's path or query string in a file name.
    dir.join(format!("title-{:016x}.failed", hash64(url)))
}

/// The cached icon of a site, if it was fetched before.
pub fn cached_icon(url: &str) -> Option<PathBuf> {
    icon_path(&cache_dir(), url).filter(|p| p.is_file())
}

fn recently_failed(marker: &Path) -> bool {
    std::fs::metadata(marker)
        .ok()
        .and_then(|m| m.modified().ok())
        .and_then(|t| SystemTime::now().duration_since(t).ok())
        .is_some_and(|age| age < RETRY_AFTER)
}

pub fn placeholder_title(title: &str, url: &str) -> bool {
    title.trim().is_empty() || title.trim() == url
}

#[derive(Debug)]
pub struct FetchRequest {
    pub url: String,
    title: bool,
    icon: bool,
    manual: bool,
}

impl FetchRequest {
    pub fn manual(url: &str) -> Self {
        Self {
            url: url.trim().to_owned(),
            title: true,
            icon: true,
            manual: true,
        }
    }

    fn check_cache(&mut self, dir: &Path) -> bool {
        let Some(path) = icon_path(dir, &self.url) else {
            return false;
        };
        if !self.manual {
            self.icon =
                self.icon && !path.is_file() && !recently_failed(&path.with_extension("none"));
            self.title = self.title && !recently_failed(&title_marker(dir, &self.url));
        }
        self.title || self.icon
    }
}

/// Combine duplicate items before deciding which parts still need a network request.
pub fn automatic_fetches<'a>(items: impl IntoIterator<Item = &'a Item>) -> Vec<FetchRequest> {
    automatic_fetches_in(items, &cache_dir())
}

fn automatic_fetches_in<'a>(
    items: impl IntoIterator<Item = &'a Item>,
    dir: &Path,
) -> Vec<FetchRequest> {
    let mut requests = BTreeMap::new();
    for item in items {
        let Some(url) = item.web_url() else { continue };
        let request = requests.entry(url).or_insert_with(|| FetchRequest {
            url: url.to_owned(),
            title: false,
            icon: false,
            manual: false,
        });
        request.title |= placeholder_title(&item.title, url);
        request.icon |= item.icon.trim().is_empty();
    }
    requests
        .into_values()
        .filter_map(|mut r| r.check_cache(dir).then_some(r))
        .collect()
}

fn record_title(dir: &Path, url: &str, title: Option<String>) -> Option<String> {
    let marker = title_marker(dir, url);
    // A page that echoes its URL would otherwise trigger another fetch on config save.
    let title = title.filter(|t| !placeholder_title(t, url));
    if title.is_some() {
        let _ = std::fs::remove_file(marker);
    } else {
        let _ = write_atomic(&marker, b"");
    }
    title
}

fn allowed_resource(parent: &str, resource: &str) -> bool {
    match (parse_http_url(parent), parse_http_url(resource)) {
        (Some(page), Some(child)) => !page.secure || child.secure,
        _ => false,
    }
}

/// Reserve time only for a missing icon. Title retries get all eight seconds.
fn fetch_deadlines(start: Instant, reserve_icon: bool) -> (Instant, Instant) {
    let deadline = start + FETCH_TIMEOUT;
    let reserve = if reserve_icon {
        ICON_RESERVE
    } else {
        Duration::ZERO
    };
    (deadline - reserve, deadline)
}

fn get_page(url: &str, deadline: Instant) -> Option<Response> {
    match crate::net::get(
        url,
        "text/html,application/xhtml+xml;q=0.9,*/*;q=0.5",
        PAGE_LIMIT,
        deadline,
    ) {
        Ok(r) if (200..300).contains(&r.status) => return Some(r),
        Ok(r) => crate::util::log(&format!("page fetch: HTTP {}", r.status)),
        Err(_) => crate::util::log("page fetch failed"),
    }
    None
}

/// Fetches the page title and icon (blocking: call on a worker thread with COM initialized).
fn fetch(
    mut request: FetchRequest,
    dir: &Path,
    page: impl FnOnce(&str, Instant) -> Option<Response>,
    mut icon: impl FnMut(&str, &Path, Instant) -> Option<PathBuf>,
) -> PageInfo {
    let mut info = PageInfo {
        url: request.url.clone(),
        manual: request.manual,
        ..Default::default()
    };
    // An earlier URL in the same batch may already have fetched this host's icon.
    let wanted_icon = request.icon;
    let needed = request.check_cache(dir);
    let url = &request.url;
    if wanted_icon && !request.icon {
        info.icon = icon_path(dir, url).filter(|path| path.is_file());
    }
    if !needed {
        return info;
    }
    let Some(path) = icon_path(dir, url) else {
        return info;
    };
    let reserve_icon = request.icon && !(request.manual && path.is_file());
    let (metadata_deadline, icon_deadline) = fetch_deadlines(Instant::now(), reserve_icon);
    let mut candidates: Vec<(i32, String)> = Vec::new();
    let mut page_url = url.to_string();
    if let Some(r) = page(url, metadata_deadline) {
        page_url = r.final_url;
        if r.content_type.to_ascii_lowercase().contains("html") || r.content_type.is_empty() {
            let text = decode_text(&r.body, &r.content_type);
            let head = head_part(&text);
            if request.title {
                info.title = page_title(head);
            }
            if request.icon {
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
    }
    if request.title {
        info.title = record_title(dir, url, info.title);
    }
    if !request.icon {
        return info;
    }
    if let Some(fav) = crate::net::join_url(&page_url, "/favicon.ico") {
        candidates.push((20, fav));
    }
    candidates.retain(|(_, src)| allowed_resource(&page_url, src));
    candidates.sort_by_key(|a| std::cmp::Reverse(a.0));
    candidates.dedup_by(|a, b| a.1 == b.1);
    // An abort during decoding must leave the same retry delay as a normal failure.
    let marker = path.with_extension("none");
    if write_atomic(&marker, b"").is_err() {
        return info;
    }
    for (_, icon_url) in candidates.iter().take(5) {
        if let Some(path) = icon(icon_url, &path, icon_deadline) {
            let _ = std::fs::remove_file(marker);
            info.icon = Some(path);
            break;
        }
    }
    info
}

/// Downloads one icon candidate and stores it as PNG (at most 256 px).
fn download_icon(
    icon_url: &str,
    path: &Path,
    loader: &ImageLoader,
    deadline: Instant,
) -> Option<PathBuf> {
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
    static TMP_SEQ: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
    let seq = TMP_SEQ.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let tmp = path.with_extension(format!("png.{}.{seq}.tmp", std::process::id()));
    if loader
        .save_png(&tmp.to_string_lossy(), sw, sh, &px)
        .is_err()
    {
        let _ = std::fs::remove_file(&tmp);
        return None;
    }
    if std::fs::rename(&tmp, path).is_err() {
        let _ = std::fs::remove_file(&tmp);
        return None;
    }
    Some(path.to_path_buf())
}

/// Fetches pages one after another on a worker thread; `done` is called for each.
pub fn spawn_fetch(requests: Vec<FetchRequest>, done: impl Fn(PageInfo) + Send + 'static) {
    if requests.is_empty() {
        return;
    }
    let r = std::thread::Builder::new()
        .name("golideck-web".into())
        .spawn(move || {
            // Declare the guard before WIC so the loader is released first.
            let com = ComGuard::new(COINIT_MULTITHREADED);
            let dir = cache_dir();
            let loader = com.as_ref().and_then(|_| ImageLoader::new().ok());
            for request in requests {
                done(fetch(request, &dir, get_page, |url, path, deadline| {
                    download_icon(url, path, loader.as_ref()?, deadline)
                }));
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
    if !(200..300).contains(&r.status) {
        return Vec::new();
    }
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
                    Some((
                        if size > 256 {
                            256 - (size - 256) / 8
                        } else {
                            size
                        },
                        src,
                    ))
                })
                .take(MAX_ICON_LINKS)
                .collect()
        })
        .unwrap_or_default()
}

#[cfg(test)]
mod resource_tests {
    use std::fs;

    use super::*;

    fn test_dir(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("golideck-web-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir(&dir).unwrap();
        dir
    }

    #[test]
    fn slow_metadata_leaves_time_for_icons_within_the_original_deadline() {
        let start = Instant::now();
        let (metadata, icons) = fetch_deadlines(start, true);
        assert_eq!(icons - start, Duration::from_secs(8));
        assert_eq!(icons - metadata, Duration::from_secs(2));
        assert_eq!(fetch_deadlines(start, false), (icons, icons));
    }

    #[test]
    fn favicon_success_after_timeout_retries_only_the_title_after_a_day() {
        let dir = test_dir("timeout");
        let url = "https://example.org/slow";
        let mut item = Item::web(url, url);
        let first = automatic_fetches_in([&item], &dir).pop().unwrap();
        let info = fetch(
            first,
            &dir,
            |_, deadline| {
                assert!(deadline <= Instant::now() + Duration::from_secs(6));
                None
            },
            |src, path, _| {
                assert_eq!(src, "https://example.org/favicon.ico");
                fs::write(path, b"cached").unwrap();
                Some(path.to_owned())
            },
        );
        assert!(info.title.is_none());
        let icon = info.icon.unwrap();
        assert!(automatic_fetches_in([&item], &dir).is_empty());

        let marker = title_marker(&dir, url);
        fs::File::options()
            .write(true)
            .open(&marker)
            .unwrap()
            .set_modified(SystemTime::now() - Duration::from_secs(24 * 3600))
            .unwrap();
        let retry = automatic_fetches_in([&item], &dir).pop().unwrap();
        let start = Instant::now();
        let info = fetch(
            retry,
            &dir,
            |url, deadline| {
                assert!(deadline >= start + Duration::from_secs(8));
                Some(Response {
                    status: 200,
                    content_type: "text/html".into(),
                    final_url: url.into(),
                    body: b"<title>Recovered</title><link rel=icon href=/other.png>".to_vec(),
                })
            },
            |_, _, _| panic!("title retry must not download any icons"),
        );
        assert_eq!(info.title.as_deref(), Some("Recovered"));
        assert!(!marker.exists());
        assert_eq!(fs::read(icon).unwrap(), b"cached");
        item.title = info.title.unwrap();
        assert!(automatic_fetches_in([&item], &dir).is_empty());
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn legacy_icon_cache_does_not_block_titles_or_share_title_failures() {
        let dir = test_dir("legacy");
        let a = "https://example.org/page?q=1";
        let b = "https://example.org/page?q=2";
        fs::write(dir.join("example.org.png"), b"cached").unwrap();
        let items = [
            Item::web("", a),
            Item::web(b, b),
            Item::web("My title", "https://example.org/c"),
        ];
        let requests = automatic_fetches_in(&items, &dir);
        assert_eq!(requests.len(), 2);
        assert!(requests.iter().all(|r| r.title && !r.icon));
        assert!(record_title(&dir, a, Some(a.into())).is_none());
        let requests = automatic_fetches_in(&items, &dir);
        assert_eq!(requests.len(), 1);
        assert_eq!(requests[0].url, b);
        let start = Instant::now();
        let info = fetch(
            FetchRequest::manual(a),
            &dir,
            |url, deadline| {
                assert!(deadline >= start + Duration::from_secs(8));
                Some(Response {
                    status: 200,
                    content_type: "text/html".into(),
                    final_url: url.into(),
                    body: b"<title>Manual</title>".to_vec(),
                })
            },
            |_, path, _| {
                fs::write(path, b"refreshed").unwrap();
                Some(path.to_owned())
            },
        );
        assert!(info.manual);
        assert_eq!(info.title.as_deref(), Some("Manual"));
        assert!(!title_marker(&dir, a).exists());
        assert_eq!(fs::read(info.icon.unwrap()).unwrap(), b"refreshed");
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn duplicate_items_merge_needs_and_queued_icons_recheck_the_host_cache() {
        let dir = test_dir("duplicates");
        let url = "https://example.org/a";
        let mut custom_icon = Item::web(" ", url);
        custom_icon.icon = "custom.png".into();
        let custom_title = Item::web("Keep", url);
        let mut requests = automatic_fetches_in([&custom_icon, &custom_title], &dir);
        assert_eq!(requests.len(), 1);
        let request = &mut requests[0];
        assert!(request.title && request.icon);
        fs::write(dir.join("example.org.none"), b"").unwrap();
        assert!(request.check_cache(&dir) && request.title && !request.icon);
        assert!(automatic_fetches_in([&custom_title], &dir).is_empty());
        fs::remove_file(dir.join("example.org.none")).unwrap();
        assert!(!automatic_fetches_in([&custom_icon], &dir)[0].icon);
        fs::remove_dir_all(dir).unwrap();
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
