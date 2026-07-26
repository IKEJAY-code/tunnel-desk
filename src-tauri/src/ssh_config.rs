use crate::{
    error::{AppError, AppResult},
    models::SshHost,
};
use directories::UserDirs;
use glob::glob;
use regex::Regex;
use std::{
    collections::{BTreeSet, HashMap, HashSet},
    env, fs,
    path::{Path, PathBuf},
    sync::OnceLock,
};

#[derive(Debug, Clone)]
struct Directive {
    key: String,
    value: String,
    source: PathBuf,
}

#[derive(Debug, Clone)]
pub struct ParsedSshConfig {
    pub hosts: Vec<SshHost>,
    pub source_files: Vec<PathBuf>,
}

pub fn default_config_path() -> PathBuf {
    UserDirs::new()
        .map(|dirs| dirs.home_dir().join(".ssh").join("config"))
        .unwrap_or_else(|| PathBuf::from(".ssh").join("config"))
}

pub fn parse_ssh_config(root: &Path) -> AppResult<ParsedSshConfig> {
    if !root.exists() {
        return Ok(ParsedSshConfig {
            hosts: Vec::new(),
            source_files: vec![root.to_path_buf()],
        });
    }

    let home = UserDirs::new()
        .map(|dirs| dirs.home_dir().to_path_buf())
        .unwrap_or_else(|| root.parent().unwrap_or(Path::new(".")).to_path_buf());
    let mut directives = Vec::new();
    let mut sources = BTreeSet::new();
    let mut stack = HashSet::new();
    parse_file(root, &home, &mut directives, &mut sources, &mut stack)?;

    let mut aliases = Vec::new();
    let mut seen = HashSet::new();
    for directive in &directives {
        if directive.key != "host" {
            continue;
        }
        for token in split_tokens(&directive.value) {
            if token.starts_with('!')
                || token.starts_with('-')
                || token.contains('*')
                || token.contains('?')
                || token.trim().is_empty()
            {
                continue;
            }
            let normalized = token.to_ascii_lowercase();
            if seen.insert(normalized) {
                aliases.push(token);
            }
        }
    }

    let source_files: Vec<PathBuf> = sources.into_iter().collect();
    let hosts = aliases
        .into_iter()
        .map(|alias| evaluate_host(&alias, &directives, &source_files))
        .collect();
    Ok(ParsedSshConfig {
        hosts,
        source_files,
    })
}

fn parse_file(
    path: &Path,
    home: &Path,
    output: &mut Vec<Directive>,
    sources: &mut BTreeSet<PathBuf>,
    stack: &mut HashSet<PathBuf>,
) -> AppResult<()> {
    let normalized = fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
    if !stack.insert(normalized.clone()) {
        return Ok(());
    }
    sources.insert(normalized.clone());

    let bytes = fs::read(path).map_err(|source| AppError::io(path, source))?;
    let content = String::from_utf8(bytes)
        .map_err(|_| AppError::Config(format!("ssh_config_not_utf8:{}", path.display())))?;
    let content = content.strip_prefix('\u{feff}').unwrap_or(&content);

    for line in content.lines() {
        let Some((key, value)) = parse_line(line) else {
            continue;
        };
        if key == "include" {
            for pattern in split_tokens(&value) {
                for included in resolve_include(&pattern, path, home)? {
                    parse_file(&included, home, output, sources, stack)?;
                }
            }
        } else {
            output.push(Directive {
                key,
                value,
                source: normalized.clone(),
            });
        }
    }
    stack.remove(&normalized);
    Ok(())
}

fn parse_line(line: &str) -> Option<(String, String)> {
    let mut quoted = false;
    let mut comment_at = None;
    let mut previous_whitespace = true;
    for (index, character) in line.char_indices() {
        match character {
            '"' => quoted = !quoted,
            '#' if !quoted && previous_whitespace => {
                comment_at = Some(index);
                break;
            }
            _ => {}
        }
        previous_whitespace = character.is_whitespace();
    }
    let clean = &line[..comment_at.unwrap_or(line.len())];
    let clean = clean.trim();
    if clean.is_empty() {
        return None;
    }

    let separator = clean
        .char_indices()
        .find(|(_, ch)| ch.is_whitespace() || *ch == '=')
        .map(|(index, _)| index);
    let (key, value) = match separator {
        Some(index) => (
            &clean[..index],
            clean[index..].trim_start_matches([' ', '\t', '=']),
        ),
        None => (clean, ""),
    };
    if key.is_empty() || value.is_empty() {
        return None;
    }
    Some((key.to_ascii_lowercase(), value.trim().to_string()))
}

fn split_tokens(value: &str) -> Vec<String> {
    let mut result = Vec::new();
    let mut current = String::new();
    let mut quoted = false;
    for character in value.chars() {
        match character {
            '"' => quoted = !quoted,
            ch if ch.is_whitespace() && !quoted => {
                if !current.is_empty() {
                    result.push(std::mem::take(&mut current));
                }
            }
            ch => current.push(ch),
        }
    }
    if !current.is_empty() {
        result.push(current);
    }
    result
}

fn resolve_include(pattern: &str, including_file: &Path, home: &Path) -> AppResult<Vec<PathBuf>> {
    let expanded = expand_path(pattern, home, |name| env::var(name).ok());
    let raw_path = PathBuf::from(expanded);
    let absolute = if raw_path.is_absolute() || looks_like_windows_absolute(&raw_path) {
        raw_path
    } else {
        including_file
            .parent()
            .unwrap_or(Path::new("."))
            .join(raw_path)
    };
    let pattern_text = absolute.to_string_lossy().into_owned();
    if pattern_text.contains('*') || pattern_text.contains('?') || pattern_text.contains('[') {
        let paths = glob(&pattern_text)
            .map_err(|error| AppError::Config(format!("invalid_include_pattern:{error}")))?
            .filter_map(Result::ok)
            .filter(|path| path.is_file())
            .collect();
        Ok(paths)
    } else if absolute.is_file() {
        Ok(vec![absolute])
    } else {
        Ok(Vec::new())
    }
}

fn looks_like_windows_absolute(path: &Path) -> bool {
    let text = path.to_string_lossy().as_bytes().to_vec();
    text.len() > 2 && text[1] == b':' && matches!(text[2], b'\\' | b'/')
}

fn expand_path<F>(input: &str, home: &Path, lookup: F) -> String
where
    F: Fn(&str) -> Option<String>,
{
    static WINDOWS_ENV: OnceLock<Regex> = OnceLock::new();
    static DOLLAR_ENV: OnceLock<Regex> = OnceLock::new();
    let mut expanded = input.to_string();

    if expanded == "~" {
        expanded = home.to_string_lossy().into_owned();
    } else if let Some(rest) = expanded
        .strip_prefix("~/")
        .or_else(|| expanded.strip_prefix("~\\"))
    {
        expanded = home.join(rest).to_string_lossy().into_owned();
    }

    expanded = WINDOWS_ENV
        .get_or_init(|| Regex::new(r"%([^%]+)%").expect("static env regex is valid"))
        .replace_all(&expanded, |captures: &regex::Captures<'_>| {
            lookup(&captures[1]).unwrap_or_else(|| captures[0].to_string())
        })
        .into_owned();
    DOLLAR_ENV
        .get_or_init(|| {
            Regex::new(r"\$\{([A-Za-z_][A-Za-z0-9_]*)\}|\$([A-Za-z_][A-Za-z0-9_]*)")
                .expect("static dollar env regex is valid")
        })
        .replace_all(&expanded, |captures: &regex::Captures<'_>| {
            let name = captures
                .get(1)
                .or_else(|| captures.get(2))
                .map(|item| item.as_str())
                .unwrap_or_default();
            lookup(name).unwrap_or_else(|| captures[0].to_string())
        })
        .into_owned()
}

fn evaluate_host(alias: &str, directives: &[Directive], sources: &[PathBuf]) -> SshHost {
    let mut active = true;
    let mut values = HashMap::<String, String>::new();
    let mut identity_files = Vec::new();
    let mut matched_sources = BTreeSet::new();

    for directive in directives {
        if directive.key == "host" {
            active = host_patterns_match(alias, &split_tokens(&directive.value));
            continue;
        }
        if directive.key == "match" {
            active = false;
            continue;
        }
        if !active {
            continue;
        }
        matched_sources.insert(directive.source.clone());
        if directive.key == "identityfile" {
            if !identity_files.contains(&directive.value) {
                identity_files.push(directive.value.clone());
            }
        } else {
            values
                .entry(directive.key.clone())
                .or_insert_with(|| directive.value.clone());
        }
    }

    let port = values
        .get("port")
        .and_then(|value| value.parse::<u16>().ok())
        .filter(|port| *port > 0)
        .unwrap_or(22);
    let source_files = if matched_sources.is_empty() {
        sources.to_vec()
    } else {
        matched_sources.into_iter().collect()
    };
    SshHost {
        alias: alias.to_string(),
        host_name: values
            .remove("hostname")
            .unwrap_or_else(|| alias.to_string())
            .replace("%h", alias),
        user: values.remove("user"),
        port,
        identity_files,
        proxy_jump: values.remove("proxyjump"),
        proxy_command: values.remove("proxycommand"),
        server_alive_interval: values
            .remove("serveraliveinterval")
            .and_then(|value| value.parse().ok()),
        server_alive_count_max: values
            .remove("serveralivecountmax")
            .and_then(|value| value.parse().ok()),
        source_files,
    }
}

fn host_patterns_match(host: &str, patterns: &[String]) -> bool {
    let mut matched = false;
    for pattern in patterns {
        if let Some(negated) = pattern.strip_prefix('!') {
            if wildcard_match(host, negated) {
                return false;
            }
        } else if wildcard_match(host, pattern) {
            matched = true;
        }
    }
    matched
}

fn wildcard_match(value: &str, pattern: &str) -> bool {
    let value: Vec<char> = value.to_ascii_lowercase().chars().collect();
    let pattern: Vec<char> = pattern.to_ascii_lowercase().chars().collect();
    let mut table = vec![vec![false; value.len() + 1]; pattern.len() + 1];
    table[0][0] = true;
    for pattern_index in 1..=pattern.len() {
        if pattern[pattern_index - 1] == '*' {
            table[pattern_index][0] = table[pattern_index - 1][0];
        }
        for value_index in 1..=value.len() {
            table[pattern_index][value_index] = match pattern[pattern_index - 1] {
                '*' => {
                    table[pattern_index - 1][value_index] || table[pattern_index][value_index - 1]
                }
                '?' => table[pattern_index - 1][value_index - 1],
                character => {
                    character == value[value_index - 1] && table[pattern_index - 1][value_index - 1]
                }
            };
        }
    }
    table[pattern.len()][value.len()]
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use tempfile::tempdir;

    #[test]
    fn parses_basic_and_multiple_hosts() {
        let dir = tempdir().expect("temp directory");
        let config = dir.path().join("config");
        fs::write(
            &config,
            r#"
              # comment
              Host prod prod-alt
                HostName example.com
                User root
                Port 2222
                IdentityFile "~/.ssh/id prod"
            "#,
        )
        .expect("write config");

        let parsed = parse_ssh_config(&config).expect("parse");
        assert_eq!(parsed.hosts.len(), 2);
        assert_eq!(parsed.hosts[0].alias, "prod");
        assert_eq!(parsed.hosts[0].host_name, "example.com");
        assert_eq!(parsed.hosts[0].user.as_deref(), Some("root"));
        assert_eq!(parsed.hosts[0].port, 2222);
    }

    #[test]
    fn merges_host_star_but_does_not_list_it() {
        let dir = tempdir().expect("temp directory");
        let config = dir.path().join("config");
        fs::write(
            &config,
            r#"
              Host *
                User shared
                ServerAliveInterval 45
              Host app
                HostName app.internal
            "#,
        )
        .expect("write config");

        let parsed = parse_ssh_config(&config).expect("parse");
        assert_eq!(parsed.hosts.len(), 1);
        assert_eq!(parsed.hosts[0].alias, "app");
        assert_eq!(parsed.hosts[0].user.as_deref(), Some("shared"));
        assert_eq!(parsed.hosts[0].server_alive_interval, Some(45));
    }

    #[test]
    fn first_obtained_value_wins() {
        let dir = tempdir().expect("temp directory");
        let config = dir.path().join("config");
        fs::write(
            &config,
            r#"
              Host app
                User specific
              Host *
                User default
                Port 2200
            "#,
        )
        .expect("write config");
        let host = &parse_ssh_config(&config).expect("parse").hosts[0];
        assert_eq!(host.user.as_deref(), Some("specific"));
        assert_eq!(host.port, 2200);
    }

    #[test]
    fn expands_relative_include_and_chinese_path() {
        let dir = tempdir().expect("temp directory");
        let include_dir = dir.path().join("配置");
        fs::create_dir(&include_dir).expect("create include directory");
        fs::write(
            include_dir.join("服务器.conf"),
            "Host cn\n  HostName cn.example.com\n",
        )
        .expect("write include");
        let config = dir.path().join("config");
        fs::write(&config, "Include 配置/*.conf\n").expect("write config");

        let parsed = parse_ssh_config(&config).expect("parse");
        assert_eq!(parsed.hosts.len(), 1);
        assert_eq!(parsed.hosts[0].alias, "cn");
    }

    #[test]
    fn expands_windows_and_dollar_environment_variables() {
        let home = Path::new(r"C:\Users\张三");
        let values = HashMap::from([("USERPROFILE", r"C:\Users\张三"), ("SSH_DIR", "work-ssh")]);
        let expanded = expand_path(
            r"%USERPROFILE%\.ssh\$SSH_DIR\${SSH_DIR}\config",
            home,
            |name| values.get(name).map(|value| value.to_string()),
        );
        assert_eq!(expanded, r"C:\Users\张三\.ssh\work-ssh\work-ssh\config");
        assert!(looks_like_windows_absolute(Path::new(&expanded)));
    }

    #[test]
    fn handles_duplicate_alias_and_wildcards() {
        let dir = tempdir().expect("temp directory");
        let config = dir.path().join("config");
        fs::write(
            &config,
            "Host app *.internal\n  User first\nHost app\n  Port 2222\n",
        )
        .expect("write config");
        let parsed = parse_ssh_config(&config).expect("parse");
        assert_eq!(parsed.hosts.len(), 1);
        assert_eq!(parsed.hosts[0].alias, "app");
        assert_eq!(parsed.hosts[0].port, 2222);
    }
}
