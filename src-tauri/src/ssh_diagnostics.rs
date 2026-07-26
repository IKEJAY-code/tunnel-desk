pub fn is_forward_success(line: &str) -> bool {
    let lower = line.to_ascii_lowercase();
    lower.contains("remote forward success")
        || lower.contains("remote forwarding listening on")
        || lower.contains("remote connections from")
}

pub fn classify_ssh_error(line: &str) -> Option<&'static str> {
    let lower = line.to_ascii_lowercase();
    let patterns = [
        (
            "remote_port_in_use",
            ["remote port forwarding failed", "address already in use"].as_slice(),
        ),
        (
            "forwarding_prohibited",
            [
                "administratively prohibited",
                "port forwarding is disabled",
                "remote port forwarding failed for listen port",
            ]
            .as_slice(),
        ),
        (
            "permission_denied",
            ["permission denied", "no supported authentication methods"].as_slice(),
        ),
        (
            "host_key_failed",
            [
                "host key verification failed",
                "remote host identification has changed",
            ]
            .as_slice(),
        ),
        (
            "hostname_unresolved",
            ["could not resolve hostname", "name or service not known"].as_slice(),
        ),
        ("connection_refused", ["connection refused"].as_slice()),
        (
            "connection_timeout",
            ["connection timed out", "operation timed out"].as_slice(),
        ),
        (
            "network_unreachable",
            ["network is unreachable", "no route to host"].as_slice(),
        ),
        (
            "connection_closed",
            ["connection closed", "connection reset", "broken pipe"].as_slice(),
        ),
    ];
    patterns.iter().find_map(|(code, needles)| {
        needles
            .iter()
            .any(|needle| lower.contains(needle))
            .then_some(*code)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn maps_common_ssh_failures() {
        assert_eq!(
            classify_ssh_error("Warning: remote port forwarding failed for listen port 7922"),
            Some("remote_port_in_use")
        );
        assert_eq!(
            classify_ssh_error("root@example: Permission denied (publickey)."),
            Some("permission_denied")
        );
        assert_eq!(
            classify_ssh_error("ssh: Could not resolve hostname bad: Name or service not known"),
            Some("hostname_unresolved")
        );
    }

    #[test]
    fn recognizes_verbose_forward_confirmation() {
        assert!(is_forward_success(
            "debug1: remote forward success for: listen 127.0.0.1 port 7922"
        ));
    }
}
