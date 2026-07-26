use crate::{
    error::{AppError, AppResult},
    models::TunnelConfig,
};
use std::collections::HashSet;
use uuid::Uuid;

pub fn validate_port(port: u16) -> AppResult<()> {
    if port == 0 {
        return Err(AppError::Validation("port_out_of_range".into()));
    }
    Ok(())
}

pub fn validate_tunnel(
    tunnel: &TunnelConfig,
    existing: &[TunnelConfig],
    known_hosts: &HashSet<String>,
) -> AppResult<()> {
    if tunnel.name.trim().is_empty() {
        return Err(AppError::Validation("name_required".into()));
    }
    if tunnel.ssh_host.trim().is_empty() {
        return Err(AppError::Validation("host_required".into()));
    }
    if tunnel.local_address.trim().is_empty() || tunnel.remote_address.trim().is_empty() {
        return Err(AppError::Validation("address_required".into()));
    }
    if tunnel.local_address.chars().any(char::is_whitespace)
        || tunnel.remote_address.chars().any(char::is_whitespace)
    {
        return Err(AppError::Validation("invalid_address".into()));
    }
    validate_port(tunnel.local_port)?;
    validate_port(tunnel.remote_port)?;
    if !known_hosts.contains(&tunnel.ssh_host) {
        return Err(AppError::Validation("host_missing".into()));
    }

    let normalized_name = tunnel.name.trim().to_lowercase();
    for other in existing.iter().filter(|item| item.id != tunnel.id) {
        if other.name.trim().to_lowercase() == normalized_name {
            return Err(AppError::Validation("duplicate_name".into()));
        }
        if other.ssh_host == tunnel.ssh_host
            && other.remote_address == tunnel.remote_address
            && other.remote_port == tunnel.remote_port
        {
            return Err(AppError::Validation("duplicate_remote_endpoint".into()));
        }
    }
    Ok(())
}

pub fn ensure_tunnel_id(id: Uuid, tunnel: &TunnelConfig) -> AppResult<()> {
    if id != tunnel.id {
        return Err(AppError::Validation("tunnel_id_mismatch".into()));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::models::TunnelConfig;

    fn hosts() -> HashSet<String> {
        HashSet::from(["server".to_string()])
    }

    #[test]
    fn rejects_zero_port() {
        assert_eq!(
            validate_port(0).expect_err("zero is invalid").code(),
            "validation_error"
        );
        assert!(validate_port(1).is_ok());
        assert!(validate_port(65535).is_ok());
    }

    #[test]
    fn detects_duplicate_remote_endpoint_on_same_host() {
        let first = TunnelConfig::new("one", "server");
        let mut second = TunnelConfig::new("two", "server");
        second.local_port = first.local_port + 1;
        let error = validate_tunnel(&second, &[first], &hosts()).expect_err("must conflict");
        assert!(error.to_string().contains("duplicate_remote_endpoint"));
    }

    #[test]
    fn allows_same_remote_port_on_different_host() {
        let first = TunnelConfig::new("one", "server");
        let mut second = TunnelConfig::new("two", "other");
        second.remote_port = first.remote_port;
        let known = HashSet::from(["server".to_string(), "other".to_string()]);
        assert!(validate_tunnel(&second, &[first], &known).is_ok());
    }
}
