//! `winmail.dat`: the format (TNEF, MS-OXTNEF) in which Outlook sometimes packs attachments and
//! the text of a message. Only what a reader needs is taken out: files, plain text and HTML.
//! The data comes from strangers, so every length is checked against what is really there.

use crate::attachments::{safe_filename, MAX_ATTACHMENTS};

const SIGNATURE: u32 = 0x223E_9F78;
/// Attributes of the message and of its attachments.
const ATT_BODY: u32 = 0x0002_800C;
const ATT_MAPI_PROPS: u32 = 0x0006_9003;
const ATT_REND_DATA: u32 = 0x0006_9002;
const ATT_ATTACHMENT: u32 = 0x0006_9005;
const ATT_TITLE: u32 = 0x0001_8010;
const ATT_DATA: u32 = 0x0006_800F;
/// MAPI properties.
const PR_BODY: u16 = 0x1000;
const PR_BODY_HTML: u16 = 0x1013;
const PR_RTF_COMPRESSED: u16 = 0x1009;
const PR_ATTACH_DATA: u16 = 0x3701;
const PR_ATTACH_FILENAME: u16 = 0x3704;
const PR_ATTACH_LONG_FILENAME: u16 = 0x3707;
const PR_ATTACH_MIME_TAG: u16 = 0x370E;
const PR_ATTACH_CONTENT_ID: u16 = 0x3712;

#[derive(Debug, Default, PartialEq, Eq)]
pub struct File {
    pub name: String,
    pub content_type: String,
    pub content_id: Option<String>,
    pub data: Vec<u8>,
}

#[derive(Debug, Default, PartialEq, Eq)]
pub struct Tnef {
    pub text: String,
    pub html: Option<String>,
    /// There is a text, but only as RTF, which is not read here.
    pub rtf: bool,
    pub files: Vec<File>,
}

pub fn is_tnef(content_type: &str, filename: &str) -> bool {
    matches!(
        content_type.to_ascii_lowercase().as_str(),
        "application/ms-tnef" | "application/vnd.ms-tnef"
    ) || filename.eq_ignore_ascii_case("winmail.dat")
}

/// Little-endian reader that never goes past the end.
struct Reader<'a>(&'a [u8]);

impl<'a> Reader<'a> {
    fn take(&mut self, n: usize) -> Option<&'a [u8]> {
        let (head, tail) = self.0.split_at_checked(n)?;
        self.0 = tail;
        Some(head)
    }
    fn u16(&mut self) -> Option<u16> {
        self.take(2)?.try_into().ok().map(u16::from_le_bytes)
    }
    fn u32(&mut self) -> Option<u32> {
        self.take(4)?.try_into().ok().map(u32::from_le_bytes)
    }
    /// Bytes with their length in front, padded to four.
    fn block(&mut self) -> Option<&'a [u8]> {
        let n = self.u32()? as usize;
        let data = self.take(n)?;
        // The last block may come without its padding.
        self.take(((4 - n % 4) % 4).min(self.0.len()))?;
        Some(data)
    }
}

/// Text in one byte per character: UTF-8 when it is that, else Windows-1250/1252 as the code page
/// of the sender says.
fn narrow(bytes: &[u8], codepage: u32) -> String {
    let bytes = bytes.split(|b| *b == 0).next().unwrap_or_default();
    if let Ok(s) = std::str::from_utf8(bytes) {
        return s.to_string();
    }
    let label = match codepage {
        1250 => "windows-1250",
        1251 => "windows-1251",
        932 => "shift_jis",
        936 => "gb2312",
        949 => "euc-kr",
        950 => "big5",
        _ => "windows-1252",
    };
    match mail_parser::decoders::charsets::charset_decoder(label.as_bytes()) {
        Some(decode) => decode(bytes),
        None => String::from_utf8_lossy(bytes).into_owned(),
    }
}

fn wide(bytes: &[u8]) -> String {
    let units: Vec<u16> = bytes
        .as_chunks::<2>()
        .0
        .iter()
        .map(|b| u16::from_le_bytes(*b))
        .take_while(|u| *u != 0)
        .collect();
    String::from_utf16_lossy(&units)
}

enum Value<'a> {
    Text(String),
    Bytes(&'a [u8]),
    Other,
}

/// Properties of a message or an attachment; stops at the first one it cannot read.
fn properties<'a>(data: &'a [u8], codepage: u32, mut found: impl FnMut(u16, Value<'a>)) {
    let mut r = Reader(data);
    let Some(count) = r.u32() else { return };
    for _ in 0..count {
        let Some((id, value)) = property(&mut r, codepage) else {
            return;
        };
        found(id, value);
    }
}

fn property<'a>(r: &mut Reader<'a>, codepage: u32) -> Option<(u16, Value<'a>)> {
    let (kind, mut id) = (r.u16()?, r.u16()?);
    if id >= 0x8000 {
        // A named property: its GUID, then a number or a name. None of those is needed here.
        r.take(16)?;
        if r.u32()? == 0 {
            r.u32()?;
        } else {
            r.block()?;
        }
        id = 0;
    }
    let many = kind & 0x1000 != 0;
    let kind = kind & 0x0FFF;
    let fixed = match kind {
        0x01 => 0,
        0x02 | 0x03 | 0x04 | 0x0A | 0x0B => 4,
        0x05 | 0x06 | 0x07 | 0x14 | 0x40 => 8,
        0x48 => 16,
        0x0D | 0x1E | 0x1F | 0x102 => {
            let mut value = Value::Other;
            for i in 0..r.u32()? {
                let block = r.block()?;
                if i == 0 && !many {
                    value = match kind {
                        0x1E => Value::Text(narrow(block, codepage)),
                        0x1F => Value::Text(wide(block)),
                        _ => Value::Bytes(block),
                    };
                }
            }
            return Some((id, value));
        }
        _ => return None,
    };
    let values = if many { r.u32()? as usize } else { 1 };
    r.take(values.checked_mul(fixed)?)?;
    Some((id, Value::Other))
}

/// `None` when this is not TNEF. Damaged data gives what could be read before the damage.
pub fn parse(data: &[u8]) -> Option<Tnef> {
    let mut r = Reader(data);
    if r.u32()? != SIGNATURE {
        return None;
    }
    r.u16()?; // key
    let mut out = Tnef::default();
    let mut codepage = 0;
    let mut attribute = || {
        let level = r.take(1)?[0];
        let (id, length) = (r.u32()?, r.u32()? as usize);
        let data = r.take(length)?;
        r.take(2.min(r.0.len()))?; // checksum: Outlook itself does not mind a wrong one
        (level == 1 || level == 2).then_some((id, data))
    };
    while let Some((id, data)) = attribute() {
        match id {
            // OEM code page of the sender.
            0x0006_9007 => codepage = Reader(data).u32().unwrap_or(0),
            ATT_BODY => out.text = narrow(data, codepage),
            ATT_MAPI_PROPS => properties(data, codepage, |id, value| match (id, value) {
                (PR_BODY, Value::Text(t)) if !t.trim().is_empty() => out.text = t,
                (PR_RTF_COMPRESSED, Value::Bytes(_)) => out.rtf = true,
                (PR_BODY_HTML, Value::Text(t)) => out.html = Some(t),
                (PR_BODY_HTML, Value::Bytes(b)) => out.html = Some(narrow(b, codepage)),
                _ => {}
            }),
            // Each attachment starts with this one.
            ATT_REND_DATA => {
                if out.files.len() >= MAX_ATTACHMENTS {
                    break;
                }
                out.files.push(File::default());
            }
            ATT_TITLE | ATT_DATA | ATT_ATTACHMENT => {
                if out.files.is_empty() {
                    out.files.push(File::default());
                }
                let Some(file) = out.files.last_mut() else {
                    break;
                };
                match id {
                    ATT_TITLE if file.name.is_empty() => file.name = narrow(data, codepage),
                    ATT_DATA => file.data = data.to_vec(),
                    ATT_ATTACHMENT => {
                        let mut long = false;
                        properties(data, codepage, |id, value| match (id, value) {
                            (PR_ATTACH_LONG_FILENAME, Value::Text(t)) if !t.is_empty() => {
                                file.name = t;
                                long = true;
                            }
                            (PR_ATTACH_FILENAME, Value::Text(t))
                                if !long && file.name.is_empty() =>
                            {
                                file.name = t;
                            }
                            (PR_ATTACH_MIME_TAG, Value::Text(t)) => file.content_type = t,
                            (PR_ATTACH_CONTENT_ID, Value::Text(t)) if !t.is_empty() => {
                                let id = t.trim().trim_matches(|c| c == '<' || c == '>');
                                file.content_id = Some(id.to_string());
                            }
                            // An object starts with the 16 bytes of its class.
                            (PR_ATTACH_DATA, Value::Bytes(b)) if file.data.is_empty() => {
                                file.data = b.get(16..).unwrap_or_default().to_vec();
                            }
                            _ => {}
                        });
                    }
                    _ => {}
                }
            }
            _ => {}
        }
    }
    out.files
        .retain(|f| !f.data.is_empty() || !f.name.is_empty());
    for f in &mut out.files {
        f.name = safe_filename(&f.name);
        if !f.content_type.contains('/') {
            f.content_type = content_type(&f.name).into();
        }
    }
    if out.text.trim().is_empty() {
        if let Some(html) = &out.html {
            out.text = mail_parser::decoders::html::html_to_text(html);
        }
    }
    Some(out)
}

/// Type for the preview, when the sender gave none.
fn content_type(name: &str) -> &'static str {
    let ext = name.rsplit_once('.').map(|(_, e)| e.to_ascii_lowercase());
    match ext.as_deref() {
        Some("pdf") => "application/pdf",
        Some("txt") => "text/plain",
        Some("png") => "image/png",
        Some("jpg" | "jpeg") => "image/jpeg",
        Some("gif") => "image/gif",
        _ => "application/octet-stream",
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    fn attribute(out: &mut Vec<u8>, level: u8, id: u32, data: &[u8]) {
        out.push(level);
        out.extend(id.to_le_bytes());
        out.extend((data.len() as u32).to_le_bytes());
        out.extend(data);
        out.extend([0, 0]);
    }

    fn text_property(kind: u16, id: u16, bytes: &[u8]) -> Vec<u8> {
        let mut p = Vec::new();
        p.extend(kind.to_le_bytes());
        p.extend(id.to_le_bytes());
        p.extend(1u32.to_le_bytes());
        p.extend((bytes.len() as u32).to_le_bytes());
        p.extend(bytes);
        p.resize(p.len().next_multiple_of(4), 0);
        p
    }

    fn properties_of(list: &[Vec<u8>]) -> Vec<u8> {
        let mut out = (list.len() as u32).to_le_bytes().to_vec();
        out.extend(list.concat());
        out
    }

    /// A letter with its text and one file with a long Polish name.
    pub(crate) fn sample() -> Vec<u8> {
        let mut out = SIGNATURE.to_le_bytes().to_vec();
        out.extend([1, 0]);
        attribute(&mut out, 1, 0x0006_9007, &1250u32.to_le_bytes());
        let named = {
            let mut p = 0x0003u16.to_le_bytes().to_vec();
            p.extend(0x8001u16.to_le_bytes());
            p.extend([0; 16]);
            p.extend([0, 0, 0, 0, 5, 0, 0, 0, 7, 0, 0, 0]);
            p
        };
        // "Zażółć" in Windows-1250.
        let body = b"Za\xbf\xf3\xb3\xe6\0";
        attribute(
            &mut out,
            1,
            ATT_MAPI_PROPS,
            &properties_of(&[named, text_property(0x1E, PR_BODY, body)]),
        );
        attribute(&mut out, 2, ATT_REND_DATA, &[0; 14]);
        attribute(&mut out, 2, ATT_TITLE, b"UMOWA~1.PDF\0");
        attribute(&mut out, 2, ATT_DATA, b"%PDF-1.4");
        let long: Vec<u8> = "Umowa żółta.pdf\0"
            .encode_utf16()
            .flat_map(u16::to_le_bytes)
            .collect();
        attribute(
            &mut out,
            2,
            ATT_ATTACHMENT,
            &properties_of(&[text_property(0x1F, PR_ATTACH_LONG_FILENAME, &long)]),
        );
        out
    }

    #[test]
    fn takes_out_text_and_files() {
        let t = parse(&sample()).unwrap();
        assert_eq!(t.text, "Zażółć");
        assert_eq!(t.files.len(), 1);
        assert_eq!(t.files[0].name, "Umowa żółta.pdf");
        assert_eq!(t.files[0].content_type, "application/pdf");
        assert_eq!(t.files[0].data, b"%PDF-1.4");
    }

    #[test]
    fn cut_or_damaged_data_never_panics() {
        let whole = sample();
        assert!(parse(b"nie to").is_none());
        for n in 0..whole.len() {
            let _ = parse(&whole[..n]);
        }
        for i in 6..whole.len() {
            let mut bad = whole.clone();
            bad[i] = 0xFF;
            let _ = parse(&bad);
        }
    }
}
