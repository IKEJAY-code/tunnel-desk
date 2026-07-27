use super::AuthPromptKind;
use std::collections::HashMap;
use uuid::Uuid;
use zeroize::Zeroizing;

pub(crate) fn classify_prompt(prompt: &str, askpass_mode: Option<&str>) -> AuthPromptKind {
    if askpass_mode.is_some_and(|mode| mode.eq_ignore_ascii_case("confirm")) {
        return AuthPromptKind::HostConfirmation;
    }

    let normalized = prompt.to_lowercase();
    if normalized.contains("passphrase") {
        AuthPromptKind::Passphrase
    } else if normalized.contains("verification code")
        || normalized.contains("one-time")
        || normalized.contains("otp")
        || normalized.contains("token code")
    {
        AuthPromptKind::VerificationCode
    } else if normalized.contains("password") {
        AuthPromptKind::Password
    } else {
        AuthPromptKind::Unknown
    }
}

pub(crate) struct SecretAnswer(Zeroizing<String>);

impl SecretAnswer {
    pub(crate) fn new(value: impl Into<String>) -> Self {
        Self(Zeroizing::new(value.into()))
    }

    pub(crate) fn expose(&self) -> &str {
        self.0.as_str()
    }
}

impl Clone for SecretAnswer {
    fn clone(&self) -> Self {
        Self::new(self.expose())
    }
}

#[derive(Clone, PartialEq, Eq)]
struct PromptSignature {
    kind: AuthPromptKind,
    normalized_prompt: String,
}

impl PromptSignature {
    fn new(kind: AuthPromptKind, prompt: &str) -> Self {
        Self {
            kind,
            normalized_prompt: prompt.split_whitespace().collect::<Vec<_>>().join(" "),
        }
    }
}

struct RememberedAnswer {
    stage: u32,
    signature: PromptSignature,
    answer: SecretAnswer,
}

#[derive(Default)]
pub(crate) struct CredentialVault {
    entries: HashMap<Uuid, Vec<RememberedAnswer>>,
}

impl CredentialVault {
    pub(crate) fn begin_attempt(&self, tunnel_id: Uuid) -> AttemptDialogue {
        AttemptDialogue {
            tunnel_id,
            source_stages: HashMap::new(),
            next_stage: 0,
            cursor: 0,
            last_replayed: None,
        }
    }
}

struct ReplayMarker {
    source_pid: u32,
    entry_index: usize,
    signature: PromptSignature,
}

pub(crate) struct AttemptDialogue {
    tunnel_id: Uuid,
    source_stages: HashMap<u32, u32>,
    next_stage: u32,
    cursor: usize,
    last_replayed: Option<ReplayMarker>,
}

impl AttemptDialogue {
    pub(crate) fn offer(
        &mut self,
        source_pid: u32,
        kind: AuthPromptKind,
        prompt: &str,
        vault: &mut CredentialVault,
    ) -> Option<SecretAnswer> {
        let stage = self.stage_for(source_pid);
        let signature = PromptSignature::new(kind, prompt);
        if self
            .last_replayed
            .as_ref()
            .is_some_and(|marker| marker.source_pid == source_pid && marker.signature == signature)
        {
            let marker = self.last_replayed.take().expect("marker checked above");
            if let Some(entries) = vault.entries.get_mut(&self.tunnel_id) {
                if marker.entry_index < entries.len() {
                    entries.remove(marker.entry_index);
                    self.cursor = self.cursor.saturating_sub(1);
                }
            }
            return None;
        }
        self.last_replayed = None;

        let entries = vault.entries.get(&self.tunnel_id)?;
        let entry = entries.get(self.cursor)?;
        if entry.stage != stage || entry.signature != signature {
            return None;
        }

        let answer = entry.answer.clone();
        self.last_replayed = Some(ReplayMarker {
            source_pid,
            entry_index: self.cursor,
            signature,
        });
        self.cursor += 1;
        Some(answer)
    }

    pub(crate) fn remember(
        &mut self,
        source_pid: u32,
        kind: AuthPromptKind,
        prompt: &str,
        answer: SecretAnswer,
        vault: &mut CredentialVault,
    ) {
        if !matches!(kind, AuthPromptKind::Password | AuthPromptKind::Passphrase) {
            return;
        }

        let stage = self.stage_for(source_pid);
        let entries = vault.entries.entry(self.tunnel_id).or_default();
        entries.insert(
            self.cursor,
            RememberedAnswer {
                stage,
                signature: PromptSignature::new(kind, prompt),
                answer,
            },
        );
        self.cursor += 1;
        self.last_replayed = None;
    }

    fn stage_for(&mut self, source_pid: u32) -> u32 {
        if let Some(stage) = self.source_stages.get(&source_pid) {
            return *stage;
        }
        let stage = self.next_stage;
        self.next_stage += 1;
        self.source_stages.insert(source_pid, stage);
        stage
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ssh_auth::AuthPromptKind;
    use uuid::Uuid;

    #[test]
    fn classifies_supported_openssh_prompts() {
        assert_eq!(
            classify_prompt("user@host's password:", None),
            AuthPromptKind::Password
        );
        assert_eq!(
            classify_prompt("Enter passphrase for key 'id_ed25519':", None),
            AuthPromptKind::Passphrase
        );
        assert_eq!(
            classify_prompt("Verification code:", None),
            AuthPromptKind::VerificationCode
        );
        assert_eq!(
            classify_prompt(
                "The authenticity of host cannot be established",
                Some("confirm")
            ),
            AuthPromptKind::HostConfirmation
        );
        assert_eq!(
            classify_prompt("Custom PAM question:", None),
            AuthPromptKind::Unknown
        );
    }

    #[test]
    fn replays_different_answers_for_identical_prompts_from_two_ssh_stages() {
        let tunnel_id = Uuid::nil();
        let mut vault = CredentialVault::default();
        let mut first = vault.begin_attempt(tunnel_id);
        first.remember(
            100,
            AuthPromptKind::Password,
            "Password:",
            SecretAnswer::new("jump"),
            &mut vault,
        );
        first.remember(
            200,
            AuthPromptKind::Password,
            "Password:",
            SecretAnswer::new("target"),
            &mut vault,
        );

        let mut reconnect = vault.begin_attempt(tunnel_id);
        assert_eq!(
            reconnect
                .offer(300, AuthPromptKind::Password, "Password:", &mut vault)
                .unwrap()
                .expose(),
            "jump"
        );
        assert_eq!(
            reconnect
                .offer(400, AuthPromptKind::Password, "Password:", &mut vault)
                .unwrap()
                .expose(),
            "target"
        );
    }

    #[test]
    fn repeated_prompt_from_same_stage_evicts_rejected_replay() {
        let tunnel_id = Uuid::nil();
        let mut vault = CredentialVault::default();
        let mut first = vault.begin_attempt(tunnel_id);
        first.remember(
            100,
            AuthPromptKind::Password,
            "Password:",
            SecretAnswer::new("wrong"),
            &mut vault,
        );

        let mut reconnect = vault.begin_attempt(tunnel_id);
        assert!(reconnect
            .offer(300, AuthPromptKind::Password, "Password:", &mut vault)
            .is_some());
        assert!(reconnect
            .offer(300, AuthPromptKind::Password, "Password:", &mut vault)
            .is_none());

        let mut third = vault.begin_attempt(tunnel_id);
        assert!(third
            .offer(500, AuthPromptKind::Password, "Password:", &mut vault)
            .is_none());
    }

    #[test]
    fn verification_codes_are_never_remembered() {
        let tunnel_id = Uuid::nil();
        let mut vault = CredentialVault::default();
        let mut first = vault.begin_attempt(tunnel_id);
        first.remember(
            100,
            AuthPromptKind::VerificationCode,
            "Verification code:",
            SecretAnswer::new("123456"),
            &mut vault,
        );

        let mut reconnect = vault.begin_attempt(tunnel_id);
        assert!(reconnect
            .offer(
                200,
                AuthPromptKind::VerificationCode,
                "Verification code:",
                &mut vault
            )
            .is_none());
    }
}
