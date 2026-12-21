//! Server settings of popular mail providers, filled in by the new-account wizard from the
//! address (The Bat! does the same in Account > New). Unknown domains get the usual
//! `imap.<domain>` / `smtp.<domain>` guess, which the user checks with "Test connection".

use crate::imap::Security;
use serde::Serialize;

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Preset {
    /// Provider name shown in the wizard; empty for a guess.
    pub provider: String,
    pub imap_host: String,
    pub imap_port: u16,
    pub imap_security: Security,
    pub smtp_host: String,
    pub smtp_port: u16,
    pub smtp_security: Security,
    /// Key of a note for the user (translated in the UI): `app_password` (an app-specific
    /// password is needed), `oauth_only` (password login is switched off by the provider),
    /// `gmail` (use the Gmail section instead), `guess` (settings not known, only guessed).
    pub note: String,
}

struct Known {
    provider: &'static str,
    domains: &'static [&'static str],
    imap: (&'static str, u16, Security),
    smtp: (&'static str, u16, Security),
    note: &'static str,
}

use Security::{Starttls, Tls};

const KNOWN: &[Known] = &[
    Known {
        provider: "WP",
        domains: &["wp.pl"],
        imap: ("imap.wp.pl", 993, Tls),
        smtp: ("smtp.wp.pl", 465, Tls),
        note: "",
    },
    Known {
        provider: "o2",
        domains: &["o2.pl", "tlen.pl", "go2.pl"],
        imap: ("poczta.o2.pl", 993, Tls),
        smtp: ("poczta.o2.pl", 465, Tls),
        note: "",
    },
    Known {
        provider: "Onet",
        domains: &[
            "onet.pl",
            "op.pl",
            "vp.pl",
            "onet.eu",
            "poczta.onet.pl",
            "poczta.onet.eu",
            "onet.com.pl",
            "spoko.pl",
            "autograf.pl",
            "buziaczek.pl",
        ],
        imap: ("imap.poczta.onet.pl", 993, Tls),
        smtp: ("smtp.poczta.onet.pl", 465, Tls),
        note: "",
    },
    Known {
        provider: "Interia",
        domains: &[
            "interia.pl",
            "interia.eu",
            "interia.com",
            "poczta.fm",
            "intmail.pl",
            "adresik.net",
            "vip.interia.pl",
            "ogarnij.se",
            "pisz.to",
            "pacz.to",
            "interiowy.pl",
            "akcja.pl",
            "czateria.pl",
            "playinteria.pl",
        ],
        imap: ("poczta.interia.pl", 993, Tls),
        smtp: ("poczta.interia.pl", 465, Tls),
        note: "",
    },
    Known {
        provider: "iCloud",
        domains: &["icloud.com", "me.com", "mac.com"],
        imap: ("imap.mail.me.com", 993, Tls),
        smtp: ("smtp.mail.me.com", 587, Starttls),
        note: "app_password",
    },
    Known {
        provider: "Yahoo",
        domains: &[
            "yahoo.com",
            "yahoo.pl",
            "yahoo.co.uk",
            "yahoo.de",
            "ymail.com",
        ],
        imap: ("imap.mail.yahoo.com", 993, Tls),
        smtp: ("smtp.mail.yahoo.com", 465, Tls),
        note: "app_password",
    },
    Known {
        provider: "AOL",
        domains: &["aol.com"],
        imap: ("imap.aol.com", 993, Tls),
        smtp: ("smtp.aol.com", 465, Tls),
        note: "app_password",
    },
    Known {
        provider: "Fastmail",
        domains: &["fastmail.com", "fastmail.fm"],
        imap: ("imap.fastmail.com", 993, Tls),
        smtp: ("smtp.fastmail.com", 465, Tls),
        note: "app_password",
    },
    Known {
        provider: "GMX",
        domains: &["gmx.com", "gmx.net", "gmx.de", "gmx.at", "gmx.ch"],
        imap: ("imap.gmx.net", 993, Tls),
        smtp: ("mail.gmx.net", 587, Starttls),
        note: "",
    },
    Known {
        provider: "Zoho",
        domains: &["zoho.com", "zohomail.com", "zohomail.eu", "zoho.eu"],
        imap: ("imap.zoho.eu", 993, Tls),
        smtp: ("smtp.zoho.eu", 465, Tls),
        note: "",
    },
    Known {
        provider: "Outlook.com",
        domains: &[
            "outlook.com",
            "outlook.pl",
            "hotmail.com",
            "live.com",
            "msn.com",
        ],
        imap: ("outlook.office365.com", 993, Tls),
        smtp: ("smtp-mail.outlook.com", 587, Starttls),
        note: "oauth_only",
    },
    Known {
        provider: "Gmail",
        domains: &["gmail.com", "googlemail.com"],
        imap: ("imap.gmail.com", 993, Tls),
        smtp: ("smtp.gmail.com", 465, Tls),
        note: "gmail",
    },
];

fn domain(email: &str) -> Option<String> {
    let d = email
        .trim()
        .rsplit_once('@')?
        .1
        .trim()
        .trim_end_matches('.')
        .to_ascii_lowercase();
    (!d.is_empty() && d.contains('.') && !d.contains(char::is_whitespace)).then_some(d)
}

/// Settings for an address, or `None` when it has no domain yet.
pub fn preset_for(email: &str) -> Option<Preset> {
    let d = domain(email)?;
    let make = |provider: &str,
                imap: (&str, u16, Security),
                smtp: (&str, u16, Security),
                note: &str| Preset {
        provider: provider.into(),
        imap_host: imap.0.into(),
        imap_port: imap.1,
        imap_security: imap.2,
        smtp_host: smtp.0.into(),
        smtp_port: smtp.1,
        smtp_security: smtp.2,
        note: note.into(),
    };
    Some(
        match KNOWN.iter().find(|k| k.domains.contains(&d.as_str())) {
            Some(k) => make(k.provider, k.imap, k.smtp, k.note),
            None => make(
                "",
                (&format!("imap.{d}"), 993, Tls),
                (&format!("smtp.{d}"), 465, Tls),
                "guess",
            ),
        },
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn known_providers_and_a_guess_for_the_rest() {
        let wp = preset_for("Jan.Kowalski@WP.pl").unwrap();
        assert_eq!(
            (wp.imap_host.as_str(), wp.imap_port, wp.smtp_port),
            ("imap.wp.pl", 993, 465)
        );
        assert_eq!(preset_for("x@op.pl").unwrap().provider, "Onet");
        let icloud = preset_for("a@me.com").unwrap();
        assert_eq!(
            (icloud.smtp_security, icloud.note.as_str()),
            (Security::Starttls, "app_password")
        );
        assert_eq!(preset_for("a@hotmail.com").unwrap().note, "oauth_only");
        let other = preset_for("biuro@moja-firma.com.pl").unwrap();
        assert_eq!(
            (
                other.imap_host.as_str(),
                other.smtp_host.as_str(),
                other.note.as_str()
            ),
            ("imap.moja-firma.com.pl", "smtp.moja-firma.com.pl", "guess")
        );
        assert!(
            preset_for("jan@").is_none()
                && preset_for("jan").is_none()
                && preset_for("a@localhost").is_none()
        );
    }
}
