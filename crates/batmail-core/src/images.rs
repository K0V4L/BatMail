//! Image Download Manager: fetches remote images of an HTML message once the user allows it.
//!
//! The web view never loads anything from the network itself (its content policy forbids it);
//! the images come through here instead, which keeps the request plain: no cookies, no referrer,
//! a generic client name, a size and time limit, only images, and no requests to this computer
//! or the local network (a message must not be able to reach a router or printer page).

use crate::{Error, Result};
use std::io::Read;
use std::net::{IpAddr, ToSocketAddrs};
use std::time::Duration;

/// Largest image fetched (bigger ones stay blocked).
pub const MAX_IMAGE_BYTES: u64 = 5 * 1024 * 1024;
const MAX_REDIRECTS: usize = 5;

#[derive(Debug, Clone, PartialEq)]
pub struct RemoteImage {
    pub content_type: String,
    pub bytes: Vec<u8>,
}

impl RemoteImage {
    /// The image as a `data:` URL, the only kind of image the reader's content policy allows.
    pub fn data_url(&self) -> String {
        use base64::Engine;
        format!(
            "data:{};base64,{}",
            self.content_type,
            base64::engine::general_purpose::STANDARD.encode(&self.bytes)
        )
    }
}

/// Checks a link from a message before it is opened in the browser: http(s) only.
pub fn check_link(url: &str) -> Result<()> {
    let lower = url.trim().to_ascii_lowercase();
    if !(lower.starts_with("https://") || lower.starts_with("http://")) {
        return Err(invalid("otwierane są tylko łącza http i https"));
    }
    if url.chars().any(|c| c.is_control() || c.is_whitespace()) {
        return Err(invalid("niepoprawny adres łącza"));
    }
    Ok(())
}

fn invalid(msg: impl Into<String>) -> Error {
    Error::Invalid(msg.into())
}

/// Scheme, host and port of an http(s) URL; anything else is refused.
fn split_url(url: &str) -> Result<(bool, String, u16)> {
    let lower = url.trim().to_ascii_lowercase();
    let (https, rest) = if let Some(r) = lower.strip_prefix("https://") {
        (true, r)
    } else if let Some(r) = lower.strip_prefix("http://") {
        (false, r)
    } else {
        return Err(invalid("obsługiwane są tylko adresy http i https"));
    };
    let authority = rest.split(['/', '?', '#']).next().unwrap_or("");
    if authority.contains('@') {
        return Err(invalid("adres z nazwą użytkownika jest niedozwolony"));
    }
    let (host, port) = if let Some(v6) = authority.strip_prefix('[') {
        let (h, after) = v6
            .split_once(']')
            .ok_or_else(|| invalid("niepoprawny adres"))?;
        (h.to_string(), after.strip_prefix(':'))
    } else {
        match authority.rsplit_once(':') {
            Some((h, p)) => (h.to_string(), Some(p)),
            None => (authority.to_string(), None),
        }
    };
    let port = match port {
        Some(p) => p.parse().map_err(|_| invalid("niepoprawny port"))?,
        None if https => 443,
        None => 80,
    };
    if host.is_empty() {
        return Err(invalid("brak serwera w adresie"));
    }
    Ok((https, host, port))
}

/// Loopback, private, link-local and similar addresses: this Mac and the local network.
pub fn is_local(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v4) => {
            let o = v4.octets();
            v4.is_loopback()
                || v4.is_private()
                || v4.is_link_local()
                || v4.is_unspecified()
                || v4.is_broadcast()
                || v4.is_multicast()
                || o[0] == 0
                || o[0] >= 240 // reserved
                || (o[0] == 100 && (64..128).contains(&o[1])) // carrier-grade NAT
                || (o[0] == 192 && o[1] == 0 && o[2] == 0) // IETF protocol assignments
                || (o[0] == 198 && (o[1] == 18 || o[1] == 19)) // benchmarking
        }
        IpAddr::V6(v6) => {
            if let Some(v4) = v6.to_ipv4_mapped() {
                return is_local(IpAddr::V4(v4));
            }
            let s = v6.segments();
            // IPv4 addresses carried inside IPv6 (NAT64 64:ff9b::/96, 6to4 2002::/16, and the old
            // IPv4-compatible ::a.b.c.d) reach the same machines as the IPv4 address itself.
            let embedded = |hi: u16, lo: u16| {
                std::net::Ipv4Addr::new((hi >> 8) as u8, hi as u8, (lo >> 8) as u8, lo as u8)
            };
            if s[0] == 0x64 && s[1] == 0xff9b && s[2..6] == [0, 0, 0, 0] {
                return is_local(IpAddr::V4(embedded(s[6], s[7])));
            }
            if s[0] == 0x2002 {
                return is_local(IpAddr::V4(embedded(s[1], s[2])));
            }
            if s[..6] == [0, 0, 0, 0, 0, 0] && !v6.is_loopback() && !v6.is_unspecified() {
                return is_local(IpAddr::V4(embedded(s[6], s[7])));
            }
            v6.is_loopback()
                || v6.is_unspecified()
                || v6.is_multicast()
                || (s[0] & 0xfe00) == 0xfc00 // unique local
                || (s[0] & 0xffc0) == 0xfe80 // link-local
                || (s[0] & 0xffc0) == 0xfec0 // site-local (deprecated, still routed on some LANs)
        }
    }
}

/// Refuses URLs that point at this computer or the local network.
pub fn check_url(url: &str) -> Result<()> {
    let (_, host, port) = split_url(url)?;
    if host == "localhost" || host.ends_with(".localhost") || host.ends_with(".local") {
        return Err(invalid("adres w sieci lokalnej jest zablokowany"));
    }
    if let Ok(ip) = host.parse::<IpAddr>() {
        return if is_local(ip) {
            Err(invalid("adres w sieci lokalnej jest zablokowany"))
        } else {
            Ok(())
        };
    }
    let addrs: Vec<_> = (host.as_str(), port)
        .to_socket_addrs()
        .map_err(|e| invalid(format!("{host}: {e}")))?
        .collect();
    if addrs.is_empty() || addrs.iter().any(|a| is_local(a.ip())) {
        return Err(invalid("adres w sieci lokalnej jest zablokowany"));
    }
    Ok(())
}

/// The type of an image from its first bytes, for servers that send a wrong Content-Type.
pub fn sniff_image(bytes: &[u8]) -> Option<&'static str> {
    if bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
        Some("image/png")
    } else if bytes.starts_with(b"\xff\xd8\xff") {
        Some("image/jpeg")
    } else if bytes.starts_with(b"GIF87a") || bytes.starts_with(b"GIF89a") {
        Some("image/gif")
    } else if bytes.len() > 12 && &bytes[..4] == b"RIFF" && &bytes[8..12] == b"WEBP" {
        Some("image/webp")
    } else if bytes.starts_with(b"BM") {
        Some("image/bmp")
    } else {
        None
    }
}

/// Picks the type to show the image with, or refuses what is not an image.
pub fn image_type(header: &str, bytes: &[u8]) -> Result<String> {
    let declared = header
        .split(';')
        .next()
        .unwrap_or("")
        .trim()
        .to_ascii_lowercase();
    // Only a plain type name: the value ends up inside a data: URL in the message's HTML/CSS.
    let plain = declared.strip_prefix("image/").is_some_and(|sub| {
        !sub.is_empty()
            && sub
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'+' | b'-'))
    });
    if plain {
        return Ok(declared);
    }
    sniff_image(bytes)
        .map(str::to_string)
        .ok_or_else(|| invalid("serwer nie zwrócił obrazka"))
}

/// Resolves a redirect target against the URL it came from.
fn redirect_target(base: &str, location: &str) -> Result<String> {
    let location = location.trim();
    let lower = location.to_ascii_lowercase();
    if lower.starts_with("http://") || lower.starts_with("https://") {
        return Ok(location.to_string());
    }
    if let Some(rest) = location.strip_prefix("//") {
        let scheme = if base.to_ascii_lowercase().starts_with("https:") {
            "https:"
        } else {
            "http:"
        };
        return Ok(format!("{scheme}//{rest}"));
    }
    if location.starts_with('/') {
        let scheme_end = base.find("://").map(|i| i + 3).unwrap_or(0);
        let host_end = base[scheme_end..]
            .find(['/', '?', '#'])
            .map(|i| i + scheme_end)
            .unwrap_or(base.len());
        return Ok(format!("{}{location}", &base[..host_end]));
    }
    Err(invalid("nieobsługiwane przekierowanie"))
}

/// Resolves names like ureq does, then drops every local address. [`check_url`] already looked
/// the name up, but the connection makes its own lookup: without this, a name that answered with
/// a public address the first time could answer with 127.0.0.1 or a router the second time
/// (DNS rebinding). A proxy the system set up is the one local address allowed.
#[derive(Debug, Default)]
struct PublicOnly(ureq::unversioned::resolver::DefaultResolver);

impl ureq::unversioned::resolver::Resolver for PublicOnly {
    fn resolve(
        &self,
        uri: &ureq::http::Uri,
        config: &ureq::config::Config,
        timeout: ureq::unversioned::transport::NextTimeout,
    ) -> std::result::Result<ureq::unversioned::resolver::ResolvedSocketAddrs, ureq::Error> {
        let found = self.0.resolve(uri, config, timeout)?;
        let port = uri.port_u16().unwrap_or(match uri.scheme_str() {
            Some("https") => 443,
            _ => 80,
        });
        let to_proxy = config.proxy().is_some_and(|p| {
            p.port() == port && uri.host().is_some_and(|h| h.eq_ignore_ascii_case(p.host()))
        });
        if to_proxy {
            return Ok(found);
        }
        let mut public = self.empty();
        public.truncate(0);
        for addr in found.iter().filter(|a| !is_local(a.ip())) {
            public.push(*addr);
        }
        if public.is_empty() {
            return Err(ureq::Error::HostNotFound);
        }
        Ok(public)
    }
}

fn agent_config() -> ureq::config::Config {
    #[allow(deprecated)]
    let provider = std::sync::Arc::new(rustls::crypto::ring::default_provider());
    let tls = ureq::tls::TlsConfig::builder()
        .provider(ureq::tls::TlsProvider::Rustls)
        .unversioned_rustls_crypto_provider(provider)
        .root_certs(ureq::tls::RootCerts::WebPki)
        .build();
    ureq::Agent::config_builder()
        .http_status_as_error(false)
        // Every redirect is checked here, so ureq must not follow them on its own.
        .max_redirects(0)
        .timeout_global(Some(Duration::from_secs(20)))
        .user_agent("Mozilla/5.0 (Macintosh)")
        .tls_config(tls)
        .build()
}

fn agent() -> ureq::Agent {
    ureq::Agent::with_parts(
        agent_config(),
        ureq::unversioned::transport::DefaultConnector::default(),
        PublicOnly::default(),
    )
}

/// Downloads one image. Refuses non-images, files over [`MAX_IMAGE_BYTES`] and local addresses.
pub fn fetch_image(url: &str) -> Result<RemoteImage> {
    let agent = agent();
    let mut current = url.trim().to_string();
    for _ in 0..=MAX_REDIRECTS {
        check_url(&current)?;
        let mut resp = agent
            .get(&current)
            .header("Accept", "image/avif,image/webp,image/png,image/*;q=0.8")
            .call()
            .map_err(|e| invalid(format!("{e}")))?;
        let status = resp.status().as_u16();
        if (300..400).contains(&status) {
            let location = resp
                .headers()
                .get("location")
                .and_then(|v| v.to_str().ok())
                .ok_or_else(|| invalid("przekierowanie bez adresu"))?
                .to_string();
            current = redirect_target(&current, &location)?;
            continue;
        }
        if status != 200 {
            return Err(invalid(format!("HTTP {status}")));
        }
        let header = resp
            .headers()
            .get("content-type")
            .and_then(|v| v.to_str().ok())
            .unwrap_or("")
            .to_string();
        let mut bytes = Vec::new();
        resp.body_mut()
            .as_reader()
            .take(MAX_IMAGE_BYTES + 1)
            .read_to_end(&mut bytes)
            .map_err(|e| invalid(format!("{e}")))?;
        if bytes.len() as u64 > MAX_IMAGE_BYTES {
            return Err(invalid("obrazek jest za duży"));
        }
        let content_type = image_type(&header, &bytes)?;
        return Ok(RemoteImage {
            content_type,
            bytes,
        });
    }
    Err(invalid("za dużo przekierowań"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_public_http_urls_are_fetched() {
        for bad in [
            "file:///etc/passwd",
            "javascript:alert(1)",
            "ftp://example.com/a.png",
            "http://localhost/a.png",
            "http://127.0.0.1/a.png",
            "http://192.168.1.1/a.png",
            "http://10.0.0.5:8080/a.png",
            "http://169.254.169.254/latest",
            "http://[::1]/a.png",
            "http://[fe80::1]/a.png",
            "http://user@example.com/a.png",
            "http://printer.local/a.png",
            "http://0.0.0.0/a.png",
        ] {
            assert!(check_url(bad).is_err(), "{bad}");
        }
        assert!(check_url("https://93.184.215.14/logo.png").is_ok());
        assert!(check_url("http://[2606:2800:21f:cb07:6820:80da:af6b:8b2c]/x").is_ok());
    }

    #[test]
    fn redirects_resolve_against_the_original_url() {
        let base = "https://cdn.example.com/a/b.png?x=1";
        assert_eq!(
            redirect_target(base, "/c.png").unwrap(),
            "https://cdn.example.com/c.png"
        );
        assert_eq!(
            redirect_target(base, "//img.example.org/d.png").unwrap(),
            "https://img.example.org/d.png"
        );
        assert_eq!(
            redirect_target(base, "http://e.example/f").unwrap(),
            "http://e.example/f"
        );
        assert!(redirect_target(base, "relative.png").is_err());
    }

    #[test]
    fn data_url_and_links() {
        let img = RemoteImage {
            content_type: "image/gif".into(),
            bytes: b"GIF89a".to_vec(),
        };
        assert_eq!(img.data_url(), "data:image/gif;base64,R0lGODlh");
        assert!(check_link("https://example.com/a?b=c").is_ok());
        assert!(check_link("javascript:alert(1)").is_err());
        assert!(check_link("file:///etc/passwd").is_err());
        assert!(check_link("https://example.com/a b").is_err());
        assert!(check_link("-a https://x").is_err());
    }

    #[test]
    fn accepts_only_images() {
        assert_eq!(image_type("image/png; q=1", b"").unwrap(), "image/png");
        assert_eq!(
            image_type("application/octet-stream", b"GIF89a....").unwrap(),
            "image/gif"
        );
        assert!(image_type("text/html", b"<html>").is_err());
        assert!(image_type("image/", b"").is_err());
        assert!(image_type("image/x</style><b>", b"").is_err());
        assert_eq!(image_type("image/svg+xml", b"").unwrap(), "image/svg+xml");
    }

    /// fetch_image checks every hop itself, so the agent must hand back a redirect unfollowed.
    #[test]
    fn the_agent_does_not_follow_redirects_on_its_own() {
        use std::io::Write;
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let server = std::thread::spawn(move || {
            let (mut s, _) = listener.accept().unwrap();
            let mut buf = [0u8; 1024];
            let _ = std::io::Read::read(&mut s, &mut buf);
            s.write_all(b"HTTP/1.1 302 Found\r\nLocation: http://192.168.1.1/x.png\r\nContent-Length: 0\r\n\r\n")
                .unwrap();
        });
        let permissive: ureq::Agent = agent_config().into();
        let resp = permissive
            .get(&format!("http://127.0.0.1:{port}/a.png"))
            .call()
            .unwrap();
        assert_eq!(resp.status().as_u16(), 302);
        assert_eq!(
            resp.headers().get("location").unwrap().to_str().unwrap(),
            "http://192.168.1.1/x.png"
        );
        server.join().unwrap();
    }

    #[test]
    fn a_local_server_is_never_contacted() {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        listener.set_nonblocking(true).unwrap();
        assert!(fetch_image(&format!("http://127.0.0.1:{port}/pixel.gif")).is_err());
        assert!(listener.accept().is_err(), "no connection may be made");
    }

    /// Even when the name check is passed (a rebinding DNS server answers differently the second
    /// time), the connection itself never goes to a local address.
    #[test]
    fn the_connection_refuses_local_addresses_on_its_own() {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        listener.set_nonblocking(true).unwrap();
        for url in [
            format!("http://127.0.0.1:{port}/pixel.gif"),
            format!("http://localhost:{port}/pixel.gif"),
        ] {
            assert!(agent().get(&url).call().is_err(), "{url}");
        }
        assert!(listener.accept().is_err(), "no connection may be made");
    }

    #[test]
    fn ipv4_hidden_in_ipv6_is_still_local() {
        for ip in [
            "64:ff9b::7f00:1",
            "64:ff9b::c0a8:101",
            "2002:c0a8:101::1",
            "::127.0.0.1",
            "::ffff:10.0.0.1",
            "fec0::1",
            "198.18.0.1",
            "240.0.0.1",
            "192.0.0.8",
        ] {
            assert!(is_local(ip.parse().unwrap()), "{ip}");
        }
        for ip in [
            "64:ff9b::808:808",
            "2002:808:808::1",
            "8.8.8.8",
            "2606:4700::1111",
        ] {
            assert!(!is_local(ip.parse().unwrap()), "{ip}");
        }
    }
}
