use crate::models::PortTestResult;
use std::time::{Duration, Instant};
use tokio::{net::TcpStream, time::timeout};

pub async fn test_tcp(address: &str, port: u16, timeout_duration: Duration) -> PortTestResult {
    let endpoint = format_endpoint(address, port);
    let started = Instant::now();
    match timeout(timeout_duration, TcpStream::connect(&endpoint)).await {
        Ok(Ok(stream)) => {
            drop(stream);
            PortTestResult {
                reachable: true,
                address: address.to_string(),
                port,
                latency_ms: Some(started.elapsed().as_millis()),
                detail_code: "port_reachable".into(),
            }
        }
        Ok(Err(error)) => PortTestResult {
            reachable: false,
            address: address.to_string(),
            port,
            latency_ms: None,
            detail_code: if error.kind() == std::io::ErrorKind::ConnectionRefused {
                "connection_refused".into()
            } else {
                "connection_failed".into()
            },
        },
        Err(_) => PortTestResult {
            reachable: false,
            address: address.to_string(),
            port,
            latency_ms: None,
            detail_code: "connection_timeout".into(),
        },
    }
}

fn format_endpoint(address: &str, port: u16) -> String {
    if address.contains(':') && !address.starts_with('[') {
        format!("[{address}]:{port}")
    } else {
        format!("{address}:{port}")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn formats_ipv4_and_ipv6() {
        assert_eq!(format_endpoint("127.0.0.1", 22), "127.0.0.1:22");
        assert_eq!(format_endpoint("::1", 22), "[::1]:22");
    }
}
