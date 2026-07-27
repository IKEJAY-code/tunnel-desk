use super::{
    dialogue::{classify_prompt, AttemptDialogue, CredentialVault, SecretAnswer},
    helper::{ENV_CAPABILITY_TOKEN, ENV_PIPE_NAME, ENV_SESSION_ID, ENV_TUNNEL_ID},
    protocol::{
        read_request_async, write_response_async, AskpassRequest, AskpassResponse,
        MAX_RESPONSE_BYTES,
    },
    windows_pipe::{create_secure_server, SecurePipeServer},
    AuthActivity, AuthPromptKind, AuthRequest,
};
use crate::error::{AppError, AppResult};
use std::{
    collections::HashMap,
    ffi::OsString,
    sync::{Arc, Mutex},
};
use tokio::sync::{broadcast, oneshot, watch};
use uuid::Uuid;

const MAX_PROMPTS_PER_ATTEMPT: u32 = 20;

#[derive(Clone)]
pub(crate) struct AuthBroker {
    inner: Arc<BrokerInner>,
}

struct BrokerInner {
    runtime: Mutex<RuntimeState>,
    events: broadcast::Sender<AuthEvent>,
    listen_on_pipes: bool,
}

#[derive(Clone)]
pub(crate) enum AuthEvent {
    Requested(AuthRequest),
    Resolved(Uuid),
}

struct RuntimeState {
    attempts: HashMap<Uuid, AttemptRuntime>,
    pending: HashMap<Uuid, PendingPrompt>,
    pending_order: Vec<Uuid>,
    vault: CredentialVault,
}

struct AttemptRuntime {
    tunnel_id: Uuid,
    tunnel_name: String,
    pipe_name: String,
    capability_token: String,
    dialogue: AttemptDialogue,
    prompt_count: u32,
    activity: watch::Sender<AuthActivity>,
    listener: Option<tokio::task::AbortHandle>,
}

struct PendingPrompt {
    public: AuthRequest,
    session_id: Uuid,
    source_pid: u32,
    raw_prompt: String,
    responder: oneshot::Sender<AskpassResponse>,
}

pub(crate) struct AuthAttempt {
    broker: AuthBroker,
    session_id: Uuid,
    tunnel_id: Uuid,
    pipe_name: String,
    capability_token: String,
    activity: watch::Receiver<AuthActivity>,
}

#[cfg(test)]
pub(crate) struct InjectedPrompt {
    pub public: AuthRequest,
    pub response: oneshot::Receiver<AskpassResponse>,
}

enum PreparedPrompt {
    Immediate(AskpassResponse),
    Pending {
        public: AuthRequest,
        response: oneshot::Receiver<AskpassResponse>,
    },
}

impl AuthBroker {
    pub(crate) fn new() -> Self {
        Self::with_pipe_listeners(true)
    }

    #[cfg(test)]
    fn new_for_test() -> Self {
        Self::with_pipe_listeners(false)
    }

    fn with_pipe_listeners(listen_on_pipes: bool) -> Self {
        let (events, _) = broadcast::channel(64);
        Self {
            inner: Arc::new(BrokerInner {
                runtime: Mutex::new(RuntimeState {
                    attempts: HashMap::new(),
                    pending: HashMap::new(),
                    pending_order: Vec::new(),
                    vault: CredentialVault::default(),
                }),
                events,
                listen_on_pipes,
            }),
        }
    }

    pub(crate) fn begin_attempt(
        &self,
        tunnel_id: Uuid,
        tunnel_name: String,
    ) -> AppResult<AuthAttempt> {
        let session_id = Uuid::new_v4();
        let capability_token = Uuid::new_v4().simple().to_string();
        let pipe_name = format!(
            r"\\.\pipe\tunnel-desk-auth-{}-{}",
            session_id.simple(),
            Uuid::new_v4().simple()
        );
        let server = if self.inner.listen_on_pipes {
            Some(
                create_secure_server(&pipe_name, true)
                    .map_err(|source| AppError::io(pipe_name.clone(), source))?,
            )
        } else {
            None
        };
        let (activity, activity_receiver) = watch::channel(AuthActivity::Idle);
        {
            let mut runtime = self.runtime();
            let dialogue = runtime.vault.begin_attempt(tunnel_id);
            runtime.attempts.insert(
                session_id,
                AttemptRuntime {
                    tunnel_id,
                    tunnel_name,
                    pipe_name: pipe_name.clone(),
                    capability_token: capability_token.clone(),
                    dialogue,
                    prompt_count: 0,
                    activity,
                    listener: None,
                },
            );
        }
        if let Some(server) = server {
            let broker = self.clone();
            let listener = tokio::spawn(async move {
                broker.listen(session_id, server).await;
            })
            .abort_handle();
            if let Some(attempt) = self.runtime().attempts.get_mut(&session_id) {
                attempt.listener = Some(listener);
            }
        }
        Ok(AuthAttempt {
            broker: self.clone(),
            session_id,
            tunnel_id,
            pipe_name,
            capability_token,
            activity: activity_receiver,
        })
    }

    pub(crate) fn subscribe_events(&self) -> broadcast::Receiver<AuthEvent> {
        self.inner.events.subscribe()
    }

    pub(crate) async fn pending_requests(&self) -> Vec<AuthRequest> {
        let runtime = self.runtime();
        runtime
            .pending_order
            .iter()
            .filter_map(|request_id| {
                runtime
                    .pending
                    .get(request_id)
                    .map(|pending| pending.public.clone())
            })
            .collect()
    }

    pub(crate) async fn respond(
        &self,
        request_id: Uuid,
        response: String,
        remember: bool,
    ) -> AppResult<()> {
        if response.len() > MAX_RESPONSE_BYTES {
            return Err(AppError::Validation(
                "SSH authentication response exceeds 4 KiB".into(),
            ));
        }
        let (pending, wire_response, activity, still_waiting, rejected_host_key) = {
            let mut runtime = self.runtime();
            let pending = remove_pending(&mut runtime, request_id)?;
            let activity = runtime
                .attempts
                .get(&pending.session_id)
                .map(|attempt| attempt.activity.clone());
            let wire_response = if pending.public.kind == AuthPromptKind::HostConfirmation {
                let accepted = matches!(
                    response.trim().to_ascii_lowercase().as_str(),
                    "true" | "yes" | "1" | "accept"
                );
                AskpassResponse::Confirm { accepted }
            } else {
                let answer = SecretAnswer::new(response);
                if remember {
                    let RuntimeState {
                        attempts, vault, ..
                    } = &mut *runtime;
                    if let Some(attempt) = attempts.get_mut(&pending.session_id) {
                        attempt.dialogue.remember(
                            pending.source_pid,
                            pending.public.kind,
                            &pending.raw_prompt,
                            answer.clone(),
                            vault,
                        );
                    }
                }
                AskpassResponse::Answer {
                    value: answer.expose().to_owned(),
                }
            };
            let still_waiting = runtime
                .pending
                .values()
                .any(|other| other.session_id == pending.session_id);
            let rejected_host_key =
                matches!(&wire_response, AskpassResponse::Confirm { accepted: false });
            (
                pending,
                wire_response,
                activity,
                still_waiting,
                rejected_host_key,
            )
        };
        let _ = pending.responder.send(wire_response);
        if let Some(activity) = activity {
            if rejected_host_key {
                let _ = activity.send(AuthActivity::Cancelled);
            } else if still_waiting {
                let _ = activity.send(AuthActivity::Waiting);
            } else {
                let _ = activity.send(AuthActivity::Answered);
                let _ = activity.send(AuthActivity::Idle);
            }
        }
        let _ = self.inner.events.send(AuthEvent::Resolved(request_id));
        Ok(())
    }

    pub(crate) async fn cancel_request(&self, request_id: Uuid) -> AppResult<()> {
        let (pending, activity) = {
            let mut runtime = self.runtime();
            let pending = remove_pending(&mut runtime, request_id)?;
            let activity = runtime
                .attempts
                .get(&pending.session_id)
                .map(|attempt| attempt.activity.clone());
            (pending, activity)
        };
        let _ = pending.responder.send(AskpassResponse::Cancel);
        if let Some(activity) = activity {
            let _ = activity.send(AuthActivity::Cancelled);
        }
        let _ = self.inner.events.send(AuthEvent::Resolved(request_id));
        Ok(())
    }

    pub(crate) async fn cancel_tunnel(&self, tunnel_id: Uuid) {
        let session_ids = {
            let runtime = self.runtime();
            runtime
                .attempts
                .iter()
                .filter_map(|(session_id, attempt)| {
                    (attempt.tunnel_id == tunnel_id).then_some(*session_id)
                })
                .collect::<Vec<_>>()
        };
        for session_id in session_ids {
            self.finish_session_with_activity(session_id, AuthActivity::Cancelled);
        }
    }

    async fn listen(&self, session_id: Uuid, mut server: SecurePipeServer) {
        loop {
            if server.connect().await.is_err() {
                break;
            }
            let response = match read_request_async(&mut server).await {
                Ok(request) => match self.prepare_helper_request(request) {
                    Ok(PreparedPrompt::Immediate(response)) => response,
                    Ok(PreparedPrompt::Pending { public, response }) => {
                        let _request_id = public.id;
                        response.await.unwrap_or(AskpassResponse::Cancel)
                    }
                    Err(_) => AskpassResponse::Cancel,
                },
                Err(_) => AskpassResponse::Cancel,
            };
            let _ = write_response_async(&mut server, &response).await;
            drop(server);
            if !self.runtime().attempts.contains_key(&session_id) {
                break;
            }
            match create_secure_server(&self.pipe_name(session_id), false) {
                Ok(next) => server = next,
                Err(_) => {
                    self.finish_session_with_activity(session_id, AuthActivity::Cancelled);
                    break;
                }
            }
        }
    }

    fn prepare_helper_request(&self, request: AskpassRequest) -> AppResult<PreparedPrompt> {
        let (public, response) = {
            let mut runtime = self.runtime();
            let RuntimeState {
                attempts,
                pending,
                pending_order,
                vault,
            } = &mut *runtime;
            let attempt = attempts.get_mut(&request.session_id).ok_or_else(|| {
                AppError::Validation("SSH authentication session is not active".into())
            })?;
            if attempt.tunnel_id != request.tunnel_id
                || attempt.capability_token != request.capability_token
            {
                return Err(AppError::Validation(
                    "SSH authentication capability did not match".into(),
                ));
            }
            if attempt.prompt_count >= MAX_PROMPTS_PER_ATTEMPT {
                return Err(AppError::Validation(
                    "SSH authentication prompt limit exceeded".into(),
                ));
            }
            attempt.prompt_count += 1;
            let kind = classify_prompt(&request.prompt, request.askpass_mode.as_deref());
            if let Some(answer) =
                attempt
                    .dialogue
                    .offer(request.source_pid, kind, &request.prompt, vault)
            {
                return Ok(PreparedPrompt::Immediate(AskpassResponse::Answer {
                    value: answer.expose().to_owned(),
                }));
            }
            let public = AuthRequest {
                id: Uuid::new_v4(),
                tunnel_id: request.tunnel_id,
                tunnel_name: attempt.tunnel_name.clone(),
                kind,
                prompt: request.prompt.clone(),
                sequence: attempt.prompt_count,
                can_remember: matches!(kind, AuthPromptKind::Password | AuthPromptKind::Passphrase),
            };
            let (responder, response) = oneshot::channel();
            pending_order.push(public.id);
            pending.insert(
                public.id,
                PendingPrompt {
                    public: public.clone(),
                    session_id: request.session_id,
                    source_pid: request.source_pid,
                    raw_prompt: request.prompt,
                    responder,
                },
            );
            let _ = attempt.activity.send(AuthActivity::Waiting);
            (public, response)
        };
        let _ = self.inner.events.send(AuthEvent::Requested(public.clone()));
        Ok(PreparedPrompt::Pending { public, response })
    }

    async fn finish_session(&self, session_id: Uuid) {
        self.finish_session_with_activity(session_id, AuthActivity::Idle);
    }

    fn finish_session_with_activity(&self, session_id: Uuid, final_activity: AuthActivity) {
        let (attempt, pending) = {
            let mut runtime = self.runtime();
            let attempt = runtime.attempts.remove(&session_id);
            let request_ids = runtime
                .pending_order
                .iter()
                .filter(|request_id| {
                    runtime
                        .pending
                        .get(request_id)
                        .is_some_and(|pending| pending.session_id == session_id)
                })
                .copied()
                .collect::<Vec<_>>();
            let pending = request_ids
                .iter()
                .filter_map(|request_id| remove_pending(&mut runtime, *request_id).ok())
                .collect::<Vec<_>>();
            (attempt, pending)
        };
        if let Some(attempt) = attempt {
            let _ = attempt.activity.send(final_activity);
            if let Some(listener) = attempt.listener {
                listener.abort();
            }
        }
        for pending in pending {
            let request_id = pending.public.id;
            let _ = pending.responder.send(AskpassResponse::Cancel);
            let _ = self.inner.events.send(AuthEvent::Resolved(request_id));
        }
    }

    fn pipe_name(&self, session_id: Uuid) -> String {
        self.runtime()
            .attempts
            .get(&session_id)
            .map(|attempt| attempt.pipe_name.clone())
            .unwrap_or_default()
    }

    fn runtime(&self) -> std::sync::MutexGuard<'_, RuntimeState> {
        self.inner
            .runtime
            .lock()
            .expect("SSH authentication broker mutex poisoned")
    }
}

impl AuthAttempt {
    pub(crate) fn command_environment(&self) -> AppResult<Vec<(OsString, OsString)>> {
        let executable = std::env::current_exe()
            .map_err(|source| AppError::io("current Tunnel Desk executable", source))?;
        Ok(vec![
            ("SSH_ASKPASS".into(), executable.into_os_string()),
            ("SSH_ASKPASS_REQUIRE".into(), "force".into()),
            ("DISPLAY".into(), "tunnel-desk".into()),
            (ENV_PIPE_NAME.into(), self.pipe_name.clone().into()),
            (ENV_SESSION_ID.into(), self.session_id.to_string().into()),
            (
                ENV_CAPABILITY_TOKEN.into(),
                self.capability_token.clone().into(),
            ),
            (ENV_TUNNEL_ID.into(), self.tunnel_id.to_string().into()),
        ])
    }

    pub(crate) fn subscribe_activity(&self) -> watch::Receiver<AuthActivity> {
        self.activity.clone()
    }

    pub(crate) async fn finish(&self) {
        self.broker.finish_session(self.session_id).await;
    }

    pub(crate) async fn cancel(&self) {
        self.broker
            .finish_session_with_activity(self.session_id, AuthActivity::Cancelled);
    }

    #[cfg(test)]
    async fn inject_prompt(
        &self,
        source_pid: u32,
        prompt: &str,
        askpass_mode: Option<&str>,
    ) -> AppResult<InjectedPrompt> {
        let request = AskpassRequest {
            session_id: self.session_id,
            capability_token: self.capability_token.clone(),
            tunnel_id: self.tunnel_id,
            source_pid,
            prompt: prompt.into(),
            askpass_mode: askpass_mode.map(str::to_owned),
        };
        match self.broker.prepare_helper_request(request)? {
            PreparedPrompt::Pending { public, response } => Ok(InjectedPrompt { public, response }),
            PreparedPrompt::Immediate(_) => Err(AppError::Process(
                "test prompt was unexpectedly answered from memory".into(),
            )),
        }
    }

    #[cfg(test)]
    fn request_with_token(
        &self,
        source_pid: u32,
        prompt: &str,
        capability_token: String,
    ) -> AskpassRequest {
        AskpassRequest {
            session_id: self.session_id,
            capability_token,
            tunnel_id: self.tunnel_id,
            source_pid,
            prompt: prompt.into(),
            askpass_mode: None,
        }
    }

    #[cfg(test)]
    fn session_id(&self) -> Uuid {
        self.session_id
    }
}

impl Drop for AuthAttempt {
    fn drop(&mut self) {
        self.broker
            .finish_session_with_activity(self.session_id, AuthActivity::Idle);
    }
}

fn remove_pending(runtime: &mut RuntimeState, request_id: Uuid) -> AppResult<PendingPrompt> {
    let pending = runtime.pending.remove(&request_id).ok_or_else(|| {
        AppError::Validation(format!(
            "SSH authentication request was not found: {request_id}"
        ))
    })?;
    runtime.pending_order.retain(|id| *id != request_id);
    Ok(pending)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn broker_queues_request_and_resolves_only_matching_capability() {
        let broker = AuthBroker::new_for_test();
        let attempt = broker.begin_attempt(Uuid::nil(), "demo".into()).unwrap();
        let request = attempt.inject_prompt(10, "Password:", None).await.unwrap();
        assert_eq!(
            broker.pending_requests().await,
            vec![request.public.clone()]
        );
        broker
            .respond(request.public.id, "pw".into(), true)
            .await
            .unwrap();
        assert!(broker.pending_requests().await.is_empty());
        assert!(matches!(
            request.response.await.unwrap(),
            AskpassResponse::Answer { ref value } if value == "pw"
        ));

        let invalid = attempt.request_with_token(10, "Password:", "wrong-token".into());
        assert!(broker.prepare_helper_request(invalid).is_err());
        assert!(broker.pending_requests().await.is_empty());
    }

    #[tokio::test]
    async fn stopping_tunnel_cancels_all_pending_helpers() {
        let tunnel_id = Uuid::new_v4();
        let broker = AuthBroker::new_for_test();
        let attempt = broker.begin_attempt(tunnel_id, "demo".into()).unwrap();
        let first = attempt.inject_prompt(10, "Password:", None).await.unwrap();
        let second = attempt
            .inject_prompt(20, "Verification code:", None)
            .await
            .unwrap();

        broker.cancel_tunnel(tunnel_id).await;

        assert!(matches!(
            first.response.await.unwrap(),
            AskpassResponse::Cancel
        ));
        assert!(matches!(
            second.response.await.unwrap(),
            AskpassResponse::Cancel
        ));
        assert!(broker.pending_requests().await.is_empty());
    }

    #[tokio::test]
    async fn twenty_first_prompt_is_rejected() {
        let broker = AuthBroker::new_for_test();
        let attempt = broker.begin_attempt(Uuid::new_v4(), "demo".into()).unwrap();
        let mut pending = Vec::new();
        for sequence in 0..20 {
            pending.push(
                attempt
                    .inject_prompt(sequence + 1, &format!("Question {sequence}"), None)
                    .await
                    .unwrap(),
            );
        }
        assert!(attempt
            .inject_prompt(99, "Question 21", None)
            .await
            .is_err());
    }

    #[tokio::test]
    async fn one_time_codes_are_not_replayed_even_when_remember_is_requested() {
        let tunnel_id = Uuid::new_v4();
        let broker = AuthBroker::new_for_test();
        let first_attempt = broker.begin_attempt(tunnel_id, "demo".into()).unwrap();
        let first = first_attempt
            .inject_prompt(10, "Verification code:", None)
            .await
            .unwrap();
        assert_eq!(first.public.kind, AuthPromptKind::VerificationCode);
        broker
            .respond(first.public.id, "123456".into(), true)
            .await
            .unwrap();
        assert!(matches!(
            first.response.await.unwrap(),
            AskpassResponse::Answer { .. }
        ));

        broker.finish_session(first_attempt.session_id()).await;
        let second_attempt = broker.begin_attempt(tunnel_id, "demo".into()).unwrap();
        let second = second_attempt
            .inject_prompt(20, "Verification code:", None)
            .await
            .unwrap();
        assert_eq!(broker.pending_requests().await, vec![second.public.clone()]);
    }

    #[tokio::test]
    async fn concurrent_tunnels_keep_their_queues_isolated() {
        let broker = AuthBroker::new_for_test();
        let tunnel_a = Uuid::new_v4();
        let tunnel_b = Uuid::new_v4();
        let attempt_a = broker.begin_attempt(tunnel_a, "A".into()).unwrap();
        let attempt_b = broker.begin_attempt(tunnel_b, "B".into()).unwrap();
        let request_a = attempt_a
            .inject_prompt(10, "Password:", None)
            .await
            .unwrap();
        let request_b = attempt_b
            .inject_prompt(20, "Password:", None)
            .await
            .unwrap();

        broker.cancel_tunnel(tunnel_a).await;

        assert!(matches!(
            request_a.response.await.unwrap(),
            AskpassResponse::Cancel
        ));
        assert_eq!(
            broker.pending_requests().await,
            vec![request_b.public.clone()]
        );
    }

    #[tokio::test]
    async fn rejecting_a_host_key_cancels_the_attempt_instead_of_retrying() {
        let broker = AuthBroker::new_for_test();
        let attempt = broker.begin_attempt(Uuid::new_v4(), "demo".into()).unwrap();
        let mut activity = attempt.subscribe_activity();
        let request = attempt
            .inject_prompt(
                10,
                "The authenticity of host cannot be established.",
                Some("confirm"),
            )
            .await
            .unwrap();

        broker
            .respond(request.public.id, "false".into(), false)
            .await
            .unwrap();
        activity.changed().await.unwrap();

        assert_eq!(*activity.borrow(), AuthActivity::Cancelled);
        assert!(matches!(
            request.response.await.unwrap(),
            AskpassResponse::Confirm { accepted: false }
        ));
    }
}
