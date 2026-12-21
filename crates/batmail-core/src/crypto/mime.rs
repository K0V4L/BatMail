//! The bits of MIME that signing and encryption need byte-exactly (RFC 1847, 3156, 8551).
//!
//! `mail-parser` decodes content, but a signature covers the part exactly as it was sent, so
//! the signed part is cut out of the raw bytes here.

use std::collections::HashMap;

/// Splits an entity into its header block and body (the empty line belongs to neither).
pub fn split(raw: &[u8]) -> (&[u8], &[u8]) {
    if raw.starts_with(b"\r\n") {
        return (&[], &raw[2..]);
    }
    if raw.starts_with(b"\n") {
        return (&[], &raw[1..]);
    }
    let mut i = 0;
    while i < raw.len() {
        if raw[i] == b'\n' {
            let rest = &raw[i + 1..];
            if rest.starts_with(b"\r\n") {
                return (&raw[..i + 1], &rest[2..]);
            }
            if rest.starts_with(b"\n") {
                return (&raw[..i + 1], &rest[1..]);
            }
        }
        i += 1;
    }
    (raw, &[])
}

/// Header fields in order, unfolded, as (lower-case name, value).
pub fn fields(header: &[u8]) -> Vec<(String, String)> {
    let text = String::from_utf8_lossy(header);
    let mut out: Vec<(String, String)> = Vec::new();
    for line in text.split('\n') {
        let line = line.strip_suffix('\r').unwrap_or(line);
        if line.starts_with([' ', '\t']) {
            if let Some(last) = out.last_mut() {
                last.1.push(' ');
                last.1.push_str(line.trim());
            }
        } else if let Some((name, value)) = line.split_once(':') {
            out.push((name.trim().to_ascii_lowercase(), value.trim().to_string()));
        }
    }
    out
}

pub fn header_value(header: &[u8], name: &str) -> Option<String> {
    fields(header)
        .into_iter()
        .find(|(n, _)| n == name)
        .map(|(_, v)| v)
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ContentType {
    /// Lower-case `type/subtype`.
    pub mime: String,
    /// Parameters with lower-case names.
    pub params: HashMap<String, String>,
}

impl ContentType {
    pub fn param(&self, name: &str) -> Option<&str> {
        self.params.get(name).map(String::as_str)
    }
}

pub fn parse_content_type(value: &str) -> ContentType {
    let mut parts = split_params(value).into_iter();
    let mime = parts.next().unwrap_or_default().trim().to_ascii_lowercase();
    let params = parts
        .filter_map(|p| {
            let (k, v) = p.split_once('=')?;
            let v = v.trim();
            let v = v
                .strip_prefix('"')
                .and_then(|v| v.strip_suffix('"'))
                .map(|v| v.replace("\\\"", "\"").replace("\\\\", "\\"))
                .unwrap_or_else(|| v.to_string());
            Some((k.trim().to_ascii_lowercase(), v))
        })
        .collect();
    ContentType {
        mime: if mime.contains('/') {
            mime
        } else {
            "text/plain".into()
        },
        params,
    }
}

/// Splits on `;` outside quotes.
fn split_params(value: &str) -> Vec<String> {
    let mut out = vec![String::new()];
    let mut quoted = false;
    let mut escaped = false;
    for c in value.chars() {
        if escaped {
            escaped = false;
        } else if c == '\\' && quoted {
            escaped = true;
        } else if c == '"' {
            quoted = !quoted;
        } else if c == ';' && !quoted {
            out.push(String::new());
            continue;
        }
        out.last_mut().unwrap().push(c);
    }
    out
}

pub fn content_type(header: &[u8]) -> ContentType {
    header_value(header, "content-type")
        .map(|v| parse_content_type(&v))
        .unwrap_or_else(|| parse_content_type("text/plain"))
}

/// Body parts of a multipart body, each exactly as transmitted. The line break before a
/// delimiter belongs to the delimiter (RFC 2046 § 5.1.1), so it is not part of the content.
pub fn parts<'a>(body: &'a [u8], boundary: &str) -> Vec<&'a [u8]> {
    let delimiter = format!("--{boundary}");
    let delimiter = delimiter.as_bytes();
    let mut out = Vec::new();
    // Start of the current part's content and whether we are past the first delimiter.
    let mut start: Option<usize> = None;
    let mut line_start = 0;
    while line_start <= body.len() {
        let line_end = body[line_start..]
            .iter()
            .position(|&b| b == b'\n')
            .map(|p| line_start + p)
            .unwrap_or(body.len());
        let line = &body[line_start..line_end];
        let line = line.strip_suffix(b"\r").unwrap_or(line);
        if let Some(rest) = line.strip_prefix(delimiter) {
            let rest = trim_ascii_end(rest);
            let closing = rest == b"--";
            if rest.is_empty() || closing {
                if let Some(s) = start {
                    // Content ends before the line break that precedes this delimiter.
                    let mut end = line_start;
                    if end > s && body[end - 1] == b'\n' {
                        end -= 1;
                        if end > s && body[end - 1] == b'\r' {
                            end -= 1;
                        }
                    }
                    out.push(&body[s..end.max(s)]);
                }
                if closing {
                    return out;
                }
                start = Some((line_end + 1).min(body.len()));
            }
        }
        if line_end >= body.len() {
            break;
        }
        line_start = line_end + 1;
    }
    out
}

fn trim_ascii_end(s: &[u8]) -> &[u8] {
    let end = s
        .iter()
        .rposition(|b| !b" \t".contains(b))
        .map_or(0, |p| p + 1);
    &s[..end]
}

/// Converts bare LF line breaks to CRLF (the canonical form that signatures cover).
pub fn canonical_crlf(data: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(data.len() + data.len() / 40);
    let mut prev = 0u8;
    for &b in data {
        if b == b'\n' && prev != b'\r' {
            out.push(b'\r');
        }
        out.push(b);
        prev = b;
    }
    out
}

/// Decodes a leaf body by its Content-Transfer-Encoding.
pub fn decode_body(header: &[u8], body: &[u8]) -> Vec<u8> {
    let cte = header_value(header, "content-transfer-encoding")
        .unwrap_or_default()
        .to_ascii_lowercase();
    match cte.trim() {
        "base64" => {
            use base64::Engine;
            let clean: Vec<u8> = body
                .iter()
                .copied()
                .filter(|b| !b.is_ascii_whitespace())
                .collect();
            base64::engine::general_purpose::STANDARD
                .decode(&clean)
                .or_else(|_| base64::engine::general_purpose::STANDARD_NO_PAD.decode(&clean))
                .unwrap_or_default()
        }
        "quoted-printable" => decode_qp(body),
        _ => body.to_vec(),
    }
}

fn decode_qp(body: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(body.len());
    let mut i = 0;
    let hex = |b: u8| (b as char).to_digit(16).map(|d| d as u8);
    while i < body.len() {
        if body[i] == b'=' {
            if body[i + 1..].starts_with(b"\r\n") {
                i += 3;
                continue;
            }
            if body[i + 1..].starts_with(b"\n") {
                i += 2;
                continue;
            }
            if let (Some(h), Some(l)) = (
                body.get(i + 1).copied().and_then(hex),
                body.get(i + 2).copied().and_then(hex),
            ) {
                out.push(h * 16 + l);
                i += 3;
                continue;
            }
        }
        out.push(body[i]);
        i += 1;
    }
    out
}

pub fn boundary(prefix: &str) -> String {
    let mut bytes = [0u8; 12];
    let _ = getrandom::fill(&mut bytes);
    let hex: String = bytes.iter().map(|b| format!("{b:02x}")).collect();
    format!("{prefix}{hex}")
}

/// Base64 in 76-character lines with CRLF.
pub fn base64_lines(data: &[u8]) -> String {
    use base64::Engine;
    let encoded = base64::engine::general_purpose::STANDARD.encode(data);
    let mut out = String::with_capacity(encoded.len() + encoded.len() / 38 + 2);
    for chunk in encoded.as_bytes().chunks(76) {
        out.push_str(std::str::from_utf8(chunk).unwrap_or_default());
        out.push_str("\r\n");
    }
    out
}

/// `multipart/signed` around `inner` (which must already be in canonical CRLF form).
pub fn signed_entity(
    inner: &[u8],
    protocol: &str,
    micalg: &str,
    preamble: &str,
    signature_part: &str,
) -> Vec<u8> {
    let b = boundary("=_bmsig_");
    let mut out = format!(
        "Content-Type: multipart/signed; protocol=\"{protocol}\"; micalg={micalg};\r\n boundary=\"{b}\"\r\n\r\n{preamble}\r\n--{b}\r\n"
    )
    .into_bytes();
    out.extend_from_slice(inner);
    out.extend_from_slice(format!("\r\n--{b}\r\n{signature_part}\r\n--{b}--\r\n").as_bytes());
    out
}

/// Replaces the Content-* fields of a message header built by lettre with `entity` (a MIME
/// entity that starts with its own Content-Type field).
pub fn wrap_message(message: &[u8], entity: &[u8]) -> Vec<u8> {
    let (header, _) = split(message);
    let text = String::from_utf8_lossy(header);
    let mut out = String::with_capacity(header.len() + 64);
    let mut skip = false;
    let mut has_mime_version = false;
    for line in text.split_inclusive('\n') {
        let continuation = line.starts_with([' ', '\t']);
        if !continuation {
            let name = line
                .split_once(':')
                .map(|(n, _)| n.trim().to_ascii_lowercase())
                .unwrap_or_default();
            skip = name.starts_with("content-");
            has_mime_version |= name == "mime-version";
        }
        if !skip && !line.trim().is_empty() {
            out.push_str(line.trim_end_matches(['\r', '\n']));
            out.push_str("\r\n");
        }
    }
    if !has_mime_version {
        out.push_str("MIME-Version: 1.0\r\n");
    }
    let mut bytes = out.into_bytes();
    bytes.extend_from_slice(entity);
    bytes
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn content_type_parameters() {
        let ct = parse_content_type(
            "multipart/signed; micalg=pgp-sha256;\tprotocol=\"application/pgp-signature\"; boundary=\"a;b\"",
        );
        assert_eq!(ct.mime, "multipart/signed");
        assert_eq!(ct.param("protocol"), Some("application/pgp-signature"));
        assert_eq!(ct.param("boundary"), Some("a;b"));
        assert_eq!(ct.param("micalg"), Some("pgp-sha256"));
    }

    #[test]
    fn parts_are_cut_byte_exactly() {
        let body = b"preamble\r\n--b\r\nContent-Type: text/plain\r\n\r\nhello\r\n\r\n--b\r\nsig\r\n--b--\r\nepilogue";
        let p = parts(body, "b");
        assert_eq!(p.len(), 2);
        assert_eq!(p[0], b"Content-Type: text/plain\r\n\r\nhello\r\n");
        assert_eq!(p[1], b"sig");
        let lf = b"--b\nA\n--b\nB\n--b--\n";
        assert_eq!(parts(lf, "b"), vec![&b"A"[..], &b"B"[..]]);
        // A line that only starts like the boundary is content.
        let tricky = b"--b\r\n--bx\r\n--b--";
        assert_eq!(parts(tricky, "b"), vec![&b"--bx"[..]]);
    }

    #[test]
    fn header_split_and_unfolding() {
        let raw = b"Subject: a\r\nContent-Type: multipart/mixed;\r\n boundary=x\r\n\r\nbody";
        let (h, b) = split(raw);
        assert_eq!(b, b"body");
        assert_eq!(content_type(h).param("boundary"), Some("x"));
        assert_eq!(canonical_crlf(b"a\nb\r\nc"), b"a\r\nb\r\nc");
    }

    #[test]
    fn wrapping_replaces_content_fields() {
        let msg = b"From: a@b.c\r\nContent-Type: text/plain;\r\n charset=utf-8\r\nContent-Transfer-Encoding: 7bit\r\nSubject: x\r\n\r\nold";
        let out = wrap_message(msg, b"Content-Type: application/x\r\n\r\nnew");
        let s = String::from_utf8(out).unwrap();
        assert_eq!(
            s,
            "From: a@b.c\r\nSubject: x\r\nMIME-Version: 1.0\r\nContent-Type: application/x\r\n\r\nnew"
        );
    }

    #[test]
    fn transfer_decoding() {
        assert_eq!(
            decode_body(b"Content-Transfer-Encoding: base64\r\n", b"aGVs\r\nbG8="),
            b"hello"
        );
        assert_eq!(
            decode_body(
                b"Content-Transfer-Encoding: quoted-printable\r\n",
                b"a=3Db=\r\nc"
            ),
            b"a=bc"
        );
    }
}
