use crate::{
    error::{AppError, AppResult},
    models::{
        AppSettings, AppSnapshot, LogEntry, LogLevel, PortTestResult, RemotePortTestResult,
        SshHost, TunnelConfig, TunnelRuntime,
    },
    port_check::test_tcp,
    redaction::redact_log,
    ssh_auth::AuthRequest,
    ssh_config::parse_ssh_config,
    ssh_locator::locate_ssh,
    validation::validate_tunnel,
    AppState,
};
use chrono::Utc;
use std::{collections::HashSet, path::PathBuf, process::Stdio, time::Duration};
use tauri::{AppHandle, Emitter, Manager, State};
use tauri_plugin_autostart::ManagerExt;
use tokio::{process::Command, time::timeout};
use uuid::Uuid;

fn sync_autostart<E>(
    desired: bool,
    is_enabled: impl FnOnce() -> Result<bool, E>,
    enable: impl FnOnce() -> Result<(), E>,
    disable: impl FnOnce() -> Result<(), E>,
) -> Result<(), E> {
    if is_enabled()? == desired {
        return Ok(());
    }

    if desired {
        enable()
    } else {
        disable()
    }
}

#[tauri::command]
pub async fn get_app_snapshot(state: State<'_, AppState>) -> AppResult<AppSnapshot> {
    let config = state.config.read().await.clone();
    let hosts = state.hosts.read().await.clone();
    let ssh_executable = locate_ssh(config.settings.ssh_executable.as_deref()).ok();
    Ok(AppSnapshot {
        config,
        hosts,
        runtimes: state.manager.snapshots().await,
        ssh_config_path: state.ssh_config_path.clone(),
        ssh_config_exists: state.ssh_config_path.exists(),
        ssh_executable,
    })
}

#[tauri::command]
pub async fn refresh_ssh_hosts(
    app: AppHandle,
    state: State<'_, AppState>,
) -> AppResult<Vec<SshHost>> {
    let parsed = parse_ssh_config(&state.ssh_config_path)?;
    *state.hosts.write().await = parsed.hosts.clone();
    let _ = app.emit("ssh-config://changed", &parsed.hosts);
    Ok(parsed.hosts)
}

#[tauri::command]
pub async fn save_tunnel(
    app: AppHandle,
    state: State<'_, AppState>,
    mut tunnel: TunnelConfig,
) -> AppResult<TunnelConfig> {
    let hosts = state.hosts.read().await;
    let known_hosts: HashSet<String> = hosts.iter().map(|host| host.alias.clone()).collect();
    drop(hosts);
    let mut config = state.config.write().await;
    validate_tunnel(&tunnel, &config.tunnels, &known_hosts)?;
    let now = Utc::now();
    tunnel.updated_at = now;
    let is_new = !config.tunnels.iter().any(|item| item.id == tunnel.id);
    if let Some(existing) = config.tunnels.iter_mut().find(|item| item.id == tunnel.id) {
        tunnel.created_at = existing.created_at;
        *existing = tunnel.clone();
    } else {
        tunnel.created_at = now;
        config.tunnels.push(tunnel.clone());
    }
    state.store.save(&config)?;
    state.manager.record(
        &app,
        tunnel.id,
        LogLevel::Info,
        "configuration",
        if is_new {
            format!(
                "tunnel_created at={} host={} forward={}:{} -> {}:{}",
                tunnel.created_at,
                tunnel.ssh_host,
                tunnel.remote_address,
                tunnel.remote_port,
                tunnel.local_address,
                tunnel.local_port
            )
        } else {
            format!("tunnel_configuration_updated at={}", tunnel.updated_at)
        },
        None,
    );
    Ok(tunnel)
}

#[tauri::command]
pub async fn delete_tunnel(state: State<'_, AppState>, tunnel_id: Uuid) -> AppResult<()> {
    state.manager.remove_runtime(tunnel_id).await?;
    let mut config = state.config.write().await;
    let old_length = config.tunnels.len();
    config.tunnels.retain(|item| item.id != tunnel_id);
    if config.tunnels.len() == old_length {
        return Err(AppError::TunnelNotFound(tunnel_id.to_string()));
    }
    state.manager.logs().clear(tunnel_id)?;
    state.store.save(&config)
}

#[tauri::command]
pub async fn save_settings(
    state: State<'_, AppState>,
    settings: AppSettings,
) -> AppResult<AppSettings> {
    if !(1..=100).contains(&settings.max_log_file_mb)
        || !(1..=100).contains(&settings.max_log_files)
    {
        return Err(AppError::Validation("invalid_log_limits".into()));
    }
    let mut config = state.config.write().await;
    config.settings = settings.clone();
    state.store.save(&config)?;
    state
        .manager
        .logs()
        .set_limits(settings.max_log_file_mb, settings.max_log_files);
    let autostart = state.app.autolaunch();
    let autostart_action = if settings.launch_at_startup {
        "enable"
    } else {
        "disable"
    };
    sync_autostart(
        settings.launch_at_startup,
        || autostart.is_enabled(),
        || autostart.enable(),
        || autostart.disable(),
    )
    .map_err(|error| AppError::Platform(format!("autostart_{autostart_action}_failed:{error}")))?;
    if let Some(tray) = state.app.try_state::<crate::tray::TrayState>() {
        tray.set_language(settings.language.clone());
    }
    Ok(settings)
}

#[tauri::command]
pub async fn start_tunnel(
    app: AppHandle,
    state: State<'_, AppState>,
    tunnel_id: Uuid,
) -> AppResult<TunnelRuntime> {
    start_tunnel_internal(&app, &state, tunnel_id).await
}

async fn start_tunnel_internal(
    app: &AppHandle,
    state: &AppState,
    tunnel_id: Uuid,
) -> AppResult<TunnelRuntime> {
    ensure_process_recovery_is_clear(app, state, tunnel_id).await?;
    let config = state.config.read().await;
    let tunnel = config
        .tunnels
        .iter()
        .find(|item| item.id == tunnel_id)
        .cloned()
        .ok_or_else(|| AppError::TunnelNotFound(tunnel_id.to_string()))?;
    let custom_ssh = config.settings.ssh_executable.clone();
    drop(config);
    let host = state
        .hosts
        .read()
        .await
        .iter()
        .find(|host| host.alias == tunnel.ssh_host)
        .cloned()
        .ok_or_else(|| AppError::Validation("host_missing".into()))?;
    let ssh_path = locate_ssh(custom_ssh.as_deref())?;
    state
        .manager
        .start(app.clone(), tunnel, host, ssh_path)
        .await
}

async fn ensure_process_recovery_is_clear(
    app: &AppHandle,
    state: &AppState,
    tunnel_id: Uuid,
) -> AppResult<()> {
    let blocked = state.blocked_tunnels.read().await.contains(&tunnel_id);
    if !blocked {
        return Ok(());
    }
    let report = state.manager.recover_process_lease(tunnel_id)?;
    if let Some(report) = report {
        let code = report.outcome.code().to_string();
        state.manager.record(
            app,
            tunnel_id,
            if report.blocks_start {
                LogLevel::Error
            } else {
                LogLevel::Info
            },
            "lifecycle",
            format!("manual_process_recovery pid={} outcome={code}", report.pid),
            Some(code),
        );
        if report.blocks_start {
            return Err(AppError::Process("orphan_cleanup_failed".into()));
        }
    }
    state.blocked_tunnels.write().await.remove(&tunnel_id);
    Ok(())
}

pub async fn start_tunnel_internal_for_startup(
    app: &AppHandle,
    state: &AppState,
    tunnel_id: Uuid,
) -> AppResult<TunnelRuntime> {
    start_tunnel_internal(app, state, tunnel_id).await
}

#[tauri::command]
pub async fn stop_tunnel(
    app: AppHandle,
    state: State<'_, AppState>,
    tunnel_id: Uuid,
) -> AppResult<TunnelRuntime> {
    state.manager.stop(&app, tunnel_id).await
}

#[tauri::command]
pub async fn restart_tunnel(
    app: AppHandle,
    state: State<'_, AppState>,
    tunnel_id: Uuid,
) -> AppResult<TunnelRuntime> {
    let _ = state.manager.stop(&app, tunnel_id).await;
    for _ in 0..100 {
        let inactive = state
            .manager
            .snapshot(tunnel_id)
            .await
            .map(|runtime| !runtime.state.is_active())
            .unwrap_or(true);
        if inactive {
            break;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    start_tunnel_internal(&app, &state, tunnel_id).await
}

#[tauri::command]
pub async fn start_all(app: AppHandle) -> AppResult<Vec<TunnelRuntime>> {
    start_all_internal(app).await
}

pub async fn start_all_internal(app: AppHandle) -> AppResult<Vec<TunnelRuntime>> {
    let state = app.state::<AppState>();
    let ids: Vec<Uuid> = state
        .config
        .read()
        .await
        .tunnels
        .iter()
        .map(|tunnel| tunnel.id)
        .collect();
    let mut started = Vec::new();
    for id in ids {
        if let Ok(runtime) = start_tunnel_internal(&app, &state, id).await {
            started.push(runtime);
        }
    }
    Ok(started)
}

#[tauri::command]
pub async fn stop_all(app: AppHandle, state: State<'_, AppState>) -> AppResult<()> {
    state.manager.stop_all(&app).await;
    Ok(())
}

#[tauri::command]
pub async fn test_local_port(
    app: AppHandle,
    state: State<'_, AppState>,
    tunnel_id: Uuid,
) -> AppResult<PortTestResult> {
    let config = state.config.read().await;
    let tunnel = config
        .tunnels
        .iter()
        .find(|item| item.id == tunnel_id)
        .cloned()
        .ok_or_else(|| AppError::TunnelNotFound(tunnel_id.to_string()))?;
    drop(config);
    let result = test_tcp(
        &tunnel.local_address,
        tunnel.local_port,
        Duration::from_secs(3),
    )
    .await;
    state.manager.record(
        &app,
        tunnel_id,
        if result.reachable {
            LogLevel::Info
        } else {
            LogLevel::Warning
        },
        "port_test",
        format!(
            "manual_local_port_test {}:{} result={}",
            result.address, result.port, result.detail_code
        ),
        (!result.reachable).then(|| result.detail_code.clone()),
    );
    Ok(result)
}

#[tauri::command]
pub async fn test_tcp_endpoint(address: String, port: u16) -> AppResult<PortTestResult> {
    if address.trim().is_empty() || port == 0 {
        return Err(AppError::Validation("invalid_tcp_endpoint".into()));
    }
    Ok(test_tcp(&address, port, Duration::from_secs(3)).await)
}

#[tauri::command]
pub async fn test_remote_port(
    app: AppHandle,
    state: State<'_, AppState>,
    tunnel_id: Uuid,
) -> AppResult<RemotePortTestResult> {
    let config = state.config.read().await;
    let tunnel = config
        .tunnels
        .iter()
        .find(|item| item.id == tunnel_id)
        .cloned()
        .ok_or_else(|| AppError::TunnelNotFound(tunnel_id.to_string()))?;
    let ssh_path = locate_ssh(config.settings.ssh_executable.as_deref())?;
    drop(config);

    let script = format!(
        "if command -v ss >/dev/null 2>&1; then T=ss; O=\"$(ss -lnt 2>/dev/null)\"; \
         elif command -v netstat >/dev/null 2>&1; then T=netstat; O=\"$(netstat -lnt 2>/dev/null)\"; \
         else echo __TOOL__:none; echo __LISTENING__:unknown; exit 0; fi; \
         echo __TOOL__:$T; echo \"$O\" | awk '{{print $4}}' | grep -Eq '(^|:|\\.){}$' \
         && echo __LISTENING__:yes || echo __LISTENING__:no",
        tunnel.remote_port
    );
    let mut command = Command::new(ssh_path);
    command
        .args(["-T", &tunnel.ssh_host, &script])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true);
    configure_no_window(&mut command);
    let output = timeout(Duration::from_secs(15), command.output())
        .await
        .map_err(|_| AppError::Timeout("remote_port_test".into()))?
        .map_err(|error| AppError::Process(error.to_string()))?;
    let stdout = redact_log(&String::from_utf8_lossy(&output.stdout));
    let stderr = redact_log(&String::from_utf8_lossy(&output.stderr));
    let tool = stdout
        .lines()
        .find_map(|line| line.strip_prefix("__TOOL__:"))
        .filter(|tool| *tool != "none")
        .map(str::to_string);
    let listening = stdout.contains("__LISTENING__:yes");
    let detail_code = if tool.is_none() {
        "remote_probe_tool_missing"
    } else if listening {
        "remote_port_listening"
    } else if output.status.success() {
        "remote_port_not_listening"
    } else {
        "remote_probe_failed"
    };
    let result = RemotePortTestResult {
        listening,
        port: tunnel.remote_port,
        tool,
        detail_code: detail_code.into(),
        detail: if stderr.is_empty() { stdout } else { stderr },
    };
    state.manager.record(
        &app,
        tunnel_id,
        if result.listening {
            LogLevel::Info
        } else {
            LogLevel::Warning
        },
        "port_test",
        format!(
            "manual_remote_port_test port={} result={} tool={}",
            result.port,
            result.detail_code,
            result.tool.as_deref().unwrap_or("none")
        ),
        (!result.listening).then(|| result.detail_code.clone()),
    );
    Ok(result)
}

#[tauri::command]
pub async fn get_tunnel_logs(
    state: State<'_, AppState>,
    tunnel_id: Uuid,
    query: Option<String>,
) -> AppResult<Vec<LogEntry>> {
    let mut entries = state.manager.logs().read(tunnel_id)?;
    if let Some(query) = query
        .map(|value| value.to_lowercase())
        .filter(|value| !value.is_empty())
    {
        entries.retain(|entry| {
            entry.message.to_lowercase().contains(&query)
                || entry.category.to_lowercase().contains(&query)
                || entry
                    .error_code
                    .as_ref()
                    .is_some_and(|code| code.to_lowercase().contains(&query))
        });
    }
    Ok(entries)
}

#[tauri::command]
pub async fn clear_tunnel_logs(state: State<'_, AppState>, tunnel_id: Uuid) -> AppResult<()> {
    state.manager.logs().clear(tunnel_id)
}

#[tauri::command]
pub async fn export_tunnel_logs(state: State<'_, AppState>, tunnel_id: Uuid) -> AppResult<PathBuf> {
    let name = state
        .config
        .read()
        .await
        .tunnels
        .iter()
        .find(|item| item.id == tunnel_id)
        .map(|item| item.name.clone())
        .ok_or_else(|| AppError::TunnelNotFound(tunnel_id.to_string()))?;
    state.manager.logs().export(tunnel_id, &name)
}

#[tauri::command]
pub async fn get_pending_ssh_auth_requests(
    state: State<'_, AppState>,
) -> AppResult<Vec<AuthRequest>> {
    Ok(state.auth.pending_requests().await)
}

#[tauri::command]
pub async fn respond_ssh_auth(
    state: State<'_, AppState>,
    request_id: Uuid,
    response: String,
    remember_for_session: bool,
) -> AppResult<()> {
    state
        .auth
        .respond(request_id, response, remember_for_session)
        .await
}

#[tauri::command]
pub async fn cancel_ssh_auth(state: State<'_, AppState>, request_id: Uuid) -> AppResult<()> {
    state.auth.cancel_request(request_id).await
}

#[tauri::command]
pub async fn quit_app(
    app: AppHandle,
    state: State<'_, AppState>,
    confirmed: bool,
) -> AppResult<()> {
    if !confirmed {
        return Ok(());
    }
    state
        .quitting
        .store(true, std::sync::atomic::Ordering::SeqCst);
    state.manager.stop_all(&app).await;
    state
        .manager
        .wait_until_stopped(Duration::from_secs(5))
        .await;
    app.exit(0);
    Ok(())
}

#[cfg(windows)]
fn configure_no_window(command: &mut Command) {
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    command.creation_flags(CREATE_NO_WINDOW);
}

#[cfg(not(windows))]
fn configure_no_window(_command: &mut Command) {}

#[cfg(test)]
mod tests {
    use super::sync_autostart;
    use std::cell::Cell;

    #[test]
    fn sync_autostart_does_not_disable_an_already_disabled_entry() {
        let disable_calls = Cell::new(0);

        let result = sync_autostart(
            false,
            || Ok::<bool, &'static str>(false),
            || Ok(()),
            || {
                disable_calls.set(disable_calls.get() + 1);
                Err("missing startup entry")
            },
        );

        assert_eq!(result, Ok(()));
        assert_eq!(disable_calls.get(), 0);
    }
}
