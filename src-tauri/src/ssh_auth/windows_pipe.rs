use super::protocol::{read_response, write_request, AskpassRequest, AskpassResponse};
use std::io::{self, Write};

#[cfg(windows)]
pub(crate) type SecurePipeServer = tokio::net::windows::named_pipe::NamedPipeServer;

#[cfg(not(windows))]
pub(crate) struct SecurePipeServer;

#[cfg(windows)]
pub(crate) fn create_secure_server(
    pipe_name: &str,
    first_instance: bool,
) -> io::Result<SecurePipeServer> {
    use std::ffi::c_void;
    use windows_sys::Win32::Security::SECURITY_ATTRIBUTES;

    let descriptor = SecurityDescriptor::for_current_user()?;
    let mut attributes = SECURITY_ATTRIBUTES {
        nLength: std::mem::size_of::<SECURITY_ATTRIBUTES>() as u32,
        lpSecurityDescriptor: descriptor.0,
        bInheritHandle: 0,
    };
    unsafe {
        tokio::net::windows::named_pipe::ServerOptions::new()
            .first_pipe_instance(first_instance)
            .reject_remote_clients(true)
            .create_with_security_attributes_raw(
                pipe_name,
                (&mut attributes as *mut SECURITY_ATTRIBUTES).cast::<c_void>(),
            )
    }
}

#[cfg(not(windows))]
pub(crate) fn create_secure_server(
    _pipe_name: &str,
    _first_instance: bool,
) -> io::Result<SecurePipeServer> {
    Err(io::Error::new(
        io::ErrorKind::Unsupported,
        "SSH AskPass named pipes require Windows",
    ))
}

#[cfg(windows)]
pub(crate) fn exchange(pipe_name: &str, request: &AskpassRequest) -> io::Result<AskpassResponse> {
    use std::{fs::OpenOptions, os::windows::ffi::OsStrExt};
    use windows_sys::Win32::System::Pipes::WaitNamedPipeW;

    let wide_name = std::ffi::OsStr::new(pipe_name)
        .encode_wide()
        .chain(Some(0))
        .collect::<Vec<_>>();
    if unsafe { WaitNamedPipeW(wide_name.as_ptr(), 10_000) } == 0 {
        return Err(io::Error::last_os_error());
    }
    let mut pipe = OpenOptions::new().read(true).write(true).open(pipe_name)?;
    write_request(&mut pipe, request)?;
    pipe.flush()?;
    read_response(&mut pipe)
}

#[cfg(not(windows))]
pub(crate) fn exchange(_pipe_name: &str, _request: &AskpassRequest) -> io::Result<AskpassResponse> {
    Err(io::Error::new(
        io::ErrorKind::Unsupported,
        "SSH AskPass named pipes require Windows",
    ))
}

#[cfg(windows)]
struct SecurityDescriptor(*mut core::ffi::c_void);

#[cfg(windows)]
impl SecurityDescriptor {
    fn for_current_user() -> io::Result<Self> {
        use std::os::windows::ffi::OsStrExt;
        use windows_sys::Win32::{
            Security::Authorization::{
                ConvertStringSecurityDescriptorToSecurityDescriptorW, SDDL_REVISION_1,
            },
            Security::PSECURITY_DESCRIPTOR,
        };

        let user_sid = current_user_sid_string()?;
        let sddl = format!("D:P(A;;GA;;;{user_sid})(A;;GA;;;SY)");
        let wide_sddl = std::ffi::OsStr::new(&sddl)
            .encode_wide()
            .chain(Some(0))
            .collect::<Vec<_>>();
        let mut descriptor: PSECURITY_DESCRIPTOR = std::ptr::null_mut();
        if unsafe {
            ConvertStringSecurityDescriptorToSecurityDescriptorW(
                wide_sddl.as_ptr(),
                SDDL_REVISION_1,
                &mut descriptor,
                std::ptr::null_mut(),
            )
        } == 0
        {
            return Err(io::Error::last_os_error());
        }
        Ok(Self(descriptor))
    }
}

#[cfg(windows)]
impl Drop for SecurityDescriptor {
    fn drop(&mut self) {
        unsafe {
            windows_sys::Win32::Foundation::LocalFree(self.0);
        }
    }
}

#[cfg(windows)]
fn current_user_sid_string() -> io::Result<String> {
    use std::os::windows::ffi::OsStringExt;
    use windows_sys::Win32::{
        Foundation::{CloseHandle, LocalFree, HANDLE},
        Security::{
            Authorization::ConvertSidToStringSidW, GetTokenInformation, TokenUser, TOKEN_QUERY,
            TOKEN_USER,
        },
        System::Threading::{GetCurrentProcess, OpenProcessToken},
    };

    let mut raw_token: HANDLE = std::ptr::null_mut();
    if unsafe { OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut raw_token) } == 0 {
        return Err(io::Error::last_os_error());
    }
    struct Token(HANDLE);
    impl Drop for Token {
        fn drop(&mut self) {
            unsafe {
                CloseHandle(self.0);
            }
        }
    }
    let token = Token(raw_token);
    let mut required = 0_u32;
    unsafe {
        GetTokenInformation(token.0, TokenUser, std::ptr::null_mut(), 0, &mut required);
    }
    if required == 0 {
        return Err(io::Error::last_os_error());
    }
    let word_size = std::mem::size_of::<usize>();
    let mut buffer = vec![0_usize; (required as usize).div_ceil(word_size)];
    if unsafe {
        GetTokenInformation(
            token.0,
            TokenUser,
            buffer.as_mut_ptr().cast(),
            required,
            &mut required,
        )
    } == 0
    {
        return Err(io::Error::last_os_error());
    }
    let user = unsafe { buffer.as_ptr().cast::<TOKEN_USER>().read() };
    let mut raw_sid = std::ptr::null_mut();
    if unsafe { ConvertSidToStringSidW(user.User.Sid, &mut raw_sid) } == 0 {
        return Err(io::Error::last_os_error());
    }
    struct LocalString(windows_sys::core::PWSTR);
    impl Drop for LocalString {
        fn drop(&mut self) {
            unsafe {
                LocalFree(self.0.cast());
            }
        }
    }
    let sid = LocalString(raw_sid);
    let length = (0..)
        .position(|index| unsafe { *sid.0.add(index) } == 0)
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidData, "unterminated user SID"))?;
    Ok(
        std::ffi::OsString::from_wide(unsafe { std::slice::from_raw_parts(sid.0, length) })
            .to_string_lossy()
            .into_owned(),
    )
}

#[cfg(all(test, windows))]
mod tests {
    use super::*;
    use crate::ssh_auth::protocol::{read_request_async, write_response_async};
    use uuid::Uuid;

    #[tokio::test]
    async fn current_user_can_exchange_a_bounded_message_over_the_secure_pipe() {
        let pipe_name = format!(r"\\.\pipe\tunnel-desk-test-{}", Uuid::new_v4());
        let mut server = create_secure_server(&pipe_name, true).unwrap();
        let request = AskpassRequest {
            session_id: Uuid::new_v4(),
            capability_token: "capability".into(),
            tunnel_id: Uuid::new_v4(),
            source_pid: 123,
            prompt: "Password:".into(),
            askpass_mode: None,
        };
        let client_name = pipe_name.clone();
        let client = tokio::task::spawn_blocking(move || exchange(&client_name, &request));

        server.connect().await.unwrap();
        let decoded = read_request_async(&mut server).await.unwrap();
        assert_eq!(decoded.prompt, "Password:");
        write_response_async(
            &mut server,
            &AskpassResponse::Answer {
                value: "session-secret".into(),
            },
        )
        .await
        .unwrap();

        let response = client.await.unwrap().unwrap();
        assert!(matches!(
            response,
            AskpassResponse::Answer { ref value } if value == "session-secret"
        ));
    }
}
