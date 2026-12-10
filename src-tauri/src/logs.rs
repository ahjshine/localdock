//! Log line cleanup: ANSI stripping, secret redaction, startup-failure explanations.
use serde::Serialize;

pub const MAX_LINES: usize = 3000;

#[derive(Serialize, Clone, Debug)]
pub struct LogLine {
    pub ts: u64,
    /// "out" | "err" | "sys"
    pub stream: &'static str,
    pub text: String,
}

pub fn strip_ansi(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut it = s.chars().peekable();
    while let Some(c) = it.next() {
        if c == '\u{1b}' {
            if it.peek() == Some(&'[') {
                it.next();
                for d in it.by_ref() { if ('\u{40}'..='\u{7e}').contains(&d) { break; } }
            } else if it.peek() == Some(&']') {
                // OSC sequence, ends with BEL or ESC \
                for d in it.by_ref() { if d == '\u{07}' || d == '\\' { break; } }
            }
            continue;
        }
        if c == '\r' || (c.is_control() && c != '\t') { continue; }
        out.push(c);
    }
    out
}

const KEYS: &[&str] = &[
    "password", "passwd", "secret", "token", "api_key", "apikey", "api-key", "authorization",
    "private_key", "access_key", "client_secret", "session_secret", "jwt",
];

/// Masks values that look like credentials: `password=...`, `"token": "..."`, `Bearer ...`, `scheme://user:pass@`.
pub fn redact(line: &str) -> String {
    let lower = line.to_ascii_lowercase();
    let bytes = line.as_bytes();
    let mut mask = vec![false; bytes.len()];

    let mark_value =|start: usize, mask: &mut Vec<bool>| {
        let mut i = start;
        while i < bytes.len() && matches!(bytes[i], b' ' | b'"' | b'\'') { i += 1; }
        let s = i;
        while i < bytes.len() && !matches!(bytes[i], b' ' | b'"' | b'\'' | b',' | b'}' | b';' | b'&' | b')') { i += 1; }
        if i > s { for m in &mut mask[s..i] { *m = true; } }
    };

    for key in KEYS {
        let mut from = 0;
        while let Some(pos) = lower[from..].find(key) {
            let mut i = from + pos + key.len();
            from = i;
            // allow suffixes like SECRET_KEY / tokenValue before the separator
            while i < bytes.len() && (bytes[i].is_ascii_alphanumeric() || bytes[i] == b'_') { i += 1; }
            while i < bytes.len() && matches!(bytes[i], b'"' | b'\'' | b' ') { i += 1; }
            if i < bytes.len() && (bytes[i] == b'=' || bytes[i] == b':') {
                mark_value(i + 1, &mut mask);
            }
        }
    }
    let mut from = 0;
    while let Some(pos) = lower[from..].find("bearer ") {
        let i = from + pos + 7;
        mark_value(i, &mut mask);
        from = i;
    }
    // URL credentials: scheme://user:pass@host
    let mut from = 0;
    while let Some(pos) = line[from..].find("://") {
        let s = from + pos + 3;
        from = s;
        let end = line[s..].find(|c: char| c == '/' || c.is_whitespace()).map(|e| s + e).unwrap_or(line.len());
        if let Some(at) = line[s..end].rfind('@') {
            if let Some(colon) = line[s..s + at].find(':') {
                for m in &mut mask[s + colon + 1..s + at] { *m = true; }
            }
        }
    }

    if !mask.iter().any(|m| *m) { return line.to_string(); }
    let mut out = String::with_capacity(line.len());
    let mut in_mask = false;
    for (i, ch) in line.char_indices() {
        if mask[i] {
            if !in_mask { out.push_str("•••"); in_mask = true; }
        } else {
            in_mask = false;
            out.push(ch);
        }
    }
    out
}

/// Turns the last output of a failed process into a human explanation.
pub fn explain(lines: &[String]) -> Option<String> {
    let all = lines.join("\n");
    let l = all.to_ascii_lowercase();
    let rules: &[(&str, &str)] = &[
        ("eaddrinuse", "The port is already in use by another process."),
        ("address already in use", "The port is already in use by another process."),
        ("cannot find module", "A module is missing. Dependencies may not be installed, or the project needs a build step first."),
        ("err_module_not_found", "A module is missing. Dependencies may not be installed, or the project needs a build step first."),
        ("is not recognized as an internal or external command", "A command in the startup script isn't installed or isn't on PATH."),
        ("econnrefused", "A service this project depends on (often a database or Redis) refused the connection. Is it running?"),
        ("access denied for user", "The database rejected the credentials in the project's environment file."),
        ("password authentication failed", "The database rejected the credentials in the project's environment file."),
        ("enoent", "A file or directory the project expects is missing."),
        ("missing script", "The npm script in the startup command doesn't exist in package.json."),
        ("modulenotfounderror", "A Python package is missing. Is the right virtual environment selected?"),
        ("eacces", "Permission denied, often because a port below 1024 or a protected file was used."),
    ];
    rules.iter().find(|(k, _)| l.contains(k)).map(|(_, v)| v.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ansi() {
        assert_eq!(strip_ansi("\u{1b}[32mok\u{1b}[0m done\r"), "ok done");
    }

    #[test]
    fn redaction() {
        assert_eq!(redact("DB_PASSWORD=hunter2 next"), "DB_PASSWORD=••• next");
        assert_eq!(redact(r#"{"token": "abc.def", "x": 1}"#), r#"{"token": "•••", "x": 1}"#);
        assert_eq!(redact("Authorization: Bearer eyJhbGci"), "Authorization: ••• •••");
        assert_eq!(redact("postgres://app:s3cret@localhost:5432/db"), "postgres://app:•••@localhost:5432/db");
        assert_eq!(redact("Server listening on http://0.0.0.0:4100"), "Server listening on http://0.0.0.0:4100");
        assert_eq!(redact("token refresh scheduled"), "token refresh scheduled");
    }

    #[test]
    fn explanations() {
        assert!(explain(&["Error: listen EADDRINUSE: address already in use :::3000".into()]).unwrap().contains("port"));
        assert!(explain(&["all good".into()]).is_none());
    }
}
