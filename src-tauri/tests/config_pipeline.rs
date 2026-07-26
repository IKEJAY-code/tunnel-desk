use std::{collections::HashSet, fs};
use tempfile::tempdir;
use tunnel_desk_lib::{
    models::TunnelConfig, ssh_args::build_tunnel_args, ssh_config::parse_ssh_config,
    validation::validate_tunnel,
};

#[test]
fn included_host_can_be_validated_and_turned_into_safe_ssh_arguments() {
    let directory = tempdir().expect("temporary directory");
    let includes = directory.path().join("conf.d");
    fs::create_dir(&includes).expect("create include directory");
    fs::write(
        includes.join("production.conf"),
        "Host production\n  HostName prod.example.com\n  User deploy\n",
    )
    .expect("write included config");
    let root = directory.path().join("config");
    fs::write(
        &root,
        "Include conf.d/*.conf\nHost *\n  ServerAliveInterval 20\n",
    )
    .expect("write root config");

    let parsed = parse_ssh_config(&root).expect("parse complete config graph");
    let host = parsed
        .hosts
        .iter()
        .find(|host| host.alias == "production")
        .expect("included Host is selectable");
    let mut tunnel = TunnelConfig::new("Production proxy", "production");
    tunnel.local_port = 3000;
    tunnel.remote_port = 8300;
    validate_tunnel(&tunnel, &[], &HashSet::from(["production".to_string()]))
        .expect("tunnel is valid");
    let args = build_tunnel_args(&tunnel, host);

    assert!(args
        .iter()
        .any(|arg| arg == "127.0.0.1:8300:127.0.0.1:3000"));
    assert_eq!(args.last().map(String::as_str), Some("production"));
    assert!(!args
        .iter()
        .any(|arg| arg.starts_with("ServerAliveInterval=")));
}
