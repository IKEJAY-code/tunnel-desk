use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use std::path::PathBuf;
use uuid::Uuid;

pub const CURRENT_SCHEMA_VERSION: u32 = 1;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct SshHost {
    pub alias: String,
    pub host_name: String,
    pub user: Option<String>,
    pub port: u16,
    pub identity_files: Vec<String>,
    pub proxy_jump: Option<String>,
    pub proxy_command: Option<String>,
    pub server_alive_interval: Option<u64>,
    pub server_alive_count_max: Option<u32>,
    pub source_files: Vec<PathBuf>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct TunnelConfig {
    pub id: Uuid,
    pub name: String,
    pub ssh_host: String,
    pub local_address: String,
    pub local_port: u16,
    pub remote_address: String,
    pub remote_port: u16,
    pub auto_reconnect: bool,
    pub auto_connect: bool,
    pub notes: String,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

impl TunnelConfig {
    pub fn new(name: impl Into<String>, ssh_host: impl Into<String>) -> Self {
        let now = Utc::now();
        Self {
            id: Uuid::new_v4(),
            name: name.into(),
            ssh_host: ssh_host.into(),
            local_address: "127.0.0.1".into(),
            local_port: 7897,
            remote_address: "127.0.0.1".into(),
            remote_port: 7922,
            auto_reconnect: true,
            auto_connect: false,
            notes: String::new(),
            created_at: now,
            updated_at: now,
        }
    }
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum TunnelState {
    Idle,
    Validating,
    Connecting,
    AwaitingAuthentication,
    Connected,
    Reconnecting,
    Stopping,
    Stopped,
    Failed,
}

impl TunnelState {
    pub fn can_transition_to(self, next: Self) -> bool {
        use TunnelState::*;
        matches!(
            (self, next),
            (Idle, Validating)
                | (Idle, Stopped)
                | (Validating, Connecting)
                | (Validating, Failed)
                | (Validating, Stopping)
                | (Connecting, Connected)
                | (Connecting, AwaitingAuthentication)
                | (Connecting, Failed)
                | (Connecting, Reconnecting)
                | (Connecting, Stopping)
                | (AwaitingAuthentication, Connecting)
                | (AwaitingAuthentication, Failed)
                | (AwaitingAuthentication, Stopping)
                | (Connected, Reconnecting)
                | (Connected, Failed)
                | (Connected, Stopping)
                | (Reconnecting, Connecting)
                | (Reconnecting, Failed)
                | (Reconnecting, Stopping)
                | (Failed, Reconnecting)
                | (Failed, Validating)
                | (Failed, Stopped)
                | (Stopping, Stopped)
                | (Stopped, Validating)
                | (Stopped, Idle)
        ) || self == next
    }

    pub fn is_active(self) -> bool {
        matches!(
            self,
            Self::Validating
                | Self::Connecting
                | Self::AwaitingAuthentication
                | Self::Connected
                | Self::Reconnecting
                | Self::Stopping
        )
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct TunnelRuntime {
    pub tunnel_id: Uuid,
    pub state: TunnelState,
    pub pid: Option<u32>,
    pub started_at: Option<DateTime<Utc>>,
    pub connected_at: Option<DateTime<Utc>>,
    pub stopped_at: Option<DateTime<Utc>>,
    pub reconnect_count: u32,
    pub next_retry_at: Option<DateTime<Utc>>,
    pub last_error_code: Option<String>,
    pub last_error_detail: Option<String>,
    pub local_service_reachable: Option<bool>,
}

impl TunnelRuntime {
    pub fn idle(tunnel_id: Uuid) -> Self {
        Self {
            tunnel_id,
            state: TunnelState::Idle,
            pid: None,
            started_at: None,
            connected_at: None,
            stopped_at: None,
            reconnect_count: 0,
            next_retry_at: None,
            last_error_code: None,
            last_error_detail: None,
            local_service_reachable: None,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum ThemeMode {
    System,
    Light,
    Dark,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum AppLanguage {
    ZhCn,
    En,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
#[serde(default)]
pub struct AppSettings {
    pub language: AppLanguage,
    pub theme: ThemeMode,
    pub close_to_tray: bool,
    pub silent_start: bool,
    pub launch_at_startup: bool,
    pub ssh_executable: Option<PathBuf>,
    pub max_log_files: u32,
    pub max_log_file_mb: u32,
}

impl Default for AppSettings {
    fn default() -> Self {
        Self {
            language: AppLanguage::ZhCn,
            theme: ThemeMode::System,
            close_to_tray: true,
            silent_start: true,
            launch_at_startup: false,
            ssh_executable: None,
            max_log_files: 10,
            max_log_file_mb: 5,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct AppConfig {
    pub schema_version: u32,
    pub tunnels: Vec<TunnelConfig>,
    pub settings: AppSettings,
}

impl Default for AppConfig {
    fn default() -> Self {
        Self {
            schema_version: CURRENT_SCHEMA_VERSION,
            tunnels: Vec::new(),
            settings: AppSettings::default(),
        }
    }
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AppSnapshot {
    pub config: AppConfig,
    pub hosts: Vec<SshHost>,
    pub runtimes: Vec<TunnelRuntime>,
    pub ssh_config_path: PathBuf,
    pub ssh_config_exists: bool,
    pub ssh_executable: Option<PathBuf>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum LogLevel {
    Debug,
    Info,
    Warning,
    Error,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct LogEntry {
    pub timestamp: DateTime<Utc>,
    pub tunnel_id: Uuid,
    pub level: LogLevel,
    pub category: String,
    pub message: String,
    pub error_code: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PortTestResult {
    pub reachable: bool,
    pub address: String,
    pub port: u16,
    pub latency_ms: Option<u128>,
    pub detail_code: String,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RemotePortTestResult {
    pub listening: bool,
    pub port: u16,
    pub tool: Option<String>,
    pub detail_code: String,
    pub detail: String,
}
