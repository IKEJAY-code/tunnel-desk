use crate::error::{AppError, AppResult};
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    fs::{self, OpenOptions},
    io::Write,
    path::{Path, PathBuf},
    sync::Arc,
};
use uuid::Uuid;

pub const PROCESS_LEASE_SCHEMA_VERSION: u32 = 1;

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

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ProcessLookup {
    Missing,
    Found(ProcessIdentity),
    AccessDenied,
}

pub trait ProcessInspector: Send + Sync {
    fn inspect(&self, pid: u32) -> AppResult<ProcessLookup>;
    fn terminate_exact(&self, expected: &ProcessIdentity) -> AppResult<()>;
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RecoveryOutcome {
    Missing,
    Terminated,
    IdentityMismatch,
    IdentityUnverified,
    TerminationFailed(String),
}

impl RecoveryOutcome {
    pub fn code(&self) -> &'static str {
        match self {
            Self::Missing => "orphan_process_missing",
            Self::Terminated => "orphan_recovered",
            Self::IdentityMismatch => "orphan_identity_mismatch",
            Self::IdentityUnverified => "orphan_identity_unverified",
            Self::TerminationFailed(_) => "orphan_cleanup_failed",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RecoveryReport {
    pub tunnel_id: Uuid,
    pub pid: u32,
    pub outcome: RecoveryOutcome,
    pub blocks_start: bool,
}

#[derive(Debug, Clone)]
pub struct ProcessLeaseStore {
    directory: Arc<PathBuf>,
}

impl ProcessLeaseStore {
    pub fn new(app_data_dir: &Path) -> AppResult<Self> {
        let directory = app_data_dir.join("runtime").join("leases");
        fs::create_dir_all(&directory).map_err(|source| AppError::io(&directory, source))?;
        Ok(Self {
            directory: Arc::new(directory),
        })
    }

    pub fn directory(&self) -> &Path {
        self.directory.as_path()
    }

    pub fn write(&self, lease: &ProcessLease) -> AppResult<()> {
        if lease.schema_version != PROCESS_LEASE_SCHEMA_VERSION {
            return Err(AppError::Process("unsupported_process_lease_schema".into()));
        }
        let final_path = self.lease_path(lease.tunnel_id);
        if final_path.exists() {
            return Err(AppError::Process("process_lease_already_exists".into()));
        }
        let temporary_path = final_path.with_extension("json.tmp");
        let bytes = serde_json::to_vec_pretty(lease)?;
        let mut file = OpenOptions::new()
            .create(true)
            .truncate(true)
            .write(true)
            .open(&temporary_path)
            .map_err(|source| AppError::io(&temporary_path, source))?;
        file.write_all(&bytes)
            .and_then(|_| file.sync_all())
            .map_err(|source| AppError::io(&temporary_path, source))?;
        if let Err(source) = fs::rename(&temporary_path, &final_path) {
            let _ = fs::remove_file(&temporary_path);
            return Err(AppError::io(&final_path, source));
        }
        Ok(())
    }

    pub fn load(&self, tunnel_id: Uuid) -> AppResult<Option<ProcessLease>> {
        let path = self.lease_path(tunnel_id);
        let bytes = match fs::read(&path) {
            Ok(bytes) => bytes,
            Err(source) if source.kind() == std::io::ErrorKind::NotFound => return Ok(None),
            Err(source) => return Err(AppError::io(&path, source)),
        };
        let lease = serde_json::from_slice::<ProcessLease>(&bytes)?;
        if lease.schema_version != PROCESS_LEASE_SCHEMA_VERSION || lease.tunnel_id != tunnel_id {
            return Err(AppError::Process("invalid_process_lease".into()));
        }
        Ok(Some(lease))
    }

    pub fn load_all(&self) -> AppResult<Vec<ProcessLease>> {
        let mut leases = Vec::new();
        let entries = fs::read_dir(self.directory())
            .map_err(|source| AppError::io(self.directory(), source))?;
        for entry in entries {
            let entry = entry.map_err(|source| AppError::io(self.directory(), source))?;
            let path = entry.path();
            if path.extension().and_then(|value| value.to_str()) != Some("json") {
                continue;
            }
            let parsed = fs::read(&path)
                .map_err(|source| AppError::io(&path, source))
                .and_then(|bytes| {
                    serde_json::from_slice::<ProcessLease>(&bytes).map_err(AppError::from)
                });
            match parsed {
                Ok(lease)
                    if lease.schema_version == PROCESS_LEASE_SCHEMA_VERSION
                        && path
                            .file_stem()
                            .and_then(|value| value.to_str())
                            .and_then(|value| Uuid::parse_str(value).ok())
                            == Some(lease.tunnel_id) =>
                {
                    leases.push(lease);
                }
                Ok(_) | Err(_) => {
                    quarantine_invalid_lease(&path);
                }
            }
        }
        leases.sort_by_key(|lease| lease.tunnel_id);
        Ok(leases)
    }

    pub fn remove(&self, tunnel_id: Uuid) -> AppResult<()> {
        let path = self.lease_path(tunnel_id);
        match fs::remove_file(&path) {
            Ok(()) => Ok(()),
            Err(source) if source.kind() == std::io::ErrorKind::NotFound => Ok(()),
            Err(source) => Err(AppError::io(&path, source)),
        }
    }

    pub fn recover_all<I: ProcessInspector>(
        &self,
        inspector: &I,
    ) -> AppResult<Vec<RecoveryReport>> {
        let leases = self.load_all()?;
        let mut reports = Vec::with_capacity(leases.len());
        for lease in leases {
            reports.push(self.recover_lease(&lease, inspector)?);
        }
        Ok(reports)
    }

    pub fn recover_one<I: ProcessInspector>(
        &self,
        tunnel_id: Uuid,
        inspector: &I,
    ) -> AppResult<Option<RecoveryReport>> {
        let Some(lease) = self.load(tunnel_id)? else {
            return Ok(None);
        };
        self.recover_lease(&lease, inspector).map(Some)
    }

    fn recover_lease<I: ProcessInspector>(
        &self,
        lease: &ProcessLease,
        inspector: &I,
    ) -> AppResult<RecoveryReport> {
        let pid = lease.identity.pid;
        let (outcome, blocks_start, remove_lease) = match inspector.inspect(pid) {
            Ok(ProcessLookup::Missing) => (RecoveryOutcome::Missing, false, true),
            Ok(ProcessLookup::AccessDenied) | Err(_) => {
                (RecoveryOutcome::IdentityUnverified, true, false)
            }
            Ok(ProcessLookup::Found(current))
                if !process_identity_matches(&lease.identity, &current) =>
            {
                (RecoveryOutcome::IdentityMismatch, false, true)
            }
            Ok(ProcessLookup::Found(_)) => match inspector.terminate_exact(&lease.identity) {
                Ok(()) => (RecoveryOutcome::Terminated, false, true),
                Err(error) => (
                    RecoveryOutcome::TerminationFailed(error.to_string()),
                    true,
                    false,
                ),
            },
        };
        if remove_lease {
            self.remove(lease.tunnel_id)?;
        }
        Ok(RecoveryReport {
            tunnel_id: lease.tunnel_id,
            pid,
            outcome,
            blocks_start,
        })
    }

    fn lease_path(&self, tunnel_id: Uuid) -> PathBuf {
        self.directory.join(format!("{tunnel_id}.json"))
    }
}

pub struct ProcessLeaseGuard {
    store: ProcessLeaseStore,
    tunnel_id: Uuid,
}

impl ProcessLeaseGuard {
    pub fn new(store: ProcessLeaseStore, tunnel_id: Uuid) -> Self {
        Self { store, tunnel_id }
    }
}

impl Drop for ProcessLeaseGuard {
    fn drop(&mut self) {
        let _ = self.store.remove(self.tunnel_id);
    }
}

pub fn fingerprint_args(args: &[String]) -> String {
    let mut hasher = Sha256::new();
    for argument in args {
        let bytes = argument.as_bytes();
        hasher.update((bytes.len() as u64).to_le_bytes());
        hasher.update(bytes);
    }
    format!("{:x}", hasher.finalize())
}

pub fn process_identity_matches(expected: &ProcessIdentity, current: &ProcessIdentity) -> bool {
    expected.pid == current.pid
        && expected.creation_time_100ns == current.creation_time_100ns
        && comparable_executable_path(&expected.executable_path)
            == comparable_executable_path(&current.executable_path)
}

pub fn executable_path_matches(left: &Path, right: &Path) -> bool {
    comparable_executable_path(left) == comparable_executable_path(right)
}

fn comparable_executable_path(path: &Path) -> String {
    let value = path.to_string_lossy().replace('/', "\\");
    let value = if let Some(rest) = value.strip_prefix("\\\\?\\UNC\\") {
        format!("\\\\{rest}")
    } else {
        value
            .strip_prefix("\\\\?\\")
            .map(str::to_owned)
            .unwrap_or(value)
    };
    value.trim_end_matches('\\').to_lowercase()
}

fn quarantine_invalid_lease(path: &Path) {
    let mut invalid_path = path.with_extension("invalid");
    if invalid_path.exists() {
        invalid_path = path.with_extension(format!("invalid-{}", Utc::now().timestamp_millis()));
    }
    let _ = fs::rename(path, invalid_path);
}

pub struct SystemProcessInspector;

#[cfg(windows)]
mod platform {
    use super::*;
    use std::{ffi::OsString, os::windows::ffi::OsStringExt};
    use windows_sys::Win32::{
        Foundation::{CloseHandle, GetLastError, FILETIME, HANDLE},
        System::Threading::{
            GetProcessTimes, OpenProcess, QueryFullProcessImageNameW, TerminateProcess,
            WaitForSingleObject,
        },
    };

    const ERROR_ACCESS_DENIED_CODE: u32 = 5;
    const ERROR_INVALID_PARAMETER_CODE: u32 = 87;
    const PROCESS_TERMINATE_RIGHT: u32 = 0x0001;
    const PROCESS_QUERY_LIMITED_INFORMATION_RIGHT: u32 = 0x1000;
    const SYNCHRONIZE_RIGHT: u32 = 0x0010_0000;
    const WAIT_OBJECT_0_CODE: u32 = 0;
    const WAIT_TIMEOUT_CODE: u32 = 258;

    struct OwnedProcessHandle(HANDLE);

    impl Drop for OwnedProcessHandle {
        fn drop(&mut self) {
            if !self.0.is_null() {
                unsafe {
                    CloseHandle(self.0);
                }
            }
        }
    }

    impl ProcessInspector for SystemProcessInspector {
        fn inspect(&self, pid: u32) -> AppResult<ProcessLookup> {
            let access = PROCESS_QUERY_LIMITED_INFORMATION_RIGHT | SYNCHRONIZE_RIGHT;
            let handle = unsafe { OpenProcess(access, 0, pid) };
            if handle.is_null() {
                return match unsafe { GetLastError() } {
                    ERROR_INVALID_PARAMETER_CODE => Ok(ProcessLookup::Missing),
                    ERROR_ACCESS_DENIED_CODE => Ok(ProcessLookup::AccessDenied),
                    code => Err(AppError::Platform(format!("open_process_failed:{code}"))),
                };
            }
            let handle = OwnedProcessHandle(handle);
            query_identity(handle.0, pid).map(ProcessLookup::Found)
        }

        fn terminate_exact(&self, expected: &ProcessIdentity) -> AppResult<()> {
            let access = PROCESS_QUERY_LIMITED_INFORMATION_RIGHT
                | PROCESS_TERMINATE_RIGHT
                | SYNCHRONIZE_RIGHT;
            let handle = unsafe { OpenProcess(access, 0, expected.pid) };
            if handle.is_null() {
                return match unsafe { GetLastError() } {
                    ERROR_INVALID_PARAMETER_CODE => Ok(()),
                    code => Err(AppError::Platform(format!(
                        "open_process_for_termination_failed:{code}"
                    ))),
                };
            }
            let handle = OwnedProcessHandle(handle);
            let current = query_identity(handle.0, expected.pid)?;
            if !process_identity_matches(expected, &current) {
                return Err(AppError::Process("orphan_identity_mismatch".into()));
            }
            if unsafe { WaitForSingleObject(handle.0, 0) } == WAIT_OBJECT_0_CODE {
                return Ok(());
            }
            if unsafe { TerminateProcess(handle.0, 1) } == 0 {
                if unsafe { WaitForSingleObject(handle.0, 0) } == WAIT_OBJECT_0_CODE {
                    return Ok(());
                }
                return Err(AppError::Platform(format!(
                    "terminate_process_failed:{}",
                    unsafe { GetLastError() }
                )));
            }
            match unsafe { WaitForSingleObject(handle.0, 5_000) } {
                WAIT_OBJECT_0_CODE => Ok(()),
                WAIT_TIMEOUT_CODE => Err(AppError::Timeout("orphan_process_exit".into())),
                code => Err(AppError::Platform(format!(
                    "wait_for_process_failed:{code}"
                ))),
            }
        }
    }

    fn query_identity(handle: HANDLE, pid: u32) -> AppResult<ProcessIdentity> {
        let mut creation: FILETIME = unsafe { std::mem::zeroed() };
        let mut exit: FILETIME = unsafe { std::mem::zeroed() };
        let mut kernel: FILETIME = unsafe { std::mem::zeroed() };
        let mut user: FILETIME = unsafe { std::mem::zeroed() };
        if unsafe { GetProcessTimes(handle, &mut creation, &mut exit, &mut kernel, &mut user) } == 0
        {
            return Err(AppError::Platform(format!(
                "get_process_times_failed:{}",
                unsafe { GetLastError() }
            )));
        }

        let mut buffer = vec![0_u16; 32_768];
        let mut length = buffer.len() as u32;
        if unsafe { QueryFullProcessImageNameW(handle, 0, buffer.as_mut_ptr(), &mut length) } == 0 {
            return Err(AppError::Platform(format!(
                "query_process_image_failed:{}",
                unsafe { GetLastError() }
            )));
        }
        buffer.truncate(length as usize);
        let raw_path = PathBuf::from(OsString::from_wide(&buffer));
        let creation_time_100ns =
            ((creation.dwHighDateTime as u64) << 32) | creation.dwLowDateTime as u64;
        Ok(ProcessIdentity {
            pid,
            creation_time_100ns,
            executable_path: PathBuf::from(comparable_executable_path(&raw_path)),
        })
    }
}

#[cfg(not(windows))]
impl ProcessInspector for SystemProcessInspector {
    fn inspect(&self, _pid: u32) -> AppResult<ProcessLookup> {
        Err(AppError::Platform(
            "process_identity_lookup_requires_windows".into(),
        ))
    }

    fn terminate_exact(&self, _expected: &ProcessIdentity) -> AppResult<()> {
        Err(AppError::Platform(
            "process_termination_requires_windows".into(),
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::Utc;
    use std::{
        collections::HashMap,
        path::PathBuf,
        sync::{Arc, Mutex},
    };
    use tempfile::tempdir;

    fn identity(pid: u32, creation_time_100ns: u64, path: &str) -> ProcessIdentity {
        ProcessIdentity {
            pid,
            creation_time_100ns,
            executable_path: PathBuf::from(path),
        }
    }

    fn lease(tunnel_id: Uuid, identity: ProcessIdentity) -> ProcessLease {
        ProcessLease {
            schema_version: PROCESS_LEASE_SCHEMA_VERSION,
            tunnel_id,
            identity,
            args_sha256: fingerprint_args(&["-N".into(), "example".into()]),
            redacted_forward: "127.0.0.1:7922 -> 127.0.0.1:7897".into(),
            created_at: Utc::now(),
        }
    }

    #[test]
    fn lease_round_trip_and_removal_are_reliable() {
        let directory = tempdir().expect("temp directory");
        let store = ProcessLeaseStore::new(directory.path()).expect("lease store");
        let tunnel_id = Uuid::new_v4();
        let expected = lease(
            tunnel_id,
            identity(42, 123_456, r"C:\Windows\System32\OpenSSH\ssh.exe"),
        );

        store.write(&expected).expect("write lease");
        assert_eq!(store.load(tunnel_id).expect("load lease"), Some(expected));
        store.remove(tunnel_id).expect("remove lease");
        store.remove(tunnel_id).expect("idempotent removal");
        assert_eq!(store.load(tunnel_id).expect("load missing"), None);
    }

    #[test]
    fn identity_match_rejects_pid_reuse_and_different_executables() {
        let expected = identity(42, 100, r"C:\Windows\System32\OpenSSH\ssh.exe");
        assert!(process_identity_matches(
            &expected,
            &identity(42, 100, r"c:/windows/system32/openssh/SSH.EXE")
        ));
        assert!(!process_identity_matches(
            &expected,
            &identity(43, 100, r"C:\Windows\System32\OpenSSH\ssh.exe")
        ));
        assert!(!process_identity_matches(
            &expected,
            &identity(42, 101, r"C:\Windows\System32\OpenSSH\ssh.exe")
        ));
        assert!(!process_identity_matches(
            &expected,
            &identity(42, 100, r"C:\Tools\ssh.exe")
        ));
    }

    #[test]
    fn fingerprint_is_length_delimited() {
        assert_ne!(
            fingerprint_args(&["ab".into(), "c".into()]),
            fingerprint_args(&["a".into(), "bc".into()])
        );
    }

    #[test]
    fn malformed_lease_is_quarantined_without_hiding_valid_leases() {
        let directory = tempdir().expect("temp directory");
        let store = ProcessLeaseStore::new(directory.path()).expect("lease store");
        let valid_id = Uuid::new_v4();
        store
            .write(&lease(
                valid_id,
                identity(11, 22, r"C:\Windows\System32\OpenSSH\ssh.exe"),
            ))
            .expect("valid lease");
        let invalid_path = store.directory().join(format!("{}.json", Uuid::new_v4()));
        std::fs::write(&invalid_path, b"{not-json").expect("invalid lease");

        let loaded = store.load_all().expect("load all");

        assert_eq!(loaded.len(), 1);
        assert_eq!(loaded[0].tunnel_id, valid_id);
        assert!(!invalid_path.exists());
        assert!(store
            .directory()
            .read_dir()
            .expect("read directory")
            .filter_map(Result::ok)
            .any(|entry| entry
                .path()
                .extension()
                .is_some_and(|value| value == "invalid")));
    }

    #[derive(Default)]
    struct FakeInspector {
        lookups: Mutex<HashMap<u32, ProcessLookup>>,
        terminated: Mutex<Vec<ProcessIdentity>>,
        terminate_error: Mutex<Option<String>>,
    }

    impl FakeInspector {
        fn with_lookup(pid: u32, lookup: ProcessLookup) -> Self {
            let mut lookups = HashMap::new();
            lookups.insert(pid, lookup);
            Self {
                lookups: Mutex::new(lookups),
                ..Self::default()
            }
        }
    }

    impl ProcessInspector for FakeInspector {
        fn inspect(&self, pid: u32) -> AppResult<ProcessLookup> {
            Ok(self
                .lookups
                .lock()
                .expect("lookup lock")
                .get(&pid)
                .cloned()
                .unwrap_or(ProcessLookup::Missing))
        }

        fn terminate_exact(&self, expected: &ProcessIdentity) -> AppResult<()> {
            if let Some(message) = self.terminate_error.lock().expect("error lock").clone() {
                return Err(AppError::Process(message));
            }
            self.terminated
                .lock()
                .expect("terminated lock")
                .push(expected.clone());
            Ok(())
        }
    }

    #[test]
    fn recovery_terminates_only_an_exact_identity() {
        let directory = tempdir().expect("temp directory");
        let store = ProcessLeaseStore::new(directory.path()).expect("lease store");
        let tunnel_id = Uuid::new_v4();
        let expected = identity(42, 100, r"C:\Windows\System32\OpenSSH\ssh.exe");
        store
            .write(&lease(tunnel_id, expected.clone()))
            .expect("lease");
        let inspector =
            FakeInspector::with_lookup(expected.pid, ProcessLookup::Found(expected.clone()));

        let reports = store.recover_all(&inspector).expect("recover");

        assert_eq!(reports.len(), 1);
        assert_eq!(reports[0].outcome, RecoveryOutcome::Terminated);
        assert!(!reports[0].blocks_start);
        assert_eq!(
            *inspector.terminated.lock().expect("terminated"),
            vec![expected]
        );
        assert_eq!(store.load(tunnel_id).expect("load"), None);
    }

    #[test]
    fn recovery_removes_a_lease_when_the_process_is_already_gone() {
        let directory = tempdir().expect("temp directory");
        let store = ProcessLeaseStore::new(directory.path()).expect("lease store");
        let tunnel_id = Uuid::new_v4();
        store
            .write(&lease(
                tunnel_id,
                identity(42, 100, r"C:\Windows\System32\OpenSSH\ssh.exe"),
            ))
            .expect("lease");
        let inspector = FakeInspector::with_lookup(42, ProcessLookup::Missing);

        let reports = store.recover_all(&inspector).expect("recover");

        assert_eq!(reports[0].outcome, RecoveryOutcome::Missing);
        assert!(!reports[0].blocks_start);
        assert!(inspector.terminated.lock().expect("terminated").is_empty());
        assert_eq!(store.load(tunnel_id).expect("load"), None);
    }

    #[test]
    fn recovery_never_terminates_a_mismatched_or_unverified_process() {
        let directory = tempdir().expect("temp directory");
        let store = ProcessLeaseStore::new(directory.path()).expect("lease store");
        let mismatch_id = Uuid::new_v4();
        let denied_id = Uuid::new_v4();
        let expected = identity(42, 100, r"C:\Windows\System32\OpenSSH\ssh.exe");
        store
            .write(&lease(mismatch_id, expected.clone()))
            .expect("mismatch lease");
        store
            .write(&lease(
                denied_id,
                identity(43, 200, r"C:\Windows\System32\OpenSSH\ssh.exe"),
            ))
            .expect("denied lease");
        let inspector = Arc::new(FakeInspector::default());
        inspector.lookups.lock().expect("lookups").extend([
            (
                42,
                ProcessLookup::Found(identity(42, 999, r"C:\Windows\System32\OpenSSH\ssh.exe")),
            ),
            (43, ProcessLookup::AccessDenied),
        ]);

        let reports = store.recover_all(inspector.as_ref()).expect("recover");

        assert!(inspector.terminated.lock().expect("terminated").is_empty());
        assert!(reports.iter().any(|report| {
            report.tunnel_id == mismatch_id
                && report.outcome == RecoveryOutcome::IdentityMismatch
                && !report.blocks_start
        }));
        assert!(reports.iter().any(|report| {
            report.tunnel_id == denied_id
                && report.outcome == RecoveryOutcome::IdentityUnverified
                && report.blocks_start
        }));
        assert_eq!(store.load(mismatch_id).expect("load mismatch"), None);
        assert!(store.load(denied_id).expect("load denied").is_some());
    }

    #[test]
    fn failed_exact_termination_keeps_the_lease_and_blocks_start() {
        let directory = tempdir().expect("temp directory");
        let store = ProcessLeaseStore::new(directory.path()).expect("lease store");
        let tunnel_id = Uuid::new_v4();
        let expected = identity(42, 100, r"C:\Windows\System32\OpenSSH\ssh.exe");
        store
            .write(&lease(tunnel_id, expected.clone()))
            .expect("lease");
        let inspector = FakeInspector::with_lookup(expected.pid, ProcessLookup::Found(expected));
        *inspector.terminate_error.lock().expect("error") = Some("denied".into());

        let reports = store.recover_all(&inspector).expect("recover");

        assert!(reports[0].blocks_start);
        assert!(matches!(
            reports[0].outcome,
            RecoveryOutcome::TerminationFailed(_)
        ));
        assert!(store.load(tunnel_id).expect("load").is_some());
    }

    #[test]
    fn lease_guard_removes_the_file_on_attempt_exit() {
        let directory = tempdir().expect("temp directory");
        let store = ProcessLeaseStore::new(directory.path()).expect("lease store");
        let tunnel_id = Uuid::new_v4();
        store
            .write(&lease(
                tunnel_id,
                identity(42, 100, r"C:\Windows\System32\OpenSSH\ssh.exe"),
            ))
            .expect("lease");

        drop(ProcessLeaseGuard::new(store.clone(), tunnel_id));

        assert_eq!(store.load(tunnel_id).expect("load"), None);
    }
}
