//! Minimal HTTP(S) GET through WinHTTP: system TLS, proxy settings and certificate
//! checks, no extra crates. Only used on worker threads (never on the dock's UI thread).
//!
//! Hardened against SSRF (blocks loopback, RFC1918, link-local, CGNAT, and non-public
//! hosts before connecting and on every redirect hop), credential leaks (disables
//! WinHTTP cookies and automatic NTLM/Negotiate authentication), and header injection.

use std::ffi::c_void;
use std::net::{IpAddr, ToSocketAddrs};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc;
use std::time::{Duration, Instant};

use windows::Win32::Networking::WinHttp::*;
use windows::core::{HSTRING, PCWSTR, w};

pub use golideck_core::security::url::join_url;
use golideck_core::security::url::{
    is_blocked_ip, is_expected_host, validate_header_value, validate_public_http_url,
};

const MAX_REDIRECTS: usize = 5;
const MAX_ACTIVE_REQUESTS: usize = 8;
const DEADLINE_ERROR: &str = "download deadline exceeded";

pub struct Response {
    pub status: u32,
    pub content_type: String,
    /// URL after redirects.
    pub final_url: String,
    pub body: Vec<u8>,
}

/// Closes a WinHTTP handle when dropped.
struct Handle(*mut c_void);

impl Drop for Handle {
    fn drop(&mut self) {
        if !self.0.is_null() {
            unsafe {
                let _ = WinHttpCloseHandle(self.0);
            }
        }
    }
}

/// Reject a mixed answer as a whole, then pin one address from this lookup.
fn public_endpoint(addresses: impl Iterator<Item = IpAddr>) -> Result<IpAddr, String> {
    let mut selected = None;
    for ip in addresses {
        if is_blocked_ip(ip) {
            return Err("blocked non-public address".into());
        }
        selected.get_or_insert(ip);
    }
    selected.ok_or_else(|| "no addresses resolved".into())
}

fn remaining(deadline: Instant) -> Result<Duration, String> {
    let left = deadline.saturating_duration_since(Instant::now());
    if left.is_zero() {
        return Err(DEADLINE_ERROR.into());
    }
    Ok(left)
}

/// Downloads a public HTTP(S) URL with SSRF checks on every redirect hop.
/// Bodies larger than `max_bytes` return an error.
pub fn get(
    url: &str,
    accept: &str,
    max_bytes: usize,
    deadline: Instant,
) -> Result<Response, String> {
    download(url, None, false, accept, max_bytes, deadline)
}

/// Downloads a URL while enforcing that the initial request and every redirect remain on
/// `expected_host` (and optionally HTTPS only).
pub fn get_on_host(
    url: &str,
    expected_host: &str,
    require_https: bool,
    accept: &str,
    max_bytes: usize,
    timeout_ms: i32,
) -> Result<Response, String> {
    download(
        url,
        Some(expected_host),
        require_https,
        accept,
        max_bytes,
        Instant::now() + Duration::from_millis(timeout_ms.max(0) as u64),
    )
}

/// System DNS and synchronous WinHTTP calls can outlive their own timeouts.
/// Bound both the caller's wait and the number of outstanding workers.
fn download(
    url: &str,
    expected_host: Option<&str>,
    require_https: bool,
    accept: &str,
    max_bytes: usize,
    deadline: Instant,
) -> Result<Response, String> {
    static ACTIVE: AtomicUsize = AtomicUsize::new(0);
    struct Slot;
    impl Drop for Slot {
        fn drop(&mut self) {
            ACTIVE.fetch_sub(1, Ordering::Relaxed);
        }
    }
    remaining(deadline)?;
    ACTIVE
        .try_update(Ordering::Relaxed, Ordering::Relaxed, |n| {
            (n < MAX_ACTIVE_REQUESTS).then_some(n + 1)
        })
        .map_err(|_| "too many downloads")?;
    let slot = Slot;
    let (tx, rx) = mpsc::sync_channel(1);
    let url = url.to_owned();
    let accept = accept.to_owned();
    let expected_host = expected_host.map(str::to_owned);
    std::thread::Builder::new()
        .name("golideck-http".into())
        .spawn(move || {
            let _slot = slot;
            let result = get_inner(
                &url,
                expected_host.as_deref(),
                require_https,
                &accept,
                max_bytes,
                deadline,
            );
            let _ = tx.send(result);
        })
        .map_err(|e| e.to_string())?;
    rx.recv_timeout(remaining(deadline)?)
        .map_err(|_| DEADLINE_ERROR)?
}

/// Keep the original HTTP Host, TLS SNI and certificate name. Only DNS
/// resolution uses the validated literal. Do not fall back to a fresh lookup.
fn pin_endpoint(request: &Handle, endpoint: IpAddr) -> Result<(), String> {
    let literal = crate::util::wide(&endpoint.to_string());
    unsafe {
        // The option expects an LPWSTR, but the binding accepts the buffer in bytes.
        let bytes = std::slice::from_raw_parts(
            literal.as_ptr().cast::<u8>(),
            std::mem::size_of_val(literal.as_slice()),
        );
        WinHttpSetOption(
            Some(request.0),
            WINHTTP_OPTION_RESOLUTION_HOSTNAME,
            Some(bytes),
        )
        .map_err(|_| "cannot pin resolved address".to_owned())
    }
}

fn get_inner(
    url: &str,
    expected_host: Option<&str>,
    require_https: bool,
    accept: &str,
    max_bytes: usize,
    deadline: Instant,
) -> Result<Response, String> {
    validate_header_value(accept).map_err(str::to_string)?;

    let mut current_url = url.trim().to_string();
    let mut was_https = false;

    unsafe {
        let agent = w!("GoliDeck/0.1");
        let session = Handle(WinHttpOpen(
            agent,
            WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY,
            PCWSTR::null(),
            PCWSTR::null(),
            0,
        ));
        if session.0.is_null() {
            return Err(format!(
                "WinHttpOpen: {}",
                windows::core::Error::from_thread()
            ));
        }
        let decompress: u32 = WINHTTP_DECOMPRESSION_FLAG_GZIP | WINHTTP_DECOMPRESSION_FLAG_DEFLATE;
        let _ = WinHttpSetOption(
            Some(session.0),
            WINHTTP_OPTION_DECOMPRESSION,
            Some(&decompress.to_le_bytes()),
        );
        // Disable automatic redirects so every hop passes our SSRF and downgrade checks.
        let redirect_policy: u32 = WINHTTP_OPTION_REDIRECT_POLICY_NEVER;
        let _ = WinHttpSetOption(
            Some(session.0),
            WINHTTP_OPTION_REDIRECT_POLICY,
            Some(&redirect_policy.to_le_bytes()),
        );

        for hop in 0..=MAX_REDIRECTS {
            remaining(deadline)?;
            let parsed = validate_public_http_url(&current_url).map_err(str::to_string)?;
            if require_https && !parsed.secure {
                return Err("HTTPS required".into());
            }
            if was_https && !parsed.secure {
                return Err("HTTPS to HTTP redirect blocked".into());
            }
            if let Some(host_req) = expected_host
                && !is_expected_host(&current_url, host_req, require_https)
            {
                return Err(format!("unexpected host: {}", parsed.host));
            }
            was_https = was_https || parsed.secure;

            let bare_host = parsed.host.trim_matches(['[', ']']);
            let addresses = (bare_host, parsed.port)
                .to_socket_addrs()
                .map_err(|_| "DNS failed")?;
            let endpoint = public_endpoint(addresses.map(|addr| addr.ip()))?;
            remaining(deadline)?;
            let connect = Handle(WinHttpConnect(
                session.0,
                &HSTRING::from(bare_host),
                parsed.port,
                0,
            ));
            if connect.0.is_null() {
                return Err(format!(
                    "connect {}: {}",
                    parsed.host,
                    windows::core::Error::from_thread()
                ));
            }
            let flags = if parsed.secure {
                WINHTTP_FLAG_SECURE
            } else {
                WINHTTP_OPEN_REQUEST_FLAGS(0)
            };
            let request = Handle(WinHttpOpenRequest(
                connect.0,
                w!("GET"),
                &HSTRING::from(&parsed.path),
                PCWSTR::null(),
                PCWSTR::null(),
                std::ptr::null(),
                flags,
            ));
            if request.0.is_null() {
                return Err(format!("request: {}", windows::core::Error::from_thread()));
            }
            pin_endpoint(&request, endpoint)?;
            // Never send Windows NTLM/Negotiate credentials or cookies on outbound fetches.
            let disable_features: u32 = WINHTTP_DISABLE_COOKIES
                | WINHTTP_DISABLE_AUTHENTICATION
                | WINHTTP_DISABLE_REDIRECTS;
            WinHttpSetOption(
                Some(request.0),
                WINHTTP_OPTION_DISABLE_FEATURE,
                Some(&disable_features.to_le_bytes()),
            )
            .map_err(|_| "cannot disable automatic request features")?;

            let ms = remaining(deadline)?.as_millis().clamp(1, i32::MAX as u128) as i32;
            WinHttpSetTimeouts(request.0, ms, ms, ms, ms).map_err(|_| "timeout setup failed")?;
            let headers: Vec<u16> = format!("Accept: {accept}\r\nAccept-Language: ja,en;q=0.8\r\n")
                .encode_utf16()
                .collect();
            WinHttpSendRequest(request.0, Some(&headers), None, 0, 0, 0)
                .map_err(|e| format!("send: {e}"))?;
            remaining(deadline)?;
            WinHttpReceiveResponse(request.0, std::ptr::null_mut())
                .map_err(|e| format!("receive: {e}"))?;
            remaining(deadline)?;

            let mut status = 0u32;
            let mut len = 4u32;
            let _ = WinHttpQueryHeaders(
                request.0,
                WINHTTP_QUERY_STATUS_CODE | WINHTTP_QUERY_FLAG_NUMBER,
                PCWSTR::null(),
                Some(&mut status as *mut u32 as *mut c_void),
                &mut len,
                std::ptr::null_mut(),
            );

            if matches!(status, 301 | 302 | 303 | 307 | 308) {
                if hop == MAX_REDIRECTS {
                    return Err("too many redirects".into());
                }
                let loc = query_string(request.0, WINHTTP_QUERY_LOCATION)
                    .ok_or_else(|| "redirect without Location header".to_string())?;
                current_url = join_url(&current_url, loc.trim())
                    .ok_or_else(|| "invalid redirect Location".to_string())?;
                continue;
            }

            let content_type =
                query_string(request.0, WINHTTP_QUERY_CONTENT_TYPE).unwrap_or_default();

            let mut body = Vec::new();
            loop {
                remaining(deadline)?;
                let mut avail = 0u32;
                WinHttpQueryDataAvailable(request.0, &mut avail)
                    .map_err(|e| format!("read: {e}"))?;
                remaining(deadline)?;
                if avail == 0 {
                    break;
                }
                let next_len = body
                    .len()
                    .checked_add(avail as usize)
                    .ok_or_else(|| "response size overflow".to_string())?;
                if next_len > max_bytes {
                    return Err("response too large".into());
                }
                let start = body.len();
                body.resize(next_len, 0);
                let mut read = 0u32;
                WinHttpReadData(
                    request.0,
                    body[start..].as_mut_ptr() as *mut c_void,
                    avail,
                    &mut read,
                )
                .map_err(|e| format!("read: {e}"))?;
                body.truncate(start + read as usize);
                if read == 0 {
                    break;
                }
            }
            return Ok(Response {
                status,
                content_type,
                final_url: current_url,
                body,
            });
        }
        Err("too many redirects".into())
    }
}

unsafe fn query_string(req: *mut c_void, what: u32) -> Option<String> {
    let mut buf = vec![0u16; 1024];
    let mut len = (buf.len() * 2) as u32;
    unsafe {
        WinHttpQueryHeaders(
            req,
            what,
            PCWSTR::null(),
            Some(buf.as_mut_ptr() as *mut c_void),
            &mut len,
            std::ptr::null_mut(),
        )
        .ok()?;
    }
    Some(crate::util::from_wide(
        &buf[..(len as usize / 2).min(buf.len())],
    ))
}

#[cfg(all(test, feature = "live-os-tests"))]
mod winhttp_tests {
    use super::*;

    #[test]
    #[ignore = "uses WinHTTP request handles without sending a request"]
    fn accepts_pinned_endpoint_before_send() {
        unsafe {
            let session = Handle(WinHttpOpen(
                w!("GoliDeck-test"),
                WINHTTP_ACCESS_TYPE_NO_PROXY,
                PCWSTR::null(),
                PCWSTR::null(),
                0,
            ));
            assert!(!session.0.is_null());
            let connect = Handle(WinHttpConnect(session.0, w!("example.org"), 443, 0));
            assert!(!connect.0.is_null());
            let request = Handle(WinHttpOpenRequest(
                connect.0,
                w!("GET"),
                w!("/"),
                PCWSTR::null(),
                PCWSTR::null(),
                std::ptr::null(),
                WINHTTP_FLAG_SECURE,
            ));
            assert!(!request.0.is_null());
            pin_endpoint(&request, IpAddr::from([192, 0, 2, 1])).unwrap();
            WinHttpSetTimeouts(request.0, 1000, 1000, 1000, 1000).unwrap();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pin_only_an_address_from_an_entirely_public_answer() {
        let public = IpAddr::from([8, 8, 8, 8]);
        let private = IpAddr::from([10, 0, 0, 1]);
        assert_eq!(public_endpoint([public].into_iter()), Ok(public));
        assert!(public_endpoint([public, private].into_iter()).is_err());
        assert!(public_endpoint([].into_iter()).is_err());
    }

    #[test]
    fn expired_download_does_not_start_a_request() {
        let expired = Instant::now();
        assert_eq!(
            get("https://example.org", "*/*", 512, expired)
                .err()
                .as_deref(),
            Some(DEADLINE_ERROR)
        );
    }
}
