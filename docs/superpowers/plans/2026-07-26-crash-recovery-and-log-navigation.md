# Crash Recovery and Log Navigation Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use `superpowers:subagent-driven-development` (recommended) or `superpowers:executing-plans` to implement this plan task by task. Use `superpowers:test-driven-development` for every behavior change and `superpowers:verification-before-completion` before claiming completion.

**Goal:** Eliminate the activity-log white screen, make log navigation recoverable, prevent duplicate application instances, and safely reclaim only SSH processes that Tunnel Desk can prove it created.

**Architecture:** Keep the existing Tauri/React process manager and add two narrow safety layers. The frontend gets a BCP-47 locale adapter and a page-level error boundary. The backend gets Tauri's single-instance plugin plus a persistent, atomically written process-lease store that validates PID, Windows process creation time, and executable path before terminating an orphan. Remote-port conflicts remain non-destructive and use the existing exponential retry schedule with clearer runtime metadata.

**Tech Stack:** Tauri 2, Rust 2021, Tokio, `windows-sys`, React 19, TypeScript strict mode, Zustand, i18next, Vitest, Testing Library.

## Global constraints

- Never terminate a process based on PID alone.
- Never run `kill`, `pkill`, `fuser`, `taskkill /IM ssh.exe`, or any broad process-name cleanup.
- Never bypass SSH host-key validation or change the user's SSH config.
- Keep leases free of passwords, private-key contents, and raw sensitive arguments.
- Register the single-instance plugin before every other Tauri plugin.
- Preserve the existing 2, 5, 10, 20, 30-second reconnect schedule.
- This workspace has no Git metadata. Do not initialize or publish a repository as part of this change. Use passing test/build commands and a versioned source archive as checkpoints instead of commits.
- Rust is not installed in the current Linux workspace. Frontend commands must be run here; Rust formatting, linting, tests, and packaging must also be listed for execution on the user's Windows machine.

## Task 1: Fix the deterministic activity-log locale crash

**Files:**

- Create: `src/logFormatting.ts`
- Create: `src/logFormatting.test.ts`
- Modify: `src/pages/LogsPage.tsx`
- Modify: `src/i18n.ts`

### Step 1: Write the failing locale tests

Create `src/logFormatting.test.ts` with literal assertions:

```ts
import { describe, expect, it } from "vitest";
import {
  createLogDateFormatter,
  toIntlLocale,
} from "./logFormatting";

describe("log formatting", () => {
  it("maps application languages to valid BCP-47 locales", () => {
    expect(toIntlLocale("zhCn")).toBe("zh-CN");
    expect(toIntlLocale("en")).toBe("en-US");
  });

  it("formats a Chinese timestamp without throwing", () => {
    const formatter = createLogDateFormatter("zhCn");
    expect(() =>
      formatter.format(new Date("2026-07-26T12:34:56Z")),
    ).not.toThrow();
  });

  it("uses a safe English fallback for an unknown language", () => {
    expect(toIntlLocale("unexpected")).toBe("en-US");
  });
});
```

Run:

```bash
npm test -- --run src/logFormatting.test.ts
```

Expected: FAIL because `src/logFormatting.ts` does not exist.

### Step 2: Implement the locale adapter and shared formatter

Create `src/logFormatting.ts`:

```ts
const logDateOptions: Intl.DateTimeFormatOptions = {
  month: "2-digit",
  day: "2-digit",
  hour: "2-digit",
  minute: "2-digit",
  second: "2-digit",
  hour12: false,
};

export function toIntlLocale(language: string): string {
  if (language === "zhCn" || language.startsWith("zh-")) return "zh-CN";
  if (language === "en" || language.startsWith("en-")) return "en-US";
  return "en-US";
}

export function createLogDateFormatter(
  language: string,
): Intl.DateTimeFormat {
  return new Intl.DateTimeFormat(toIntlLocale(language), logDateOptions);
}
```

### Step 3: Use one memoized formatter in the log page

In `src/pages/LogsPage.tsx`:

- import `ArrowLeft`;
- import `createLogDateFormatter`;
- read `setView` from `useAppStore`;
- create `const dateFormatter = useMemo(() => createLogDateFormatter(i18n.language), [i18n.language]);`;
- replace the row-local `new Intl.DateTimeFormat(...)` call with `dateFormatter.format(...)`;
- add a small back button before the title that calls `setView("tunnels")`.

Add `common.back` and `logs.backToTunnels` in both language resources:

```text
返回 / Back
返回隧道 / Back to tunnels
```

### Step 4: Verify the focused fix

Run:

```bash
npm test -- --run src/logFormatting.test.ts
npm run build
```

Expected: both pass; TypeScript reports no invalid locale or unused imports.

## Task 2: Contain page render failures and preserve navigation

**Files:**

- Create: `src/components/PageErrorBoundary.tsx`
- Create: `src/components/PageErrorBoundary.test.tsx`
- Modify: `src/App.tsx`
- Modify: `src/i18n.ts`
- Modify: `src/styles.css`

### Step 1: Write the failing boundary tests

Create `src/components/PageErrorBoundary.test.tsx` with a child that throws during render. Assert:

- fallback title is shown;
- the original child is absent;
- clicking “Back to tunnels” invokes `onBack`;
- replacing `resetKey` remounts healthy content.

Use `vi.spyOn(console, "error").mockImplementation(() => undefined)` during the throwing render and restore it after each test.

Run:

```bash
npm test -- --run src/components/PageErrorBoundary.test.tsx
```

Expected: FAIL because the component does not exist.

### Step 2: Implement the boundary

Implement `PageErrorBoundary` as a React class component with:

```ts
interface Props {
  resetKey: string;
  title: string;
  detail: string;
  backLabel: string;
  retryLabel: string;
  onBack: () => void;
  children: React.ReactNode;
}

interface State {
  error: Error | null;
}
```

Required behavior:

- `getDerivedStateFromError` stores the error;
- `componentDidUpdate` clears the error when `resetKey` changes;
- retry clears the error so React renders the active page again;
- fallback uses existing `Button` components;
- error details are generic localized copy, not a raw stack trace.

### Step 3: Wrap only the active page

In `src/App.tsx`:

- read `setView` from the store;
- wrap the contents of `.page-scroll` in `PageErrorBoundary`;
- pass `resetKey={view}`;
- pass localized fallback strings;
- make `onBack` select `"tunnels"`.

Do not wrap `Sidebar`, `Header`, dialogs, or toasts. They must remain usable if the active page fails.

Add bilingual keys:

```text
errors.pageRenderFailed
errors.pageRenderDetail
common.backToTunnels
```

Add restrained fallback/back-button styles to `src/styles.css`, including both light and dark theme behavior.

### Step 4: Run focused and full frontend verification

Run:

```bash
npm test -- --run src/components/PageErrorBoundary.test.tsx
npm test
npm run build
```

Expected: all tests and the production build pass.

## Task 3: Enforce one Tunnel Desk instance

**Files:**

- Modify: `src-tauri/Cargo.toml`
- Modify: `src-tauri/src/lib.rs`
- Modify: `src-tauri/src/tray.rs`

### Step 1: Expose one tested window-showing function

Keep the existing runtime-generic window helper in `src-tauri/src/tray.rs` and
make every entry point use it:

```rust
pub fn show_main_window<R: tauri::Runtime>(app: &tauri::AppHandle<R>) {
    if let Some(window) = app.get_webview_window("main") {
        let _ = window.show();
        let _ = window.unminimize();
        let _ = window.set_focus();
    }
}
```

Use this same function from the tray menu and the single-instance callback so behavior cannot diverge.

### Step 2: Add and register the official plugin

Add:

```toml
tauri-plugin-single-instance = "2"
```

Register it as the first builder plugin:

```rust
let builder = tauri::Builder::default()
    .plugin(tauri_plugin_single_instance::init(|app, _argv, _cwd| {
        tray::show_main_window(app);
    }))
    .plugin(tauri_plugin_window_state::Builder::default().build())
```

No second application instance may initialize `AppState`, build a tray, or start auto-connect tunnels.

### Step 3: Verify on Windows

Run from PowerShell:

```powershell
cargo fmt --manifest-path src-tauri\Cargo.toml -- --check
cargo check --manifest-path src-tauri\Cargo.toml
npm run tauri dev
```

While the first window is running, start a second `tunnel-desk.exe`. Expected:

- no second tray icon;
- no duplicate SSH child;
- the existing main window is shown and focused.

## Task 4: Add a durable, PID-reuse-safe process lease store

**Files:**

- Create: `src-tauri/src/process_lease.rs`
- Modify: `src-tauri/src/lib.rs`
- Modify: `src-tauri/src/error.rs`
- Modify: `src-tauri/Cargo.toml`

### Step 1: Write pure identity and serialization tests first

Add `#[cfg(test)]` tests in `process_lease.rs` for:

- JSON round-trip preserves schema, tunnel ID, PID, creation timestamp, normalized executable path, argument hash, and redacted forward;
- exact PID + creation timestamp + case-insensitive normalized Windows path matches;
- different PID rejects;
- different creation timestamp rejects;
- different executable path rejects;
- corrupt JSON is renamed to `<name>.invalid` and does not stop loading other leases;
- atomic write followed by load returns the same lease;
- removing a lease is idempotent.

The exact identity types are:

```rust
const PROCESS_LEASE_SCHEMA_VERSION: u32 = 1;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct ProcessIdentity {
    pub pid: u32,
    pub creation_time_100ns: u64,
    pub executable_path: PathBuf,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct ProcessLease {
    pub schema_version: u32,
    pub tunnel_id: Uuid,
    pub identity: ProcessIdentity,
    pub args_sha256: String,
    pub redacted_forward: String,
    pub created_at: DateTime<Utc>,
}
```

Run on Windows:

```powershell
cargo test --manifest-path src-tauri\Cargo.toml process_lease
```

Expected: FAIL before the module implementation is complete.

### Step 2: Implement atomic persistence

Implement `ProcessLeaseStore` rooted at:

```text
<ConfigStore directory>\runtime\leases
```

Required public API:

```rust
#[derive(Clone)]
pub struct ProcessLeaseStore { /* shared directory */ }

impl ProcessLeaseStore {
    pub fn new(app_data_dir: &Path) -> AppResult<Self>;
    pub fn write(&self, lease: &ProcessLease) -> AppResult<()>;
    pub fn load_all(&self) -> AppResult<Vec<ProcessLease>>;
    pub fn remove(&self, tunnel_id: Uuid) -> AppResult<()>;
}
```

For writes:

1. serialize to `<uuid>.json.tmp`;
2. flush with `sync_all`;
3. rename to `<uuid>.json`;
4. never expose a partially written lease as valid.

`load_all` must ignore `.tmp` files. Malformed `.json` files must be renamed to `.invalid` and reported as warnings, never treated as process ownership.

### Step 3: Implement Windows process identity lookup

Extend existing `windows-sys` features only as required; add `sha2 = "0.10"`.

Implement:

```rust
pub enum ProcessLookup {
    Missing,
    Found(ProcessIdentity),
    AccessDenied,
}

pub trait ProcessInspector: Send + Sync {
    fn inspect(&self, pid: u32) -> AppResult<ProcessLookup>;
    fn terminate_exact(&self, expected: &ProcessIdentity) -> AppResult<()>;
}

pub struct SystemProcessInspector;
```

Windows implementation requirements:

- call `OpenProcess` with the minimum query/synchronize rights;
- get creation time using `GetProcessTimes`;
- get the full executable path using `QueryFullProcessImageNameW`;
- close every handle with `CloseHandle`;
- distinguish missing process from access denied;
- for termination, reopen the process, read identity again through that handle, compare all identity fields, and only then call `TerminateProcess`;
- wait up to five seconds with `WaitForSingleObject`;
- return `orphan_identity_mismatch` instead of terminating if identity changed.

Provide a `#[cfg(not(windows))]` implementation returning a clear unsupported-platform error so unit-test compilation stays explicit.

### Step 4: Implement argument fingerprints without storing secrets

Add:

```rust
pub fn fingerprint_args(args: &[String]) -> String;
```

Hash a length-delimited representation with SHA-256 so `["ab", "c"]` cannot collide structurally with `["a", "bc"]`. Store only the hex digest. Build `redacted_forward` only from the tunnel's listen/target addresses and ports; do not store `IdentityFile`, `ProxyCommand`, or the full command line.

### Step 5: Run module verification

Run on Windows:

```powershell
cargo fmt --manifest-path src-tauri\Cargo.toml -- --check
cargo test --manifest-path src-tauri\Cargo.toml process_lease
cargo clippy --manifest-path src-tauri\Cargo.toml --all-targets -- -D warnings
```

Expected: all pass without `unwrap` in production code.

## Task 5: Wire leases into SSH startup, exit, and application recovery

**Files:**

- Modify: `src-tauri/src/tunnel_manager.rs`
- Modify: `src-tauri/src/lib.rs`
- Modify: `src-tauri/src/models.rs`
- Modify: `src-tauri/src/log_store.rs`
- Modify: `src/i18n.ts`

### Step 1: Write recovery-decision tests

In `process_lease.rs`, add a fake `ProcessInspector` and tests for:

- missing process removes the lease;
- exact identity terminates exactly once and removes the lease;
- mismatched identity is not terminated and the unusable lease is removed;
- access denied is not terminated and the lease remains;
- exact termination failure keeps the lease and blocks that tunnel;
- one failed lease does not prevent recovery of another.

Represent results as:

```rust
pub struct RecoveryReport {
    pub tunnel_id: Uuid,
    pub outcome: RecoveryOutcome,
    pub blocks_start: bool,
}

pub enum RecoveryOutcome {
    Missing,
    Terminated,
    IdentityMismatch,
    IdentityUnverified,
    TerminationFailed(String),
}
```

Run:

```powershell
cargo test --manifest-path src-tauri\Cargo.toml process_lease::tests::recover
```

Expected: FAIL before recovery is implemented.

### Step 2: Create a lease immediately after spawn

Change `TunnelManager::new` to receive `ProcessLeaseStore`.

In `run_attempt`, after spawn and Job Object assignment:

1. require `child.id()`;
2. inspect the child and require `Found(identity)`;
3. confirm the inspected executable path is the launched `ssh_path`;
4. build and atomically write a `ProcessLease`;
5. only then expose `runtime.pid` and continue reading output.

If any step fails:

- call `child.start_kill()`;
- wait for the child;
- remove any partial lease;
- return `process_lease_failed`;
- never leave an untracked child running.

Use a local lease guard whose `Drop` removes the lease. Keep it alive for the complete attempt so normal exit, manual stop, timeout, supervisor error, and application-controlled shutdown all remove the lease.

### Step 3: Recover leases before auto-connect

During `initialize_state`:

1. construct the log store;
2. construct the lease store;
3. run recovery with `SystemProcessInspector`;
4. append one structured log entry per report for tunnel IDs still present in config;
5. store the set of `blocks_start` tunnel IDs in `AppState`;
6. create `TunnelManager` with the lease store.

`spawn_auto_connect` must filter out blocked tunnel IDs. A manual start for a blocked tunnel must first retry recovery for only that lease; if it still cannot be verified/terminated, return `orphan_cleanup_failed`.

Use these stable error codes:

```text
process_lease_failed
orphan_recovered
orphan_process_missing
orphan_identity_mismatch
orphan_identity_unverified
orphan_cleanup_failed
```

Add natural Chinese and English UI messages for user-visible errors. Recovery log messages should contain tunnel ID, outcome, PID where safe, and no full command line.

### Step 4: Prove lease cleanup after observed child exit

Add a manager-level test using a fake child-attempt lifecycle or an extracted `LeaseGuard` unit test:

- write a lease;
- create the guard;
- drop the guard as the attempt exits;
- assert the file no longer exists.

Also retain and run the existing process-exit state test to prove runtime PID becomes `None` and state leaves `connected`.

### Step 5: Run backend verification

Run on Windows:

```powershell
cargo fmt --manifest-path src-tauri\Cargo.toml -- --check
cargo test --manifest-path src-tauri\Cargo.toml
cargo clippy --manifest-path src-tauri\Cargo.toml --all-targets -- -D warnings
```

Expected: all tests pass and there are no unused Windows imports.

## Task 6: Expose remote-port recovery progress

**Files:**

- Modify: `src-tauri/src/models.rs`
- Modify: `src-tauri/src/reconnect.rs`
- Modify: `src-tauri/src/tunnel_manager.rs`
- Modify: `src/types.ts`
- Modify: `src/components/TunnelCard.tsx`
- Modify: `src/i18n.ts`
- Modify: `src/styles.css`
- Modify: `src/utils.test.ts`
- Modify: `src/utils.ts`

### Step 1: Write failing reconnect metadata tests

Extend `src-tauri/src/reconnect.rs` with tests for a new pure helper:

```rust
pub struct ReconnectSchedule {
    pub delay_seconds: u64,
    pub retry_at: DateTime<Utc>,
}

pub fn reconnect_schedule(attempt: u32, now: DateTime<Utc>) -> ReconnectSchedule;
```

Assert attempts 1–6 yield delays `2, 5, 10, 20, 30, 30`, and `retry_at` equals `now + delay`.

Add a frontend unit test for:

```ts
formatRetryCountdown(nextRetryAt, now, t)
```

covering a future timestamp and an expired timestamp.

Run:

```bash
npm test -- --run src/utils.test.ts
```

Run on Windows:

```powershell
cargo test --manifest-path src-tauri\Cargo.toml reconnect
```

Expected: the new assertions fail before implementation.

### Step 2: Add optional retry metadata to runtime

Add to Rust `TunnelRuntime`:

```rust
pub next_retry_at: Option<DateTime<Utc>>,
```

Initialize it to `None`. Set it to the schedule's `retry_at` when entering `reconnecting`. Clear it when entering `connecting`, `connected`, `stopping`, `stopped`, or terminal `failed`.

Add `nextRetryAt: string | null` to the TypeScript `TunnelRuntime`.

### Step 3: Show a dedicated stale-session recovery message

When:

```text
runtime.state === "reconnecting"
runtime.lastErrorCode === "remote_port_in_use"
```

render localized text explaining:

```text
上一次远程 SSH 会话可能仍在释放端口，将在 {{seconds}} 秒后重试。
The previous remote SSH session may still be releasing the port. Retrying in {{seconds}} seconds.
```

Keep the Stop action available. Do not add any remote process-kill action.

Use the card's existing one-second clock only while connected or reconnecting so the countdown updates without a global timer.

### Step 4: Verify runtime/UI compatibility

Run:

```bash
npm test
npm run build
```

Run on Windows:

```powershell
cargo test --manifest-path src-tauri\Cargo.toml
cargo check --manifest-path src-tauri\Cargo.toml
```

Expected: serialization remains camelCase; old persisted tunnel configs require no migration because runtime state is not persisted.

## Task 7: Version, documentation, Windows integration, and package

**Files:**

- Modify: `package.json`
- Modify: `package-lock.json`
- Modify: `src-tauri/Cargo.toml`
- Modify: `src-tauri/Cargo.lock`
- Modify: `src-tauri/tauri.conf.json`
- Modify: `README.md`
- Create: `docs/windows-crash-recovery-test.md`

### Step 1: Bump the patch version

Set the application version to `0.1.1` in all package and Tauri metadata. Let Cargo/npm regenerate lockfile dependency sections; do not hand-edit dependency checksums.

### Step 2: Document recovery behavior

Update README with:

- single-instance behavior;
- safe orphan-process recovery and PID-reuse protection;
- why a remote port can remain occupied briefly after hard power loss;
- the automatic 2/5/10/20/30-second retry behavior;
- a note for server administrators about `ClientAliveInterval` and `ClientAliveCountMax`;
- an explicit statement that Tunnel Desk never performs a generic remote process kill.

Create `docs/windows-crash-recovery-test.md` with these manual cases:

1. Open a log page containing entries under Chinese UI; verify no white screen and Back works.
2. Force a page-render test error in a test build; verify sidebar/header remain and Back works.
3. Start the app twice; verify one tray icon and one process manager.
4. Start a tunnel, record its PID, terminate Tunnel Desk abnormally, relaunch, and verify only the leased matching SSH PID is reclaimed.
5. Replace a test lease's creation timestamp with a nonmatching value; relaunch and verify the live process is not terminated.
6. Power off the client while connected; relaunch; verify remote-port-in-use becomes a visible retry state and eventually reconnects after the server releases the old session.
7. Manually stop during retry; verify no further retries occur.

### Step 3: Run final frontend verification in the current workspace

Run:

```bash
npm test
npm run build
```

Record the exact test count and build result.

### Step 4: Run final Windows backend verification

Run from a Visual C++ developer PowerShell:

```powershell
cargo fmt --manifest-path src-tauri\Cargo.toml -- --check
cargo clippy --manifest-path src-tauri\Cargo.toml --all-targets -- -D warnings
cargo test --manifest-path src-tauri\Cargo.toml
npm run tauri build -- --bundles nsis
```

Expected:

- Rust format check passes;
- Clippy has zero warnings;
- all Rust tests pass;
- `target\release\tunnel-desk.exe` exists;
- the NSIS installer exists under `src-tauri\target\release\bundle\nsis\`.

If the NSIS download again fails with `unexpected end of file`, do not classify it as a code failure. Delete only the incomplete Tauri NSIS cache entry, retry on a stable connection, and keep the already built portable release EXE for functional testing.

### Step 5: Produce the handoff archive

Create a source archive named:

```text
Tunnel-Desk-0.1.1-source-crash-recovery.zip
```

Exclude:

```text
node_modules
dist
src-tauri/target
.git
```

Include the design, implementation plan, Windows test guide, and all lockfiles. Report every changed/created file and distinguish commands verified in the current workspace from commands still requiring Windows.
