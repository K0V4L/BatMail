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

#[cfg(test)]
mod tests {
    use super::*;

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
