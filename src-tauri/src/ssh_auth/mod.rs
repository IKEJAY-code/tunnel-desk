mod dialogue;
mod helper;
mod protocol;
mod types;
mod windows_pipe;

pub(crate) use dialogue::{classify_prompt, AttemptDialogue, CredentialVault, SecretAnswer};
pub(crate) use helper::try_run_askpass_helper;
pub(crate) use protocol::{AskpassRequest, AskpassResponse};
pub use types::{AuthActivity, AuthPromptKind, AuthRequest, AuthResolution};
