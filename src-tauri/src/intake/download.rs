use super::{Attachments, MAX_BYTES};
use anyhow::{ensure, Context, Result};
use order_core::catalog::Attachment;
use std::{io::Read, sync::Arc, time::Duration};
use tauri::{AppHandle, Manager};

/// URL path segments arrive percent-encoded (`%E5%86%99%E7%9C%9F.jpg`).
fn percent_decode(segment: &str) -> String {
    let raw = segment.as_bytes();
    let mut out = Vec::with_capacity(raw.len());
    let mut i = 0;
    while i < raw.len() {
        let hex = |b: u8| (b as char).to_digit(16);
        match (
            raw[i],
            raw.get(i + 1).copied().and_then(hex),
            raw.get(i + 2).copied().and_then(hex),
        ) {
            (b'%', Some(h), Some(l)) => {
                out.push((h * 16 + l) as u8);
                i += 3;
            }
            (b, _, _) => {
                out.push(b);
                i += 1;
            }
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}
/// Link-local addresses, which include cloud instance metadata endpoints
/// (169.254.169.254, fd00:ec2::254). A dropped image never needs them, and a
/// page could otherwise make Order fetch credentials from a cloud dev box.
/// Other private and local addresses stay allowed: the browser has already
/// loaded the image from there (architecture: "Downloading a dropped image URL").
fn metadata_address(ip: std::net::IpAddr) -> bool {
    use std::net::IpAddr;
    match ip {
        IpAddr::V4(a) => a.is_link_local(),
        IpAddr::V6(a) => {
            if let Some(v4) = a.to_ipv4_mapped() {
                return v4.is_link_local();
            }
            let s = a.segments();
            (s[0] & 0xffc0) == 0xfe80 || s == [0xfd00, 0xec2, 0, 0, 0, 0, 0, 0x254]
        }
    }
}
/// Refuse a URL whose host is a literal link-local address.
fn allowed_host(url: &reqwest::Url) -> Result<()> {
    let host = url.host_str().context("Image URL has no host")?;
    if let Ok(ip) = host.trim_matches(['[', ']']).parse::<std::net::IpAddr>() {
        ensure!(
            !metadata_address(ip),
            "Image URL points to a link-local or cloud metadata address"
        );
    }
    Ok(())
}
/// Resolves names for image downloads without link-local answers, so a public
/// name cannot lead to a metadata endpoint either.
struct NoMetadata;
impl reqwest::dns::Resolve for NoMetadata {
    fn resolve(&self, name: reqwest::dns::Name) -> reqwest::dns::Resolving {
        let host = name.as_str().to_owned();
        Box::pin(async move {
            let found: Vec<_> = tokio::net::lookup_host((host.as_str(), 0))
                .await?
                .filter(|a| !metadata_address(a.ip()))
                .collect();
            if found.is_empty() {
                return Err(format!("{host} resolves only to link-local addresses").into());
            }
            Ok(Box::new(found.into_iter()) as reqwest::dns::Addrs)
        })
    }
}
static CLIENT: std::sync::LazyLock<Result<reqwest::blocking::Client, String>> =
    std::sync::LazyLock::new(|| {
        reqwest::blocking::Client::builder()
            // The client timeout stops at the headers; the body has its own deadline.
            .timeout(Duration::from_secs(10))
            .dns_resolver(Arc::new(NoMetadata))
            // A proxy resolves names itself, past the check above.
            .no_proxy()
            .redirect(reqwest::redirect::Policy::custom(|attempt| {
                if attempt.previous().len() >= 5 {
                    return attempt.error("Too many redirects");
                }
                let downgrade = attempt.url().scheme() == "http"
                    && attempt.previous().iter().any(|u| u.scheme() == "https");
                if downgrade {
                    return attempt.error("Redirect from https to http refused");
                }
                if !matches!(attempt.url().scheme(), "http" | "https") {
                    return attempt.error("Redirect to an unsupported scheme");
                }
                if let Err(e) = allowed_host(attempt.url()) {
                    return attempt.error(e.to_string());
                }
                attempt.follow()
            }))
            .build()
            .map_err(|e| e.to_string())
    });
static DOWNLOADS: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
struct Slot;
impl Drop for Slot {
    fn drop(&mut self) {
        DOWNLOADS.fetch_sub(1, std::sync::atomic::Ordering::SeqCst);
    }
}
/// A downloaded file's name, safe to show and to save on Windows.
fn download_name(raw: &str) -> String {
    let cleaned: String = raw
        .chars()
        .map(|c| {
            if c.is_control() || matches!(c, '<' | '>' | ':' | '"' | '/' | '\\' | '|' | '?' | '*') {
                '_'
            } else {
                c
            }
        })
        .take(120)
        .collect();
    let cleaned = cleaned.trim().trim_end_matches(['.', ' ']).to_owned();
    let stem = cleaned
        .split('.')
        .next()
        .unwrap_or("")
        .trim_end()
        .to_ascii_uppercase();
    let device = matches!(
        stem.as_str(),
        "CON" | "PRN" | "AUX" | "NUL" | "CONIN$" | "CONOUT$"
    ) || (stem.len() == 4
        && (stem.starts_with("COM") || stem.starts_with("LPT"))
        && matches!(stem.chars().nth(3), Some('1'..='9' | '¹' | '²' | '³')));
    if cleaned.is_empty() {
        "image".into()
    } else if device {
        format!("_{cleaned}")
    } else {
        cleaned
    }
}
#[tauri::command]
pub async fn attach_url(app: AppHandle, url: String) -> Result<Attachment, String> {
    tauri::async_runtime::spawn_blocking(move || -> Result<Attachment> {
        let url = reqwest::Url::parse(&url)?;
        ensure!(
            matches!(url.scheme(), "http" | "https"),
            "Unsupported image URL"
        );
        // reqwest would turn user:password@ into an Authorization header.
        ensure!(
            url.username().is_empty() && url.password().is_none(),
            "Image URLs with credentials are not downloaded"
        );
        allowed_host(&url)?;
        if DOWNLOADS.fetch_add(1, std::sync::atomic::Ordering::SeqCst) >= 2 {
            DOWNLOADS.fetch_sub(1, std::sync::atomic::Ordering::SeqCst);
            anyhow::bail!("Two images are already downloading; try again shortly");
        }
        let _slot = Slot;
        let deadline = std::time::Instant::now() + Duration::from_secs(10);
        let client = CLIENT.as_ref().map_err(|e| anyhow::anyhow!("{e}"))?;
        let res = client.get(url).send()?.error_for_status()?;
        ensure!(
            res.content_length().unwrap_or(0) <= MAX_BYTES as u64,
            "Download exceeds 20 MiB"
        );
        let name = download_name(
            &res.url()
                .path_segments()
                .and_then(|mut s| s.next_back())
                .map(percent_decode)
                .unwrap_or_default(),
        );
        let mut bytes = vec![];
        let mut body = res.take(MAX_BYTES as u64 + 1);
        let mut chunk = [0u8; 64 * 1024];
        loop {
            ensure!(
                std::time::Instant::now() < deadline,
                "Download took longer than 10 s"
            );
            let n = body.read(&mut chunk)?;
            if n == 0 {
                break;
            }
            bytes.extend_from_slice(&chunk[..n]);
        }
        ensure!(bytes.len() <= MAX_BYTES, "Download exceeds 20 MiB");
        app.state::<Attachments>().bytes(&bytes, name, true)
    })
    .await
    .map_err(|e| e.to_string())?
    .map_err(|e| e.to_string())
}
#[cfg(test)]
mod download_tests {
    use super::*;
    #[test]
    fn metadata_addresses_are_refused_and_lan_stays_allowed() {
        for ip in [
            "169.254.169.254",
            "169.254.0.1",
            "fe80::1",
            "fd00:ec2::254",
            "::ffff:169.254.169.254",
        ] {
            assert!(metadata_address(ip.parse().unwrap()), "{ip}");
        }
        for ip in [
            "192.168.1.10",
            "10.0.0.5",
            "127.0.0.1",
            "93.184.216.34",
            "fd00::1",
        ] {
            assert!(!metadata_address(ip.parse().unwrap()), "{ip}");
        }
        for url in [
            "http://169.254.169.254/latest/meta-data/",
            "http://[fd00:ec2::254]/x.png",
            "http://[fe80::1]/a.png",
        ] {
            assert!(
                allowed_host(&reqwest::Url::parse(url).unwrap()).is_err(),
                "{url}"
            );
        }
        assert!(allowed_host(&reqwest::Url::parse("http://192.168.1.10/a.png").unwrap()).is_ok());
    }
    #[test]
    fn downloaded_names_are_safe_on_windows() {
        assert_eq!(download_name("a\u{7}b:c?.png"), "a_b_c_.png");
        assert_eq!(download_name("CON.png"), "_CON.png");
        assert_eq!(download_name("com1"), "_com1");
        assert_eq!(download_name("photo.png. "), "photo.png");
        assert_eq!(download_name(""), "image");
        assert_eq!(download_name("console.png"), "console.png");
    }
}
