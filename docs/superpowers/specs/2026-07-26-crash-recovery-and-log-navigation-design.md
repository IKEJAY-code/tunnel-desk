# Tunnel Crash Recovery and Log Navigation Design

## Goal

Prevent duplicate Tunnel Desk instances and safely recover SSH processes left by
an abnormal application exit, while ensuring the activity log can never replace
the entire application with an unrecoverable white screen.

## Scope

This change covers:

- one running Tunnel Desk instance per Windows user session;
- durable ownership records for SSH processes created by Tunnel Desk;
- verified cleanup of owned orphan processes during the next startup;
- explicit retry feedback when a remote port is temporarily held by a stale
  server-side SSH session;
- the activity-log locale crash;
- a visible return action on the activity-log page;
- a page-level React error boundary.

It does not run remote `kill`, `pkill`, `fuser`, or similar commands. A new SSH
session cannot safely prove that an existing remote listener belongs to the old
Tunnel Desk session on every supported server. Remote cleanup therefore remains
non-destructive: classify the conflict, display a recovery message, and retry.

## Root Causes

### Duplicate or orphan SSH process

The app has a Windows Job Object with `KILL_ON_JOB_CLOSE`, but it does not
persist process ownership. If a duplicate application instance is launched, or
if an exceptional path leaves an SSH process outside the current manager's
in-memory controls, the next instance has no safe evidence with which to recover
that process.

### Remote listener after power loss

After a hard power loss, the local process no longer exists, but the remote
server can retain the TCP-backed SSH session until its own liveness policy
expires. The client cannot safely terminate that server process from an
unrelated SSH session. Existing exponential reconnect behavior is the safe
recovery mechanism, but its status does not explain that recovery is in
progress.

### Activity-log white screen

The application stores Simplified Chinese as `zhCn` for i18next. The activity
log passes that value directly to `Intl.DateTimeFormat`, which expects a BCP 47
locale such as `zh-CN`. Rendering a non-empty log throws a `RangeError`. Because
the active page has no React error boundary, the complete React tree is removed
and the window becomes white.

## Architecture

### Single-instance boundary

Add Tauri's official single-instance plugin as the first registered plugin. A
second launch sends focus to the existing main window and exits before creating
another tunnel manager. The existing instance and its tunnels remain unchanged.

### Process lease store

Add a focused `process_lease` backend module. Each active tunnel owns one JSON
lease file under:

```text
%APPDATA%\Tunnel Desk\runtime\leases\<tunnel-id>.json
```

Each lease contains:

- schema version;
- tunnel UUID;
- process ID;
- Windows process creation timestamp;
- normalized `ssh.exe` path;
- SHA-256 fingerprint of the argument array;
- redacted forward description;
- lease creation time.

The argument fingerprint is retained for diagnostics. Termination authority is
based on all three OS-verifiable identity fields:

1. PID matches;
2. current process creation timestamp exactly matches;
3. current executable path matches the normalized stored path.

This prevents PID reuse from causing another process to be terminated. A lease
that is missing, unreadable, or mismatched never grants termination authority.

### Lease lifecycle

After `ssh.exe` starts and is assigned to the Job Object:

1. Query its creation timestamp and executable path.
2. Atomically write the lease file.
3. Store a lease guard beside the running child.
4. Remove the lease on every observed child exit, manual stop, timeout, or
   normal manager shutdown.

If creating a verifiable lease fails, terminate that newly created child and
report `process_lease_failed`; do not run an untracked SSH process.

During application startup, before auto-connect:

1. Read every lease file.
2. If the PID no longer exists, remove the stale lease.
3. If PID, creation timestamp, and path match, terminate that exact process,
   wait for exit, and remove the lease.
4. If identity does not match, leave the process untouched, remove the unusable
   lease, and record a recovery warning.
5. Append recovery results to the matching tunnel's log after the log manager
   is initialized.

### Remote conflict recovery

Keep the existing exponential retry sequence. When SSH reports
`remote_port_in_use`, the runtime enters `reconnecting` with:

- `lastErrorCode = remote_port_in_use`;
- `nextRetryAt` populated;
- localized text explaining that Tunnel Desk is waiting for a previous remote
  SSH session to release the port.

The user may stop the retry or request an immediate reconnect. The app never
executes a generic remote process kill. Documentation explains that servers
under the user's administration can shorten hard-power-loss recovery using
`ClientAliveInterval` and `ClientAliveCountMax`.

### Log rendering and navigation

Add a locale adapter:

```text
zhCn -> zh-CN
en   -> en-US
```

Create one memoized date-time formatter per active language instead of creating
one formatter per log row.

The log-page heading receives a "Back to tunnels" action. Sidebar navigation
continues to work normally.

Wrap only the active page area in a React error boundary. If any page throws,
the sidebar and header remain visible. The fallback displays a localized error,
a "Back to tunnels" action, and a retry action. Changing the active view resets
the boundary.

## Data and Compatibility

- Bump the application patch version from `0.1.0` to `0.1.1`.
- Process leases use their own schema version and do not change
  `config.json`.
- Runtime `nextRetryAt` is optional and does not require configuration
  migration.
- Existing tunnel configurations and logs remain compatible.
- No SSH password, private-key content, or unredacted identity-file path is
  written to a lease.

## Error Handling

- Lease directory unavailable: refuse to start a new SSH child and show a
  localized process-tracking error.
- Lease file malformed: quarantine it by renaming with a `.invalid` suffix and
  continue startup.
- Process query denied: do not terminate; log `orphan_identity_unverified`.
- Verified termination fails: log `orphan_cleanup_failed`, retain the lease for
  the next startup, and do not auto-connect that tunnel during this run.
- Remote port still occupied: retain automatic reconnect behavior and show the
  dedicated recovery message.
- Log render failure: contain it inside the page error boundary; never replace
  the application shell with a white window.

## Testing

Backend tests cover:

- lease serialization and atomic round-trip;
- exact process-identity matching;
- rejection when PID, creation timestamp, or executable path differs;
- startup recovery decisions for missing, matched, mismatched, and
  query-denied processes;
- lease removal after an observed process exit;
- remote-port conflict selecting reconnect state and setting `nextRetryAt`;
- manual stop suppressing reconnect.

Windows integration verification covers:

- launch a tracked harmless child fixture, simulate a stale lease, restart the
  recovery component, and confirm only that fixture exits;
- create a lease that points at a different live process and confirm it remains
  alive;
- launch Tunnel Desk twice and confirm the second launch focuses the first.

Frontend tests cover:

- `zhCn` maps to `zh-CN` and formats a timestamp without throwing;
- the activity log renders a non-empty Chinese log;
- the log-page back action selects the tunnel view;
- a throwing page is contained by the error boundary and can return to tunnels.

Final verification commands:

```text
npm test
npm run build
cargo fmt --manifest-path src-tauri\Cargo.toml -- --check
cargo clippy --manifest-path src-tauri\Cargo.toml --all-targets -- -D warnings
cargo test --manifest-path src-tauri\Cargo.toml
npx tauri build --bundles nsis
```

