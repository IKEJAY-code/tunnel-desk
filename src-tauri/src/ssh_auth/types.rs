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
