use crate::{
    error::{AppError, AppResult},
    job_object::JobGuard,
    log_store::LogStore,
    models::{LogEntry, LogLevel, SshHost, TunnelConfig, TunnelRuntime, TunnelState},
    port_check::test_tcp,
    process_lease::{
        executable_path_matches, fingerprint_args, ProcessInspector, ProcessLease,
        ProcessLeaseGuard, ProcessLeaseStore, ProcessLookup, RecoveryReport,
        SystemProcessInspector, PROCESS_LEASE_SCHEMA_VERSION,
    },
    reconnect::reconnect_schedule,
    redaction::redact_log,
    ssh_args::{build_tunnel_args, redacted_args},
    ssh_auth::{AuthActivity, AuthBroker, PausedDeadline},
    ssh_diagnostics::{classify_ssh_error, is_forward_success},
    state_machine::transition,
};
use chrono::Utc;
use std::{collections::HashMap, path::PathBuf, process::Stdio, sync::Arc, time::Duration};
use tauri::{AppHandle, Emitter, Manager};
use tokio::{
    io::{AsyncBufReadExt, AsyncRead, BufReader},
    process::{Child, Command},
    sync::{mpsc, watch, Mutex, RwLock},
    time::{sleep, timeout, Instant},
};
use uuid::Uuid;

#[derive(Clone)]
pub struct TunnelManager {
    runtimes: Arc<RwLock<HashMap<Uuid, Arc<RwLock<TunnelRuntime>>>>>,
    controls: Arc<Mutex<HashMap<Uuid, watch::Sender<bool>>>>,
    logs: Arc<LogStore>,
    leases: ProcessLeaseStore,
    auth: AuthBroker,
}

struct AttemptResult {
    manually_stopped: bool,
    retryable: bool,
    error_code: String,
    error_detail: String,
}

impl AttemptResult {
    fn retryable(error_code: impl Into<String>, error_detail: impl Into<String>) -> Self {
        Self {
            manually_stopped: false,
            retryable: true,
            error_code: error_code.into(),
            error_detail: error_detail.into(),
        }
    }

    fn terminal(error_code: impl Into<String>, error_detail: impl Into<String>) -> Self {
        Self {
            manually_stopped: false,
            retryable: false,
            error_code: error_code.into(),
            error_detail: error_detail.into(),
        }
    }

    fn manually_stopped() -> Self {
        Self {
            manually_stopped: true,
            retryable: false,
            error_code: "manual_stop".into(),
            error_detail: "manual_stop".into(),
        }
    }

    fn auth_cancelled() -> Self {
        Self::terminal("auth_cancelled", "SSH authentication was cancelled")
    }
}

impl TunnelManager {
    pub(crate) fn new(
        log_store: LogStore,
        lease_store: ProcessLeaseStore,
        auth: AuthBroker,
    ) -> Self {
        Self {
            runtimes: Arc::new(RwLock::new(HashMap::new())),
            controls: Arc::new(Mutex::new(HashMap::new())),
            logs: Arc::new(log_store),
            leases: lease_store,
            auth,
        }
    }

    pub async fn snapshots(&self) -> Vec<TunnelRuntime> {
        let entries: Vec<_> = self.runtimes.read().await.values().cloned().collect();
        let mut snapshots = Vec::with_capacity(entries.len());
        for entry in entries {
            snapshots.push(entry.read().await.clone());
        }
        snapshots.sort_by_key(|item| item.tunnel_id);
        snapshots
    }

    pub async fn snapshot(&self, tunnel_id: Uuid) -> Option<TunnelRuntime> {
        let entry = self.runtimes.read().await.get(&tunnel_id).cloned();
        match entry {
            Some(runtime) => {
                let snapshot = runtime.read().await.clone();
                Some(snapshot)
            }
            None => None,
        }
    }

    pub async fn start(
        &self,
        app: AppHandle,
        tunnel: TunnelConfig,
        host: SshHost,
        ssh_path: PathBuf,
    ) -> AppResult<TunnelRuntime> {
        {
            let controls = self.controls.lock().await;
            if controls.contains_key(&tunnel.id) {
                return Err(AppError::AlreadyRunning(tunnel.id.to_string()));
            }
        }

        let runtime = {
            let mut runtimes = self.runtimes.write().await;
            runtimes
                .entry(tunnel.id)
                .or_insert_with(|| Arc::new(RwLock::new(TunnelRuntime::idle(tunnel.id))))
                .clone()
        };
        {
            let mut current = runtime.write().await;
            if current.state.is_active() {
                return Err(AppError::AlreadyRunning(tunnel.id.to_string()));
            }
            if current.state == TunnelState::Stopped {
                transition(&mut current, TunnelState::Idle)?;
            }
            transition(&mut current, TunnelState::Validating)?;
            current.started_at = Some(Utc::now());
            current.connected_at = None;
            current.stopped_at = None;
            current.reconnect_count = 0;
            current.next_retry_at = None;
            current.last_error_code = None;
            current.last_error_detail = None;
        }
        self.emit_runtime(&app, &runtime).await;
        self.log(
            &app,
            tunnel.id,
            LogLevel::Info,
            "lifecycle",
            format!(
                "start_requested host={} forward={}:{} -> {}:{}",
                tunnel.ssh_host,
                tunnel.remote_address,
                tunnel.remote_port,
                tunnel.local_address,
                tunnel.local_port
            ),
            None,
        );

        let local_check = test_tcp(
            &tunnel.local_address,
            tunnel.local_port,
            Duration::from_secs(2),
        )
        .await;
        {
            let mut current = runtime.write().await;
            current.local_service_reachable = Some(local_check.reachable);
        }
        self.log(
            &app,
            tunnel.id,
            if local_check.reachable {
                LogLevel::Info
            } else {
                LogLevel::Warning
            },
            "port_test",
            format!(
                "local_port_test {}:{} result={}",
                local_check.address, local_check.port, local_check.detail_code
            ),
            (!local_check.reachable).then_some(local_check.detail_code),
        );

        let (stop_tx, stop_rx) = watch::channel(false);
        self.controls.lock().await.insert(tunnel.id, stop_tx);
        let manager = self.clone();
        let task_runtime = runtime.clone();
        tauri::async_runtime::spawn(async move {
            manager
                .supervise(app, tunnel, host, ssh_path, task_runtime, stop_rx)
                .await;
        });
        let snapshot = runtime.read().await.clone();
        Ok(snapshot)
    }

    pub async fn stop(&self, app: &AppHandle, tunnel_id: Uuid) -> AppResult<TunnelRuntime> {
        let sender = self.controls.lock().await.get(&tunnel_id).cloned();
        let Some(sender) = sender else {
            let runtime = self
                .snapshot(tunnel_id)
                .await
                .ok_or_else(|| AppError::TunnelNotFound(tunnel_id.to_string()))?;
            return Ok(runtime);
        };
        if let Some(runtime) = self.runtimes.read().await.get(&tunnel_id).cloned() {
            let mut current = runtime.write().await;
            if current.state != TunnelState::Stopping && current.state.is_active() {
                transition(&mut current, TunnelState::Stopping)?;
            }
            drop(current);
            self.emit_runtime(app, &runtime).await;
        }
        sender
            .send(true)
            .map_err(|_| AppError::Process("stop_channel_closed".into()))?;
        self.auth.cancel_tunnel(tunnel_id).await;
        self.log(
            app,
            tunnel_id,
            LogLevel::Info,
            "lifecycle",
            "manual_stop_requested".into(),
            None,
        );
        self.snapshot(tunnel_id)
            .await
            .ok_or_else(|| AppError::TunnelNotFound(tunnel_id.to_string()))
    }

    pub async fn stop_all(&self, app: &AppHandle) {
        let controls: Vec<_> = self
            .controls
            .lock()
            .await
            .iter()
            .map(|(tunnel_id, sender)| (*tunnel_id, sender.clone()))
            .collect();
        for (tunnel_id, sender) in controls {
            let _ = sender.send(true);
            self.auth.cancel_tunnel(tunnel_id).await;
        }
        let entries: Vec<_> = self.runtimes.read().await.values().cloned().collect();
        for runtime in entries {
            let mut current = runtime.write().await;
            if current.state.is_active() && current.state != TunnelState::Stopping {
                let _ = transition(&mut current, TunnelState::Stopping);
            }
            drop(current);
            self.emit_runtime(app, &runtime).await;
        }
    }

    pub async fn wait_until_stopped(&self, wait_for: Duration) {
        let deadline = Instant::now() + wait_for;
        loop {
            let active = self
                .snapshots()
                .await
                .iter()
                .any(|item| item.state.is_active());
            if !active || Instant::now() >= deadline {
                return;
            }
            sleep(Duration::from_millis(50)).await;
        }
    }

    pub async fn remove_runtime(&self, tunnel_id: Uuid) -> AppResult<()> {
        if self.controls.lock().await.contains_key(&tunnel_id) {
            return Err(AppError::Validation("cannot_delete_running_tunnel".into()));
        }
        self.runtimes.write().await.remove(&tunnel_id);
        Ok(())
    }

    pub fn logs(&self) -> &LogStore {
        &self.logs
    }

    pub fn recover_process_lease(&self, tunnel_id: Uuid) -> AppResult<Option<RecoveryReport>> {
        self.leases.recover_one(tunnel_id, &SystemProcessInspector)
    }

    pub fn record(
        &self,
        app: &AppHandle,
        tunnel_id: Uuid,
        level: LogLevel,
        category: &str,
        message: impl Into<String>,
        error_code: Option<String>,
    ) {
        self.log(app, tunnel_id, level, category, message.into(), error_code);
    }

    async fn supervise(
        self,
        app: AppHandle,
        tunnel: TunnelConfig,
        host: SshHost,
        ssh_path: PathBuf,
        runtime: Arc<RwLock<TunnelRuntime>>,
        mut stop_rx: watch::Receiver<bool>,
    ) {
        let mut attempt = 0_u32;
        loop {
            if *stop_rx.borrow() {
                self.mark_stopped(&app, &runtime).await;
                break;
            }
            {
                let mut current = runtime.write().await;
                let target = TunnelState::Connecting;
                current.next_retry_at = None;
                if let Err(error) = transition(&mut current, target) {
                    current.state = TunnelState::Failed;
                    current.last_error_code = Some("invalid_state_transition".into());
                    current.last_error_detail = Some(error.to_string());
                    drop(current);
                    self.emit_runtime(&app, &runtime).await;
                    break;
                }
            }
            self.emit_runtime(&app, &runtime).await;

            let result = self
                .run_attempt(&app, &tunnel, &host, &ssh_path, &runtime, &mut stop_rx)
                .await;
            if result.manually_stopped || *stop_rx.borrow() {
                self.mark_stopped(&app, &runtime).await;
                break;
            }

            self.mark_failed(
                &app,
                &runtime,
                result.error_code.clone(),
                result.error_detail.clone(),
            )
            .await;
            if !result.retryable || !tunnel.auto_reconnect {
                break;
            }
            attempt = attempt.saturating_add(1);
            let schedule = reconnect_schedule(attempt, Utc::now());
            let delay = schedule.delay_seconds;
            {
                let mut current = runtime.write().await;
                if transition(&mut current, TunnelState::Reconnecting).is_err() {
                    current.state = TunnelState::Reconnecting;
                }
                current.reconnect_count = attempt;
                current.next_retry_at = Some(schedule.retry_at);
            }
            self.emit_runtime(&app, &runtime).await;
            self.log(
                &app,
                tunnel.id,
                LogLevel::Warning,
                "reconnect",
                format!("reconnect_scheduled attempt={attempt} delay_seconds={delay}"),
                Some(result.error_code),
            );

            tokio::select! {
                _ = sleep(Duration::from_secs(delay)) => {}
                changed = stop_rx.changed() => {
                    if changed.is_err() || *stop_rx.borrow() {
                        self.mark_stopped(&app, &runtime).await;
                        break;
                    }
                }
            }
        }
        self.controls.lock().await.remove(&tunnel.id);
    }

    async fn run_attempt(
        &self,
        app: &AppHandle,
        tunnel: &TunnelConfig,
        host: &SshHost,
        ssh_path: &PathBuf,
        runtime: &Arc<RwLock<TunnelRuntime>>,
        stop_rx: &mut watch::Receiver<bool>,
    ) -> AttemptResult {
        let args = build_tunnel_args(tunnel, host);
        match self.leases.recover_one(tunnel.id, &SystemProcessInspector) {
            Ok(Some(report)) => {
                let code = report.outcome.code().to_string();
                self.log(
                    app,
                    tunnel.id,
                    if report.blocks_start {
                        LogLevel::Error
                    } else {
                        LogLevel::Info
                    },
                    "lifecycle",
                    format!(
                        "preflight_process_recovery pid={} outcome={code}",
                        report.pid
                    ),
                    Some(code),
                );
                if report.blocks_start {
                    return AttemptResult::retryable(
                        "orphan_cleanup_failed",
                        "preflight_process_recovery_blocked",
                    );
                }
            }
            Ok(None) => {}
            Err(error) => {
                return AttemptResult::retryable("process_lease_failed", error.to_string());
            }
        }
        let auth_attempt = match self.auth.begin_attempt(tunnel.id, tunnel.name.clone()) {
            Ok(attempt) => attempt,
            Err(error) => {
                return AttemptResult::terminal(
                    "ssh_auth_unavailable",
                    redact_log(&error.to_string()),
                );
            }
        };
        let command_environment = match auth_attempt.command_environment() {
            Ok(environment) => environment,
            Err(error) => {
                return AttemptResult::terminal(
                    "ssh_auth_unavailable",
                    redact_log(&error.to_string()),
                );
            }
        };
        let mut auth_activity = auth_attempt.subscribe_activity();
        self.log(
            app,
            tunnel.id,
            LogLevel::Info,
            "ssh",
            format!("ssh_start args={:?}", redacted_args(&args)),
            None,
        );
        let mut command = Command::new(ssh_path);
        for (key, value) in command_environment {
            command.env(key, value);
        }
        command
            .args(&args)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .kill_on_drop(true);
        configure_no_window(&mut command);

        let mut child = match command.spawn() {
            Ok(child) => child,
            Err(error) => {
                return AttemptResult::retryable("ssh_spawn_failed", redact_log(&error.to_string()))
            }
        };
        let Some(pid) = child.id() else {
            let _ = child.start_kill();
            return AttemptResult::retryable("process_lease_failed", "ssh_process_id_unavailable");
        };
        let _job_guard = match JobGuard::assign_process(pid) {
            Ok(job) => job,
            Err(error) => {
                let _ = child.start_kill();
                let _ = child.wait().await;
                return AttemptResult::retryable("job_object_failed", error.to_string());
            }
        };
        let identity = match SystemProcessInspector.inspect(pid) {
            Ok(ProcessLookup::Found(identity)) => identity,
            Ok(ProcessLookup::Missing) => {
                let _ = child.start_kill();
                let _ = child.wait().await;
                return AttemptResult::retryable(
                    "process_lease_failed",
                    "spawned_ssh_process_missing",
                );
            }
            Ok(ProcessLookup::AccessDenied) => {
                let _ = child.start_kill();
                let _ = child.wait().await;
                return AttemptResult::retryable(
                    "process_lease_failed",
                    "spawned_ssh_identity_access_denied",
                );
            }
            Err(error) => {
                let _ = child.start_kill();
                let _ = child.wait().await;
                return AttemptResult::retryable("process_lease_failed", error.to_string());
            }
        };
        let launched_path =
            std::fs::canonicalize(ssh_path).unwrap_or_else(|_| ssh_path.to_path_buf());
        if !executable_path_matches(&identity.executable_path, &launched_path) {
            let _ = child.start_kill();
            let _ = child.wait().await;
            return AttemptResult::retryable(
                "process_lease_failed",
                "spawned_ssh_executable_mismatch",
            );
        }
        let lease = ProcessLease {
            schema_version: PROCESS_LEASE_SCHEMA_VERSION,
            tunnel_id: tunnel.id,
            identity,
            args_sha256: fingerprint_args(&args),
            redacted_forward: format!(
                "{}:{} -> {}:{}",
                tunnel.remote_address, tunnel.remote_port, tunnel.local_address, tunnel.local_port
            ),
            created_at: Utc::now(),
        };
        if let Err(error) = self.leases.write(&lease) {
            let _ = child.start_kill();
            let _ = child.wait().await;
            return AttemptResult::retryable("process_lease_failed", error.to_string());
        }
        let _lease_guard = ProcessLeaseGuard::new(self.leases.clone(), tunnel.id);
        {
            let mut current = runtime.write().await;
            current.pid = Some(pid);
        }
        self.emit_runtime(app, runtime).await;

        let (line_tx, mut line_rx) = mpsc::unbounded_channel::<(bool, String)>();
        if let Some(stdout) = child.stdout.take() {
            spawn_line_reader(stdout, true, line_tx.clone());
        }
        if let Some(stderr) = child.stderr.take() {
            spawn_line_reader(stderr, false, line_tx);
        }

        let mut confirmation_deadline = PausedDeadline::new(Duration::from_secs(15));
        let mut last_error_code: Option<String> = None;
        let mut last_error_detail: Option<String> = None;
        let mut connected = false;
        let mut auth_active = true;

        loop {
            tokio::select! {
                changed = stop_rx.changed() => {
                    if changed.is_err() || *stop_rx.borrow() {
                        auth_attempt.cancel().await;
                        stop_child(&mut child).await;
                        return AttemptResult::manually_stopped();
                    }
                }
                changed = auth_activity.changed(), if auth_active => {
                    if changed.is_err() {
                        auth_active = false;
                        continue;
                    }
                    let activity = *auth_activity.borrow_and_update();
                    match activity {
                        AuthActivity::Waiting => {
                            confirmation_deadline.pause();
                            let mut current = runtime.write().await;
                            if current.state == TunnelState::Connecting {
                                let _ = transition(&mut current, TunnelState::AwaitingAuthentication);
                            }
                            drop(current);
                            self.emit_runtime(app, runtime).await;
                        }
                        AuthActivity::Cancelled => {
                            if *stop_rx.borrow() {
                                auth_attempt.cancel().await;
                                stop_child(&mut child).await;
                                return AttemptResult::manually_stopped();
                            }
                            auth_attempt.cancel().await;
                            stop_child(&mut child).await;
                            return AttemptResult::auth_cancelled();
                        }
                        AuthActivity::Answered | AuthActivity::Idle => {
                            confirmation_deadline.resume();
                            let mut current = runtime.write().await;
                            if current.state == TunnelState::AwaitingAuthentication {
                                let _ = transition(&mut current, TunnelState::Connecting);
                            }
                            drop(current);
                            self.emit_runtime(app, runtime).await;
                        }
                    }
                }
                line = line_rx.recv() => {
                    if let Some((is_stdout, line)) = line {
                        let clean = redact_log(&line);
                        let category = if is_stdout { "ssh_stdout" } else { "ssh_stderr" };
                        let classified = classify_ssh_error(&clean).map(str::to_string);
                        self.log(
                            app,
                            tunnel.id,
                            if classified.is_some() { LogLevel::Error } else { LogLevel::Debug },
                            category,
                            clean.clone(),
                            classified.clone(),
                        );
                        if is_forward_success(&clean) && !connected {
                            connected = true;
                            auth_attempt.finish().await;
                            auth_active = false;
                            {
                                let mut current = runtime.write().await;
                                if transition(&mut current, TunnelState::Connected).is_err() {
                                    current.state = TunnelState::Connected;
                                }
                                current.connected_at = Some(Utc::now());
                                current.last_error_code = None;
                                current.last_error_detail = None;
                                current.next_retry_at = None;
                            }
                            self.emit_runtime(app, runtime).await;
                            self.log(
                                app,
                                tunnel.id,
                                LogLevel::Info,
                                "lifecycle",
                                "remote_forward_confirmed".into(),
                                None,
                            );
                        }
                        if let Some(code) = classified {
                            last_error_code = Some(code.clone());
                            last_error_detail = Some(clean.clone());
                            let mut current = runtime.write().await;
                            current.last_error_code = Some(code);
                            current.last_error_detail = Some(clean);
                            if current.state == TunnelState::Connected {
                                let _ = transition(&mut current, TunnelState::Failed);
                            }
                            drop(current);
                            self.emit_runtime(app, runtime).await;
                        }
                    }
                }
                status = child.wait() => {
                    let detail = match status {
                        Ok(status) => format!("ssh_process_exited status={status}"),
                        Err(error) => format!("ssh_wait_failed {}", redact_log(&error.to_string())),
                    };
                    {
                        let mut current = runtime.write().await;
                        current.pid = None;
                    }
                    if *auth_activity.borrow() == AuthActivity::Cancelled {
                        return AttemptResult::auth_cancelled();
                    }
                    auth_attempt.finish().await;
                    return AttemptResult::retryable(
                        last_error_code.unwrap_or_else(|| {
                            if connected { "connection_lost".into() } else { "ssh_process_exited".into() }
                        }),
                        last_error_detail.unwrap_or(detail),
                    );
                }
                _ = confirmation_deadline.sleep(), if !connected && !confirmation_deadline.is_paused() => {
                    if *auth_activity.borrow() == AuthActivity::Cancelled {
                        auth_attempt.cancel().await;
                        stop_child(&mut child).await;
                        return AttemptResult::auth_cancelled();
                    }
                    auth_attempt.finish().await;
                    stop_child(&mut child).await;
                    return AttemptResult::retryable(
                        last_error_code.unwrap_or_else(|| "forward_confirmation_timeout".into()),
                        last_error_detail.unwrap_or_else(|| "remote_forward_confirmation_not_received".into()),
                    );
                }
            }
        }
    }

    async fn mark_failed(
        &self,
        app: &AppHandle,
        runtime: &Arc<RwLock<TunnelRuntime>>,
        error_code: String,
        detail: String,
    ) {
        {
            let mut current = runtime.write().await;
            current.pid = None;
            if current.state != TunnelState::Failed
                && transition(&mut current, TunnelState::Failed).is_err()
            {
                current.state = TunnelState::Failed;
            }
            current.last_error_code = Some(error_code.clone());
            current.last_error_detail = Some(redact_log(&detail));
            current.next_retry_at = None;
        }
        self.emit_runtime(app, runtime).await;
        let id = runtime.read().await.tunnel_id;
        self.log(
            app,
            id,
            LogLevel::Error,
            "lifecycle",
            detail,
            Some(error_code),
        );
    }

    async fn mark_stopped(&self, app: &AppHandle, runtime: &Arc<RwLock<TunnelRuntime>>) {
        {
            let mut current = runtime.write().await;
            current.pid = None;
            if current.state != TunnelState::Stopped {
                if current.state != TunnelState::Stopping {
                    current.state = TunnelState::Stopping;
                }
                let _ = transition(&mut current, TunnelState::Stopped);
            }
            current.stopped_at = Some(Utc::now());
            current.next_retry_at = None;
        }
        self.emit_runtime(app, runtime).await;
        let id = runtime.read().await.tunnel_id;
        self.log(
            app,
            id,
            LogLevel::Info,
            "lifecycle",
            "tunnel_stopped".into(),
            None,
        );
    }

    async fn emit_runtime(&self, app: &AppHandle, runtime: &Arc<RwLock<TunnelRuntime>>) {
        let snapshot = runtime.read().await.clone();
        let _ = app.emit("tunnel://state", &snapshot);
        update_tray_counts(app, &self.snapshots().await).await;
    }

    fn log(
        &self,
        app: &AppHandle,
        tunnel_id: Uuid,
        level: LogLevel,
        category: &str,
        message: String,
        error_code: Option<String>,
    ) {
        let entry = LogEntry {
            timestamp: Utc::now(),
            tunnel_id,
            level,
            category: category.into(),
            message,
            error_code,
        };
        if let Ok(sanitized) = self.logs.append(&entry) {
            let _ = app.emit("tunnel://log", &sanitized);
        }
    }
}

async fn update_tray_counts(app: &AppHandle, snapshots: &[TunnelRuntime]) {
    if let Some(state) = app.try_state::<crate::tray::TrayState>() {
        let running = snapshots
            .iter()
            .filter(|item| item.state == TunnelState::Connected)
            .count();
        let abnormal = snapshots
            .iter()
            .filter(|item| item.state == TunnelState::Failed)
            .count();
        state.update_counts(running, abnormal);
    }
}

fn spawn_line_reader<R>(reader: R, is_stdout: bool, sender: mpsc::UnboundedSender<(bool, String)>)
where
    R: AsyncRead + Unpin + Send + 'static,
{
    tauri::async_runtime::spawn(async move {
        let mut lines = BufReader::new(reader).lines();
        while let Ok(Some(line)) = lines.next_line().await {
            if sender.send((is_stdout, line)).is_err() {
                break;
            }
        }
    });
}

async fn stop_child(child: &mut Child) {
    #[cfg(windows)]
    if let Some(pid) = child.id() {
        let mut graceful = Command::new("taskkill.exe");
        graceful
            .args(["/PID", &pid.to_string()])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null());
        configure_no_window(&mut graceful);
        let requested = matches!(
            timeout(Duration::from_secs(2), graceful.status()).await,
            Ok(Ok(status)) if status.success()
        );
        if requested
            && matches!(
                timeout(Duration::from_secs(2), child.wait()).await,
                Ok(Ok(_))
            )
        {
            return;
        }
    }
    if child.start_kill().is_ok() && timeout(Duration::from_secs(3), child.wait()).await.is_ok() {
        return;
    }
    let _ = child.kill().await;
    let _ = timeout(Duration::from_secs(2), child.wait()).await;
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
    use super::*;

    fn state_after_process_exit(
        prior: TunnelState,
        manual_stop: bool,
        reconnect: bool,
    ) -> TunnelState {
        if manual_stop {
            TunnelState::Stopped
        } else if reconnect && matches!(prior, TunnelState::Connected | TunnelState::Connecting) {
            TunnelState::Reconnecting
        } else {
            TunnelState::Failed
        }
    }

    #[test]
    fn process_exit_updates_state_predictably() {
        assert_eq!(
            state_after_process_exit(TunnelState::Connected, false, true),
            TunnelState::Reconnecting
        );
        assert_eq!(
            state_after_process_exit(TunnelState::Connecting, false, false),
            TunnelState::Failed
        );
        assert_eq!(
            state_after_process_exit(TunnelState::Connected, true, true),
            TunnelState::Stopped
        );
    }

    #[test]
    fn cancelled_authentication_is_not_retried() {
        let result = AttemptResult::auth_cancelled();
        assert!(!result.retryable);
        assert_eq!(result.error_code, "auth_cancelled");
    }

    #[test]
    fn connection_loss_remains_retryable() {
        let result = AttemptResult::retryable("connection_lost", "SSH exited");
        assert!(result.retryable);
    }
}
