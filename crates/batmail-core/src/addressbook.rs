//! Address book exchange formats: vCard (2.1/3.0/4.0), CSV (Outlook, Google, Thunderbird and
//! Polish headers) and LDIF (Thunderbird/Mozilla), plus contact groups (mailing lists).
//!
//! Parsers are lenient (they skip what they do not understand); writers produce the most widely
//! accepted variant: vCard 3.0, Outlook-style CSV in UTF-8 with BOM, and Mozilla LDIF.

use crate::{
    store::{valid_email, ContactInput, SavedContact, Store},
    Error, Result,
};
use base64::{engine::general_purpose::STANDARD, Engine};
use rusqlite::{params, OptionalExtension};
use serde::{Deserialize, Serialize};

/// Largest photo kept from an imported card (as a `data:` URL). Bigger ones are dropped.
pub const MAX_PHOTO_BYTES: usize = 300 * 1024;

/// Fields of a contact beyond name, primary address and note.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default)]
pub struct ContactDetails {
    pub first_name: String,
    pub last_name: String,
    pub nickname: String,
    /// Additional addresses (the primary one is `email` of the contact).
    pub emails: Vec<String>,
    pub phone_work: String,
    pub phone_home: String,
    pub phone_mobile: String,
    pub company: String,
    pub job_title: String,
    pub street: String,
    pub city: String,
    pub postal_code: String,
    pub region: String,
    pub country: String,
    pub website: String,
    /// `YYYY-MM-DD` (or `--MM-DD` without a year).
    pub birthday: String,
}

impl ContactDetails {
    /// Fills every empty field from `other` and adds its extra addresses. Returns whether
    /// anything changed. Values already set are the user's and are never overwritten.
    pub fn fill_from(&mut self, other: &ContactDetails, primary: &str) -> bool {
        let mut changed = false;
        let mut fill = |mine: &mut String, theirs: &String| {
            if mine.trim().is_empty() && !theirs.trim().is_empty() {
                *mine = theirs.trim().to_string();
                changed = true;
            }
        };
        fill(&mut self.first_name, &other.first_name);
        fill(&mut self.last_name, &other.last_name);
        fill(&mut self.nickname, &other.nickname);
        fill(&mut self.phone_work, &other.phone_work);
        fill(&mut self.phone_home, &other.phone_home);
        fill(&mut self.phone_mobile, &other.phone_mobile);
        fill(&mut self.company, &other.company);
        fill(&mut self.job_title, &other.job_title);
        fill(&mut self.street, &other.street);
        fill(&mut self.city, &other.city);
        fill(&mut self.postal_code, &other.postal_code);
        fill(&mut self.region, &other.region);
        fill(&mut self.country, &other.country);
        fill(&mut self.website, &other.website);
        fill(&mut self.birthday, &other.birthday);
        for e in &other.emails {
            let e = e.trim();
            if !e.is_empty()
                && !e.eq_ignore_ascii_case(primary)
                && !self.emails.iter().any(|x| x.eq_ignore_ascii_case(e))
            {
                self.emails.push(e.to_string());
                changed = true;
            }
        }
        changed
    }

    /// Drops empty and duplicate extra addresses (and the primary one).
    pub fn normalize(&mut self, primary: &str) {
        let mut seen: Vec<String> = vec![primary.to_lowercase()];
        self.emails.retain_mut(|e| {
            *e = e.trim().to_string();
            let key = e.to_lowercase();
            if e.is_empty() || seen.contains(&key) {
                false
            } else {
                seen.push(key);
                true
            }
        });
    }
}

/// One contact as exchanged with other programs.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Card {
    pub name: String,
    pub email: String,
    pub note: String,
    pub details: ContactDetails,
    /// `data:image/…;base64,…` or empty.
    pub photo: String,
    /// Names of the groups the contact belongs to.
    pub groups: Vec<String>,
}

impl Card {
    /// Display name, or one made of first and last name.
    pub fn display_name(&self) -> String {
        if !self.name.trim().is_empty() {
            return self.name.trim().to_string();
        }
        [
            self.details.first_name.trim(),
            self.details.last_name.trim(),
        ]
        .iter()
        .filter(|s| !s.is_empty())
        .copied()
        .collect::<Vec<_>>()
        .join(" ")
    }

    fn all_emails(&self) -> Vec<String> {
        let mut v = vec![self.email.clone()];
        v.extend(self.details.emails.iter().cloned());
        v.retain(|e| !e.trim().is_empty());
        v
    }

    /// Makes the first extra address primary when the card has none.
    fn settle_primary(&mut self) {
        if self.email.trim().is_empty() && !self.details.emails.is_empty() {
            self.email = self.details.emails.remove(0);
        }
        self.email = self.email.trim().to_string();
        let primary = self.email.clone();
        self.details.normalize(&primary);
        self.groups.retain(|g| !g.trim().is_empty());
        for g in &mut self.groups {
            *g = g.trim().to_string();
        }
        self.groups.dedup();
    }
}

/// A group of contacts as exchanged with other programs, members by address.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct GroupCard {
    pub name: String,
    pub members: Vec<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Book {
    pub cards: Vec<Card>,
    pub groups: Vec<GroupCard>,
}

impl Book {
    /// Group names from both explicit group records and per-card categories, with members.
    pub fn all_groups(&self) -> Vec<GroupCard> {
        let mut out: Vec<GroupCard> = Vec::new();
        let mut add = |name: &str, email: &str| {
            let name = name.trim();
            if name.is_empty() {
                return;
            }
            let g = match out
                .iter_mut()
                .position(|g| g.name.eq_ignore_ascii_case(name))
            {
                Some(i) => &mut out[i],
                None => {
                    out.push(GroupCard {
                        name: name.to_string(),
                        members: Vec::new(),
                    });
                    out.last_mut().unwrap()
                }
            };
            if !email.is_empty() && !g.members.iter().any(|m| m.eq_ignore_ascii_case(email)) {
                g.members.push(email.to_string());
            }
        };
        for g in &self.groups {
            add(&g.name, "");
            for m in &g.members {
                add(&g.name, m.trim());
            }
        }
        for c in &self.cards {
            for g in &c.groups {
                add(g, c.email.trim());
            }
        }
        out
    }
}

/// Exchange formats.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Format {
    Vcf,
    Csv,
    Ldif,
}

impl Format {
    pub fn extension(self) -> &'static str {
        match self {
            Format::Vcf => "vcf",
            Format::Csv => "csv",
            Format::Ldif => "ldif",
        }
    }

    /// Guesses the format from the file name, then from the contents.
    pub fn detect(file_name: &str, data: &str) -> Option<Format> {
        let ext = file_name
            .rsplit_once('.')
            .map(|(_, e)| e.to_ascii_lowercase())
            .unwrap_or_default();
        match ext.as_str() {
            "vcf" | "vcard" => return Some(Format::Vcf),
            "ldif" | "ldi" => return Some(Format::Ldif),
            "csv" | "tsv" => return Some(Format::Csv),
            _ => {}
        }
        let head = data.trim_start().to_ascii_uppercase();
        if head.starts_with("BEGIN:VCARD") {
            Some(Format::Vcf)
        } else if head.starts_with("DN:")
            || head.starts_with("VERSION: 1\n")
            || head.starts_with('#')
        {
            Some(Format::Ldif)
        } else if data
            .lines()
            .next()
            .is_some_and(|l| l.contains([',', ';', '\t']))
        {
            Some(Format::Csv)
        } else {
            None
        }
    }
}

pub fn parse(format: Format, data: &str) -> Book {
    let mut book = match format {
        Format::Vcf => parse_vcf(data),
        Format::Csv => parse_csv(data),
        Format::Ldif => parse_ldif(data),
    };
    for c in &mut book.cards {
        c.settle_primary();
    }
    book
}

pub fn write(format: Format, book: &Book) -> Vec<u8> {
    match format {
        Format::Vcf => write_vcf(book).into_bytes(),
        Format::Csv => {
            let mut v = "\u{feff}".as_bytes().to_vec();
            v.extend(write_csv(book).into_bytes());
            v
        }
        Format::Ldif => write_ldif(book).into_bytes(),
    }
}

/// File bytes to text: UTF-8 (with or without BOM), UTF-16 with BOM, otherwise Windows-1250
/// (what Outlook on Polish Windows writes as "CSV").
pub fn decode_text(data: &[u8]) -> String {
    if let Some(rest) = data.strip_prefix(b"\xef\xbb\xbf") {
        return String::from_utf8_lossy(rest).into_owned();
    }
    let utf16 = |rest: &[u8], le: bool| {
        let units: Vec<u16> = rest
            .as_chunks::<2>()
            .0
            .iter()
            .map(|p| {
                if le {
                    u16::from_le_bytes(*p)
                } else {
                    u16::from_be_bytes(*p)
                }
            })
            .collect();
        String::from_utf16_lossy(&units)
    };
    if let Some(rest) = data.strip_prefix(b"\xff\xfe") {
        return utf16(rest, true);
    }
    if let Some(rest) = data.strip_prefix(b"\xfe\xff") {
        return utf16(rest, false);
    }
    match std::str::from_utf8(data) {
        Ok(s) => s.to_string(),
        Err(_) => data.iter().map(|&b| cp1250(b)).collect(),
    }
}

fn cp1250(b: u8) -> char {
    const HIGH: &str = "€\u{81}‚\u{83}„…†‡\u{88}‰Š‹ŚŤŽŹ\u{90}‘’“”•–—\u{98}™š›śťžź\u{a0}ˇ˘Ł¤Ą¦§¨©Ş«¬\u{ad}®Ż°±˛ł´µ¶·¸ąş»Ľ˝ľżŔÁÂĂÄĹĆÇČÉĘËĚÍÎĎĐŃŇÓÔŐÖ×ŘŮÚŰÜÝŢßŕáâăäĺćçčéęëěíîďđńňóôőö÷řůúűüýţ˙";
    if b < 0x80 {
        b as char
    } else {
        HIGH.chars().nth((b - 0x80) as usize).unwrap_or('\u{fffd}')
    }
}

/// `YYYYMMDD`, `YYYY-MM-DD`, `--MMDD`, `YYYY-MM-DDT…` and `DD.MM.YYYY` to `YYYY-MM-DD`.
fn normalize_date(s: &str) -> String {
    let s = s.trim();
    let date = s.split(['T', ' ']).next().unwrap_or("");
    let digits: String = date.chars().filter(|c| c.is_ascii_digit()).collect();
    if let Some((d, rest)) = date.split_once('.') {
        if let Some((m, y)) = rest.split_once('.') {
            if let (Ok(d), Ok(m), Ok(y)) = (d.parse::<u32>(), m.parse::<u32>(), y.parse::<u32>()) {
                return format!("{y:04}-{m:02}-{d:02}");
            }
        }
    }
    if date.starts_with("--") && digits.len() == 4 {
        return format!("--{}-{}", &digits[..2], &digits[2..]);
    }
    if digits.len() == 8 {
        return format!("{}-{}-{}", &digits[..4], &digits[4..6], &digits[6..]);
    }
    s.to_string()
}

fn looks_like_email(s: &str) -> bool {
    let s = s.trim();
    s.split_once('@')
        .is_some_and(|(l, d)| !l.is_empty() && d.contains('.') && !s.contains(char::is_whitespace))
}

/// A `data:` URL of a JPEG, PNG, GIF or WebP picture (not SVG, which can carry scripts) with
/// valid base64 content, within the size limit.
pub fn valid_photo(data_url: &str) -> bool {
    let Some(rest) = data_url.strip_prefix("data:image/") else {
        return false;
    };
    let Some((kind, b64)) = rest.split_once(";base64,") else {
        return false;
    };
    ["jpeg", "jpg", "png", "gif", "webp"].contains(&kind.to_ascii_lowercase().as_str())
        && b64.len() <= MAX_PHOTO_BYTES.div_ceil(3) * 4
        && STANDARD.decode(b64).is_ok()
}

fn accept_photo(data_url: String) -> String {
    if valid_photo(&data_url) {
        data_url
    } else {
        String::new()
    }
}

/// `data:image/jpeg;base64,AAA` -> ("JPEG", "AAA").
fn split_photo(photo: &str) -> Option<(String, &str)> {
    let rest = photo.strip_prefix("data:image/")?;
    let (kind, b64) = rest.split_once(";base64,")?;
    Some((kind.to_ascii_uppercase(), b64))
}

// ---------------------------------------------------------------------------------------------
// vCard

fn vcard_escape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '\\' => out.push_str("\\\\"),
            ',' => out.push_str("\\,"),
            ';' => out.push_str("\\;"),
            '\n' => out.push_str("\\n"),
            '\r' => {}
            c => out.push(c),
        }
    }
    out
}

fn vcard_unescape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut it = s.chars();
    while let Some(c) = it.next() {
        if c == '\\' {
            match it.next() {
                Some('n') | Some('N') => out.push('\n'),
                Some(o) => out.push(o),
                None => {}
            }
        } else {
            out.push(c);
        }
    }
    out
}

/// Splits on `sep` that is not escaped with a backslash, then unescapes each part.
fn split_escaped(s: &str, sep: char) -> Vec<String> {
    let mut parts = Vec::new();
    let mut cur = String::new();
    let mut it = s.chars();
    while let Some(c) = it.next() {
        if c == '\\' {
            cur.push(c);
            if let Some(n) = it.next() {
                cur.push(n);
            }
        } else if c == sep {
            parts.push(vcard_unescape(&cur));
            cur.clear();
        } else {
            cur.push(c);
        }
    }
    parts.push(vcard_unescape(&cur));
    parts
}

/// Folds a content line at 75 octets without splitting a UTF-8 character.
fn fold_line(out: &mut String, line: &str) {
    let mut width = 0;
    for c in line.chars() {
        if width + c.len_utf8() > 75 {
            out.push_str("\r\n ");
            width = 1;
        }
        out.push(c);
        width += c.len_utf8();
    }
    out.push_str("\r\n");
}

pub fn write_vcf(book: &Book) -> String {
    let mut out = String::new();
    for c in &book.cards {
        let d = &c.details;
        let mut lines = vec!["BEGIN:VCARD".to_string(), "VERSION:3.0".to_string()];
        let name = c.display_name();
        lines.push(format!(
            "FN:{}",
            vcard_escape(if name.is_empty() { &c.email } else { &name })
        ));
        lines.push(format!(
            "N:{};{};;;",
            vcard_escape(&d.last_name),
            vcard_escape(&d.first_name)
        ));
        if !d.nickname.is_empty() {
            lines.push(format!("NICKNAME:{}", vcard_escape(&d.nickname)));
        }
        if !c.email.is_empty() {
            lines.push(format!("EMAIL;TYPE=INTERNET,PREF:{}", c.email));
        }
        for e in &d.emails {
            lines.push(format!("EMAIL;TYPE=INTERNET:{e}"));
        }
        for (kind, v) in [
            ("WORK,VOICE", &d.phone_work),
            ("HOME,VOICE", &d.phone_home),
            ("CELL", &d.phone_mobile),
        ] {
            if !v.is_empty() {
                lines.push(format!("TEL;TYPE={kind}:{}", vcard_escape(v)));
            }
        }
        if !d.company.is_empty() {
            lines.push(format!("ORG:{}", vcard_escape(&d.company)));
        }
        if !d.job_title.is_empty() {
            lines.push(format!("TITLE:{}", vcard_escape(&d.job_title)));
        }
        if [&d.street, &d.city, &d.region, &d.postal_code, &d.country]
            .iter()
            .any(|v| !v.is_empty())
        {
            lines.push(format!(
                "ADR;TYPE=HOME:;;{};{};{};{};{}",
                vcard_escape(&d.street),
                vcard_escape(&d.city),
                vcard_escape(&d.region),
                vcard_escape(&d.postal_code),
                vcard_escape(&d.country)
            ));
        }
        if !d.website.is_empty() {
            lines.push(format!("URL:{}", vcard_escape(&d.website)));
        }
        if !d.birthday.is_empty() {
            lines.push(format!("BDAY:{}", d.birthday));
        }
        if !c.note.is_empty() {
            lines.push(format!("NOTE:{}", vcard_escape(&c.note)));
        }
        if !c.groups.is_empty() {
            let cats: Vec<String> = c.groups.iter().map(|g| vcard_escape(g)).collect();
            lines.push(format!("CATEGORIES:{}", cats.join(",")));
        }
        if let Some((kind, b64)) = split_photo(&c.photo) {
            lines.push(format!("PHOTO;ENCODING=b;TYPE={kind}:{b64}"));
        }
        lines.push("END:VCARD".into());
        for l in lines {
            fold_line(&mut out, &l);
        }
    }
    out
}

struct VLine {
    name: String,
    params: Vec<(String, String)>,
    value: String,
}

impl VLine {
    fn types(&self) -> Vec<String> {
        let mut v = Vec::new();
        for (k, val) in &self.params {
            if k == "TYPE" || k.is_empty() {
                v.extend(
                    val.split(',')
                        .map(|t| t.trim_matches('"').to_ascii_uppercase()),
                );
            }
        }
        v
    }

    fn param(&self, key: &str) -> Option<&str> {
        self.params
            .iter()
            .find(|(k, _)| k == key)
            .map(|(_, v)| v.as_str())
    }

    fn is_pref(&self) -> bool {
        self.types().iter().any(|t| t == "PREF") || self.param("PREF").is_some()
    }
}

fn decode_qp(s: &str) -> Vec<u8> {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'=' && i + 2 < b.len() {
            let hex = |h: u8| (h as char).to_digit(16);
            if let (Some(h), Some(l)) = (hex(b[i + 1]), hex(b[i + 2])) {
                out.push((h * 16 + l) as u8);
                i += 3;
                continue;
            }
        }
        out.push(b[i]);
        i += 1;
    }
    out
}

/// Unfolds lines (RFC 6350 continuation and vCard 2.1 quoted-printable soft breaks) and splits
/// each into name, parameters and value.
fn vcard_lines(data: &str) -> Vec<VLine> {
    let mut logical: Vec<String> = Vec::new();
    let mut qp_open = false;
    for raw in data.split('\n') {
        let line = raw.strip_suffix('\r').unwrap_or(raw);
        if let Some(cont) = line.strip_prefix([' ', '\t']) {
            if let Some(last) = logical.last_mut() {
                last.push_str(cont);
                continue;
            }
        }
        if qp_open {
            if let Some(last) = logical.last_mut() {
                last.push_str(line);
                qp_open = line.ends_with('=');
                if qp_open {
                    last.pop();
                }
                continue;
            }
        }
        let upper = line.to_ascii_uppercase();
        let head = upper.split(':').next().unwrap_or("");
        qp_open = head.contains("QUOTED-PRINTABLE") && line.ends_with('=');
        let mut l = line.to_string();
        if qp_open {
            l.pop();
        }
        logical.push(l);
    }
    let mut out = Vec::new();
    for l in logical {
        let Some((head, value)) = l.split_once(':') else {
            continue;
        };
        let mut parts = head.split(';');
        let name = parts.next().unwrap_or("");
        let name = name
            .rsplit('.')
            .next()
            .unwrap_or(name)
            .trim()
            .to_ascii_uppercase();
        let params: Vec<(String, String)> = parts
            .map(|p| match p.split_once('=') {
                Some((k, v)) => (
                    k.trim().to_ascii_uppercase(),
                    v.trim().trim_matches('"').to_string(),
                ),
                None => (String::new(), p.trim().to_string()),
            })
            .collect();
        let encoding = params
            .iter()
            .find(|(k, v)| {
                k == "ENCODING" || (k.is_empty() && v.eq_ignore_ascii_case("QUOTED-PRINTABLE"))
            })
            .map(|(_, v)| v.to_ascii_uppercase());
        let value = if encoding.as_deref() == Some("QUOTED-PRINTABLE") {
            let bytes = decode_qp(value);
            let charset = params
                .iter()
                .find(|(k, _)| k == "CHARSET")
                .map(|(_, v)| v.to_ascii_uppercase());
            if charset.as_deref().is_some_and(|c| c.contains("1250")) {
                bytes.iter().map(|&b| cp1250(b)).collect()
            } else {
                decode_text(&bytes)
            }
        } else {
            value.to_string()
        };
        out.push(VLine {
            name,
            params,
            value,
        });
    }
    out
}

pub fn parse_vcf(data: &str) -> Book {
    let mut book = Book::default();
    // Group records reference members by address or by UID; resolved after all cards are read.
    let mut uid_email: Vec<(String, String)> = Vec::new();
    let mut pending_groups: Vec<(String, Vec<String>)> = Vec::new();
    let mut current: Option<Vec<VLine>> = None;
    for line in vcard_lines(data) {
        match line.name.as_str() {
            "BEGIN" if line.value.trim().eq_ignore_ascii_case("VCARD") => {
                current = Some(Vec::new())
            }
            "END" if line.value.trim().eq_ignore_ascii_case("VCARD") => {
                if let Some(lines) = current.take() {
                    let is_group = lines.iter().any(|l| {
                        (l.name == "KIND" || l.name == "X-ADDRESSBOOKSERVER-KIND")
                            && l.value.trim().eq_ignore_ascii_case("group")
                    });
                    let uid = lines
                        .iter()
                        .find(|l| l.name == "UID")
                        .map(|l| l.value.trim().to_string());
                    if is_group {
                        let name = lines
                            .iter()
                            .find(|l| l.name == "FN")
                            .map(|l| vcard_unescape(&l.value))
                            .unwrap_or_default();
                        let members = lines
                            .iter()
                            .filter(|l| {
                                l.name == "MEMBER" || l.name == "X-ADDRESSBOOKSERVER-MEMBER"
                            })
                            .map(|l| l.value.trim().to_string())
                            .collect();
                        pending_groups.push((name, members));
                    } else {
                        let card = card_from_lines(&lines);
                        if let Some(uid) = uid {
                            uid_email.push((
                                uid,
                                card.all_emails().first().cloned().unwrap_or_default(),
                            ));
                        }
                        book.cards.push(card);
                    }
                }
            }
            _ => {
                if let Some(lines) = current.as_mut() {
                    lines.push(line);
                }
            }
        }
    }
    for (name, members) in pending_groups {
        let mut emails = Vec::new();
        for m in members {
            let lower = m.to_ascii_lowercase();
            if let Some(addr) = lower.strip_prefix("mailto:").map(|_| m[7..].to_string()) {
                emails.push(addr);
                continue;
            }
            let key = m.strip_prefix("urn:uuid:").unwrap_or(&m);
            if let Some((_, e)) = uid_email
                .iter()
                .find(|(u, _)| u == &m || u.strip_prefix("urn:uuid:").unwrap_or(u) == key)
            {
                if !e.is_empty() {
                    emails.push(e.clone());
                }
            }
        }
        book.groups.push(GroupCard {
            name,
            members: emails,
        });
    }
    book
}

fn card_from_lines(lines: &[VLine]) -> Card {
    let mut c = Card::default();
    let mut emails: Vec<(bool, String)> = Vec::new();
    let mut have_adr = false;
    for l in lines {
        let v = &l.value;
        match l.name.as_str() {
            "FN" => c.name = vcard_unescape(v).trim().to_string(),
            "N" => {
                let parts = split_escaped(v, ';');
                c.details.last_name = parts
                    .first()
                    .cloned()
                    .unwrap_or_default()
                    .trim()
                    .to_string();
                c.details.first_name = parts.get(1).cloned().unwrap_or_default().trim().to_string();
            }
            "NICKNAME" => c.details.nickname = vcard_unescape(v).trim().to_string(),
            "EMAIL" => {
                let e = vcard_unescape(v)
                    .trim()
                    .trim_start_matches("mailto:")
                    .to_string();
                if looks_like_email(&e) {
                    emails.push((l.is_pref(), e));
                }
            }
            "TEL" => {
                let num = vcard_unescape(v)
                    .trim()
                    .trim_start_matches("tel:")
                    .to_string();
                let types = l.types();
                let slot = if types
                    .iter()
                    .any(|t| t == "CELL" || t == "MOBILE" || t == "IPHONE")
                {
                    &mut c.details.phone_mobile
                } else if types.iter().any(|t| t == "HOME") {
                    &mut c.details.phone_home
                } else if types.iter().any(|t| t == "WORK") || c.details.phone_work.is_empty() {
                    &mut c.details.phone_work
                } else {
                    &mut c.details.phone_home
                };
                if slot.is_empty() {
                    *slot = num;
                }
            }
            "ORG" => {
                c.details.company = split_escaped(v, ';')
                    .into_iter()
                    .filter(|s| !s.trim().is_empty())
                    .collect::<Vec<_>>()
                    .join(", ")
            }
            "TITLE" => c.details.job_title = vcard_unescape(v).trim().to_string(),
            "ADR" => {
                let home = l.types().iter().any(|t| t == "HOME");
                if !have_adr || home {
                    let p = split_escaped(v, ';');
                    let get = |i: usize| p.get(i).map(|s| s.trim().to_string()).unwrap_or_default();
                    let street = [get(1), get(2)]
                        .into_iter()
                        .filter(|s| !s.is_empty())
                        .collect::<Vec<_>>()
                        .join(" ");
                    c.details.street = street;
                    c.details.city = get(3);
                    c.details.region = get(4);
                    c.details.postal_code = get(5);
                    c.details.country = get(6);
                    have_adr = true;
                }
            }
            "URL" => {
                if c.details.website.is_empty() {
                    c.details.website = vcard_unescape(v).trim().to_string();
                }
            }
            "BDAY" => c.details.birthday = normalize_date(v),
            "NOTE" => c.note = vcard_unescape(v).trim().to_string(),
            "CATEGORIES" => c.groups.extend(
                split_escaped(v, ',')
                    .into_iter()
                    .map(|s| s.trim().to_string()),
            ),
            "PHOTO" => {
                let value = v.trim();
                let enc = l.param("ENCODING").map(|e| e.to_ascii_uppercase());
                let b64ish = enc.as_deref().is_some_and(|e| e == "B" || e == "BASE64")
                    || l.params
                        .iter()
                        .any(|(k, v)| k.is_empty() && v.eq_ignore_ascii_case("BASE64"));
                if value.starts_with("data:") {
                    c.photo = accept_photo(value.to_string());
                } else if b64ish {
                    let kind = l
                        .types()
                        .into_iter()
                        .find(|t| ["JPEG", "JPG", "PNG", "GIF", "WEBP"].contains(&t.as_str()))
                        .unwrap_or_else(|| "JPEG".into());
                    let kind = if kind == "JPG" {
                        "jpeg".to_string()
                    } else {
                        kind.to_ascii_lowercase()
                    };
                    let clean: String = value.chars().filter(|c| !c.is_whitespace()).collect();
                    if STANDARD.decode(&clean).is_ok() {
                        c.photo = accept_photo(format!("data:image/{kind};base64,{clean}"));
                    }
                }
            }
            _ => {}
        }
    }
    // The preferred address becomes primary; the rest are extra.
    if let Some(i) = emails.iter().position(|(p, _)| *p) {
        let e = emails.remove(i);
        emails.insert(0, e);
    }
    let mut it = emails.into_iter().map(|(_, e)| e);
    c.email = it.next().unwrap_or_default();
    c.details.emails = it.collect();
    if c.name.is_empty() {
        c.name = c.display_name();
    }
    c
}

// ---------------------------------------------------------------------------------------------
// CSV

pub fn parse_csv_rows(data: &str) -> Vec<Vec<String>> {
    let data = data.strip_prefix('\u{feff}').unwrap_or(data);
    let first = data.lines().next().unwrap_or("");
    let count = |d: char| {
        let mut n = 0;
        let mut quoted = false;
        for c in first.chars() {
            if c == '"' {
                quoted = !quoted;
            } else if c == d && !quoted {
                n += 1;
            }
        }
        n
    };
    let delim = [',', ';', '\t']
        .into_iter()
        .max_by_key(|d| count(*d))
        .unwrap_or(',');
    let mut rows = Vec::new();
    let mut row: Vec<String> = Vec::new();
    let mut field = String::new();
    let mut quoted = false;
    let mut it = data.chars().peekable();
    while let Some(c) = it.next() {
        if quoted {
            if c == '"' {
                if it.peek() == Some(&'"') {
                    field.push('"');
                    it.next();
                } else {
                    quoted = false;
                }
            } else {
                field.push(c);
            }
        } else if c == '"' {
            quoted = true;
        } else if c == delim {
            row.push(std::mem::take(&mut field));
        } else if c == '\n' || c == '\r' {
            if c == '\r' && it.peek() == Some(&'\n') {
                it.next();
            }
            row.push(std::mem::take(&mut field));
            if row.iter().any(|f| !f.is_empty()) {
                rows.push(std::mem::take(&mut row));
            } else {
                row.clear();
            }
        } else {
            field.push(c);
        }
    }
    row.push(field);
    if row.iter().any(|f| !f.is_empty()) {
        rows.push(row);
    }
    rows
}

/// Quotes a CSV cell. Text that a spreadsheet would run as a formula gets a leading `'`
/// (phone numbers such as `+48 600 100 200` are left as they are).
pub fn csv_cell(s: &str) -> String {
    let phone = s
        .chars()
        .all(|c| c.is_ascii_digit() || " +-()./".contains(c));
    let guarded = if !phone && s.starts_with(['=', '+', '-', '@', '\t', '\r']) {
        format!("'{s}")
    } else {
        s.to_string()
    };
    if guarded.contains([',', '"', '\n', '\r', ';'])
        || guarded.starts_with(' ')
        || guarded.ends_with(' ')
    {
        format!("\"{}\"", guarded.replace('"', "\"\""))
    } else {
        guarded
    }
}

fn unguard(s: &str) -> String {
    let s = s.trim();
    match s.strip_prefix('\'') {
        Some(rest) if rest.starts_with(['=', '+', '-', '@']) => rest.to_string(),
        _ => s.to_string(),
    }
}

const CSV_HEADER: [&str; 21] = [
    "First Name",
    "Last Name",
    "Display Name",
    "Nickname",
    "E-mail Address",
    "E-mail 2 Address",
    "E-mail 3 Address",
    "Business Phone",
    "Home Phone",
    "Mobile Phone",
    "Company",
    "Job Title",
    "Home Street",
    "Home City",
    "Home State",
    "Home Postal Code",
    "Home Country",
    "Web Page",
    "Birthday",
    "Notes",
    "Categories",
];

pub fn write_csv(book: &Book) -> String {
    let mut out = CSV_HEADER
        .iter()
        .map(|h| csv_cell(h))
        .collect::<Vec<_>>()
        .join(",");
    out.push_str("\r\n");
    for c in &book.cards {
        let d = &c.details;
        let extra = |i: usize| d.emails.get(i).cloned().unwrap_or_default();
        // More than three addresses do not fit Outlook's columns; the rest go to the third, space separated.
        let third = if d.emails.len() > 2 {
            d.emails[1..].join(" ")
        } else {
            extra(1)
        };
        let cells = [
            d.first_name.clone(),
            d.last_name.clone(),
            c.display_name(),
            d.nickname.clone(),
            c.email.clone(),
            extra(0),
            third,
            d.phone_work.clone(),
            d.phone_home.clone(),
            d.phone_mobile.clone(),
            d.company.clone(),
            d.job_title.clone(),
            d.street.clone(),
            d.city.clone(),
            d.region.clone(),
            d.postal_code.clone(),
            d.country.clone(),
            d.website.clone(),
            d.birthday.clone(),
            c.note.clone(),
            c.groups.join(";"),
        ];
        out.push_str(
            &cells
                .iter()
                .map(|v| csv_cell(v))
                .collect::<Vec<_>>()
                .join(","),
        );
        out.push_str("\r\n");
    }
    out
}

#[derive(Clone, Copy, PartialEq)]
enum Col {
    Name,
    First,
    Last,
    Nick,
    Email,
    ExtraEmail,
    Work,
    Home,
    Mobile,
    /// Google `Phone N - Value`, typed by the matching `Phone N - Type` column.
    GooglePhone(u8),
    GooglePhoneType(u8),
    Company,
    Title,
    Street,
    City,
    Region,
    Postal,
    Country,
    Web,
    Birthday,
    Note,
    Groups,
    Skip,
}

fn csv_column(header: &str) -> Col {
    let h = header.trim().trim_matches('"').to_lowercase();
    let h = h.as_str();
    if let Some(rest) = h.strip_prefix("phone ") {
        let n: u8 = rest
            .split_whitespace()
            .next()
            .and_then(|n| n.parse().ok())
            .unwrap_or(0);
        if h.ends_with("- value") {
            return Col::GooglePhone(n);
        }
        if h.ends_with("- type") || h.ends_with("- label") {
            return Col::GooglePhoneType(n);
        }
    }
    match h {
        "display name" | "name" | "full name" | "nazwa" | "nazwa wyświetlana"
        | "imię i nazwisko" | "wyświetlana nazwa" => Col::Name,
        "first name" | "given name" | "imię" => Col::First,
        "last name" | "family name" | "surname" | "nazwisko" => Col::Last,
        "nickname" | "nick name" | "pseudonim" | "przydomek" => Col::Nick,
        "e-mail address" | "email" | "e-mail" | "email address" | "primary email"
        | "e-mail 1 - value" | "adres e-mail" | "e-mail 1" | "mail" => Col::Email,
        "e-mail 2 address"
        | "e-mail 3 address"
        | "secondary email"
        | "e-mail 2 - value"
        | "e-mail 3 - value"
        | "e-mail 2"
        | "e-mail 3"
        | "dodatkowy adres e-mail"
        | "adres e-mail 2"
        | "adres e-mail 3" => Col::ExtraEmail,
        "business phone" | "work phone" | "phone" | "telephone" | "telefon"
        | "telefon służbowy" | "telefon w pracy" => Col::Work,
        "home phone" | "telefon domowy" => Col::Home,
        "mobile phone" | "mobile number" | "mobile" | "cell phone" | "telefon komórkowy"
        | "komórka" => Col::Mobile,
        "company"
        | "organization"
        | "organization 1 - name"
        | "organization name"
        | "firma"
        | "organizacja" => Col::Company,
        "job title" | "title" | "organization 1 - title" | "stanowisko" => Col::Title,
        "home street" | "street" | "address 1 - street" | "home address" | "ulica" | "adres" => {
            Col::Street
        }
        "home city" | "city" | "address 1 - city" | "miasto" | "miejscowość" => Col::City,
        "home state" | "state" | "region" | "address 1 - region" | "województwo" => Col::Region,
        "home postal code"
        | "home zipcode"
        | "zip code"
        | "postal code"
        | "address 1 - postal code"
        | "kod pocztowy" => Col::Postal,
        "home country" | "home country/region" | "country" | "address 1 - country" | "kraj" => {
            Col::Country
        }
        "web page" | "website" | "web address" | "website 1 - value" | "web page 1"
        | "strona www" | "strona internetowa" => Col::Web,
        "birthday" | "urodziny" | "data urodzenia" => Col::Birthday,
        "notes" | "note" | "notatka" | "notatki" | "uwagi" => Col::Note,
        "categories" | "group membership" | "labels" | "grupy" | "kategorie" | "etykiety" => {
            Col::Groups
        }
        _ => Col::Skip,
    }
}

pub fn parse_csv(data: &str) -> Book {
    let mut rows = parse_csv_rows(data).into_iter();
    let Some(header) = rows.next() else {
        return Book::default();
    };
    let cols: Vec<Col> = header.iter().map(|h| csv_column(h)).collect();
    let mut book = Book::default();
    for row in rows {
        let mut c = Card::default();
        let mut google_phones: Vec<(u8, String, String)> = Vec::new();
        for (i, raw) in row.iter().enumerate() {
            let v = unguard(raw);
            if v.is_empty() {
                continue;
            }
            match cols.get(i).copied().unwrap_or(Col::Skip) {
                Col::Name => c.name = v,
                Col::First => c.details.first_name = v,
                Col::Last => c.details.last_name = v,
                Col::Nick => c.details.nickname = v,
                Col::Email | Col::ExtraEmail => {
                    // Google writes several addresses into one cell, separated by " ::: ".
                    for e in v
                        .split([' ', ':', ',', ';'])
                        .filter(|e| looks_like_email(e))
                    {
                        if c.email.is_empty() && cols[i] == Col::Email {
                            c.email = e.to_string();
                        } else {
                            c.details.emails.push(e.to_string());
                        }
                    }
                }
                Col::Work => c.details.phone_work = v,
                Col::Home => c.details.phone_home = v,
                Col::Mobile => c.details.phone_mobile = v,
                Col::GooglePhone(n) => google_phones.push((n, String::new(), v)),
                Col::GooglePhoneType(n) => google_phones.push((n, v, String::new())),
                Col::Company => c.details.company = v,
                Col::Title => c.details.job_title = v,
                Col::Street => c.details.street = v,
                Col::City => c.details.city = v,
                Col::Region => c.details.region = v,
                Col::Postal => c.details.postal_code = v,
                Col::Country => c.details.country = v,
                Col::Web => c.details.website = v,
                Col::Birthday => c.details.birthday = normalize_date(&v),
                Col::Note => c.note = v,
                Col::Groups => c.groups.extend(
                    v.split(":::")
                        .flat_map(|p| p.split(';'))
                        .map(|g| g.trim().to_string())
                        // Google's system groups ("* myContacts", "* starred").
                        .filter(|g| !g.starts_with('*')),
                ),
                Col::Skip => {}
            }
        }
        let mut phones: Vec<(u8, String, String)> = Vec::new();
        for (n, kind, value) in google_phones {
            match phones.iter_mut().find(|p| p.0 == n) {
                Some(p) => {
                    if !kind.is_empty() {
                        p.1 = kind;
                    }
                    if !value.is_empty() {
                        p.2 = value;
                    }
                }
                None => phones.push((n, kind, value)),
            }
        }
        for (_, kind, value) in phones {
            let value = value.split(":::").next().unwrap_or("").trim().to_string();
            let kind = kind.to_lowercase();
            let slot = if kind.contains("mobile") || kind.contains("cell") || kind.contains("komór")
            {
                &mut c.details.phone_mobile
            } else if kind.contains("home") || kind.contains("dom") {
                &mut c.details.phone_home
            } else {
                &mut c.details.phone_work
            };
            if slot.is_empty() {
                *slot = value;
            }
        }
        if c.name.is_empty() {
            c.name = c.display_name();
        }
        book.cards.push(c);
    }
    book
}

// ---------------------------------------------------------------------------------------------
// LDIF (Mozilla Thunderbird address book)

fn ldif_safe(v: &str) -> bool {
    !v.is_empty()
        && v.is_ascii()
        && !v.starts_with([' ', ':', '<'])
        && !v.ends_with(' ')
        && !v.contains(['\r', '\n', '\0'])
}

fn ldif_attr(out: &mut String, key: &str, value: &str) {
    if value.is_empty() {
        return;
    }
    let line = if ldif_safe(value) {
        format!("{key}: {value}")
    } else {
        format!("{key}:: {}", STANDARD.encode(value.as_bytes()))
    };
    fold_ldif(out, &line);
}

fn fold_ldif(out: &mut String, line: &str) {
    let mut width = 0;
    for c in line.chars() {
        if width + c.len_utf8() > 76 {
            out.push_str("\n ");
            width = 1;
        }
        out.push(c);
        width += c.len_utf8();
    }
    out.push('\n');
}

fn dn_escape(v: &str) -> String {
    let mut out = String::new();
    for (i, c) in v.chars().enumerate() {
        if matches!(c, ',' | '+' | '"' | '\\' | '<' | '>' | ';' | '=')
            || (i == 0 && matches!(c, '#' | ' '))
        {
            out.push('\\');
        }
        out.push(c);
    }
    out
}

fn card_dn(c: &Card) -> String {
    let name = c.display_name();
    if name.is_empty() {
        format!("mail={}", dn_escape(&c.email))
    } else {
        format!("cn={},mail={}", dn_escape(&name), dn_escape(&c.email))
    }
}

pub fn write_ldif(book: &Book) -> String {
    let mut out = String::new();
    for c in &book.cards {
        let d = &c.details;
        ldif_attr(&mut out, "dn", &card_dn(c));
        for oc in [
            "top",
            "person",
            "organizationalPerson",
            "inetOrgPerson",
            "mozillaAbPersonAlpha",
        ] {
            ldif_attr(&mut out, "objectclass", oc);
        }
        ldif_attr(&mut out, "givenName", &d.first_name);
        ldif_attr(&mut out, "sn", &d.last_name);
        ldif_attr(&mut out, "cn", &c.display_name());
        ldif_attr(&mut out, "mozillaNickname", &d.nickname);
        ldif_attr(&mut out, "mail", &c.email);
        ldif_attr(
            &mut out,
            "mozillaSecondEmail",
            d.emails.first().map(String::as_str).unwrap_or(""),
        );
        for e in d.emails.iter().skip(1) {
            ldif_attr(&mut out, "mail", e);
        }
        ldif_attr(&mut out, "telephoneNumber", &d.phone_work);
        ldif_attr(&mut out, "homePhone", &d.phone_home);
        ldif_attr(&mut out, "mobile", &d.phone_mobile);
        ldif_attr(&mut out, "o", &d.company);
        ldif_attr(&mut out, "title", &d.job_title);
        ldif_attr(&mut out, "mozillaHomeStreet", &d.street);
        ldif_attr(&mut out, "mozillaHomeLocalityName", &d.city);
        ldif_attr(&mut out, "mozillaHomeState", &d.region);
        ldif_attr(&mut out, "mozillaHomePostalCode", &d.postal_code);
        ldif_attr(&mut out, "mozillaHomeCountryName", &d.country);
        ldif_attr(&mut out, "mozillaHomeUrl", &d.website);
        let parts: Vec<&str> = d.birthday.split('-').collect();
        if let [y, m, day] = parts.as_slice() {
            ldif_attr(&mut out, "birthyear", y);
            ldif_attr(&mut out, "birthmonth", m);
            ldif_attr(&mut out, "birthday", day);
        } else if let ["", "", m, day] = parts.as_slice() {
            ldif_attr(&mut out, "birthmonth", m);
            ldif_attr(&mut out, "birthday", day);
        }
        ldif_attr(&mut out, "description", &c.note);
        if let Some((_, b64)) = split_photo(&c.photo) {
            fold_ldif(&mut out, &format!("jpegPhoto:: {b64}"));
        }
        out.push('\n');
    }
    for g in book.all_groups() {
        ldif_attr(&mut out, "dn", &format!("cn={}", dn_escape(&g.name)));
        ldif_attr(&mut out, "objectclass", "top");
        ldif_attr(&mut out, "objectclass", "groupOfNames");
        ldif_attr(&mut out, "cn", &g.name);
        for m in &g.members {
            if let Some(c) = book.cards.iter().find(|c| c.email.eq_ignore_ascii_case(m)) {
                ldif_attr(&mut out, "member", &card_dn(c));
            } else {
                ldif_attr(&mut out, "member", &format!("mail={}", dn_escape(m)));
            }
        }
        out.push('\n');
    }
    out
}

/// `mail=` part of a DN, unescaped.
fn dn_mail(dn: &str) -> Option<String> {
    let mut parts = Vec::new();
    let mut cur = String::new();
    let mut it = dn.chars();
    while let Some(c) = it.next() {
        match c {
            '\\' => {
                if let Some(n) = it.next() {
                    cur.push(n);
                }
            }
            ',' => parts.push(std::mem::take(&mut cur)),
            c => cur.push(c),
        }
    }
    parts.push(cur);
    parts.into_iter().find_map(|p| {
        let (k, v) = p.split_once('=')?;
        k.trim()
            .eq_ignore_ascii_case("mail")
            .then(|| v.trim().to_string())
    })
}

pub fn parse_ldif(data: &str) -> Book {
    let mut records: Vec<Vec<(String, String)>> = Vec::new();
    let mut cur: Vec<(String, String)> = Vec::new();
    let mut lines: Vec<String> = Vec::new();
    for raw in data.split('\n') {
        let line = raw.strip_suffix('\r').unwrap_or(raw);
        if let Some(cont) = line.strip_prefix(' ') {
            if let Some(last) = lines.last_mut() {
                last.push_str(cont);
                continue;
            }
        }
        lines.push(line.to_string());
    }
    for line in lines {
        if line.trim().is_empty() {
            if !cur.is_empty() {
                records.push(std::mem::take(&mut cur));
            }
            continue;
        }
        if line.starts_with('#') {
            continue;
        }
        let Some((key, rest)) = line.split_once(':') else {
            continue;
        };
        let key = key.trim().to_ascii_lowercase();
        let value = if let Some(b64) = rest.strip_prefix(':') {
            STANDARD
                .decode(b64.trim())
                .map(|b| {
                    if key == "jpegphoto" {
                        STANDARD.encode(&b)
                    } else {
                        decode_text(&b)
                    }
                })
                .unwrap_or_default()
        } else if rest.starts_with('<') {
            // A URL to load the value from: never followed.
            continue;
        } else {
            rest.trim().to_string()
        };
        cur.push((key, value));
    }
    if !cur.is_empty() {
        records.push(cur);
    }

    let mut book = Book::default();
    let mut dn_email: Vec<(String, String)> = Vec::new();
    let mut groups: Vec<(String, Vec<String>)> = Vec::new();
    // A record without a DN is not an entry (e.g. the `version: 1` line at the top).
    for rec in records
        .into_iter()
        .filter(|r| r.iter().any(|(k, _)| k == "dn"))
    {
        let get = |k: &str| {
            rec.iter()
                .find(|(key, _)| key == k)
                .map(|(_, v)| v.clone())
                .unwrap_or_default()
        };
        let is_group = rec.iter().any(|(k, v)| {
            k == "objectclass"
                && (v.eq_ignore_ascii_case("groupOfNames")
                    || v.eq_ignore_ascii_case("groupOfUniqueNames"))
        });
        let dn = get("dn");
        if is_group {
            let members = rec
                .iter()
                .filter(|(k, _)| k == "member" || k == "uniquemember")
                .map(|(_, v)| v.clone())
                .collect();
            groups.push((get("cn"), members));
            continue;
        }
        let mut c = Card::default();
        let d = &mut c.details;
        d.first_name = get("givenname");
        d.last_name = get("sn");
        c.name = get("cn");
        if c.name.is_empty() {
            c.name = get("displayname");
        }
        d.nickname = [get("mozillanickname"), get("xmozillanickname")]
            .into_iter()
            .find(|s| !s.is_empty())
            .unwrap_or_default();
        // In record order: Thunderbird writes `mail`, then `mozillaSecondEmail`; more go to `mail`.
        let mut mails: Vec<String> = rec
            .iter()
            .filter(|(k, _)| {
                matches!(
                    k.as_str(),
                    "mail" | "mozillasecondemail" | "xmozillasecondemail"
                )
            })
            .map(|(_, v)| v.clone())
            .collect();
        mails.retain(|m| looks_like_email(m));
        let mut it = mails.into_iter();
        c.email = it.next().unwrap_or_default();
        d.emails = it.collect();
        d.phone_work = get("telephonenumber");
        d.phone_home = get("homephone");
        d.phone_mobile = [get("mobile"), get("cellphone")]
            .into_iter()
            .find(|s| !s.is_empty())
            .unwrap_or_default();
        d.company = get("o");
        d.job_title = get("title");
        d.street = [
            get("mozillahomestreet"),
            get("street"),
            get("homepostaladdress"),
        ]
        .into_iter()
        .find(|s| !s.is_empty())
        .unwrap_or_default();
        d.city = [get("mozillahomelocalityname"), get("l")]
            .into_iter()
            .find(|s| !s.is_empty())
            .unwrap_or_default();
        d.region = [get("mozillahomestate"), get("st")]
            .into_iter()
            .find(|s| !s.is_empty())
            .unwrap_or_default();
        d.postal_code = [get("mozillahomepostalcode"), get("postalcode")]
            .into_iter()
            .find(|s| !s.is_empty())
            .unwrap_or_default();
        d.country = [get("mozillahomecountryname"), get("c")]
            .into_iter()
            .find(|s| !s.is_empty())
            .unwrap_or_default();
        d.website = [
            get("mozillahomeurl"),
            get("mozillaworkurl"),
            get("labeleduri"),
        ]
        .into_iter()
        .find(|s| !s.is_empty())
        .unwrap_or_default();
        let (y, m, day) = (get("birthyear"), get("birthmonth"), get("birthday"));
        if !m.is_empty() && !day.is_empty() {
            let (m, day) = (
                m.parse::<u32>().unwrap_or(0),
                day.parse::<u32>().unwrap_or(0),
            );
            d.birthday = if y.is_empty() {
                format!("--{m:02}-{day:02}")
            } else {
                format!("{y}-{m:02}-{day:02}")
            };
        }
        c.note = get("description");
        let photo = get("jpegphoto");
        if !photo.is_empty() {
            c.photo = accept_photo(format!("data:image/jpeg;base64,{photo}"));
        }
        if c.name.is_empty() {
            c.name = c.display_name();
        }
        if !dn.is_empty() {
            dn_email.push((dn.to_lowercase(), c.email.clone()));
        }
        book.cards.push(c);
    }
    for (name, members) in groups {
        let emails = members
            .into_iter()
            .filter_map(|m| {
                dn_email
                    .iter()
                    .find(|(dn, _)| *dn == m.to_lowercase())
                    .map(|(_, e)| e.clone())
                    .or_else(|| dn_mail(&m))
            })
            .filter(|e| !e.is_empty())
            .collect();
        book.groups.push(GroupCard {
            name,
            members: emails,
        });
    }
    book
}

// ---------------------------------------------------------------------------------------------
// Groups and exchange with the store

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct ContactGroup {
    pub id: i64,
    pub name: String,
    pub note: String,
    /// Writing to the group puts its members in Bcc, so they do not see each other.
    pub hidden: bool,
    /// Ids of member contacts.
    pub members: Vec<i64>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct ContactImportReport {
    /// Contacts found in the file.
    pub found: u32,
    pub added: u32,
    /// Existing contacts that got new fields, addresses or groups.
    pub updated: u32,
    pub unchanged: u32,
    /// Without a usable e-mail address.
    pub skipped: u32,
    /// Groups created.
    pub groups: u32,
}

impl Store {
    pub fn list_groups(&self, book_id: i64) -> Result<Vec<ContactGroup>> {
        let mut stmt = self.conn.prepare(
            "SELECT id, name, note, hidden FROM contact_groups WHERE book_id = ?1 ORDER BY name COLLATE NOCASE",
        )?;
        let mut groups = stmt
            .query_map([book_id], |r| {
                Ok(ContactGroup {
                    id: r.get(0)?,
                    name: r.get(1)?,
                    note: r.get(2)?,
                    hidden: r.get(3)?,
                    members: Vec::new(),
                })
            })?
            .collect::<std::result::Result<Vec<_>, _>>()?;
        let mut stmt = self.conn.prepare(
            "SELECT gm.contact_id FROM contact_group_members gm JOIN contacts c ON c.id = gm.contact_id
             WHERE gm.group_id = ?1 ORDER BY c.name COLLATE NOCASE, c.email",
        )?;
        for g in &mut groups {
            g.members = stmt
                .query_map([g.id], |r| r.get(0))?
                .collect::<std::result::Result<Vec<_>, _>>()?;
        }
        Ok(groups)
    }

    /// Adds (`id` None) or edits a group. `members` None keeps the current members.
    pub fn save_group(
        &self,
        book_id: i64,
        id: Option<i64>,
        name: &str,
        note: &str,
        hidden: bool,
        members: Option<&[i64]>,
    ) -> Result<ContactGroup> {
        let name = name.trim();
        if name.is_empty() {
            return Err(Error::Invalid("podaj nazwę grupy".into()));
        }
        let dup: Option<i64> = self
            .conn
            .query_row(
                "SELECT id FROM contact_groups WHERE book_id = ?1 AND name = ?2",
                params![book_id, name],
                |r| r.get(0),
            )
            .optional()?;
        if dup.is_some_and(|d| Some(d) != id) {
            return Err(Error::Invalid(format!("grupa „{name}” już istnieje")));
        }
        let id = self.atomic(|| {
            let id = match id {
                Some(id) => {
                    let n = self.conn.execute(
                        "UPDATE contact_groups SET name = ?3, note = ?4, hidden = ?5 WHERE id = ?1 AND book_id = ?2",
                        params![id, book_id, name, note.trim(), hidden],
                    )?;
                    if n == 0 {
                        return Err(Error::Invalid("nie ma takiej grupy".into()));
                    }
                    id
                }
                None => {
                    self.conn.execute(
                        "INSERT INTO contact_groups(book_id, name, note, hidden) VALUES (?1, ?2, ?3, ?4)",
                        params![book_id, name, note.trim(), hidden],
                    )?;
                    self.conn.last_insert_rowid()
                }
            };
            if let Some(members) = members {
                self.conn.execute("DELETE FROM contact_group_members WHERE group_id = ?1", [id])?;
                for m in members {
                    self.conn.execute(
                        "INSERT OR IGNORE INTO contact_group_members(group_id, contact_id)
                         SELECT ?1, id FROM contacts WHERE id = ?2 AND book_id = ?3",
                        params![id, m, book_id],
                    )?;
                }
            }
            Ok(id)
        })?;
        self.list_groups(book_id)?
            .into_iter()
            .find(|g| g.id == id)
            .ok_or_else(|| Error::Invalid("nie ma takiej grupy".into()))
    }

    /// Deletes the group only; its contacts stay in the address book.
    pub fn delete_group(&self, book_id: i64, id: i64) -> Result<()> {
        self.conn.execute(
            "DELETE FROM contact_groups WHERE id = ?1 AND book_id = ?2",
            params![id, book_id],
        )?;
        Ok(())
    }

    /// Contacts (all, or of one group) with their group names, for export.
    pub fn export_book(&self, book_id: i64, group: Option<i64>) -> Result<Book> {
        let groups = self.list_groups(book_id)?;
        let contacts = self.list_contacts(book_id)?;
        let name_of = |id: &i64| groups.iter().find(|g| g.id == *id).map(|g| g.name.clone());
        let cards = contacts
            .into_iter()
            .filter(|c| group.is_none_or(|g| c.groups.contains(&g)))
            .map(|c| Card {
                // Exporting one group exports that list only, not the members' other groups.
                groups: c
                    .groups
                    .iter()
                    .filter(|g| group.is_none_or(|only| only == **g))
                    .filter_map(name_of)
                    .collect(),
                name: c.name,
                email: c.email,
                note: c.note,
                details: c.details,
                photo: c.photo,
            })
            .collect();
        Ok(Book {
            cards,
            groups: Vec::new(),
        })
    }

    /// Adds new contacts and completes existing ones (matched by any of their addresses) without
    /// overwriting what is already filled in. Groups are created by name and get the members.
    pub fn import_book(&self, book_id: i64, book: &Book) -> Result<ContactImportReport> {
        self.atomic(|| self.import_book_inner(book_id, book))
    }

    fn import_book_inner(&self, book_id: i64, book: &Book) -> Result<ContactImportReport> {
        let mut report = ContactImportReport {
            found: book.cards.len() as u32,
            ..Default::default()
        };
        let mut contacts: Vec<SavedContact> = self.list_contacts(book_id)?;
        let find = |contacts: &[SavedContact], emails: &[String]| {
            contacts.iter().position(|c| {
                emails.iter().any(|e| {
                    c.email.eq_ignore_ascii_case(e)
                        || c.details.emails.iter().any(|x| x.eq_ignore_ascii_case(e))
                })
            })
        };
        for card in &book.cards {
            let emails: Vec<String> = card
                .all_emails()
                .into_iter()
                .filter(|e| valid_email(e))
                .collect();
            let Some(primary) = emails.first().cloned() else {
                report.skipped += 1;
                continue;
            };
            match find(&contacts, &emails) {
                Some(i) => {
                    // An address that another contact already has stays with that contact.
                    let owned_elsewhere = |e: &String| {
                        contacts.iter().enumerate().any(|(j, o)| {
                            j != i
                                && (o.email.eq_ignore_ascii_case(e)
                                    || o.details.emails.iter().any(|x| x.eq_ignore_ascii_case(e)))
                        })
                    };
                    let free: Vec<String> = emails
                        .iter()
                        .filter(|e| !owned_elsewhere(e))
                        .cloned()
                        .collect();
                    let c = &mut contacts[i];
                    let mut changed = false;
                    let mut incoming = card.details.clone();
                    incoming.emails = free;
                    changed |= c.details.fill_from(&incoming, &c.email.clone());
                    for (mine, theirs) in [
                        (&mut c.name, &card.name),
                        (&mut c.note, &card.note),
                        (&mut c.photo, &card.photo),
                    ] {
                        if mine.trim().is_empty() && !theirs.trim().is_empty() {
                            *mine = theirs.trim().to_string();
                            changed = true;
                        }
                    }
                    if changed {
                        let input = ContactInput {
                            name: c.name.clone(),
                            email: c.email.clone(),
                            note: c.note.clone(),
                            details: c.details.clone(),
                            photo: c.photo.clone(),
                            groups: c.groups.clone(),
                        };
                        *c = self.save_contact_full(book_id, Some(c.id), &input)?;
                        report.updated += 1;
                    } else {
                        report.unchanged += 1;
                    }
                }
                None => {
                    let mut details = card.details.clone();
                    details.emails = emails[1..].to_vec();
                    let input = ContactInput {
                        name: card.display_name(),
                        email: primary,
                        note: card.note.clone(),
                        details,
                        photo: card.photo.clone(),
                        groups: Vec::new(),
                    };
                    contacts.push(self.save_contact_full(book_id, None, &input)?);
                    report.added += 1;
                }
            }
        }
        let mut groups = self.list_groups(book_id)?;
        for g in book.all_groups() {
            let group_id = match groups.iter().find(|x| x.name.eq_ignore_ascii_case(&g.name)) {
                Some(x) => x.id,
                None => {
                    let created = self.save_group(book_id, None, &g.name, "", true, Some(&[]))?;
                    report.groups += 1;
                    let id = created.id;
                    groups.push(created);
                    id
                }
            };
            for m in &g.members {
                if let Some(i) = find(&contacts, std::slice::from_ref(m)) {
                    self.conn.execute(
                        "INSERT OR IGNORE INTO contact_group_members(group_id, contact_id) VALUES (?1, ?2)",
                        params![group_id, contacts[i].id],
                    )?;
                }
            }
        }
        Ok(report)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn anna() -> Card {
        Card {
            name: "Anna Nowak".into(),
            email: "anna@klient.pl".into(),
            note: "Linia 1\nLinia 2; z przecinkiem, i \\".into(),
            details: ContactDetails {
                first_name: "Anna".into(),
                last_name: "Nowak".into(),
                nickname: "Ania".into(),
                emails: vec!["anna.prywatna@example.com".into(), "a.n@example.org".into()],
                phone_work: "+48 22 100 20 30".into(),
                phone_home: "22 111 22 33".into(),
                phone_mobile: "+48 600 100 200".into(),
                company: "Klient, Sp. z o.o.".into(),
                job_title: "Dyrektor".into(),
                street: "ul. Złota 1".into(),
                city: "Łódź".into(),
                postal_code: "90-001".into(),
                region: "łódzkie".into(),
                country: "Polska".into(),
                website: "https://klient.pl".into(),
                birthday: "1990-01-15".into(),
            },
            photo: "data:image/jpeg;base64,/9j/4AAQSkZJRgABAQAAAQABAAD/2wBDAAgGBgcGBQgHBwcJCQgKDBQNDAsLDBkSEw8UHRofHh0aHBwgJC4nICIsIxwcKDcpLDAxNDQ0Hyc5PTgyPC4zNDL/wAALCAABAAEBAREA/8QAFAABAAAAAAAAAAAAAAAAAAAACf/EABQQAQAAAAAAAAAAAAAAAAAAAAD/2gAIAQEAAD8AKp//2Q==".into(),
            groups: vec!["Rodzina".into(), "Praca, zespół".into()],
        }
    }

    fn book() -> Book {
        Book {
            cards: vec![
                anna(),
                Card {
                    name: "Jan".into(),
                    email: "jan@example.com".into(),
                    groups: vec!["Rodzina".into()],
                    ..Default::default()
                },
            ],
            groups: vec![],
        }
    }

    #[test]
    fn vcard_round_trip_keeps_every_field() {
        let text = write_vcf(&book());
        assert!(text.lines().all(|l| l.len() <= 76), "folded at 75 octets");
        assert!(text.contains("EMAIL;TYPE=INTERNET,PREF:anna@klient.pl"));
        let back = parse(Format::Vcf, &text);
        assert_eq!(back.cards, book().cards);
    }

    #[test]
    fn csv_round_trip_keeps_every_field_but_photo() {
        let mut expected = book().cards;
        expected[0].photo.clear();
        let bytes = write(Format::Csv, &book());
        assert!(bytes.starts_with(b"\xef\xbb\xbf"), "BOM for Excel");
        let back = parse(Format::Csv, &decode_text(&bytes));
        assert_eq!(back.cards, expected);
    }

    #[test]
    fn ldif_round_trip_keeps_fields_and_groups() {
        let text = write_ldif(&book());
        let back = parse(Format::Ldif, &text);
        let mut expected = book().cards;
        for c in &mut expected {
            c.groups.clear();
        }
        assert_eq!(back.cards, expected);
        let groups = back.all_groups();
        let rodzina = groups.iter().find(|g| g.name == "Rodzina").unwrap();
        assert_eq!(rodzina.members, vec!["anna@klient.pl", "jan@example.com"]);
        assert!(groups
            .iter()
            .any(|g| g.name == "Praca, zespół" && g.members == ["anna@klient.pl"]));
    }

    #[test]
    fn reads_vcard_21_from_old_phones_and_apple_groups() {
        let data = "BEGIN:VCARD\r\nVERSION:2.1\r\nN;CHARSET=UTF-8;ENCODING=QUOTED-PRINTABLE:Kr=C3=\r\n=B3l;Pawe=C5=82\r\nTEL;CELL:600700800\r\nTEL;WORK;VOICE:221112233\r\nEMAIL;INTERNET:pawel@example.com\r\nEMAIL;INTERNET;PREF:p.k@firma.pl\r\nUID:abc-1\r\nEND:VCARD\r\nBEGIN:VCARD\r\nVERSION:3.0\r\nFN:Znajomi\r\nX-ADDRESSBOOKSERVER-KIND:group\r\nX-ADDRESSBOOKSERVER-MEMBER:urn:uuid:abc-1\r\nEND:VCARD\r\nBEGIN:VCARD\r\nVERSION:4.0\r\nKIND:group\r\nFN:Klub\r\nMEMBER:mailto:obcy@example.net\r\nEND:VCARD\r\n";
        let b = parse(Format::Vcf, data);
        assert_eq!(b.cards.len(), 1);
        let c = &b.cards[0];
        assert_eq!(c.details.last_name, "Król");
        assert_eq!(c.details.first_name, "Paweł");
        assert_eq!(c.name, "Paweł Król");
        assert_eq!(c.email, "p.k@firma.pl", "PREF wins");
        assert_eq!(c.details.emails, vec!["pawel@example.com"]);
        assert_eq!(c.details.phone_mobile, "600700800");
        assert_eq!(c.details.phone_work, "221112233");
        assert_eq!(
            b.groups[0],
            GroupCard {
                name: "Znajomi".into(),
                members: vec!["p.k@firma.pl".into()]
            }
        );
        assert_eq!(
            b.groups[1],
            GroupCard {
                name: "Klub".into(),
                members: vec!["obcy@example.net".into()]
            }
        );
    }

    #[test]
    fn reads_google_and_polish_outlook_csv() {
        let google = "Name,Given Name,Family Name,Group Membership,E-mail 1 - Type,E-mail 1 - Value,E-mail 2 - Value,Phone 1 - Type,Phone 1 - Value,Phone 2 - Type,Phone 2 - Value\n\
            Ewa Zielińska,Ewa,Zielińska,* myContacts ::: Klub,* Home,ewa@example.com ::: ewa2@example.com,ewa@praca.pl,Mobile,+48 500 600 700,Home,22 333 44 55\n";
        let b = parse(Format::Csv, google);
        let c = &b.cards[0];
        assert_eq!(c.email, "ewa@example.com");
        assert_eq!(c.details.emails, vec!["ewa2@example.com", "ewa@praca.pl"]);
        assert_eq!(c.details.phone_mobile, "+48 500 600 700");
        assert_eq!(c.details.phone_home, "22 333 44 55");
        assert_eq!(c.groups, vec!["Klub"]);

        // Outlook on Polish Windows: semicolons and Windows-1250.
        let mut outlook = b"Imi\xea;Nazwisko;Adres e-mail;Telefon kom\xf3rkowy\r\n".to_vec();
        outlook.extend_from_slice(b"\xa3ukasz;\x8cliwa;lukasz@example.pl;'+48 1\r\n");
        let b = parse(Format::Csv, &decode_text(&outlook));
        let c = &b.cards[0];
        assert_eq!(c.name, "Łukasz Śliwa");
        assert_eq!(c.email, "lukasz@example.pl");
        assert_eq!(c.details.phone_mobile, "+48 1", "formula guard removed");
    }

    #[test]
    fn csv_guards_formulas_but_not_phone_numbers() {
        assert_eq!(csv_cell("=HYPERLINK(\"x\")"), "\"'=HYPERLINK(\"\"x\"\")\"");
        assert_eq!(csv_cell("+48 600 100 200"), "+48 600 100 200");
        assert_eq!(csv_cell("@SUM(1)"), "'@SUM(1)");
        assert_eq!(csv_cell("a;b"), "\"a;b\"");
    }

    #[test]
    fn import_adds_completes_and_groups_without_overwriting() {
        let store = Store::open_in_memory().unwrap();
        let acc = store.ensure_account("me@example.com", "Me").unwrap();
        let acc = store.main_book(acc).unwrap();
        let other = store.ensure_account("other@example.com", "Other").unwrap();
        let other = store.main_book(other).unwrap();
        // Existing contact with the user's own name; the file knows it under an extra address.
        let mine = store
            .save_contact(
                acc,
                None,
                "Ania (moja nazwa)",
                "anna.prywatna@example.com",
                "",
            )
            .unwrap();
        let r = store.import_book(acc, &book()).unwrap();
        assert_eq!(
            r,
            ContactImportReport {
                found: 2,
                added: 1,
                updated: 1,
                unchanged: 0,
                skipped: 0,
                groups: 2
            }
        );
        let list = store.list_contacts(acc).unwrap();
        let a = list.iter().find(|c| c.id == mine.id).unwrap();
        assert_eq!(a.name, "Ania (moja nazwa)", "user's name kept");
        assert_eq!(a.email, "anna.prywatna@example.com");
        assert_eq!(a.details.emails, vec!["anna@klient.pl", "a.n@example.org"]);
        assert_eq!(a.details.phone_mobile, "+48 600 100 200");
        assert!(a.photo.starts_with("data:image/jpeg"));
        let groups = store.list_groups(acc).unwrap();
        assert_eq!(
            groups.iter().map(|g| g.name.as_str()).collect::<Vec<_>>(),
            ["Praca, zespół", "Rodzina"]
        );
        assert_eq!(groups[1].members.len(), 2);
        assert!(
            groups.iter().all(|g| g.hidden),
            "imported groups hide recipients"
        );
        // Importing again changes nothing.
        let again = store.import_book(acc, &book()).unwrap();
        assert_eq!(
            (again.added, again.updated, again.unchanged, again.groups),
            (0, 0, 2, 0)
        );
        // Export carries group names; the other account sees nothing.
        let exported = store.export_book(acc, Some(groups[0].id)).unwrap();
        assert_eq!(exported.cards.len(), 1);
        assert_eq!(
            exported.cards[0].groups,
            vec!["Praca, zespół"],
            "only the exported group"
        );
        let everything = store.export_book(acc, None).unwrap();
        let anna = everything
            .cards
            .iter()
            .find(|c| c.details.phone_mobile.starts_with("+48 600"))
            .unwrap();
        assert_eq!(anna.groups, vec!["Praca, zespół", "Rodzina"]);
        assert!(store.export_book(other, None).unwrap().cards.is_empty());
        // A card without an address is skipped.
        let none = Book {
            cards: vec![Card {
                name: "Bez adresu".into(),
                ..Default::default()
            }],
            groups: vec![],
        };
        assert_eq!(store.import_book(acc, &none).unwrap().skipped, 1);
    }

    #[test]
    fn an_address_belongs_to_one_contact_only() {
        let store = Store::open_in_memory().unwrap();
        let acc = store.ensure_account("me@example.com", "Me").unwrap();
        let acc = store.main_book(acc).unwrap();
        let a = store
            .save_contact(acc, None, "A", "a@example.com", "")
            .unwrap();
        let b = store
            .save_contact(acc, None, "B", "b@example.com", "")
            .unwrap();
        let mut input = ContactInput {
            name: "A".into(),
            email: "a@example.com".into(),
            ..Default::default()
        };
        input.details.emails = vec!["B@example.com".into()];
        let e = store
            .save_contact_full(acc, Some(a.id), &input)
            .unwrap_err()
            .to_string();
        assert!(
            e.contains("b@example.com") || e.contains("B@example.com"),
            "{e}"
        );
        input.details.emails = vec!["a2@example.com".into()];
        store.save_contact_full(acc, Some(a.id), &input).unwrap();
        // B cannot take A's extra address as its primary one.
        assert!(store
            .save_contact(acc, Some(b.id), "B", "a2@example.com", "")
            .is_err());
        assert!(store
            .save_contact(acc, None, "X", "A2@example.com", "")
            .is_err());
        // A file that puts A's and B's addresses on one card completes A and leaves B's address with B.
        let card = Card {
            name: "A z pliku".into(),
            email: "a@example.com".into(),
            details: ContactDetails {
                emails: vec!["b@example.com".into(), "a3@example.com".into()],
                phone_mobile: "600".into(),
                ..Default::default()
            },
            ..Default::default()
        };
        let r = store
            .import_book(
                acc,
                &Book {
                    cards: vec![card],
                    groups: vec![],
                },
            )
            .unwrap();
        assert_eq!((r.updated, r.added), (1, 0));
        let list = store.list_contacts(acc).unwrap();
        let a = list.iter().find(|c| c.id == a.id).unwrap();
        assert_eq!(a.details.emails, vec!["a2@example.com", "a3@example.com"]);
        assert_eq!(a.details.phone_mobile, "600");
    }

    #[test]
    fn photos_must_be_raster_images() {
        assert!(valid_photo("data:image/png;base64,iVBORw0KGgo="));
        assert!(
            !valid_photo("data:image/svg+xml;base64,PHN2Zz48L3N2Zz4="),
            "SVG can carry scripts"
        );
        assert!(!valid_photo("data:image/png;base64,***"));
        assert!(!valid_photo("https://example.com/a.png"));
    }

    #[test]
    fn groups_belong_to_one_account_and_keep_contacts_on_delete() {
        let store = Store::open_in_memory().unwrap();
        let acc = store.ensure_account("me@example.com", "Me").unwrap();
        let acc = store.main_book(acc).unwrap();
        let other = store.ensure_account("other@example.com", "Other").unwrap();
        let other = store.main_book(other).unwrap();
        let a = store
            .save_contact(acc, None, "A", "a@example.com", "")
            .unwrap();
        let foreign = store
            .save_contact(other, None, "F", "f@example.com", "")
            .unwrap();
        let g = store
            .save_group(acc, None, "Klub", "", true, Some(&[a.id, foreign.id]))
            .unwrap();
        assert_eq!(
            g.members,
            vec![a.id],
            "a contact of another account is not added"
        );
        assert!(
            store
                .save_group(acc, None, "klub", "", false, None)
                .is_err(),
            "names are unique"
        );
        let g = store
            .save_group(acc, Some(g.id), "Klub książki", "", false, None)
            .unwrap();
        assert_eq!(
            (g.name.as_str(), g.hidden, g.members.len()),
            ("Klub książki", false, 1)
        );
        assert!(store
            .save_group(other, Some(g.id), "X", "", true, None)
            .is_err());
        store.delete_group(acc, g.id).unwrap();
        assert!(store.list_groups(acc).unwrap().is_empty());
        assert_eq!(store.list_contacts(acc).unwrap().len(), 1);
    }

    #[test]
    fn full_contact_save_validates_and_keeps_details_on_basic_edit() {
        let store = Store::open_in_memory().unwrap();
        let acc = store.ensure_account("me@example.com", "Me").unwrap();
        let acc = store.main_book(acc).unwrap();
        let g = store
            .save_group(acc, None, "Rodzina", "", true, None)
            .unwrap();
        let mut input = ContactInput {
            name: "Ola".into(),
            email: "ola@example.com".into(),
            groups: vec![g.id],
            ..Default::default()
        };
        input.details.emails = vec![
            "ola@example.com".into(),
            " ola2@example.com ".into(),
            "".into(),
        ];
        input.details.company = "Firma".into();
        let c = store.save_contact_full(acc, None, &input).unwrap();
        assert_eq!(
            c.details.emails,
            vec!["ola2@example.com"],
            "primary and empty dropped"
        );
        assert_eq!(c.groups, vec![g.id]);
        // The basic form (name/address/note) keeps everything else.
        let c = store
            .save_contact(acc, Some(c.id), "Aleksandra", "ola@example.com", "n")
            .unwrap();
        assert_eq!(
            (c.details.company.as_str(), c.groups.clone()),
            ("Firma", vec![g.id])
        );
        input.details.emails = vec!["zly adres".into()];
        assert!(store.save_contact_full(acc, Some(c.id), &input).is_err());
        input.details.emails.clear();
        input.photo = "javascript:alert(1)".into();
        assert!(store.save_contact_full(acc, Some(c.id), &input).is_err());
        // Extra addresses are suggested too.
        input.photo.clear();
        input.details.emails = vec!["ola.domowa@example.org".into()];
        store.save_contact_full(acc, Some(c.id), &input).unwrap();
        let s = store.suggest_contacts(acc, "domowa", &[], 5).unwrap();
        assert_eq!(s[0].email, "ola.domowa@example.org");
        assert_eq!(s[0].name, "Ola");
    }

    #[test]
    fn ldif_version_line_is_not_a_contact() {
        let b = parse(
            Format::Ldif,
            "version: 1\n\ndn: cn=A,mail=a@x.pl\nobjectclass: person\ncn: A\nmail: a@x.pl\n",
        );
        assert_eq!(b.cards.len(), 1);
        assert_eq!(b.cards[0].email, "a@x.pl");
    }

    #[test]
    fn detects_formats() {
        assert_eq!(Format::detect("x.VCF", ""), Some(Format::Vcf));
        assert_eq!(Format::detect("x.txt", "BEGIN:VCARD\n"), Some(Format::Vcf));
        assert_eq!(Format::detect("x", "dn: cn=a\n"), Some(Format::Ldif));
        assert_eq!(Format::detect("x", "Name,E-mail\n"), Some(Format::Csv));
        assert_eq!(Format::detect("x", "hello"), None);
    }

    #[test]
    fn drops_oversized_or_remote_photos() {
        let big = format!(
            "BEGIN:VCARD\nFN:X\nEMAIL:x@y.pl\nPHOTO;ENCODING=b;TYPE=JPEG:{}\nEND:VCARD\n",
            "A".repeat(MAX_PHOTO_BYTES * 2)
        );
        assert!(parse(Format::Vcf, &big).cards[0].photo.is_empty());
        let remote = "BEGIN:VCARD\nFN:X\nEMAIL:x@y.pl\nPHOTO;VALUE=uri:https://tracker.example/p.jpg\nEND:VCARD\n";
        assert!(parse(Format::Vcf, remote).cards[0].photo.is_empty());
    }
}
