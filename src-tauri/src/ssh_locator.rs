use crate::error::{AppError, AppResult};
#[cfg(windows)]
use std::ffi::OsString;
use std::{
    env,
    path::{Path, PathBuf},
};

pub fn locate_ssh(custom: Option<&Path>) -> AppResult<PathBuf> {
    if let Some(path) = custom {
        if path.is_file() {
            return Ok(path.to_path_buf());
        }
        return Err(AppError::Validation(format!(
            "custom_ssh_not_found:{}",
            path.display()
        )));
    }

    #[cfg(windows)]
    if let Some(found) = locate_with_where() {
        return Ok(found);
    }

    let executable_names: &[&str] = if cfg!(windows) {
        &["ssh.exe", "ssh"]
    } else {
        &["ssh"]
    };
    if let Some(path_value) = env::var_os("PATH") {
        for directory in env::split_paths(&path_value) {
            for name in executable_names {
                let candidate = directory.join(name);
                if candidate.is_file() {
                    return Ok(candidate);
                }
            }
        }
    }

    #[cfg(windows)]
    {
        let system_root =
            env::var_os("SystemRoot").unwrap_or_else(|| OsString::from(r"C:\Windows"));
        let candidate = PathBuf::from(system_root)
            .join("System32")
            .join("OpenSSH")
            .join("ssh.exe");
        if candidate.is_file() {
            return Ok(candidate);
        }
    }
    Err(AppError::SshNotFound)
}

#[cfg(windows)]
fn locate_with_where() -> Option<PathBuf> {
    use std::os::windows::process::CommandExt;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    let output = std::process::Command::new("where.exe")
        .arg("ssh")
        .creation_flags(CREATE_NO_WINDOW)
        .output()
        .ok()?;
    if !output.status.success() {
        return None;
    }
    String::from_utf8_lossy(&output.stdout)
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty())
        .map(PathBuf::from)
        .find(|path| path.is_file())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rejects_missing_custom_path_instead_of_silently_falling_back() {
        let missing = Path::new("definitely-missing-ssh-binary.exe");
        assert!(locate_ssh(Some(missing))
            .expect_err("missing custom executable")
            .to_string()
            .contains("custom_ssh_not_found"));
    }
}
