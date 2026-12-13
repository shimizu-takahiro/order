mod text;

use crate::shell::Runtime;
use anyhow::{bail, ensure, Context, Result};
use order_app::submission::PagePreview;
use reqwest::{
    dns::{Addrs, Name, Resolve, Resolving},
    header::{ACCEPT, ACCEPT_ENCODING, CONTENT_ENCODING, CONTENT_TYPE},
    redirect::Policy,
    Client, Url,
};
use std::{
    net::{IpAddr, SocketAddr, ToSocketAddrs},
    sync::{Arc, LazyLock},
    time::Duration,
};
use tauri::{Manager, WebviewWindow};
use tokio::sync::Semaphore;

const TIMEOUT: Duration = Duration::from_secs(10);
const MAX_BODY: usize = 1024 * 1024;
const MAX_URL: usize = 8192;
const MAX_REDIRECTS: usize = 4;

fn public_ip(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(ip) => !matches!(
            ip.octets(),
            [0 | 10 | 127 | 224..=255, ..]
                | [100, 64..=127, ..]
                | [169, 254, ..]
                | [172, 16..=31, ..]
                | [192, 0, 0 | 2, _]
                | [192, 168, ..]
                | [192, 88, 99, _]
                | [198, 18 | 19, ..]
                | [198, 51, 100, _]
                | [203, 0, 113, _]
                | [168, 63, 129, 16] // Azure WireServer
        ),
        IpAddr::V6(ip) => {
            if let Some(mapped) = ip.to_ipv4_mapped() {
                return public_ip(IpAddr::V4(mapped));
            }
            // Global unicast currently occupies 2000::/3. Exclude protocol
            // assignments, documentation, and addresses that embed a 6to4 target.
            let [first, second, ..] = ip.segments();
            (0x2000..=0x3fff).contains(&first)
                && !matches!((first, second), (0x2001, 0..=0x01ff | 0x0db8))
                && !matches!(first, 0x2002 | 0x3ffe)
                && !(first == 0x3fff && second <= 0x0fff)
        }
    }
}

fn public_name(host: &str) -> bool {
    let host = host.trim_end_matches('.');
    host.contains('.')
        && ![".localhost", ".local", ".internal", ".home.arpa", ".onion"]
            .iter()
            .any(|&suffix| host.ends_with(suffix))
}

fn validate_url(url: &Url) -> Result<()> {
    ensure!(url.as_str().len() <= MAX_URL, "Page URL is too long");
    ensure!(url.scheme() == "https", "Page capture requires HTTPS");
    ensure!(
        url.username().is_empty() && url.password().is_none(),
        "Page URLs cannot contain credentials"
    );
    let host = url.host_str().context("Page URL has no host")?;
    let public = match host.trim_matches(['[', ']']).parse::<IpAddr>() {
        Ok(ip) => public_ip(ip),
        Err(_) => public_name(host),
    };
    ensure!(public, "Page capture requires a public host");
    Ok(())
}

fn validate_redirect(url: &Url, previous: usize) -> Result<()> {
    ensure!(previous <= MAX_REDIRECTS, "Too many redirects");
    validate_url(url)
}

fn require_public_addresses(addresses: &[SocketAddr]) -> Result<()> {
    ensure!(
        !addresses.is_empty() && addresses.iter().all(|address| public_ip(address.ip())),
        "Name did not resolve exclusively to public addresses"
    );
    Ok(())
}

struct PublicDns;

impl Resolve for PublicDns {
    fn resolve(&self, name: Name) -> Resolving {
        static LOOKUPS: Semaphore = Semaphore::const_new(2);
        Box::pin(async move {
            if !public_name(name.as_str()) {
                return Err("Page capture requires a public DNS name".into());
            }
            // An absolute DNS name keeps the OS search suffix list out of the
            // lookup. The connector receives only the exact addresses checked here.
            let host = format!("{}.", name.as_str().trim_end_matches('.'));
            let permit = LOOKUPS.try_acquire().context("Page DNS is busy")?;
            let addresses = tauri::async_runtime::spawn_blocking(move || {
                // The OS lookup can finish after the request times out.
                let _permit = permit;
                (host.as_str(), 0)
                    .to_socket_addrs()
                    .map(|addresses| addresses.collect::<Vec<_>>())
            })
            .await??;
            require_public_addresses(&addresses)?;
            Ok(Box::new(addresses.into_iter()) as Addrs)
        })
    }
}

static CLIENT: LazyLock<reqwest::Result<Client>> = LazyLock::new(|| {
    Client::builder()
        .https_only(true)
        .no_proxy()
        .referer(false)
        // A fresh client neither imports browser cookies nor enables a cookie jar.
        .http1_only()
        .pool_max_idle_per_host(0)
        .no_gzip()
        .no_brotli()
        .no_deflate()
        .no_zstd()
        .timeout(TIMEOUT)
        .dns_resolver(Arc::new(PublicDns))
        .redirect(Policy::custom(|attempt| {
            match validate_redirect(attempt.url(), attempt.previous().len()) {
                Ok(()) => attempt.follow(),
                Err(error) => attempt.error(error.to_string()),
            }
        }))
        .build()
});

async fn fetch(url: Url) -> Result<(String, bool, Vec<u8>)> {
    let client = CLIENT
        .as_ref()
        .map_err(|_| anyhow::anyhow!("Could not start page capture"))?;
    let mut response = client
        .get(url)
        .header(ACCEPT, "text/html, application/xhtml+xml, text/plain")
        .header(ACCEPT_ENCODING, "identity")
        .send()
        .await
        .map_err(|_| anyhow::anyhow!("Could not fetch the public HTTPS page"))?;
    ensure!(
        response.status().is_success(),
        "The page returned HTTP {}",
        response.status().as_u16()
    );
    ensure!(
        response
            .headers()
            .get_all(CONTENT_ENCODING)
            .iter()
            .all(|value| value.as_bytes().eq_ignore_ascii_case(b"identity")),
        "The page uses an unsupported content encoding"
    );
    let mime = response
        .headers()
        .get(CONTENT_TYPE)
        .and_then(|value| value.to_str().ok())
        .and_then(|value| value.split(';').next())
        .unwrap_or_default()
        .trim()
        .to_ascii_lowercase();
    let html = match mime.as_str() {
        "text/html" | "application/xhtml+xml" => true,
        "text/plain" => false,
        _ => bail!("The page does not contain HTML or plain text"),
    };
    ensure!(
        response.content_length().unwrap_or(0) <= MAX_BODY as u64,
        "Page exceeds 1 MiB"
    );
    let source = response.url().to_string();
    let mut body = Vec::new();
    while let Some(chunk) = response
        .chunk()
        .await
        .map_err(|_| anyhow::anyhow!("Could not read the page"))?
    {
        ensure!(chunk.len() <= MAX_BODY - body.len(), "Page exceeds 1 MiB");
        body.extend_from_slice(&chunk);
    }
    Ok((source, html, body))
}

fn check_launcher(window: &WebviewWindow, epoch: u64) -> Result<()> {
    ensure!(
        window.label() == "launcher",
        "Page capture is available in the launcher"
    );
    ensure!(
        window
            .state::<Runtime>()
            .read(|_, _, launcher| launcher.active(epoch)),
        "This draft is no longer active"
    );
    Ok(())
}

#[tauri::command]
pub async fn preview_page(
    window: WebviewWindow,
    epoch: u64,
    url: String,
) -> Result<PagePreview, String> {
    static PREVIEWS: Semaphore = Semaphore::const_new(2);
    let preview = async {
        check_launcher(&window, epoch)?;
        ensure!(url.len() <= MAX_URL, "Page URL is too long");
        let url = Url::parse(&url).map_err(|_| anyhow::anyhow!("Enter a valid HTTPS URL"))?;
        validate_url(&url)?;
        let slot = PREVIEWS
            .try_acquire()
            .context("Page capture is busy. Try again shortly.")?;
        let result = tokio::time::timeout(TIMEOUT, async {
            let (source, html, body) = fetch(url).await?;
            tauri::async_runtime::spawn_blocking(move || {
                let _slot = slot;
                let text = text::extract(&body, html)?;
                Ok::<_, anyhow::Error>(PagePreview { source, text })
            })
            .await?
        })
        .await
        .context("Page capture took longer than 10 s")??;
        check_launcher(&window, epoch)?;
        Ok::<_, anyhow::Error>(result)
    };
    preview.await.map_err(|error| error.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_public_https_targets_are_allowed_at_every_hop() {
        for refused in [
            "http://example.com/",
            "https://user:pass@example.com/",
            "https://localhost/",
            "https://app.localhost./",
            "https://host.local/",
            "https://single-label/",
            "https://127.0.0.1/",
            "https://2130706433/",
            "https://0x7f000001/",
            "https://100.100.100.200/",
            "https://169.254.169.254/",
            "https://168.63.129.16/",
            "https://192.0.0.8/",
            "https://192.0.2.8/",
            "https://192.168.1.8/",
            "https://[::ffff:127.0.0.1]/",
            "https://[fd00:ec2::254]/",
            "https://[64:ff9b::7f00:1]/",
            "https://[2002:7f00:1::]/",
            "https://[2001:db8::1]/",
        ] {
            let url = Url::parse(refused).unwrap();
            assert!(validate_url(&url).is_err(), "{refused}");
            assert!(validate_redirect(&url, 1).is_err(), "{refused}");
        }
        for allowed in [
            "https://example.com/",
            "https://1.1.1.1/",
            "https://192.0.78.8/",
            "https://[2606:4700::1111]/",
        ] {
            let url = Url::parse(allowed).unwrap();
            assert!(validate_url(&url).is_ok(), "{allowed}");
            assert!(validate_redirect(&url, MAX_REDIRECTS).is_ok());
            assert!(validate_redirect(&url, MAX_REDIRECTS + 1).is_err());
        }
    }

    #[test]
    fn dns_resolution_rejects_empty_and_mixed_answers() {
        let v4 = "1.1.1.1:0".parse().unwrap();
        let v6 = "[2606:4700::1111]:0".parse().unwrap();
        let local = "[::ffff:10.1.2.3]:0".parse().unwrap();
        assert!(require_public_addresses(&[]).is_err());
        assert!(require_public_addresses(&[v4, v6]).is_ok());
        assert!(require_public_addresses(&[v4, local]).is_err());
    }
}
