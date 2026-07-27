# Interactive SSH Authentication Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Add secure, session-only interactive OpenSSH authentication for passwords, private-key passphrases, ProxyJump chains, keyboard-interactive challenges, and host confirmation without displaying a terminal.

**Architecture:** Run the packaged Tunnel Desk executable in a short-lived AskPass helper mode when OpenSSH invokes `SSH_ASKPASS`. A Rust authentication broker exchanges prompt/response messages over a current-user-only Windows named pipe, queues display-safe request metadata for React, and keeps explicitly remembered reusable answers only in zeroizing process memory. Tunnel supervision observes broker activity, exposes `awaiting_authentication`, pauses forward-confirmation timeout while the user is answering, and suppresses automatic retry after cancellation.

**Tech Stack:** Tauri 2, Rust 2021, Tokio named pipes, `windows-sys`, `zeroize`, React 19, TypeScript, Zustand, Vitest, Windows OpenSSH.

## Global Constraints

- Windows is the only platform required for this release; non-Windows builds must continue compiling through explicit stubs.
- Keep using the user's selected Windows `ssh.exe`; do not bundle or replace OpenSSH.
- Never place a password, passphrase, verification code, AskPass token, or raw broker message in command arguments, configuration, process leases, logs, toasts, or Tauri events.
- Remember reusable secrets only in zeroizing backend memory for the lifetime of the current Tunnel Desk process.
- Never remember verification codes, host-key decisions, or unknown prompt responses.
- Keep host-key checking enabled; accept first-use keys only through an explicit user decision and reject changed keys.
- Limit each SSH attempt to 20 prompts, each prompt to 8 KiB, and each response to 4 KiB.
- Silent startup must remain hidden; password-based auto-connect waits in `awaiting_authentication` until the user opens the app.
- Waiting for authentication must not consume the 15-second forward-confirmation budget or increment reconnect count.
- Add the approved authentication sequence diagram to README and release this feature as `0.2.0`.

---

## File Structure

### New backend files

- `src-tauri/src/ssh_auth/mod.rs` — public module boundary and re-exports.
- `src-tauri/src/ssh_auth/types.rs` — serialized request metadata, prompt kinds, secret-safe response wrappers, and activity enums.
- `src-tauri/src/ssh_auth/dialogue.rs` — prompt classification, SSH-source stage mapping, ordered session replay, rejection invalidation, and zeroizing vault.
- `src-tauri/src/ssh_auth/protocol.rs` — length-bounded newline JSON protocol between helper and broker.
- `src-tauri/src/ssh_auth/windows_pipe.rs` — current-user SID lookup, restrictive named-pipe security descriptor, async server creation, and synchronous helper client.
- `src-tauri/src/ssh_auth/helper.rs` — early executable AskPass mode and parent SSH PID discovery.
- `src-tauri/src/ssh_auth/broker.rs` — attempt registration, pending queue, request resolution, cancellation, activity watches, and broker listener.
- `src-tauri/src/ssh_auth/paused_deadline.rs` — testable 15-second budget that pauses during authentication.

### New frontend files

- `src/components/SshAuthDialog.tsx` — queued password/challenge/confirmation UI.
- `src/components/SshAuthDialog.test.tsx` — prompt behavior, masking, remember rules, cancellation, and queue tests.

### Modified files

- `src-tauri/Cargo.toml`, `src-tauri/Cargo.lock` — `zeroize` and required Windows API features.
- `src-tauri/src/main.rs`, `src-tauri/src/lib.rs` — helper entry, broker ownership, event bridge, and commands.
- `src-tauri/src/models.rs`, `src-tauri/src/state_machine.rs` — authentication runtime state.
- `src-tauri/src/ssh_args.rs` — enable OpenSSH interaction through AskPass.
- `src-tauri/src/tunnel_manager.rs` — attempt-scoped broker environment, activity state, timeout pause, and cancellation/reconnect semantics.
- `src-tauri/src/commands.rs` — pending/respond/cancel authentication commands.
- `src/types.ts`, `src/api.ts`, `src/store.ts`, `src/App.tsx` — frontend contracts, durable queue reconciliation, and root dialog.
- `src/components/TunnelCard.tsx`, `src/components/Header.tsx`, `src/utils.ts`, `src/utils.test.ts` — waiting-authentication presentation and active-state behavior.
- `src/i18n.ts`, `src/styles.css` — bilingual authentication copy and dialog/status styling.
- `README.md`, `docs/ARCHITECTURE.md` — user/security documentation and Mermaid flow.
- `package.json`, `package-lock.json`, `src-tauri/tauri.conf.json` — version `0.2.0`.

---

### Task 1: Shared authentication contracts and runtime state

**Files:**
- Create: `src-tauri/src/ssh_auth/mod.rs`
- Create: `src-tauri/src/ssh_auth/types.rs`
- Modify: `src-tauri/src/lib.rs`
- Modify: `src-tauri/src/models.rs`
- Modify: `src-tauri/src/state_machine.rs`
- Modify: `src/types.ts`
- Modify: `src/utils.ts`
- Test: `src-tauri/src/state_machine.rs`
- Test: `src/utils.test.ts`

**Interfaces:**
- Produces: Rust `AuthPromptKind`, `AuthRequest`, `AuthActivity`, and `AuthResolution`.
- Produces: Rust `TunnelState::AwaitingAuthentication`.
- Produces: TypeScript `AuthPromptKind`, `AuthRequest`, and `"awaitingAuthentication"` runtime state.
- Consumes: existing UUID, serde camel-case serialization, Zustand runtime snapshots.

- [ ] **Step 1: Write failing Rust state-machine tests**

Add transitions to `state_machine.rs` tests:

```rust
#[test]
fn authentication_wait_can_resume_connecting_or_stop() {
    let mut runtime = TunnelRuntime::idle(Uuid::new_v4());
    transition(&mut runtime, TunnelState::Validating).unwrap();
    transition(&mut runtime, TunnelState::Connecting).unwrap();
    transition(&mut runtime, TunnelState::AwaitingAuthentication).unwrap();
    assert!(runtime.state.is_active());
    transition(&mut runtime, TunnelState::Connecting).unwrap();
    transition(&mut runtime, TunnelState::AwaitingAuthentication).unwrap();
    transition(&mut runtime, TunnelState::Stopping).unwrap();
    transition(&mut runtime, TunnelState::Stopped).unwrap();
}
```

- [ ] **Step 2: Write failing frontend active-state test**

Extend `src/utils.test.ts`:

```ts
expect(isActiveState("awaitingAuthentication")).toBe(true);
```

- [ ] **Step 3: Run the focused tests and verify RED**

Run:

```powershell
cargo test --manifest-path src-tauri/Cargo.toml authentication_wait_can_resume_connecting_or_stop
npm test -- src/utils.test.ts
```

Expected: Rust fails because `AwaitingAuthentication` does not exist; TypeScript fails because the string is not a `TunnelState`.

- [ ] **Step 4: Add the minimal shared types**

Create `ssh_auth/types.rs` with these public contracts:

```rust
use serde::{Deserialize, Serialize};
use uuid::Uuid;

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, Hash)]
#[serde(rename_all = "camelCase")]
pub enum AuthPromptKind {
    Password,
    Passphrase,
    VerificationCode,
    HostConfirmation,
    Unknown,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct AuthRequest {
    pub id: Uuid,
    pub tunnel_id: Uuid,
    pub tunnel_name: String,
    pub kind: AuthPromptKind,
    pub prompt: String,
    pub sequence: u32,
    pub can_remember: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AuthActivity {
    Idle,
    Waiting,
    Answered,
    Cancelled,
}

pub enum AuthResolution {
    Answer { value: String, remember: bool },
    Confirm(bool),
    Cancel,
}
```

Create `ssh_auth/mod.rs`:

```rust
mod types;

pub use types::{AuthActivity, AuthPromptKind, AuthRequest, AuthResolution};
```

Add `pub mod ssh_auth;` in `lib.rs`. Add `AwaitingAuthentication` to Rust and TypeScript states, legal transitions, and `is_active`.

- [ ] **Step 5: Run focused tests and type-check GREEN**

Run:

```powershell
cargo test --manifest-path src-tauri/Cargo.toml authentication_wait_can_resume_connecting_or_stop
npm test -- src/utils.test.ts
npm run lint
```

Expected: all commands exit `0`.

- [ ] **Step 6: Commit**

```powershell
git add src-tauri/src/ssh_auth src-tauri/src/lib.rs src-tauri/src/models.rs src-tauri/src/state_machine.rs src/types.ts src/utils.ts src/utils.test.ts
git commit -m "feat: add SSH authentication runtime contracts"
```

---

### Task 2: Prompt classification and session-only credential dialogue

**Files:**
- Modify: `src-tauri/Cargo.toml`
- Modify: `src-tauri/Cargo.lock`
- Modify: `src-tauri/src/ssh_auth/mod.rs`
- Modify: `src-tauri/src/ssh_auth/types.rs`
- Create: `src-tauri/src/ssh_auth/dialogue.rs`
- Test: `src-tauri/src/ssh_auth/dialogue.rs`

**Interfaces:**
- Produces: `classify_prompt(prompt, askpass_mode) -> AuthPromptKind`.
- Produces: `CredentialVault::begin_attempt(tunnel_id) -> AttemptDialogue`.
- Produces: `AttemptDialogue::offer(source_pid, kind, prompt, vault) -> Option<SecretAnswer>`.
- Produces: `AttemptDialogue::remember(source_pid, kind, prompt, SecretAnswer, vault)`.
- Consumes: `AuthPromptKind` from Task 1.

- [ ] **Step 1: Add `zeroize` and write failing classification tests**

Add to `Cargo.toml`:

```toml
zeroize = { version = "1.8", features = ["derive"] }
```

Start `dialogue.rs` tests with literal expected classifications:

```rust
#[test]
fn classifies_supported_openssh_prompts() {
    assert_eq!(classify_prompt("user@host's password:", None), AuthPromptKind::Password);
    assert_eq!(classify_prompt("Enter passphrase for key 'id_ed25519':", None), AuthPromptKind::Passphrase);
    assert_eq!(classify_prompt("Verification code:", None), AuthPromptKind::VerificationCode);
    assert_eq!(classify_prompt("The authenticity of host cannot be established", Some("confirm")), AuthPromptKind::HostConfirmation);
    assert_eq!(classify_prompt("Custom PAM question:", None), AuthPromptKind::Unknown);
}
```

- [ ] **Step 2: Write failing multi-stage and rejection tests**

Use two source PIDs with identical prompts:

```rust
#[test]
fn replays_different_answers_for_identical_prompts_from_two_ssh_stages() {
    let tunnel_id = Uuid::nil();
    let mut vault = CredentialVault::default();
    let mut first = vault.begin_attempt(tunnel_id);
    first.remember(100, AuthPromptKind::Password, "Password:", SecretAnswer::new("jump"), &mut vault);
    first.remember(200, AuthPromptKind::Password, "Password:", SecretAnswer::new("target"), &mut vault);

    let mut reconnect = vault.begin_attempt(tunnel_id);
    assert_eq!(reconnect.offer(300, AuthPromptKind::Password, "Password:", &mut vault).unwrap().expose(), "jump");
    assert_eq!(reconnect.offer(400, AuthPromptKind::Password, "Password:", &mut vault).unwrap().expose(), "target");
}

#[test]
fn repeated_prompt_from_same_stage_evicts_rejected_replay() {
    // Seed one remembered answer, replay it, then offer the same source and
    // signature again. The second offer must return None and remove the entry.
}
```

Add tests proving verification codes, confirmations, and unknown answers cannot be remembered.

- [ ] **Step 3: Run focused tests and verify RED**

Run:

```powershell
cargo test --manifest-path src-tauri/Cargo.toml ssh_auth::dialogue -- --nocapture
```

Expected: compile failure because the dialogue API does not exist.

- [ ] **Step 4: Implement secret-safe dialogue**

Use a non-`Debug`, zeroizing wrapper:

```rust
use zeroize::Zeroizing;

pub struct SecretAnswer(Zeroizing<String>);

impl SecretAnswer {
    pub fn new(value: impl Into<String>) -> Self {
        Self(Zeroizing::new(value.into()))
    }

    pub fn expose(&self) -> &str {
        self.0.as_str()
    }
}

impl Clone for SecretAnswer {
    fn clone(&self) -> Self {
        Self::new(self.expose())
    }
}
```

Implement stage assignment as first-seen source PID order per attempt. Store reusable entries by `(stage_ordinal, kind, normalized_prompt, occurrence)` and track whether the last answer came from replay. A repeated matching prompt from the same source PID immediately after replay evicts that entry and returns `None`. `remember` returns without storing unless `kind` is `Password` or `Passphrase`.

Export the dialogue API from `mod.rs`.

- [ ] **Step 5: Run focused and full Rust tests GREEN**

Run:

```powershell
cargo test --manifest-path src-tauri/Cargo.toml ssh_auth::dialogue -- --nocapture
cargo test --manifest-path src-tauri/Cargo.toml
```

Expected: all tests pass with no secret values printed.

- [ ] **Step 6: Commit**

```powershell
git add src-tauri/Cargo.toml src-tauri/Cargo.lock src-tauri/src/ssh_auth
git commit -m "feat: add session-only SSH credential dialogue"
```

---

### Task 3: AskPass protocol, secure named pipe, and helper entry mode

**Files:**
- Modify: `src-tauri/Cargo.toml`
- Modify: `src-tauri/Cargo.lock`
- Modify: `src-tauri/src/main.rs`
- Modify: `src-tauri/src/ssh_auth/mod.rs`
- Create: `src-tauri/src/ssh_auth/protocol.rs`
- Create: `src-tauri/src/ssh_auth/windows_pipe.rs`
- Create: `src-tauri/src/ssh_auth/helper.rs`
- Test: `src-tauri/src/ssh_auth/protocol.rs`
- Test: `src-tauri/src/ssh_auth/helper.rs`
- Test: `src-tauri/src/ssh_auth/windows_pipe.rs`

**Interfaces:**
- Produces: `try_run_askpass_helper() -> bool`.
- Produces: `create_user_only_pipe(name, first_instance) -> io::Result<NamedPipeServer>`.
- Produces: `open_pipe_client(name) -> io::Result<std::fs::File>`.
- Produces: bounded `HelperRequest` and `HelperResponse` newline-JSON messages.
- Consumes: `AuthPromptKind`, `SecretAnswer`, and the current executable.

- [ ] **Step 1: Add required Windows API features**

Extend `windows-sys` features:

```toml
"Win32_Security",
"Win32_Security_Authorization",
"Win32_Storage_FileSystem",
"Win32_System_Diagnostics_ToolHelp",
"Win32_System_Memory",
"Win32_System_Pipes",
```

- [ ] **Step 2: Write failing protocol boundary tests**

Create tests that:

```rust
#[test]
fn protocol_rejects_oversized_prompt_and_response() {
    assert_eq!(validate_prompt(&"x".repeat(8193)).unwrap_err(), ProtocolError::PromptTooLong);
    assert_eq!(validate_response(&"x".repeat(4097)).unwrap_err(), ProtocolError::ResponseTooLong);
}

#[test]
fn helper_response_debug_never_contains_secret() {
    let response = HelperResponse::answer(SecretAnswer::new("fixture-secret"));
    assert!(!format!("{response:?}").contains("fixture-secret"));
}
```

- [ ] **Step 3: Write failing helper-mode tests**

Test mode detection without launching Tauri:

```rust
#[test]
fn helper_mode_requires_all_private_environment_values() {
    let env = HashMap::from([
        ("TUNNEL_DESK_AUTH_PIPE".into(), r"\\.\pipe\test".into()),
        ("TUNNEL_DESK_AUTH_SESSION".into(), "session".into()),
        ("TUNNEL_DESK_AUTH_TOKEN".into(), "token".into()),
        ("TUNNEL_DESK_TUNNEL_ID".into(), Uuid::nil().to_string()),
    ]);
    assert!(AskPassInvocation::from_parts(env, vec!["Password:".into()]).is_ok());
}
```

Add a Windows-only test that maps two synthetic parent PIDs to distinct source IDs using an injectable parent-PID provider; do not depend on the actual test-runner parent.

- [ ] **Step 4: Run focused tests and verify RED**

Run:

```powershell
cargo test --manifest-path src-tauri/Cargo.toml ssh_auth -- --nocapture
```

Expected: compile failure for missing modules and interfaces.

- [ ] **Step 5: Implement bounded protocol**

Use tagged responses:

```rust
#[derive(Serialize, Deserialize)]
#[serde(tag = "status", rename_all = "camelCase")]
pub enum HelperResponse {
    Answer { value: String },
    Confirm { accepted: bool },
    Cancel,
}
```

Implement custom `Debug` for secret-bearing messages that emits only status and lengths. Read at most 16 KiB from the pipe, require exactly one JSON object, and validate the 8 KiB/4 KiB limits before allocation or dispatch.

- [ ] **Step 6: Implement current-user-only named pipe creation**

On Windows:

1. Query the current process token with `OpenProcessToken`.
2. Read `TokenUser` with `GetTokenInformation`.
3. Convert the SID with `ConvertSidToStringSidW`.
4. Build SDDL with `format!("D:P(A;;GA;;;{sid})(A;;GA;;;SY)")`.
5. Convert it with `ConvertStringSecurityDescriptorToSecurityDescriptorW`.
6. Call Tokio's `ServerOptions::create_with_security_attributes_raw`.
7. Free every token, SID string, and security descriptor through RAII guards.

If any security step fails, return an error and do not call the unrestricted `create` method. Add non-Windows stubs returning `Unsupported`.

- [ ] **Step 7: Implement early helper mode**

`try_run_askpass_helper()` must:

```rust
pub fn try_run_askpass_helper() -> bool {
    let Some(invocation) = AskPassInvocation::from_current_process() else {
        return false;
    };
    let exit_code = invocation.run().unwrap_or(1);
    std::process::exit(exit_code);
}
```

For normal answers print only the answer plus newline. For `SSH_ASKPASS_PROMPT=confirm`, return exit code `0` on acceptance and non-zero on rejection. Discover the nearest `ssh.exe` ancestor using the ToolHelp process snapshot and include its PID in `HelperRequest`.

Call it before Tauri startup:

```rust
fn main() {
    if tunnel_desk_lib::ssh_auth::try_run_askpass_helper() {
        return;
    }
    tunnel_desk_lib::run();
}
```

- [ ] **Step 8: Run tests and compile all targets GREEN**

Run:

```powershell
cargo test --manifest-path src-tauri/Cargo.toml ssh_auth -- --nocapture
cargo check --manifest-path src-tauri/Cargo.toml --all-targets
```

Expected: exit `0`; no fixture secret in output.

- [ ] **Step 9: Commit**

```powershell
git add src-tauri/Cargo.toml src-tauri/Cargo.lock src-tauri/src/main.rs src-tauri/src/ssh_auth
git commit -m "feat: add secure Windows AskPass helper"
```

---

### Task 4: Authentication broker, queue commands, and event bridge

**Files:**
- Modify: `src-tauri/src/ssh_auth/mod.rs`
- Modify: `src-tauri/src/ssh_auth/types.rs`
- Create: `src-tauri/src/ssh_auth/broker.rs`
- Modify: `src-tauri/src/lib.rs`
- Modify: `src-tauri/src/commands.rs`
- Test: `src-tauri/src/ssh_auth/broker.rs`

**Interfaces:**
- Produces: `AuthBroker::new()`, `spawn_listener()`, `begin_attempt()`, `pending_requests()`, `respond()`, `cancel_request()`, and `cancel_tunnel()`.
- Produces: `AuthAttempt::command_environment()`, `subscribe_activity()`, `finish()`, and `cancel()`.
- Produces Tauri commands: `get_pending_ssh_auth_requests`, `respond_ssh_auth`, and `cancel_ssh_auth`.
- Produces events: `ssh-auth://requested` and `ssh-auth://resolved`.
- Consumes: secure pipe/protocol from Task 3 and credential vault from Task 2.

- [ ] **Step 1: Write failing broker tests**

Use an injected event sink and pipe-independent request entrypoint:

```rust
#[tokio::test]
async fn broker_queues_request_and_resolves_only_matching_capability() {
    let broker = AuthBroker::new_for_test();
    let attempt = broker.begin_attempt(Uuid::nil(), "demo".into()).unwrap();
    let request = attempt.inject_prompt(10, "Password:", None).await.unwrap();
    assert_eq!(broker.pending_requests().await, vec![request.public.clone()]);
    assert!(broker.respond(request.public.id, SecretAnswer::new("pw"), true).await.is_ok());
    assert!(broker.pending_requests().await.is_empty());
}

#[tokio::test]
async fn stopping_tunnel_cancels_all_pending_helpers() {
    // Queue two requests for one tunnel, cancel the tunnel, and assert both
    // helper receivers resolve with HelperResponse::Cancel.
}
```

Add tests for wrong capability token, 21st prompt rejection, OTP not cached, and concurrent tunnel queue isolation.

- [ ] **Step 2: Run broker tests and verify RED**

Run:

```powershell
cargo test --manifest-path src-tauri/Cargo.toml ssh_auth::broker -- --nocapture
```

Expected: compile failure because `AuthBroker` does not exist.

- [ ] **Step 3: Implement broker and attempt handles**

Use `Arc<BrokerInner>`, `RwLock`/`Mutex`, `oneshot` response channels, `watch::Sender<AuthActivity>`, and a broadcast metadata channel. Public request metadata contains no secret. `AuthAttempt::command_environment()` returns the seven environment entries from the design and never implements secret-revealing `Debug`.

The listener validates pipe ACL creation before accepting attempts. Each accepted helper request must match session ID, tunnel ID, and capability token before prompt classification or queue insertion.

- [ ] **Step 4: Wire AppState and Tauri commands**

Add:

```rust
pub struct AppState {
    // existing fields
    auth: AuthBroker,
}
```

Register commands:

```rust
commands::get_pending_ssh_auth_requests,
commands::respond_ssh_auth,
commands::cancel_ssh_auth,
```

Command signatures:

```rust
pub async fn get_pending_ssh_auth_requests(
    state: State<'_, AppState>,
) -> AppResult<Vec<AuthRequest>>;

pub async fn respond_ssh_auth(
    state: State<'_, AppState>,
    request_id: Uuid,
    response: String,
    remember_for_session: bool,
) -> AppResult<()>;

pub async fn cancel_ssh_auth(
    state: State<'_, AppState>,
    request_id: Uuid,
) -> AppResult<()>;
```

Enforce the 4 KiB response limit before constructing `SecretAnswer`.

- [ ] **Step 5: Bridge broker metadata to Tauri events**

After `app.manage(state)`, subscribe to broker metadata and emit:

```rust
app.emit("ssh-auth://requested", request);
app.emit("ssh-auth://resolved", request_id);
```

Events contain only `AuthRequest` or UUID. Pipe/token/answer values remain backend-only.

- [ ] **Step 6: Run focused and full Rust tests GREEN**

Run:

```powershell
cargo test --manifest-path src-tauri/Cargo.toml ssh_auth::broker -- --nocapture
cargo test --manifest-path src-tauri/Cargo.toml
```

Expected: all tests pass.

- [ ] **Step 7: Commit**

```powershell
git add src-tauri/src/ssh_auth src-tauri/src/lib.rs src-tauri/src/commands.rs
git commit -m "feat: add SSH authentication broker"
```

---

### Task 5: Tunnel supervision, AskPass environment, and paused timeout

**Files:**
- Create: `src-tauri/src/ssh_auth/paused_deadline.rs`
- Modify: `src-tauri/src/ssh_auth/mod.rs`
- Modify: `src-tauri/src/ssh_args.rs`
- Modify: `src-tauri/src/tunnel_manager.rs`
- Modify: `src-tauri/src/lib.rs`
- Test: `src-tauri/src/ssh_auth/paused_deadline.rs`
- Test: `src-tauri/src/ssh_args.rs`
- Test: `src-tauri/src/tunnel_manager.rs`

**Interfaces:**
- Produces: `PausedDeadline::new(duration)`, `pause()`, `resume()`, and `sleep()`.
- Consumes: `AuthBroker`, `AuthAttempt`, and `AuthActivity` from Task 4.
- Changes: `AttemptResult` adds `retryable: bool`.

- [ ] **Step 1: Write failing SSH argument test**

Replace the existing BatchMode expectation with:

```rust
assert!(args.windows(2).any(|pair| pair == ["-o", "BatchMode=no"]));
assert!(!args.iter().any(|arg| arg == "BatchMode=yes"));
```

- [ ] **Step 2: Write failing paused-budget tests**

Use Tokio paused time:

```rust
#[tokio::test(start_paused = true)]
async fn authentication_wait_does_not_consume_confirmation_budget() {
    let mut deadline = PausedDeadline::new(Duration::from_secs(15));
    tokio::time::advance(Duration::from_secs(5)).await;
    deadline.pause();
    tokio::time::advance(Duration::from_secs(60)).await;
    deadline.resume();
    assert_eq!(deadline.remaining(), Duration::from_secs(10));
}
```

Enable Tokio's `test-util` feature for dev/test builds if `advance` is unavailable.

- [ ] **Step 3: Write failing supervisor policy tests**

Extract and test:

```rust
#[test]
fn cancelled_authentication_is_not_retried() {
    let result = AttemptResult::auth_cancelled();
    assert!(!result.retryable);
    assert_eq!(result.error_code, "auth_cancelled");
}
```

Add a test proving ordinary `connection_lost` remains retryable.

- [ ] **Step 4: Run focused tests and verify RED**

Run:

```powershell
cargo test --manifest-path src-tauri/Cargo.toml -- --nocapture
```

Expected: failures for `BatchMode=yes`, missing deadline, and missing retryable policy.

- [ ] **Step 5: Implement SSH attempt integration**

At attempt start:

```rust
let auth_attempt = self.auth.begin_attempt(tunnel.id, tunnel.name.clone())?;
for (key, value) in auth_attempt.command_environment() {
    command.env(key, value);
}
```

Keep `.stdin(Stdio::null())`, stdout/stderr pipes, and `CREATE_NO_WINDOW`. Change only the explicit BatchMode override to `BatchMode=no`.

Select on auth activity beside stop, process output, process exit, and deadline:

```rust
AuthActivity::Waiting => {
    confirmation.pause();
    transition(runtime, TunnelState::AwaitingAuthentication);
}
AuthActivity::Answered => {
    confirmation.resume();
    transition(runtime, TunnelState::Connecting);
}
AuthActivity::Cancelled => {
    stop_child(&mut child).await;
    return AttemptResult::auth_cancelled();
}
```

On forward confirmation call `auth_attempt.finish_success()`. On every other exit call `finish_failure()` so pending helpers resolve and attempt-scoped tokens are invalidated.

- [ ] **Step 6: Update reconnect and stop semantics**

Supervisor behavior:

```rust
if !result.retryable {
    self.mark_failed(&app, &runtime, result.error_code, result.error_detail).await;
    break;
}
```

Manual stop remains `stopped`. Cancelling the authentication dialog becomes `failed/auth_cancelled` and requires explicit Connect. A network failure continues through existing `2, 5, 10, 20, 30` backoff and may replay session credentials.

- [ ] **Step 7: Run Rust tests GREEN**

Run:

```powershell
cargo test --manifest-path src-tauri/Cargo.toml
cargo clippy --manifest-path src-tauri/Cargo.toml --all-targets -- -D warnings
```

Expected: all tests pass; Clippy exits `0`.

- [ ] **Step 8: Commit**

```powershell
git add src-tauri/Cargo.toml src-tauri/Cargo.lock src-tauri/src/ssh_auth src-tauri/src/ssh_args.rs src-tauri/src/tunnel_manager.rs src-tauri/src/lib.rs
git commit -m "feat: integrate interactive authentication with tunnels"
```

---

### Task 6: Frontend authentication queue and durable reconciliation

**Files:**
- Modify: `src/types.ts`
- Modify: `src/api.ts`
- Modify: `src/store.ts`
- Test: `src/store.test.ts`

**Interfaces:**
- Produces store state: `authRequests: AuthRequest[]`.
- Produces actions: `respondSshAuth`, `cancelSshAuth`.
- Consumes backend commands/events from Task 4.

- [ ] **Step 1: Write failing store tests**

Create `src/store.test.ts` with Tauri event/invoke fakes and assert:

```ts
it("deduplicates requested events against the pending-request reconciliation", async () => {
  // Deliver request A through ssh-auth://requested, then return A from
  // get_pending_ssh_auth_requests. Expect exactly one queued request.
});

it("removes a request after ssh-auth://resolved", async () => {
  // Seed request A, emit resolved(A.id), and expect an empty queue.
});
```

Add a test proving `respondSshAuth` never stores the supplied response in Zustand state.

- [ ] **Step 2: Run store tests and verify RED**

Run:

```powershell
npm test -- src/store.test.ts
```

Expected: failure because auth queue/actions do not exist.

- [ ] **Step 3: Add frontend contracts and API**

In `types.ts`:

```ts
export type AuthPromptKind =
  | "password"
  | "passphrase"
  | "verificationCode"
  | "hostConfirmation"
  | "unknown";

export interface AuthRequest {
  id: string;
  tunnelId: string;
  tunnelName: string;
  kind: AuthPromptKind;
  prompt: string;
  sequence: number;
  canRemember: boolean;
}
```

In `api.ts`:

```ts
pendingSshAuth: () =>
  invoke<AuthRequest[]>("get_pending_ssh_auth_requests"),
respondSshAuth: (requestId: string, response: string, rememberForSession: boolean) =>
  invoke<void>("respond_ssh_auth", { requestId, response, rememberForSession }),
cancelSshAuth: (requestId: string) =>
  invoke<void>("cancel_ssh_auth", { requestId }),
```

- [ ] **Step 4: Implement queue reconciliation**

Register `ssh-auth://requested` and `ssh-auth://resolved` listeners before calling `pendingSshAuth()`. Merge by request ID so an event/query race cannot duplicate an item. Sort by `sequence`, then ID. Store request metadata only.

`respondSshAuth` passes the response directly to `api.respondSshAuth` and never calls `set` with it. `cancelSshAuth` calls the backend; removal occurs through the resolved event or a final pending query.

- [ ] **Step 5: Run tests and lint GREEN**

Run:

```powershell
npm test -- src/store.test.ts
npm run lint
```

Expected: exit `0`.

- [ ] **Step 6: Commit**

```powershell
git add src/types.ts src/api.ts src/store.ts src/store.test.ts
git commit -m "feat: add frontend SSH authentication queue"
```

---

### Task 7: Authentication dialog and waiting-state presentation

**Files:**
- Create: `src/components/SshAuthDialog.tsx`
- Create: `src/components/SshAuthDialog.test.tsx`
- Modify: `src/App.tsx`
- Modify: `src/components/TunnelCard.tsx`
- Modify: `src/components/Header.tsx`
- Modify: `src/i18n.ts`
- Modify: `src/styles.css`
- Test: `src/components/SshAuthDialog.test.tsx`
- Test: `src/utils.test.ts`

**Interfaces:**
- Consumes: `authRequests`, `respondSshAuth`, and `cancelSshAuth` from Task 6.
- Produces: one root modal displaying the first request.

- [ ] **Step 1: Write failing dialog tests**

Cover literal behavior:

```tsx
it("masks reusable password and clears it after submit", async () => {
  render(<SshAuthDialog />);
  const input = screen.getByLabelText("SSH 密码");
  expect(input).toHaveAttribute("type", "password");
  await user.type(input, "fixture-secret");
  await user.click(screen.getByRole("button", { name: "提交" }));
  expect(input).toHaveValue("");
});

it("does not offer remember for a verification code", () => {
  // Seed verificationCode request and assert the remember checkbox is absent.
});

it("renders accept and reject controls for host confirmation", () => {
  // Seed hostConfirmation request and assert there is no text input.
});
```

Add a queue test showing request 2 only after request 1 resolves.

- [ ] **Step 2: Run dialog tests and verify RED**

Run:

```powershell
npm test -- src/components/SshAuthDialog.test.tsx
```

Expected: failure because the component does not exist.

- [ ] **Step 3: Implement dialog**

Use local component state only:

```tsx
const request = authRequests[0] ?? null;
const [response, setResponse] = useState("");
const [remember, setRemember] = useState(true);

const submit = async () => {
  if (!request) return;
  const value = response;
  setResponse("");
  await respondSshAuth(request.id, value, request.canRemember && remember);
};
```

Reset local fields whenever `request.id` changes. Use `autoComplete="off"`, masked password/passphrase inputs, plain text for verification/unknown challenges, and accept/reject buttons for confirmation. Escape key and the close button call `cancelSshAuth`.

Mount `<SshAuthDialog />` once in `App.tsx` so page navigation cannot discard it.

- [ ] **Step 4: Add bilingual copy and styling**

Add exact keys for:

```text
auth.title
auth.waiting
auth.password
auth.passphrase
auth.verificationCode
auth.unknown
auth.rememberForSession
auth.memoryOnlyHint
auth.pendingCount
auth.acceptHost
auth.rejectHost
auth.cancelled
```

Style the prompt in a wrapping code-like block, keep the dialog within the current app theme, and never use `dangerouslySetInnerHTML`.

- [ ] **Step 5: Update card/header presentation**

Map `awaitingAuthentication` to the localized waiting label and active card styling. Keep Stop enabled. Do not include it in the header failure count. Update the active-state test if the card has a local state list.

- [ ] **Step 6: Run frontend tests, lint, and build GREEN**

Run:

```powershell
npm test
npm run lint
npm run build
```

Expected: all tests pass and production build exits `0`.

- [ ] **Step 7: Commit**

```powershell
git add src/App.tsx src/components/SshAuthDialog.tsx src/components/SshAuthDialog.test.tsx src/components/TunnelCard.tsx src/components/Header.tsx src/i18n.ts src/styles.css src/utils.test.ts
git commit -m "feat: add interactive SSH authentication dialog"
```

---

### Task 8: README flow, architecture, and version 0.2.0

**Files:**
- Modify: `README.md`
- Modify: `docs/ARCHITECTURE.md`
- Modify: `package.json`
- Modify: `package-lock.json`
- Modify: `src-tauri/Cargo.toml`
- Modify: `src-tauri/Cargo.lock`
- Modify: `src-tauri/tauri.conf.json`

**Interfaces:**
- Consumes: final user-visible behavior from Tasks 1–7.
- Produces: release metadata and accurate public documentation.

- [ ] **Step 1: Bump all project versions**

Run:

```powershell
npm version 0.2.0 --no-git-tag-version
node -e "const fs=require('fs'); for (const p of ['src-tauri/Cargo.toml','src-tauri/tauri.conf.json']) { const s=fs.readFileSync(p,'utf8'); fs.writeFileSync(p,s.replace('0.1.2','0.2.0')); }"
cargo check --manifest-path src-tauri/Cargo.toml
```

Verify:

```powershell
rg -n '0\.1\.2|0\.2\.0' package.json package-lock.json src-tauri/Cargo.toml src-tauri/Cargo.lock src-tauri/tauri.conf.json
```

Expected: project-owned version fields are `0.2.0`; dependency versions may legitimately contain `0.1.2`.

- [ ] **Step 2: Update README behavior and security claims**

Add:

````markdown
## 交互认证流程

```mermaid
sequenceDiagram
    participant SSH as Windows OpenSSH
    participant Helper as Tunnel Desk AskPass helper
    participant Broker as Rust authentication broker
    participant UI as Authentication dialog
    participant Memory as Session-only secret memory

    SSH->>Helper: Password/passphrase/challenge prompt
    Helper->>Broker: Current-user named-pipe request
    Broker->>Memory: Match this tunnel and SSH stage
    alt Matching reusable response exists
        Memory-->>Broker: Session-only response
    else User input is required
        Broker->>UI: Show authentication request
        UI-->>Broker: Submit response
        opt Remember for this app session
            Broker->>Memory: Store reusable response only
        end
    end
    Broker-->>Helper: Response or cancellation
    Helper-->>SSH: Continue authentication
```
````

Explain that passwords/passphrases are optional session-only memory, OTP is never remembered, app restart requires authentication again, and keys/`ssh-agent` remain the recommended fully unattended mode. Update the current version link to `v0.2.0` only when that release is created; before release, link "current development version" to the repository rather than a nonexistent tag.

- [ ] **Step 3: Update architecture**

Add the AskPass helper, broker, named pipe, zeroizing vault, `awaiting_authentication` state, and event/query reconciliation to `docs/ARCHITECTURE.md`. Replace the statement that the frontend never touches passwords with the precise statement that the webview temporarily submits a response but never stores or receives remembered values.

- [ ] **Step 4: Run documentation and version checks**

Run:

```powershell
npm run format:check
cargo fmt --manifest-path src-tauri/Cargo.toml -- --check
git diff --check
```

Expected: exit `0`.

- [ ] **Step 5: Commit**

```powershell
git add README.md docs/ARCHITECTURE.md package.json package-lock.json src-tauri/Cargo.toml src-tauri/Cargo.lock src-tauri/tauri.conf.json
git commit -m "docs: document interactive authentication"
```

---

### Task 9: End-to-end regression and Windows packaging verification

**Files:**
- Modify only files required by failures found in this task.
- Test: all Rust, frontend, and packaging checks.

**Interfaces:**
- Consumes: completed Tasks 1–8.
- Produces: verified Windows installers and a release-readiness report.

- [ ] **Step 1: Run the complete automated verification suite**

Run:

```powershell
npm test
npm run lint
npm run format:check
npm run build
cargo fmt --manifest-path src-tauri/Cargo.toml --all --check
cargo clippy --manifest-path src-tauri/Cargo.toml --all-targets -- -D warnings
cargo test --manifest-path src-tauri/Cargo.toml
git diff --check
```

Expected: every command exits `0`, frontend reports zero failed tests, and Rust reports zero failed tests.

- [ ] **Step 2: Rerun the controlled authentication regressions**

Run the independently named tests created in Tasks 2–5:

```powershell
cargo test --manifest-path src-tauri/Cargo.toml replays_different_answers_for_identical_prompts_from_two_ssh_stages -- --nocapture
cargo test --manifest-path src-tauri/Cargo.toml repeated_prompt_from_same_stage_evicts_rejected_replay -- --nocapture
cargo test --manifest-path src-tauri/Cargo.toml verification_codes_are_never_remembered -- --nocapture
cargo test --manifest-path src-tauri/Cargo.toml helper_response_debug_never_contains_secret -- --nocapture
cargo test --manifest-path src-tauri/Cargo.toml authentication_wait_does_not_consume_confirmation_budget -- --nocapture
```

Expected: each unique filter runs one test, passes, and prints no secret
response.

- [ ] **Step 3: Build Windows installers**

Close any running Tunnel Desk instance, then run:

```powershell
npm run tauri build
```

Expected artifacts:

```text
src-tauri\target\release\bundle\nsis\Tunnel Desk_0.2.0_x64-setup.exe
src-tauri\target\release\bundle\msi\Tunnel Desk_0.2.0_x64_en-US.msi
src-tauri\target\release\bundle\msi\Tunnel Desk_0.2.0_x64_zh-CN.msi
```

- [ ] **Step 4: Perform real Windows OpenSSH acceptance checks**

Verify, in order:

1. key-only destination connects without a dialog;
2. password-only destination prompts once and connects;
3. encrypted key prompts for passphrase and reconnect reuses it;
4. ProxyJump and destination request different passwords in order;
5. OTP is requested again on reconnect;
6. first-use host fingerprint requires explicit acceptance;
7. changed host key is rejected;
8. silent auto-connect remains hidden and shows waiting authentication after opening the app;
9. cancelling auth stops retries until explicit Connect;
10. exiting/restarting Tunnel Desk clears remembered answers.

- [ ] **Step 5: Inspect final change set**

Run:

```powershell
git status --short
git log --oneline --decorate -12
```

Expected: only intentional source changes remain; `src-tauri/target` and installers are ignored.

- [ ] **Step 6: Commit any verification-only fixes**

If Step 1–4 required fixes, rerun the exact failing check, then the full Step 1 suite, and commit only the verified fix:

Stage only the bounded authentication feature surface:

```powershell
git add src src-tauri/src src-tauri/tests src-tauri/Cargo.toml src-tauri/Cargo.lock package.json package-lock.json README.md docs/ARCHITECTURE.md
git commit -m "fix: harden interactive SSH authentication"
```

If no fix was required, do not create an empty commit.
