//! Fetch explicit public image URLs without giving either webview network access.
use super::storage::library::sniff_safe_image_mime;
use reqwest::{dns, header, redirect, Client, Url};
use std::{net::IpAddr, time::Duration};

const MAX_BYTES: usize = 8 * 1024 * 1024;
const INVALID: &str = "whiteboardImageUrlInvalid";
const DOWNLOAD: &str = "whiteboardImageDownloadFailed";
const UNSUPPORTED: &str = "whiteboardUnsupportedMedia";
const TOO_LARGE: &str = "whiteboardAssetTooLarge";

// Conservative subset of global unicast. Exclude IANA special-purpose ranges,
// transition addresses, and the Azure platform virtual address.
fn public(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v4) => !matches!(
            v4.octets(),
            [0 | 10 | 127 | 224..=255, ..]
                | [100, 64..=127, ..]
                | [168, 63, 129, 16]
                | [169, 254, ..]
                | [172, 16..=31, ..]
                | [192, 0, 0 | 2, _]
                | [192, 88, 99, _]
                | [192, 168, ..]
                | [198, 18 | 19, ..]
                | [198, 51, 100, _]
                | [203, 0, 113, _]
        ),
        IpAddr::V6(v6) => {
            let [first, second, ..] = v6.segments();
            (0x2000..=0x3fff).contains(&first)
                && !matches!(
                    (first, second),
                    (0x2001, 0..=0x1ff | 0xdb8) | (0x2002, _) | (0x3fff, 0..=0xfff)
                )
        }
    }
}

fn target(input: &str) -> Result<Url, &'static str> {
    if input.len() > 8192 {
        return Err(INVALID);
    }
    let url = Url::parse(input).map_err(|_| INVALID)?;
    if !matches!(url.scheme(), "http" | "https")
        || !url.username().is_empty()
        || url.password().is_some()
        || url.port().is_some()
    {
        return Err(INVALID);
    }
    // Literal addresses bypass the HTTP client's DNS resolver.
    if let Some(domain) = url.domain() {
        let domain = domain.trim_end_matches('.');
        if !domain.contains('.')
            || domain.ends_with(".local")
            || domain.ends_with(".localhost")
            || domain.ends_with(".internal")
            || domain.ends_with(".home.arpa")
            || domain.ends_with(".onion")
        {
            return Err(INVALID);
        }
    } else {
        let host = url.host_str().ok_or(INVALID)?.trim_matches(['[', ']']);
        if !host.parse().is_ok_and(public) {
            return Err(INVALID);
        }
    }
    Ok(url)
}

// Validate the exact socket addresses handed to the connector. Never check a
// name and then resolve it a second time, or use the OS DNS search suffix.
struct PublicDns;

impl dns::Resolve for PublicDns {
    fn resolve(&self, name: dns::Name) -> dns::Resolving {
        Box::pin(async move {
            let fqdn = format!("{}.", name.as_str().trim_end_matches('.'));
            let addresses: Vec<_> = tokio::net::lookup_host((fqdn.as_str(), 0)).await?.collect();
            if addresses.is_empty() || addresses.iter().any(|addr| !public(addr.ip())) {
                return Err(INVALID.into());
            }
            Ok(Box::new(addresses.into_iter()) as dns::Addrs)
        })
    }
}

fn append(bytes: &mut Vec<u8>, chunk: &[u8]) -> Result<(), &'static str> {
    if chunk.len() > MAX_BYTES - bytes.len() {
        return Err(TOO_LARGE);
    }
    bytes.extend_from_slice(chunk);
    Ok(())
}

fn check_image(content_type: &str, bytes: &[u8]) -> Result<&'static str, &'static str> {
    let mime = sniff_safe_image_mime(bytes).ok_or(UNSUPPORTED)?;
    let declared = content_type.split(';').next().unwrap_or_default().trim();
    if !declared.eq_ignore_ascii_case(mime) {
        return Err(UNSUPPORTED);
    }
    Ok(mime)
}

pub async fn fetch(input: &str) -> Result<(&'static str, Vec<u8>), &'static str> {
    let url = target(input)?;
    crate::providers::install_crypto();
    let client = Client::builder()
        .user_agent(concat!("LazyWorker/", env!("CARGO_PKG_VERSION"), " (interactive image import)"))
        .dns_resolver(PublicDns)
        .no_proxy()
        .redirect(redirect::Policy::none())
        .timeout(Duration::from_secs(15))
        .build()
        .map_err(|_| DOWNLOAD)?;
    let mut response = client
        .get(url)
        .header(header::ACCEPT, "image/png,image/jpeg,image/webp,image/gif")
        .send()
        .await
        .map_err(|_| DOWNLOAD)?;
    if response.status() != reqwest::StatusCode::OK {
        return Err(DOWNLOAD);
    }
    if response
        .content_length()
        .is_some_and(|len| len > MAX_BYTES as u64)
    {
        return Err(TOO_LARGE);
    }
    let mut bytes = Vec::new();
    while let Some(chunk) = response.chunk().await.map_err(|_| DOWNLOAD)? {
        append(&mut bytes, &chunk)?;
    }
    let declared = response
        .headers()
        .get(header::CONTENT_TYPE)
        .and_then(|value| value.to_str().ok())
        .ok_or(UNSUPPORTED)?;
    Ok((check_image(declared, &bytes)?, bytes))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn accepts_direct_web_urls_and_excludes_local_or_special_destinations() {
        for url in [
            "https://example.com/figure.png?q=1",
            "http://1.1.1.1/x",
            "https://[2606:4700::1111]/",
        ] {
            assert!(target(url).is_ok(), "{url}");
        }
        for url in [
            "file:///etc/hosts",
            "ftp://example.org/image",
            "https://user@example.com/image",
            "https://example.com:8443/image",
            "http://localhost",
            "http://printer.local.",
            "http://127.1",
            "http://2130706433",
            "http://0x7f000001",
            "http://10.1.2.3",
            "http://192.168.0.1",
            "http://172.31.0.1",
            "http://169.254.169.254",
            "http://100.100.100.100",
            "http://[::1]",
            "https://[::ffff:192.168.0.1]",
            "https://[fc00::1]",
            "http://[64:ff9b::a00:1]",
            "http://[2002:a00:1::]",
        ] {
            assert_eq!(target(url), Err(INVALID), "{url}");
        }
    }

    #[test]
    fn checks_real_gif_mime_and_bounds_chunked_bodies() {
        let gif = &std::fs::read(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../docs/images/devices.gif"
        ))
        .unwrap();
        assert_eq!(
            check_image("image/gif; charset=binary", gif),
            Ok("image/gif")
        );
        assert_eq!(check_image("text/html", gif), Err(UNSUPPORTED));
        assert_eq!(check_image("image/png", gif), Err(UNSUPPORTED));
        assert_eq!(check_image("image/gif", b"<svg/>"), Err(UNSUPPORTED));
        let mut bytes = vec![0; MAX_BYTES - gif.len()];
        append(&mut bytes, gif).unwrap();
        assert_eq!(append(&mut bytes, b"x"), Err(TOO_LARGE));
        assert_eq!(bytes.len(), MAX_BYTES);
    }
}
