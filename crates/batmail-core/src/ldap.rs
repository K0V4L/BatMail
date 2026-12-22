//! Searching people in an LDAP directory (LDAPv3, RFC 4511): log in, one search, log out.
//! Only what that takes is implemented, always over TLS; nothing in the directory is changed.

use crate::{
    addressbook::{Card, ContactDetails},
    books::Directory,
    imap::{tcp_connect, tls_trusting, Security, TlsStream},
    Error, Result,
};
use std::io::{Read, Write};

/// Largest single answer accepted.
const MAX_ANSWER: usize = 4 * 1024 * 1024;
/// Results asked for; the user narrows the search when there are more.
const MAX_RESULTS: u8 = 100;
const START_TLS: &str = "1.3.6.1.4.1.1466.20037";

/// Attributes searched for the typed words.
const SEARCHED: [&str; 6] = ["cn", "displayName", "givenName", "sn", "mail", "uid"];
const WANTED: [&str; 18] = [
    "cn",
    "displayName",
    "givenName",
    "sn",
    "mail",
    "telephoneNumber",
    "homePhone",
    "mobile",
    "o",
    "company",
    "title",
    "street",
    "streetAddress",
    "l",
    "postalCode",
    "st",
    "c",
    "description",
];

fn err(msg: impl Into<String>) -> Error {
    Error::Server(msg.into())
}

// ---------- BER ----------

const SEQUENCE: u8 = 0x30;
const OCTETS: u8 = 0x04;
const INTEGER: u8 = 0x02;
const ENUM: u8 = 0x0a;

fn tlv(tag: u8, content: &[u8]) -> Vec<u8> {
    let mut out = vec![tag];
    let n = content.len();
    if n < 0x80 {
        out.push(n as u8);
    } else {
        let bytes = n.to_be_bytes();
        let from = bytes.iter().position(|b| *b != 0).unwrap_or(0);
        out.push(0x80 | (bytes.len() - from) as u8);
        out.extend_from_slice(&bytes[from..]);
    }
    out.extend_from_slice(content);
    out
}

fn text(s: &str) -> Vec<u8> {
    tlv(OCTETS, s.as_bytes())
}

/// One element at the start of `data`: tag, content, the rest.
fn element(data: &[u8]) -> Result<(u8, &[u8], &[u8])> {
    let bad = || err("LDAP: uszkodzona odpowiedź serwera");
    let (&tag, rest) = data.split_first().ok_or_else(bad)?;
    let (&first, mut rest) = rest.split_first().ok_or_else(bad)?;
    let mut len = first as usize;
    if first & 0x80 != 0 {
        let count = (first & 0x7f) as usize;
        if count == 0 || count > 4 || rest.len() < count {
            return Err(bad());
        }
        len = rest[..count].iter().fold(0, |n, b| (n << 8) | *b as usize);
        rest = &rest[count..];
    }
    if len > rest.len() {
        return Err(bad());
    }
    Ok((tag, &rest[..len], &rest[len..]))
}

fn number(content: &[u8]) -> i64 {
    content
        .iter()
        .take(8)
        .fold(0, |n, b| (n << 8) | i64::from(*b))
}

// ---------- the protocol ----------

pub struct Ldap<S: Read + Write> {
    stream: S,
    id: u8,
}

impl<S: Read + Write> Ldap<S> {
    pub fn new(stream: S) -> Self {
        Self { stream, id: 0 }
    }

    fn send(&mut self, operation: &[u8]) -> Result<()> {
        self.id += 1;
        let message = [tlv(INTEGER, &[self.id]), operation.to_vec()].concat();
        self.stream
            .write_all(&tlv(SEQUENCE, &message))
            .and_then(|_| self.stream.flush())
            .map_err(|e| err(format!("LDAP: {e}")))
    }

    /// The next answer to the last request: its kind and content.
    fn receive(&mut self) -> Result<(u8, Vec<u8>)> {
        let mut read = |buf: &mut [u8]| {
            self.stream
                .read_exact(buf)
                .map_err(|e| err(format!("LDAP: {e}")))
        };
        loop {
            let mut head = vec![0u8; 2];
            read(&mut head)?;
            let more = if head[1] & 0x80 != 0 {
                (head[1] & 0x7f) as usize
            } else {
                0
            };
            if head[0] != SEQUENCE || more > 4 {
                return Err(err("LDAP: to nie jest odpowiedź serwera LDAP"));
            }
            let len = if more == 0 {
                head[1] as usize
            } else {
                let mut bytes = vec![0u8; more];
                read(&mut bytes)?;
                number(&bytes) as usize
            };
            if len > MAX_ANSWER {
                return Err(err("LDAP: zbyt duża odpowiedź serwera"));
            }
            let mut body = vec![0u8; len];
            read(&mut body)?;
            let (_, id, rest) = element(&body)?;
            let (kind, content, _) = element(rest)?;
            // Id 0: the server ends the session on its own.
            if number(id) == 0 {
                check(content)?;
                return Err(err("LDAP: serwer zakończył połączenie"));
            }
            if number(id) == i64::from(self.id) {
                return Ok((kind, content.to_vec()));
            }
        }
    }

    pub fn start_tls(&mut self) -> Result<()> {
        self.send(&tlv(0x77, &tlv(0x80, START_TLS.as_bytes())))?;
        check(&self.receive()?.1)
    }

    /// An empty `user` is an anonymous login.
    pub fn login(&mut self, user: &str, password: &str) -> Result<()> {
        // With a name and no password the server would let anyone in as anonymous (RFC 4513).
        if !user.is_empty() && password.is_empty() {
            return Err(err("Podaj hasło do katalogu LDAP"));
        }
        let password = if user.is_empty() { "" } else { password };
        let request = [
            tlv(INTEGER, &[3]),
            text(user),
            tlv(0x80, password.as_bytes()),
        ]
        .concat();
        self.send(&tlv(0x60, &request))?;
        check(&self.receive()?.1)
    }

    /// People whose name, address or login contain every word of `query`.
    pub fn search(&mut self, base: &str, query: &str) -> Result<Vec<Card>> {
        let mut filter = tlv(0x87, b"mail");
        for word in query.split_whitespace() {
            let any: Vec<u8> = SEARCHED
                .iter()
                .flat_map(|name| {
                    let part = tlv(SEQUENCE, &tlv(0x81, word.as_bytes()));
                    tlv(0xa4, &[text(name), part].concat())
                })
                .collect();
            filter.extend(tlv(0xa1, &any));
        }
        let wanted: Vec<u8> = WANTED.iter().flat_map(|a| text(a)).collect();
        let request = [
            text(base),
            tlv(ENUM, &[2]),              // the whole subtree
            tlv(ENUM, &[0]),              // aliases are not followed
            tlv(INTEGER, &[MAX_RESULTS]), // at most this many
            tlv(INTEGER, &[15]),          // seconds
            tlv(0x01, &[0]),              // with values
            tlv(0xa0, &filter),
            tlv(SEQUENCE, &wanted),
        ]
        .concat();
        self.send(&tlv(0x63, &request))?;
        let mut found = Vec::new();
        loop {
            let (kind, content) = self.receive()?;
            match kind {
                0x64 => found.extend(card(&content)?),
                0x65 => {
                    let code = number(element(&content)?.1);
                    // 3, 4: time or size limit; what came so far is still good.
                    if !matches!(code, 3 | 4) {
                        check(&content)?;
                    }
                    return Ok(found);
                }
                // References to other servers are not followed.
                _ => {}
            }
        }
    }

    pub fn quit(&mut self) {
        let _ = self.send(&tlv(0x42, &[]));
    }
}

/// Checks an LDAPResult: code, matched name, message.
fn check(content: &[u8]) -> Result<()> {
    let (_, code, rest) = element(content)?;
    let (_, _, rest) = element(rest)?;
    let (_, message, _) = element(rest)?;
    let message = String::from_utf8_lossy(message);
    match number(code) {
        0 => Ok(()),
        49 => Err(err("LDAP: błędny login lub hasło")),
        32 => Err(err("LDAP: nie ma takiej bazy wyszukiwania")),
        n => Err(err(format!("LDAP: błąd {n} {message}"))),
    }
}

/// A search result as a contact; `None` when it has no address.
fn card(content: &[u8]) -> Result<Option<Card>> {
    let (_, _, rest) = element(content)?;
    let (_, mut list, _) = element(rest)?;
    let mut attributes: Vec<(String, Vec<String>)> = Vec::new();
    while !list.is_empty() {
        let (_, one, rest) = element(list)?;
        list = rest;
        let (_, name, set) = element(one)?;
        // `cn;lang-pl` is `cn` with an option.
        let name = String::from_utf8_lossy(name).to_lowercase();
        let name = name.split(';').next().unwrap_or_default().to_string();
        let (_, mut set, _) = element(set)?;
        let mut values = Vec::new();
        while !set.is_empty() {
            let (_, value, rest) = element(set)?;
            set = rest;
            // Control characters would break one-line fields.
            let value: String = String::from_utf8_lossy(value)
                .chars()
                .map(|c| if c.is_control() { ' ' } else { c })
                .collect();
            if !value.trim().is_empty() {
                values.push(value.trim().to_string());
            }
        }
        attributes.push((name, values));
    }
    let first = |names: &[&str]| {
        names
            .iter()
            .flat_map(|n| {
                attributes
                    .iter()
                    .filter(|(a, _)| a == &n.to_lowercase())
                    .flat_map(|(_, v)| v)
            })
            .next()
            .cloned()
            .unwrap_or_default()
    };
    let mut mails: Vec<String> = attributes
        .iter()
        .filter(|(a, _)| a == "mail")
        .flat_map(|(_, v)| v.clone())
        .filter(|m| crate::store::valid_email(m))
        .collect();
    if mails.is_empty() {
        return Ok(None);
    }
    let email = mails.remove(0);
    Ok(Some(Card {
        name: first(&["displayName", "cn"]),
        email,
        note: first(&["description"]),
        details: ContactDetails {
            first_name: first(&["givenName"]),
            last_name: first(&["sn"]),
            emails: mails,
            phone_work: first(&["telephoneNumber"]),
            phone_home: first(&["homePhone"]),
            phone_mobile: first(&["mobile"]),
            company: first(&["company", "o"]),
            job_title: first(&["title"]),
            street: first(&["street", "streetAddress"]),
            city: first(&["l"]),
            postal_code: first(&["postalCode"]),
            region: first(&["st"]),
            country: first(&["c"]),
            ..Default::default()
        },
        ..Default::default()
    }))
}

/// Company directories often have a certificate signed by the company itself, so the authorities
/// trusted by this computer count too.
fn connect(d: &Directory) -> Result<Ldap<TlsStream>> {
    let mut tcp = tcp_connect(&d.host, d.port)?;
    if d.security == Security::Starttls {
        Ldap::new(&mut tcp).start_tls()?;
    }
    Ok(Ldap::new(tls_trusting(&d.host, tcp, true)?))
}

/// Searches one directory.
pub fn find(d: &Directory, password: &str, query: &str) -> Result<Vec<Card>> {
    let mut c = connect(d)?;
    c.login(&d.user, password)?;
    let found = c.search(&d.base, query)?;
    c.quit();
    Ok(found)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;

    struct Scripted {
        input: Cursor<Vec<u8>>,
        output: Vec<u8>,
    }
    impl Read for Scripted {
        fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
            self.input.read(buf)
        }
    }
    impl Write for Scripted {
        fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
            self.output.extend_from_slice(buf);
            Ok(buf.len())
        }
        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }
    fn client(answers: Vec<Vec<u8>>) -> Ldap<Scripted> {
        Ldap::new(Scripted {
            input: Cursor::new(answers.concat()),
            output: Vec::new(),
        })
    }
    fn answer(id: u8, kind: u8, content: Vec<u8>) -> Vec<u8> {
        tlv(
            SEQUENCE,
            &[tlv(INTEGER, &[id]), tlv(kind, &content)].concat(),
        )
    }
    fn result(code: u8) -> Vec<u8> {
        [tlv(ENUM, &[code]), text(""), text("powód")].concat()
    }
    fn entry(attributes: &[(&str, &[&str])]) -> Vec<u8> {
        let list: Vec<u8> = attributes
            .iter()
            .flat_map(|(name, values)| {
                let set: Vec<u8> = values.iter().flat_map(|v| text(v)).collect();
                tlv(SEQUENCE, &[text(name), tlv(0x31, &set)].concat())
            })
            .collect();
        [text("uid=x"), tlv(SEQUENCE, &list)].concat()
    }

    #[test]
    fn finds_people_and_keeps_partial_results() {
        let long = "x".repeat(300);
        let mut c = client(vec![
            answer(1, 0x61, result(0)),
            answer(
                2,
                0x64,
                entry(&[
                    ("cn", &["Ola N"]),
                    ("displayName;lang-pl", &["Ola Nowak"]),
                    ("mail", &["ola@x.pl", "o.nowak@x.pl"]),
                    ("description", &[&long]),
                ]),
            ),
            answer(2, 0x64, entry(&[("cn", &["Bez adresu"])])),
            answer(2, 0x73, text("ldap://inny/")),
            answer(2, 0x65, result(4)),
        ]);
        c.login("cn=jan", "tajne").unwrap();
        let found = c.search("dc=x", "ola nowak").unwrap();
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].name, "Ola Nowak");
        assert_eq!(found[0].details.emails, ["o.nowak@x.pl"]);
        assert_eq!(found[0].note.len(), 300);
    }

    #[test]
    fn refusals_and_broken_answers_are_errors() {
        let mut c = client(vec![answer(1, 0x61, result(49))]);
        assert!(c
            .login("cn=jan", "x")
            .unwrap_err()
            .to_string()
            .contains("hasło"));
        // Never an anonymous login in place of the one the user asked for.
        let mut c = client(vec![]);
        assert!(c.login("cn=jan", "").is_err());
        assert!(c.stream.output.is_empty());
        for bytes in [
            &b"HTTP/1.1 400"[..],
            &[0x30, 0x84, 0xff, 0xff, 0xff, 0xff],
            &[0x30, 3, 2, 1, 1],
            &[0x30, 5, 2, 1, 1, 0x61, 9],
            &[0x30, 5, 2, 1, 1, 0x61, 0x80],
        ] {
            assert!(client(vec![bytes.to_vec()]).login("", "").is_err());
        }
    }
}
