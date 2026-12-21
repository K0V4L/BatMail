//! Attachment limits and safe display/save names.

pub const MAX_ATTACHMENT_BYTES: usize = 15 * 1024 * 1024;
pub const MAX_ATTACHMENTS: usize = 1024;

pub fn safe_filename(name: &str) -> String {
    let basename = name.rsplit(['/', '\\']).next().unwrap_or("");
    let sanitized: String = basename
        .chars()
        .filter(|c| !c.is_control() && !matches!(*c, '\u{200e}' | '\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}' | '\u{feff}'))
        .map(|c| if matches!(c, ':' | '*' | '?' | '"' | '<' | '>' | '|') { '_' } else { c })
        .collect();
    let sanitized = sanitized.trim().trim_start_matches('.').trim();
    let mut result = String::new();
    for c in sanitized.chars() {
        if result.len() + c.len_utf8() > 200 {
            break;
        }
        result.push(c);
    }
    if result.is_empty() {
        "zalacznik".into()
    } else {
        result
    }
}

/// Extensions that run code when opened (macOS first, plus common cross-platform ones). Opening
/// such a file from mail needs an explicit confirmation, like The Bat!'s warning.
const RISKY_EXTENSIONS: &[&str] = &[
    "app",
    "command",
    "tool",
    "sh",
    "bash",
    "zsh",
    "csh",
    "ksh",
    "pkg",
    "mpkg",
    "dmg",
    "scpt",
    "scptd",
    "applescript",
    "workflow",
    "action",
    "terminal",
    "jar",
    "py",
    "pl",
    "rb",
    "php",
    "js",
    "jse",
    "vbs",
    "vbe",
    "wsf",
    "ps1",
    "bat",
    "cmd",
    "com",
    "exe",
    "msi",
    "scr",
    "pif",
    "cpl",
    "hta",
    "lnk",
    "reg",
    "inf",
    "url",
    "webloc",
    "fileloc",
    "inetloc",
    "dylib",
    "kext",
    "prefpane",
    "saver",
    "plugin",
    "iso",
    "img",
    "mobileconfig",
    "shortcut",
    "osax",
    "xpc",
    "appex",
    "bundle",
    "service",
    "xip",
    "sparseimage",
    "sparsebundle",
    "cdr",
    "jnlp",
    "desktop",
    "docm",
    "xlsm",
    "pptm",
];

/// True when opening the attachment could run code (by extension, or by an executable MIME type).
pub fn is_risky(filename: &str, content_type: &str) -> bool {
    let ext = filename
        .rsplit_once('.')
        .map(|(_, e)| e.trim().to_ascii_lowercase());
    let ct = content_type.to_ascii_lowercase();
    ext.is_some_and(|e| RISKY_EXTENSIONS.contains(&e.as_str()))
        || ct.contains("executable")
        || ct.contains("x-msdownload")
        || ct.contains("x-sh")
        || ct.contains("x-apple-diskimage")
        || ct.contains("java-archive")
}

/// Picks a name in `taken` that does not repeat: `a.txt`, `a (2).txt`, `a (3).txt`…
pub fn unique_name(name: &str, taken: &mut std::collections::HashSet<String>) -> String {
    let (stem, ext) = match name.rsplit_once('.') {
        Some((s, e)) if !s.is_empty() => (s.to_string(), format!(".{e}")),
        _ => (name.to_string(), String::new()),
    };
    let mut candidate = name.to_string();
    let mut n = 2;
    while !taken.insert(candidate.to_lowercase()) {
        candidate = format!("{stem} ({n}){ext}");
        n += 1;
    }
    candidate
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn risky_files_are_detected() {
        assert!(is_risky("Faktura.pdf.app", "application/octet-stream"));
        assert!(is_risky("run.COMMAND", "text/plain"));
        assert!(is_risky("x.bin", "application/x-msdownload"));
        assert!(is_risky("wifi.mobileconfig", "application/octet-stream"));
        assert!(is_risky("Faktura.shortcut", "application/octet-stream"));
        assert!(!is_risky("faktura.pdf", "application/pdf"));
        assert!(!is_risky("strona.html", "text/html"));
        assert!(!is_risky("bez_rozszerzenia", "application/octet-stream"));
    }

    #[test]
    fn unique_names_do_not_overwrite_each_other() {
        let mut taken = std::collections::HashSet::new();
        assert_eq!(unique_name("a.txt", &mut taken), "a.txt");
        assert_eq!(unique_name("A.txt", &mut taken), "A (2).txt");
        assert_eq!(unique_name("a.txt", &mut taken), "a (3).txt");
        assert_eq!(unique_name("README", &mut taken), "README");
        assert_eq!(unique_name("README", &mut taken), "README (2)");
    }

    #[test]
    fn hostile_names_cannot_escape_or_create_hidden_files() {
        assert_eq!(safe_filename("../../secret.txt"), "secret.txt");
        assert_eq!(safe_filename("C:\\Windows\\evil.txt"), "evil.txt");
        assert_eq!(safe_filename("../..\0"), "zalacznik");
        assert_eq!(safe_filename(".\n./.hidden"), "hidden");
        assert_eq!(safe_filename("a:b?.txt"), "a_b_.txt");
        assert_eq!(safe_filename("photo\u{202e}gpj.exe"), "photogpj.exe");
        assert!(safe_filename(&"ż".repeat(150)).len() <= 200);
    }
}
