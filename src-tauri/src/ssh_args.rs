use crate::models::{SshHost, TunnelConfig};

pub fn build_tunnel_args(tunnel: &TunnelConfig, host: &SshHost) -> Vec<String> {
    let forward = format!(
        "{}:{}:{}:{}",
        forward_address(&tunnel.remote_address),
        tunnel.remote_port,
        forward_address(&tunnel.local_address),
        tunnel.local_port
    );
    let mut args = vec![
        "-v".into(),
        "-N".into(),
        "-T".into(),
        "-R".into(),
        forward,
        "-o".into(),
        "ExitOnForwardFailure=yes".into(),
        "-o".into(),
        "BatchMode=no".into(),
    ];

    if host.server_alive_interval.is_none() {
        args.extend(["-o".into(), "ServerAliveInterval=30".into()]);
    }
    if host.server_alive_count_max.is_none() {
        args.extend(["-o".into(), "ServerAliveCountMax=3".into()]);
    }
    args.push(tunnel.ssh_host.clone());
    args
}

fn forward_address(address: &str) -> String {
    if address.contains(':') && !address.starts_with('[') {
        format!("[{address}]")
    } else {
        address.to_string()
    }
}

pub fn redacted_args(args: &[String]) -> Vec<String> {
    let mut redacted = Vec::with_capacity(args.len());
    let mut redact_next = false;
    for arg in args {
        if redact_next {
            redacted.push("<redacted-path>".into());
            redact_next = false;
            continue;
        }
        if matches!(arg.as_str(), "-i" | "-F" | "-J") {
            redacted.push(arg.clone());
            redact_next = true;
        } else if arg.to_ascii_lowercase().contains("proxycommand=") {
            redacted.push("ProxyCommand=<redacted>".into());
        } else {
            redacted.push(arg.clone());
        }
    }
    redacted
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    fn host() -> SshHost {
        SshHost {
            alias: "5000".into(),
            host_name: "example.com".into(),
            user: Some("root".into()),
            port: 22,
            identity_files: Vec::new(),
            proxy_jump: None,
            proxy_command: None,
            server_alive_interval: None,
            server_alive_count_max: None,
            source_files: vec![PathBuf::from("config")],
        }
    }

    #[test]
    fn builds_remote_forward_as_argument_array() {
        let tunnel = TunnelConfig::new("proxy", "5000");
        let args = build_tunnel_args(&tunnel, &host());
        assert!(args.windows(2).any(|pair| {
            pair == [
                "-R".to_string(),
                "127.0.0.1:7922:127.0.0.1:7897".to_string(),
            ]
        }));
        assert_eq!(args.last().map(String::as_str), Some("5000"));
        assert!(args.windows(2).any(|pair| pair == ["-o", "BatchMode=no"]));
        assert!(!args.iter().any(|arg| arg == "BatchMode=yes"));
    }

    #[test]
    fn respects_alive_options_already_in_config() {
        let tunnel = TunnelConfig::new("proxy", "5000");
        let mut configured_host = host();
        configured_host.server_alive_interval = Some(10);
        configured_host.server_alive_count_max = Some(6);
        let args = build_tunnel_args(&tunnel, &configured_host);
        assert!(!args.iter().any(|arg| arg.starts_with("ServerAlive")));
    }

    #[test]
    fn brackets_ipv6_addresses_in_forward_specification() {
        let mut tunnel = TunnelConfig::new("ipv6", "5000");
        tunnel.local_address = "::1".into();
        tunnel.remote_address = "::".into();
        let args = build_tunnel_args(&tunnel, &host());
        assert!(args.iter().any(|arg| arg == "[::]:7922:[::1]:7897"));
    }
}
