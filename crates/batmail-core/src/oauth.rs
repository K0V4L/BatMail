//! Google OAuth 2.0 for installed apps: authorization code + PKCE over a loopback redirect.
//!
//! Network access goes through the `HttpPost` trait so the flow is testable without Google.

use crate::{Error, Result};
use base64::Engine;
use sha2::{Digest, Sha256};
use std::io::{BufRead, BufReader, Write};
use std::net::TcpListener;
use std::time::{Duration, Instant};

pub const AUTH_URL: &str = "https://accounts.google.com/o/oauth2/v2/auth";
pub const TOKEN_URL: &str = "https://oauth2.googleapis.com/token";
/// Full IMAP/SMTP access to Gmail (what XOAUTH2 requires) plus the account's address.
pub const SCOPE: &str = "https://mail.google.com/ email";

fn err(msg: impl Into<String>) -> Error {
    Error::Server(msg.into())
}

/// Client credentials entered in the app's settings. Google issues a secret even for desktop
/// clients; it is not confidential there, but the token endpoint still wants it when present.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ClientConfig {
    pub client_id: String,
    pub client_secret: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Tokens {
    pub access_token: String,
    pub refresh_token: Option<String>,
    /// Seconds until the access token expires.
    pub expires_in: u64,
    /// The account address from the ID token or userinfo, when Google returned it.
    pub email: Option<String>,
}

pub trait HttpPost {
    /// POSTs `application/x-www-form-urlencoded` and returns the response body, also for 4xx
    /// (OAuth errors are JSON in the body).
    fn post_form(&self, url: &str, form: &[(&str, &str)]) -> Result<String>;
}

pub struct UreqHttp;

impl HttpPost for UreqHttp {
    fn post_form(&self, url: &str, form: &[(&str, &str)]) -> Result<String> {
        // Same ring provider as the IMAP transport (avoids pulling in aws-lc and its C build).
        #[allow(deprecated)]
        let provider = std::sync::Arc::new(rustls::crypto::ring::default_provider());
        let tls = ureq::tls::TlsConfig::builder()
            .provider(ureq::tls::TlsProvider::Rustls)
            .unversioned_rustls_crypto_provider(provider)
            // Bundled Mozilla roots, as for IMAP (needs ureq's `rustls-webpki-roots` feature;
            // without it ureq panics on the first HTTPS request).
            .root_certs(ureq::tls::RootCerts::WebPki)
            .build();
        let agent: ureq::Agent = ureq::Agent::config_builder()
            .http_status_as_error(false)
            .tls_config(tls)
            .build()
            .into();
        let mut resp = agent
            .post(url)
            .send_form(form.iter().copied())
            .map_err(|e| err(format!("http: {e}")))?;
        resp.body_mut()
            .read_to_string()
            .map_err(|e| err(format!("http: {e}")))
    }
}

pub fn percent_encode(s: &str) -> String {
    let mut out = String::new();
    for b in s.bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'.' | b'_' | b'~') {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

pub fn percent_decode(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = Vec::new();
    let mut i = 0;
    while i < b.len() {
        match b[i] {
            b'+' => out.push(b' '),
            b'%' if i + 2 < b.len() => match u8::from_str_radix(&s[i + 1..i + 3], 16) {
                Ok(v) => {
                    out.push(v);
                    i += 2;
                }
                Err(_) => out.push(b'%'),
            },
            c => out.push(c),
        }
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn random_token(bytes: usize) -> Result<String> {
    let mut buf = vec![0u8; bytes];
    getrandom::fill(&mut buf).map_err(|e| err(format!("random: {e}")))?;
    Ok(base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(buf))
}

pub fn code_challenge(verifier: &str) -> String {
    base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(Sha256::digest(verifier.as_bytes()))
}

/// A started authorization: open `url` in the browser, then call `finish`.
pub struct Authorization {
    pub url: String,
    verifier: String,
    state: String,
    redirect_uri: String,
    listener: TcpListener,
}

pub fn begin(cfg: &ClientConfig, login_hint: Option<&str>) -> Result<Authorization> {
    if cfg.client_id.trim().is_empty() {
        return Err(Error::Invalid(
            "brak identyfikatora klienta OAuth (zakładka Konta)".into(),
        ));
    }
    let listener =
        TcpListener::bind("127.0.0.1:0").map_err(|e| err(format!("loopback listener: {e}")))?;
    let port = listener
        .local_addr()
        .map_err(|e| err(e.to_string()))?
        .port();
    let redirect_uri = format!("http://127.0.0.1:{port}");
    let verifier = random_token(48)?;
    let state = random_token(24)?;
    let mut url = format!(
        "{AUTH_URL}?client_id={}&redirect_uri={}&response_type=code&scope={}&code_challenge={}&code_challenge_method=S256&state={}&access_type=offline&prompt=consent",
        percent_encode(cfg.client_id.trim()),
        percent_encode(&redirect_uri),
        percent_encode(SCOPE),
        code_challenge(&verifier),
        state,
    );
    if let Some(h) = login_hint {
        url.push_str(&format!("&login_hint={}", percent_encode(h)));
    }
    Ok(Authorization {
        url,
        verifier,
        state,
        redirect_uri,
        listener,
    })
}

fn query_param(query: &str, key: &str) -> Option<String> {
    query.split('&').find_map(|kv| {
        let (k, v) = kv.split_once('=')?;
        (k == key).then(|| percent_decode(v))
    })
}

impl Authorization {
    /// Waits (up to `timeout`) for the browser redirect and returns the authorization code.
    pub fn wait_for_code(&self, timeout: Duration) -> Result<String> {
        self.listener
            .set_nonblocking(true)
            .map_err(|e| err(e.to_string()))?;
        let deadline = Instant::now() + timeout;
        loop {
            match self.listener.accept() {
                Ok((mut stream, _)) => {
                    stream.set_nonblocking(false).ok();
                    stream.set_read_timeout(Some(Duration::from_secs(5))).ok();
                    let mut line = String::new();
                    BufReader::new(&stream)
                        .read_line(&mut line)
                        .map_err(|e| err(e.to_string()))?;
                    // "GET /?code=...&state=... HTTP/1.1"
                    let target = line.split_whitespace().nth(1).unwrap_or("");
                    let query = target.split_once('?').map(|x| x.1).unwrap_or("");
                    let result =
                        if query_param(query, "state").as_deref() != Some(self.state.as_str()) {
                            // Favicon requests and stray hits land here too: keep waiting for a valid one.
                            None
                        } else if let Some(e) = query_param(query, "error") {
                            Some(Err(err(format!("Google odrzucił logowanie: {e}"))))
                        } else {
                            query_param(query, "code").map(Ok)
                        };
                    let (status, body) = match &result {
                        Some(Ok(_)) => {
                            ("200 OK", "Zalogowano w StormBOX. Możesz zamknąć tę kartę.")
                        }
                        Some(Err(_)) => ("200 OK", "Logowanie nie powiodło się. Wróć do StormBOX."),
                        None => ("404 Not Found", "Nieprawidłowe żądanie."),
                    };
                    let page = format!(
                        "<!doctype html><meta charset=utf-8><title>StormBOX</title><p>{body}</p>"
                    );
                    let _ = write!(
                        stream,
                        "HTTP/1.1 {status}\r\nContent-Type: text/html; charset=utf-8\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{page}",
                        page.len()
                    );
                    if let Some(r) = result {
                        return r;
                    }
                }
                Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                    if Instant::now() >= deadline {
                        return Err(err("upłynął czas oczekiwania na logowanie w przeglądarce"));
                    }
                    std::thread::sleep(Duration::from_millis(100));
                }
                Err(e) => return Err(err(e.to_string())),
            }
        }
    }

    /// Exchanges the code for tokens.
    pub fn exchange(&self, http: &dyn HttpPost, cfg: &ClientConfig, code: &str) -> Result<Tokens> {
        let mut form = vec![
            ("grant_type", "authorization_code"),
            ("code", code),
            ("client_id", cfg.client_id.trim()),
            ("redirect_uri", self.redirect_uri.as_str()),
            ("code_verifier", self.verifier.as_str()),
        ];
        if let Some(s) = cfg.client_secret.as_deref().filter(|s| !s.is_empty()) {
            form.push(("client_secret", s));
        }
        parse_token_response(&http.post_form(TOKEN_URL, &form)?)
    }
}

/// Gets a fresh access token from a stored refresh token.
pub fn refresh(http: &dyn HttpPost, cfg: &ClientConfig, refresh_token: &str) -> Result<Tokens> {
    let mut form = vec![
        ("grant_type", "refresh_token"),
        ("refresh_token", refresh_token),
        ("client_id", cfg.client_id.trim()),
    ];
    if let Some(s) = cfg.client_secret.as_deref().filter(|s| !s.is_empty()) {
        form.push(("client_secret", s));
    }
    let mut t = parse_token_response(&http.post_form(TOKEN_URL, &form)?)?;
    // Google omits the refresh token on refresh; the caller keeps the one it has.
    if t.refresh_token.is_none() {
        t.refresh_token = Some(refresh_token.to_string());
    }
    Ok(t)
}

fn parse_token_response(body: &str) -> Result<Tokens> {
    let v: serde_json::Value =
        serde_json::from_str(body).map_err(|_| err("nieprawidłowa odpowiedź serwera OAuth"))?;
    if let Some(e) = v.get("error").and_then(|e| e.as_str()) {
        let desc = v
            .get("error_description")
            .and_then(|d| d.as_str())
            .unwrap_or("");
        return Err(err(format!("OAuth: {e} {desc}").trim().to_string()));
    }
    let access = v
        .get("access_token")
        .and_then(|t| t.as_str())
        .ok_or_else(|| err("OAuth: brak access_token"))?;
    Ok(Tokens {
        access_token: access.to_string(),
        refresh_token: v
            .get("refresh_token")
            .and_then(|t| t.as_str())
            .map(String::from),
        expires_in: v.get("expires_in").and_then(|t| t.as_u64()).unwrap_or(3600),
        email: v
            .get("id_token")
            .and_then(|t| t.as_str())
            .and_then(email_from_id_token),
    })
}

/// Reads the `email` claim from an ID token. The token came straight from Google over TLS in the
/// code exchange, so its signature is not re-checked; the address only labels the account.
fn email_from_id_token(jwt: &str) -> Option<String> {
    let payload = jwt.split('.').nth(1)?;
    let bytes = base64::engine::general_purpose::URL_SAFE_NO_PAD
        .decode(payload.trim_end_matches('='))
        .ok()?;
    let v: serde_json::Value = serde_json::from_slice(&bytes).ok()?;
    v.get("email").and_then(|e| e.as_str()).map(String::from)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;
    use std::io::{Read, Write};
    use std::net::TcpStream;

    type Call = (String, Vec<(String, String)>);

    /// Regression: with ureq's `rustls-no-provider` alone, building the TLS config panicked
    /// ("WebPki is disabled") as soon as the TCP connection was open. A local listener that
    /// drops the connection must now give an ordinary error.
    #[test]
    fn ureq_https_has_root_certs() {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let server = std::thread::spawn(move || {
            let _ = listener.accept();
        });
        let r = std::panic::catch_unwind(|| {
            UreqHttp.post_form(&format!("https://127.0.0.1:{port}/token"), &[("a", "b")])
        });
        server.join().unwrap();
        assert!(r.expect("TLS setup must not panic").is_err());
    }

    struct FakeHttp {
        reply: String,
        seen: RefCell<Vec<Call>>,
    }
    impl HttpPost for FakeHttp {
        fn post_form(&self, url: &str, form: &[(&str, &str)]) -> Result<String> {
            self.seen.borrow_mut().push((
                url.into(),
                form.iter()
                    .map(|(k, v)| (k.to_string(), v.to_string()))
                    .collect(),
            ));
            Ok(self.reply.clone())
        }
    }

    fn cfg() -> ClientConfig {
        ClientConfig {
            client_id: "abc.apps.googleusercontent.com".into(),
            client_secret: Some("shh".into()),
        }
    }

    fn hit(url: &str) -> String {
        let (host, path) = url
            .strip_prefix("http://")
            .unwrap()
            .split_once('/')
            .unwrap();
        let mut s = TcpStream::connect(host).unwrap();
        write!(s, "GET /{path} HTTP/1.1\r\nHost: {host}\r\n\r\n").unwrap();
        let mut out = String::new();
        s.read_to_string(&mut out).unwrap();
        out
    }

    #[test]
    fn pkce_challenge_matches_rfc7636_example() {
        assert_eq!(
            code_challenge("dBjftJeZ4CVP-mB92K27uhbUJU1p1r_wW1gFWFOEjXk"),
            "E9Melhoa2OwvFrEMTJguCHaoeK1t8URWbuGJSstw-cM"
        );
    }

    #[test]
    fn percent_roundtrip() {
        let s = "http://127.0.0.1:1234 a&b=ł";
        assert_eq!(percent_decode(&percent_encode(s)), s);
        assert_eq!(percent_decode("a%2Fb+c%"), "a/b c%");
    }

    #[test]
    fn full_flow_with_fake_google() {
        let auth = begin(&cfg(), Some("jan@gmail.com")).unwrap();
        assert!(auth.url.starts_with(AUTH_URL));
        for needle in [
            "code_challenge_method=S256",
            "access_type=offline",
            "login_hint=jan%40gmail.com",
            "scope=https%3A%2F%2Fmail.google.com%2F%20email",
        ] {
            assert!(
                auth.url.contains(needle),
                "{needle} missing in {}",
                auth.url
            );
        }
        let state = query_param(auth.url.split_once('?').unwrap().1, "state").unwrap();
        let base = auth.redirect_uri.clone();

        let t = std::thread::spawn(move || {
            // A stray request with a wrong state must be ignored, then the real one succeeds.
            assert!(hit(&format!("{base}/?code=evil&state=nope")).starts_with("HTTP/1.1 404"));
            assert!(hit(&format!("{base}/?code=4%2Fabc&state={state}")).starts_with("HTTP/1.1 200"));
        });
        let code = auth.wait_for_code(Duration::from_secs(5)).unwrap();
        t.join().unwrap();
        assert_eq!(code, "4/abc");

        let payload =
            base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(r#"{"email":"jan@gmail.com"}"#);
        let http = FakeHttp {
            reply: format!(
                r#"{{"access_token":"at","refresh_token":"rt","expires_in":3599,"id_token":"x.{payload}.y"}}"#
            ),
            seen: RefCell::default(),
        };
        let tokens = auth.exchange(&http, &cfg(), &code).unwrap();
        assert_eq!(tokens.access_token, "at");
        assert_eq!(tokens.refresh_token.as_deref(), Some("rt"));
        assert_eq!(tokens.email.as_deref(), Some("jan@gmail.com"));
        let seen = http.seen.borrow();
        assert_eq!(seen[0].0, TOKEN_URL);
        let get = |k: &str| {
            seen[0]
                .1
                .iter()
                .find(|(a, _)| a == k)
                .map(|(_, v)| v.clone())
        };
        assert_eq!(get("code_verifier"), Some(auth.verifier.clone()));
        assert_eq!(get("client_secret").as_deref(), Some("shh"));
        assert_eq!(get("redirect_uri"), Some(auth.redirect_uri.clone()));
    }

    #[test]
    fn denied_login_and_oauth_errors_are_reported() {
        let auth = begin(&cfg(), None).unwrap();
        let state = query_param(auth.url.split_once('?').unwrap().1, "state").unwrap();
        let base = auth.redirect_uri.clone();
        let t =
            std::thread::spawn(move || hit(&format!("{base}/?error=access_denied&state={state}")));
        let e = auth.wait_for_code(Duration::from_secs(5)).unwrap_err();
        t.join().unwrap();
        assert!(e.to_string().contains("access_denied"), "{e}");

        let http = FakeHttp {
            reply: r#"{"error":"invalid_grant","error_description":"Bad Request"}"#.into(),
            seen: RefCell::default(),
        };
        let e = refresh(&http, &cfg(), "rt").unwrap_err();
        assert!(e.to_string().contains("invalid_grant"), "{e}");
        assert!(begin(
            &ClientConfig {
                client_id: " ".into(),
                client_secret: None
            },
            None
        )
        .is_err());
    }

    #[test]
    fn refresh_keeps_the_stored_refresh_token() {
        let http = FakeHttp {
            reply: r#"{"access_token":"new","expires_in":3600}"#.into(),
            seen: RefCell::default(),
        };
        let t = refresh(&http, &cfg(), "old-rt").unwrap();
        assert_eq!(
            (t.access_token.as_str(), t.refresh_token.as_deref()),
            ("new", Some("old-rt"))
        );
    }

    #[test]
    fn wait_times_out() {
        let auth = begin(&cfg(), None).unwrap();
        assert!(auth.wait_for_code(Duration::from_millis(150)).is_err());
    }
}
