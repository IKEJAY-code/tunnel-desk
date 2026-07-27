use super::{protocol::AskpassRequest, windows_pipe, AskpassResponse};
use std::io::{self, Write};
use uuid::Uuid;

pub(crate) const ENV_HELPER_MODE: &str = "TUNNEL_DESK_ASKPASS";
pub(crate) const ENV_PIPE_NAME: &str = "TUNNEL_DESK_ASKPASS_PIPE";
pub(crate) const ENV_SESSION_ID: &str = "TUNNEL_DESK_ASKPASS_SESSION";
pub(crate) const ENV_CAPABILITY_TOKEN: &str = "TUNNEL_DESK_ASKPASS_TOKEN";
pub(crate) const ENV_TUNNEL_ID: &str = "TUNNEL_DESK_ASKPASS_TUNNEL";

#[derive(Debug, PartialEq, Eq)]
struct HelperEnvironment {
    pipe_name: String,
    session_id: Uuid,
    capability_token: String,
    tunnel_id: Uuid,
}

impl HelperEnvironment {
    fn from_lookup(mut lookup: impl FnMut(&str) -> Option<String>) -> Option<Self> {
        if lookup(ENV_HELPER_MODE)?.as_str() != "1" {
            return None;
        }
        let pipe_name = lookup(ENV_PIPE_NAME)?;
        let session_id = lookup(ENV_SESSION_ID)?.parse().ok()?;
        let capability_token = lookup(ENV_CAPABILITY_TOKEN)?;
        let tunnel_id = lookup(ENV_TUNNEL_ID)?.parse().ok()?;
        if pipe_name.is_empty() || capability_token.is_empty() {
            return None;
        }
        Some(Self {
            pipe_name,
            session_id,
            capability_token,
            tunnel_id,
        })
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct ProcessInfo {
    pid: u32,
    parent_pid: u32,
    executable_name: String,
}

trait ProcessLookup {
    fn get(&self, pid: u32) -> Option<ProcessInfo>;
}

fn nearest_ssh_parent(start_pid: u32, processes: &impl ProcessLookup) -> Option<u32> {
    let mut pid = start_pid;
    let mut visited = std::collections::HashSet::new();
    for _ in 0..64 {
        if pid == 0 || !visited.insert(pid) {
            return None;
        }
        let process = processes.get(pid)?;
        if process.pid != start_pid && process.executable_name.eq_ignore_ascii_case("ssh.exe") {
            return Some(process.pid);
        }
        pid = process.parent_pid;
    }
    None
}

pub(crate) fn try_run_askpass_helper() -> Option<i32> {
    let environment = HelperEnvironment::from_lookup(|key| std::env::var(key).ok())?;
    Some(run_helper(environment).unwrap_or(1))
}

fn run_helper(environment: HelperEnvironment) -> io::Result<i32> {
    let prompt = std::env::args()
        .nth(1)
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "missing AskPass prompt"))?;
    let source_pid = current_ssh_parent_pid().ok_or_else(|| {
        io::Error::new(
            io::ErrorKind::PermissionDenied,
            "SSH parent process not found",
        )
    })?;
    let request = AskpassRequest {
        session_id: environment.session_id,
        capability_token: environment.capability_token,
        tunnel_id: environment.tunnel_id,
        source_pid,
        prompt,
        askpass_mode: std::env::var("SSH_ASKPASS_PROMPT").ok(),
    };
    let response = windows_pipe::exchange(&environment.pipe_name, &request)?;
    match &response {
        AskpassResponse::Answer { value } => {
            let mut stdout = io::stdout().lock();
            stdout.write_all(value.as_bytes())?;
            stdout.write_all(b"\n")?;
            stdout.flush()?;
            Ok(0)
        }
        AskpassResponse::Confirm { accepted } => Ok(if *accepted { 0 } else { 1 }),
        AskpassResponse::Cancel => Ok(1),
    }
}

#[cfg(windows)]
fn current_ssh_parent_pid() -> Option<u32> {
    let processes = SystemProcesses::snapshot().ok()?;
    nearest_ssh_parent(std::process::id(), &processes)
}

#[cfg(not(windows))]
fn current_ssh_parent_pid() -> Option<u32> {
    None
}

#[cfg(windows)]
struct SystemProcesses(std::collections::HashMap<u32, ProcessInfo>);

#[cfg(windows)]
impl SystemProcesses {
    fn snapshot() -> io::Result<Self> {
        use std::{mem::size_of, os::windows::ffi::OsStringExt};
        use windows_sys::Win32::{
            Foundation::INVALID_HANDLE_VALUE,
            System::Diagnostics::ToolHelp::{
                CreateToolhelp32Snapshot, Process32FirstW, Process32NextW, PROCESSENTRY32W,
                TH32CS_SNAPPROCESS,
            },
        };

        let snapshot = unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) };
        if snapshot == INVALID_HANDLE_VALUE {
            return Err(io::Error::last_os_error());
        }
        let _guard = SnapshotHandle(snapshot);
        let mut entry = PROCESSENTRY32W {
            dwSize: size_of::<PROCESSENTRY32W>() as u32,
            ..Default::default()
        };
        let mut processes = std::collections::HashMap::new();
        if unsafe { Process32FirstW(snapshot, &mut entry) } == 0 {
            return Err(io::Error::last_os_error());
        }
        loop {
            let end = entry
                .szExeFile
                .iter()
                .position(|character| *character == 0)
                .unwrap_or(entry.szExeFile.len());
            let executable_name = std::ffi::OsString::from_wide(&entry.szExeFile[..end])
                .to_string_lossy()
                .into_owned();
            processes.insert(
                entry.th32ProcessID,
                ProcessInfo {
                    pid: entry.th32ProcessID,
                    parent_pid: entry.th32ParentProcessID,
                    executable_name,
                },
            );
            if unsafe { Process32NextW(snapshot, &mut entry) } == 0 {
                break;
            }
        }
        Ok(Self(processes))
    }
}

#[cfg(windows)]
impl ProcessLookup for SystemProcesses {
    fn get(&self, pid: u32) -> Option<ProcessInfo> {
        self.0.get(&pid).cloned()
    }
}

#[cfg(windows)]
struct SnapshotHandle(windows_sys::Win32::Foundation::HANDLE);

#[cfg(windows)]
impl Drop for SnapshotHandle {
    fn drop(&mut self) {
        unsafe {
            windows_sys::Win32::Foundation::CloseHandle(self.0);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;

    #[test]
    fn helper_environment_requires_every_capability_field() {
        let session_id = Uuid::new_v4();
        let tunnel_id = Uuid::new_v4();
        let complete = HashMap::from([
            (ENV_HELPER_MODE, "1".to_string()),
            (ENV_PIPE_NAME, r"\\.\pipe\tunnel-desk-test".to_string()),
            (ENV_SESSION_ID, session_id.to_string()),
            (ENV_CAPABILITY_TOKEN, "random-token".to_string()),
            (ENV_TUNNEL_ID, tunnel_id.to_string()),
        ]);

        assert!(HelperEnvironment::from_lookup(|key| complete.get(key).cloned()).is_some());

        for missing in [
            ENV_HELPER_MODE,
            ENV_PIPE_NAME,
            ENV_SESSION_ID,
            ENV_CAPABILITY_TOKEN,
            ENV_TUNNEL_ID,
        ] {
            let mut incomplete = complete.clone();
            incomplete.remove(missing);
            assert!(
                HelperEnvironment::from_lookup(|key| incomplete.get(key).cloned()).is_none(),
                "accepted helper environment without {missing}"
            );
        }
    }

    struct FakeProcesses(HashMap<u32, ProcessInfo>);

    impl ProcessLookup for FakeProcesses {
        fn get(&self, pid: u32) -> Option<ProcessInfo> {
            self.0.get(&pid).cloned()
        }
    }

    #[test]
    fn finds_the_nearest_ssh_executable_in_the_parent_chain() {
        let processes = FakeProcesses(HashMap::from([
            (
                100,
                ProcessInfo {
                    pid: 100,
                    parent_pid: 200,
                    executable_name: "tunnel-desk.exe".into(),
                },
            ),
            (
                200,
                ProcessInfo {
                    pid: 200,
                    parent_pid: 300,
                    executable_name: "ssh.exe".into(),
                },
            ),
            (
                300,
                ProcessInfo {
                    pid: 300,
                    parent_pid: 0,
                    executable_name: "ssh.exe".into(),
                },
            ),
        ]));

        assert_eq!(nearest_ssh_parent(100, &processes), Some(200));
    }
}
