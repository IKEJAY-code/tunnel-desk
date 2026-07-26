use serde::ser::{Serialize, SerializeStruct, Serializer};
use std::{io, path::PathBuf};
use thiserror::Error;

pub type AppResult<T> = Result<T, AppError>;

#[derive(Debug, Error)]
pub enum AppError {
    #[error("I/O error at {path}: {source}")]
    Io {
        path: PathBuf,
        #[source]
        source: io::Error,
    },
    #[error("configuration error: {0}")]
    Config(String),
    #[error("validation error: {0}")]
    Validation(String),
    #[error("SSH executable was not found")]
    SshNotFound,
    #[error("tunnel was not found: {0}")]
    TunnelNotFound(String),
    #[error("tunnel is already running: {0}")]
    AlreadyRunning(String),
    #[error("process error: {0}")]
    Process(String),
    #[error("operation timed out: {0}")]
    Timeout(String),
    #[error("serialization error: {0}")]
    Serialization(#[from] serde_json::Error),
    #[error("platform error: {0}")]
    Platform(String),
}

impl AppError {
    pub fn io(path: impl Into<PathBuf>, source: io::Error) -> Self {
        Self::Io {
            path: path.into(),
            source,
        }
    }

    pub fn code(&self) -> &'static str {
        match self {
            Self::Io { .. } => "io_error",
            Self::Config(_) => "config_error",
            Self::Validation(_) => "validation_error",
            Self::SshNotFound => "ssh_not_found",
            Self::TunnelNotFound(_) => "tunnel_not_found",
            Self::AlreadyRunning(_) => "already_running",
            Self::Process(_) => "process_error",
            Self::Timeout(_) => "timeout",
            Self::Serialization(_) => "serialization_error",
            Self::Platform(_) => "platform_error",
        }
    }
}

impl Serialize for AppError {
    fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
    where
        S: Serializer,
    {
        let mut state = serializer.serialize_struct("AppError", 2)?;
        state.serialize_field("code", self.code())?;
        state.serialize_field("message", &self.to_string())?;
        state.end()
    }
}
