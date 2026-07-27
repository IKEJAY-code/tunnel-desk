mod commands;
mod config_store;
pub mod error;
mod job_object;
mod log_store;
pub mod models;
mod port_check;
mod process_lease;
pub mod reconnect;
pub mod redaction;
pub mod ssh_args;
pub mod ssh_auth;
pub mod ssh_config;
mod ssh_diagnostics;
mod ssh_locator;
pub mod state_machine;
mod tray;
mod tunnel_manager;
pub mod validation;

use crate::{
    config_store::ConfigStore,
    error::AppResult,
    log_store::LogStore,
    models::{AppConfig, LogEntry, LogLevel, SshHost},
    process_lease::{ProcessLeaseStore, RecoveryOutcome, SystemProcessInspector},
    ssh_auth::{AuthBroker, AuthEvent},
    ssh_config::{default_config_path, parse_ssh_config},
    tunnel_manager::TunnelManager,
};
use std::{
    collections::HashSet,
    path::PathBuf,
    sync::atomic::{AtomicBool, Ordering},
    time::Duration,
};
use tauri::{Emitter, Manager, WindowEvent};
use tauri_plugin_autostart::ManagerExt;
use tokio::sync::RwLock;

pub struct AppState {
    store: ConfigStore,
    config: RwLock<AppConfig>,
    hosts: RwLock<Vec<SshHost>>,
    ssh_config_path: PathBuf,
    manager: TunnelManager,
    auth: AuthBroker,
    blocked_tunnels: RwLock<HashSet<uuid::Uuid>>,
    quitting: AtomicBool,
    app: tauri::AppHandle,
}

fn initialize_state(app: &tauri::AppHandle) -> AppResult<AppState> {
    let store = ConfigStore::discover()?;
    let config = store.load()?;
    let parsed = parse_ssh_config(&default_config_path())?;
    let log_store = LogStore::new(
        store.directory(),
        config.settings.max_log_file_mb,
        config.settings.max_log_files,
    )?;
    let lease_store = ProcessLeaseStore::new(store.directory())?;
    let recovery_reports = lease_store.recover_all(&SystemProcessInspector)?;
    let known_tunnels = config
        .tunnels
        .iter()
        .map(|tunnel| tunnel.id)
        .collect::<HashSet<_>>();
    let mut blocked_tunnels = HashSet::new();
    for report in recovery_reports {
        if report.blocks_start {
            blocked_tunnels.insert(report.tunnel_id);
        }
        if known_tunnels.contains(&report.tunnel_id) {
            let level = match &report.outcome {
                RecoveryOutcome::Missing | RecoveryOutcome::Terminated => LogLevel::Info,
                _ => LogLevel::Warning,
            };
            let code = report.outcome.code().to_string();
            let _ = log_store.append(&LogEntry {
                timestamp: chrono::Utc::now(),
                tunnel_id: report.tunnel_id,
                level,
                category: "lifecycle".into(),
                message: format!("startup_process_recovery pid={} outcome={code}", report.pid),
                error_code: Some(code),
            });
        }
    }
    let auth = AuthBroker::new();
    Ok(AppState {
        store,
        config: RwLock::new(config),
        hosts: RwLock::new(parsed.hosts),
        ssh_config_path: default_config_path(),
        manager: TunnelManager::new(log_store, lease_store, auth.clone()),
        auth,
        blocked_tunnels: RwLock::new(blocked_tunnels),
        quitting: AtomicBool::new(false),
        app: app.clone(),
    })
}

fn spawn_config_watcher(app: tauri::AppHandle) {
    tauri::async_runtime::spawn(async move {
        let mut previous: Option<Vec<SshHost>> = None;
        loop {
            let state = app.state::<AppState>();
            match parse_ssh_config(&state.ssh_config_path) {
                Ok(parsed) => {
                    if previous.as_ref() != Some(&parsed.hosts) {
                        previous = Some(parsed.hosts.clone());
                        *state.hosts.write().await = parsed.hosts.clone();
                        let _ = app.emit("ssh-config://changed", &parsed.hosts);
                    }
                }
                Err(error) => {
                    let _ = app.emit("ssh-config://error", &error);
                }
            }
            tokio::time::sleep(Duration::from_secs(2)).await;
        }
    });
}

fn spawn_auth_event_bridge(app: tauri::AppHandle) {
    let mut events = app.state::<AppState>().auth.subscribe_events();
    tauri::async_runtime::spawn(async move {
        loop {
            match events.recv().await {
                Ok(AuthEvent::Requested(request)) => {
                    let _ = app.emit("ssh-auth://requested", request);
                }
                Ok(AuthEvent::Resolved(request_id)) => {
                    let _ = app.emit("ssh-auth://resolved", request_id);
                }
                Err(tokio::sync::broadcast::error::RecvError::Lagged(_)) => continue,
                Err(tokio::sync::broadcast::error::RecvError::Closed) => break,
            }
        }
    });
}

fn spawn_auto_connect(app: tauri::AppHandle) {
    tauri::async_runtime::spawn(async move {
        tokio::time::sleep(Duration::from_millis(500)).await;
        let ids = {
            let state = app.state::<AppState>();
            let blocked_tunnels = state.blocked_tunnels.read().await.clone();
            let config = state.config.read().await;
            config
                .tunnels
                .iter()
                .filter(|tunnel| tunnel.auto_connect && !blocked_tunnels.contains(&tunnel.id))
                .map(|tunnel| tunnel.id)
                .collect::<Vec<_>>()
        };
        for id in ids {
            let state = app.state::<AppState>();
            let _ = commands::start_tunnel_internal_for_startup(&app, &state, id).await;
        }
    });
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    if let Some(exit_code) = ssh_auth::try_run_askpass_helper() {
        std::process::exit(exit_code);
    }
    let builder = tauri::Builder::default()
        .plugin(tauri_plugin_single_instance::init(|app, _args, _cwd| {
            tray::show_main_window(app);
        }))
        .plugin(tauri_plugin_window_state::Builder::default().build())
        .setup(|app| {
            let state = initialize_state(app.handle())?;
            let silent_start = tauri::async_runtime::block_on(async {
                state.config.read().await.settings.silent_start
            });
            app.handle().plugin(tauri_plugin_autostart::init(
                tauri_plugin_autostart::MacosLauncher::LaunchAgent,
                silent_start.then(|| vec!["--silent"]),
            ))?;
            if tauri::async_runtime::block_on(async {
                state.config.read().await.settings.launch_at_startup
            }) {
                let _ = app.handle().autolaunch().enable();
            }
            let language = tauri::async_runtime::block_on(async {
                state.config.read().await.settings.language.clone()
            });
            tray::build_tray(app, language)?;
            app.manage(state);
            spawn_auth_event_bridge(app.handle().clone());
            spawn_config_watcher(app.handle().clone());
            spawn_auto_connect(app.handle().clone());
            let silent = std::env::args().any(|argument| argument == "--silent");
            if silent {
                if let Some(window) = app.get_webview_window("main") {
                    let _ = window.hide();
                }
            }
            Ok(())
        })
        .on_window_event(|window, event| {
            if let WindowEvent::CloseRequested { api, .. } = event {
                let app = window.app_handle();
                let state = app.state::<AppState>();
                if !state.quitting.load(Ordering::SeqCst) {
                    let close_to_tray = tauri::async_runtime::block_on(async {
                        state.config.read().await.settings.close_to_tray
                    });
                    if close_to_tray {
                        api.prevent_close();
                        let _ = window.hide();
                    }
                }
            }
        })
        .invoke_handler(tauri::generate_handler![
            commands::get_app_snapshot,
            commands::refresh_ssh_hosts,
            commands::save_tunnel,
            commands::delete_tunnel,
            commands::save_settings,
            commands::start_tunnel,
            commands::stop_tunnel,
            commands::restart_tunnel,
            commands::start_all,
            commands::stop_all,
            commands::test_local_port,
            commands::test_tcp_endpoint,
            commands::test_remote_port,
            commands::get_tunnel_logs,
            commands::clear_tunnel_logs,
            commands::export_tunnel_logs,
            commands::get_pending_ssh_auth_requests,
            commands::respond_ssh_auth,
            commands::cancel_ssh_auth,
            commands::quit_app
        ]);

    if let Err(error) = builder.run(tauri::generate_context!()) {
        eprintln!("Tunnel Desk failed to start: {error}");
    }
}
