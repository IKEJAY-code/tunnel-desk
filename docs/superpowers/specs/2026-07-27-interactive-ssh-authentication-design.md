# Interactive SSH Authentication Design

## Goal

Allow Tunnel Desk to establish and maintain Windows SSH remote-forward tunnels
when OpenSSH requires interactive authentication. The application must support:

- a destination host password;
- an encrypted private-key passphrase;
- one or more `ProxyJump` hosts with independent prompts;
- keyboard-interactive challenges such as one-time verification codes;
- first-use host-key confirmation;
- automatic reconnect using credentials remembered only for the current
  application process.

The user must not need a visible terminal. Secrets must never be placed in SSH
arguments, configuration files, process leases, events, toasts, or JSONL logs.

## Confirmed Product Behavior

- Public-key and `ssh-agent` authentication continue without any dialog.
- When OpenSSH requests input, the tunnel enters `awaiting_authentication`.
- A visible main window shows one authentication dialog at a time. Concurrent
  requests remain queued and display a pending count.
- A silently started or tray-hidden application does not force the window open.
  The tunnel remains in `awaiting_authentication` until the user opens the app.
- Passwords and private-key passphrases can be remembered in memory for the
  current application process. They are cleared when the application exits.
- One-time codes, host-key decisions, and unknown prompt types are never
  remembered automatically.
- Jump-host and destination-host prompts are handled sequentially, including
  multiple prompts with different answers.
- Stopping a tunnel or cancelling its authentication terminates that SSH
  attempt and removes its pending requests.

## Why AskPass

OpenSSH supports password authentication, private-key passphrases, arbitrary
keyboard-interactive challenges, and multiple jump hops. It also supports
delegating prompts to a program named by `SSH_ASKPASS`; setting
`SSH_ASKPASS_REQUIRE=force` makes OpenSSH use that program without a visible
terminal.

Tunnel Desk currently sets `BatchMode=yes`, which explicitly disables password
and host-key interaction. The new connection mode removes that override and
uses a private AskPass broker while retaining `CREATE_NO_WINDOW`.

Compared with hosting SSH inside a Windows ConPTY, AskPass preserves the current
process and logging architecture, avoids implementing a terminal emulator, and
exposes only authentication prompts rather than a general command terminal.
A fixed password field per SSH host is rejected because it cannot correctly
model jump hosts, passphrases, one-time codes, or multi-question
keyboard-interactive authentication.

References:

- <https://man.openbsd.org/ssh.1#AUTHENTICATION>
- <https://man.openbsd.org/ssh.1#SSH_ASKPASS>
- <https://man.openbsd.org/ssh_config.5#BatchMode>
- <https://man.openbsd.org/ssh_config.5#KbdInteractiveAuthentication>
- <https://learn.microsoft.com/windows/console/pseudoconsoles>

## Architecture

### App-owned AskPass helper mode

The packaged Tunnel Desk executable serves two mutually exclusive entry modes:

1. normal Tauri application;
2. short-lived AskPass helper.

Before constructing the Tauri application, `main` checks for a private
AskPass-session environment variable. In helper mode it:

1. reads the OpenSSH prompt from its argument;
2. reads the broker pipe name, session ID, and one-time capability token from
   environment variables;
3. sends a prompt request to the running Tunnel Desk backend;
4. waits for an answer or cancellation;
5. writes only the answer and a trailing newline to stdout;
6. clears owned secret buffers and exits.

The helper path is the current executable path, so no separately installed
script or interpreter is required. Helper mode exits before Tauri's
single-instance plugin is initialized.

### Authentication broker

Add a focused Rust `ssh_auth` module owned by `AppState`. It manages:

- one random local named-pipe endpoint per application process;
- one random capability token and session ID per SSH attempt;
- pending requests keyed by an opaque request UUID;
- a bounded prompt queue;
- a per-tunnel, in-memory credential dialogue;
- cancellation when a tunnel stops or the application exits.

The named pipe uses a random unguessable name and an ACL restricted to the
current Windows user. If that ACL cannot be established, interactive
authentication fails closed instead of creating a broader pipe. Every message
also proves possession of the per-attempt capability token. Pipe names, tokens,
responses, and raw serialized messages are never logged.

Each SSH process receives only these scoped environment variables:

```text
SSH_ASKPASS=<current Tunnel Desk executable>
SSH_ASKPASS_REQUIRE=force
DISPLAY=tunnel-desk
TUNNEL_DESK_AUTH_PIPE=<random pipe name>
TUNNEL_DESK_AUTH_SESSION=<random session id>
TUNNEL_DESK_AUTH_TOKEN=<random capability token>
TUNNEL_DESK_TUNNEL_ID=<tunnel uuid>
```

`DISPLAY` is a compatibility hint for older Windows OpenSSH builds.
`SSH_ASKPASS_REQUIRE=force` is the controlling setting on current builds.
Environment values are scoped to the SSH child and inherited by ProxyJump
children. They are not written into process leases.

### Prompt and response model

The backend exposes only display-safe request metadata to the webview:

```text
AuthRequest
  id
  tunnelId
  tunnelName
  kind: password | passphrase | verification_code | host_confirmation | unknown
  prompt
  sequence
  canRemember
```

Prompt text is untrusted server-controlled text. React renders it as text only;
the application never inserts it as HTML. The backend accepts at most 20
prompts per SSH attempt, 8 KiB of prompt text per request, and 4 KiB per
response. It rejects malformed or over-limit broker messages.

For normal secret prompts, the frontend submits:

```text
respond_ssh_auth(requestId, response, rememberForSession)
```

For host confirmation it submits an explicit accept or reject decision. The
frontend clears its input immediately after invoking the command. The backend
stores only responses that are both classified as reusable and explicitly
marked for the current session.

### Session-only credential dialogue

A single host-keyed password map is insufficient because two jump stages can
present identical text such as `Password:` but require different answers. The
AskPass helper therefore reports the PID of its nearest SSH parent process.
Within one attempt, the broker maps each first-seen SSH parent PID to a stable
stage ordinal. New PIDs receive the same ordinals in first-prompt order on the
next attempt; raw PIDs are never used as persistent credential keys.

The broker records an ordered dialogue for each tunnel using both stage and
prompt signature:

```text
stage 0 + prompt signature -> remembered response A
stage 1 + prompt signature -> remembered response B
```

Each reconnect attempt starts a fresh stage map and replay cursor and reuses an
entry only when both the stage ordinal and next prompt signature match. This
preserves two different answers for two identical-looking stages. If the same
SSH parent repeats a prompt after a replayed answer, that replay entry is
treated as rejected, removed from the in-memory dialogue, and shown to the user
instead of retrying forever.

Responses classified as verification codes, confirmations, or unknown input
are never added to the replay dialogue. All remembered responses use
zeroizing secret containers and are dropped on app exit. No promise is made
that pageable process memory cannot be inspected by a process already running
with the same user authority; the guarantee is that Tunnel Desk performs no
intentional disk persistence or logging of these values.

### Runtime state and timeouts

Add `AwaitingAuthentication` / `awaiting_authentication` to the shared runtime
state:

```text
validating -> connecting -> awaiting_authentication -> connecting -> connected
                                  |
                                  v
                               stopping -> stopped
```

Reconnect follows the same path after its existing backoff. Waiting for the
user is not a connection failure and does not increment `reconnectCount`.

The existing 15-second forward-confirmation deadline must exclude time spent
waiting for authentication. Each pending AskPass interval pauses the deadline;
after a response, the remaining connection-confirmation budget resumes.
Authentication may wait without an arbitrary timeout while the application is
running. The user can always cancel or stop the tunnel.

### Backend/frontend synchronization

The broker emits `ssh-auth://requested` and `ssh-auth://resolved` events.
Because auto-connect can request authentication before React listeners are
registered, events are not the source of truth. Add a
`get_pending_ssh_auth_requests` command and reconcile the queue immediately
after event listeners are installed.

The Zustand store owns only request metadata, never responses. A root-level
`SshAuthDialog` consumes the first queued request. Closing the main window to
the tray only hides the dialog; it does not cancel the backend request.
Reopening the window displays it again.

Tunnel cards and aggregate counts treat `awaiting_authentication` as active.
The primary action remains "Stop", and the card shows a localized
"Waiting for authentication" status. The header anomaly count does not treat
this state as a failure.

## Data Flow

```mermaid
sequenceDiagram
    participant SSH as Windows OpenSSH
    participant Helper as Tunnel Desk AskPass helper
    participant Broker as Rust authentication broker
    participant UI as Authentication dialog
    participant Memory as Session-only secret memory

    SSH->>Helper: Password/passphrase/challenge prompt
    Helper->>Broker: Named-pipe request with session capability
    Broker->>Memory: Match next remembered prompt
    alt Matching reusable response exists
        Memory-->>Broker: Zeroizing secret response
    else User input is required
        Broker->>UI: ssh-auth://requested metadata
        UI-->>Broker: Tauri command with response
        opt Remember for this app session
            Broker->>Memory: Store reusable response only
        end
    end
    Broker-->>Helper: Response or cancellation
    Helper-->>SSH: Response on stdout
    SSH->>SSH: Continue jump-host or destination authentication
```

This diagram is also added to README under a new "交互认证流程" section, with a
short explanation that reusable secrets remain only in memory until Tunnel Desk
exits.

## Error Handling

- AskPass helper cannot reach the broker: exit non-zero; classify the SSH
  attempt as `auth_broker_unavailable`.
- Capability token or message is invalid: reject without exposing whether a
  request ID exists; record only a non-secret security error code.
- User cancels: terminate the attempt and set `auth_cancelled`; automatic
  reconnect does not immediately reprompt until the user explicitly connects
  again.
- Tunnel is stopped while waiting: resolve every pending helper with
  cancellation, terminate SSH, and enter `stopped`.
- Replayed password is rejected: evict it, request fresh input, and continue
  within OpenSSH's own prompt limit.
- Too many outstanding prompts for one attempt: cancel with
  `auth_prompt_limit_exceeded` to bound local resource use.
- Frontend reloads: repopulate metadata from
  `get_pending_ssh_auth_requests`; secrets remain backend-only.
- App exits: cancel all helpers, zeroize the session vault, and let the
  existing Job Object terminate SSH children.
- Host key changes: retain OpenSSH's rejection behavior. Never offer an
  automatic accept option for a changed key.

## Security Boundaries

- No password, passphrase, verification code, or capability token is written to
  `config.json`, process leases, exported logs, crash-recovery files, or the
  command line.
- Authentication responses are not Tauri events. They travel only through a
  command into Rust and are immediately removed from frontend state.
- Logging APIs accept structured non-secret metadata; raw broker messages and
  response objects do not implement diagnostic formatting that reveals their
  contents.
- Existing redaction remains defense in depth, not the primary secret-handling
  mechanism.
- Host-key verification remains enabled. First-use acceptance writes through
  normal OpenSSH behavior to the user's `known_hosts`; changed keys fail.
- The feature does not provide permanent password storage. Auto-connect after a
  fresh application or Windows restart waits for authentication unless key or
  agent authentication succeeds.

## Testing

### Rust unit tests

- prompt classification for password, key passphrase, verification code,
  confirmation, and unknown prompts;
- ordered dialogue replay for two ProxyJump passwords;
- repeated prompt invalidates a rejected replay entry;
- OTP and confirmation responses are never cached;
- cancellation resolves pending helper requests;
- per-attempt capability validation rejects wrong tokens;
- secret-bearing types redact `Debug` output and zeroize on drop;
- authentication waiting pauses the forward-confirmation deadline;
- all legal and illegal state transitions involving
  `AwaitingAuthentication`.

### Backend integration tests

Use a controlled fake AskPass client and fake SSH prompt sequence to verify:

- no prompt when key authentication succeeds;
- one password prompt;
- key passphrase followed by destination password;
- two independent ProxyJump-stage passwords;
- keyboard-interactive password plus one-time code;
- remembered responses replay on reconnect in order;
- a rejected remembered response falls back to UI;
- stop and app shutdown cancel pending helpers;
- logs, lease files, and command arguments never contain fixture secrets.

### Frontend tests

- pending requests are reconciled after listener registration;
- only one queued request is shown at a time;
- secret input is masked and cleared after submission;
- remember control appears only for reusable prompt kinds;
- host confirmation uses accept/reject actions rather than a text field;
- silent startup does not force window visibility;
- reopening the window shows pending authentication;
- waiting-authentication cards remain stoppable and are not counted as failed.

### Windows verification

- built-in Windows OpenSSH with password-only destination;
- encrypted private key;
- one password-protected ProxyJump host plus a different destination password;
- keyboard-interactive OTP server;
- first-use host fingerprint acceptance and changed-key rejection;
- automatic reconnect with session-cached reusable passwords;
- full app restart returns the tunnel to waiting authentication;
- NSIS and MSI builds invoke the packaged executable in AskPass helper mode.

## Documentation and Release

- Add the authentication sequence diagram to README.
- Update the security model to distinguish session-only memory from persistent
  storage.
- Document that keys and `ssh-agent` remain the recommended unattended option.
- Describe silent-start behavior for password-based auto-connect.
- Treat this user-visible authentication capability as version `0.2.0`.

## Non-goals

- Saving passwords in `config.json` or Windows Credential Manager.
- Bundling an SSH implementation or replacing Windows OpenSSH.
- Automatically accepting unknown or changed host keys.
- Persisting one-time codes.
- Providing a general interactive SSH terminal.
- Supporting non-Windows platforms in this release.
