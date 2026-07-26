use regex::Regex;
use std::sync::OnceLock;

pub fn redact_log(input: &str) -> String {
    static KEY_PATH: OnceLock<Regex> = OnceLock::new();
    static PASSWORD: OnceLock<Regex> = OnceLock::new();
    static TOKEN: OnceLock<Regex> = OnceLock::new();
    static PROXY_COMMAND: OnceLock<Regex> = OnceLock::new();

    let result = KEY_PATH
        .get_or_init(|| {
            Regex::new(r#"(?i)(identityfile|identity file|private key)[=\s:]+(?:"[^"]+"|\S+)"#)
                .expect("static identity regex is valid")
        })
        .replace_all(input, "$1=<redacted-path>");
    let result = PASSWORD
        .get_or_init(|| {
            Regex::new(r"(?i)(password|passphrase)[=\s:]+\S+")
                .expect("static password regex is valid")
        })
        .replace_all(&result, "$1=<redacted>");
    let result = TOKEN
        .get_or_init(|| {
            Regex::new(r"(?i)(token|secret)[=\s:]+\S+").expect("static token regex is valid")
        })
        .replace_all(&result, "$1=<redacted>")
        .into_owned();
    PROXY_COMMAND
        .get_or_init(|| {
            Regex::new(r"(?i)(executing proxy command|proxycommand)[=\s:]+.*$")
                .expect("static proxy command regex is valid")
        })
        .replace_all(&result, "$1=<redacted-command>")
        .into_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn removes_sensitive_values_but_keeps_diagnostic_text() {
        let line =
            r#"Permission denied. IdentityFile C:\Users\张三\.ssh\id_ed25519 password=hunter2"#;
        let output = redact_log(line);
        assert!(output.contains("Permission denied"));
        assert!(!output.contains("id_ed25519"));
        assert!(!output.contains("hunter2"));
    }

    #[test]
    fn removes_full_proxy_command() {
        let output = redact_log(
            "debug1: Executing proxy command: exec cloudflared access ssh --hostname secret",
        );
        assert!(!output.contains("cloudflared"));
        assert!(output.contains("<redacted-command>"));
    }
}
