use crate::{
    error::{AppError, AppResult},
    models::{TunnelRuntime, TunnelState},
};

pub fn transition(runtime: &mut TunnelRuntime, next: TunnelState) -> AppResult<()> {
    if !runtime.state.can_transition_to(next) {
        return Err(AppError::Process(format!(
            "invalid_state_transition:{:?}->{:?}",
            runtime.state, next
        )));
    }
    runtime.state = next;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use uuid::Uuid;

    #[test]
    fn accepts_expected_lifecycle() {
        let mut runtime = TunnelRuntime::idle(Uuid::new_v4());
        for next in [
            TunnelState::Validating,
            TunnelState::Connecting,
            TunnelState::Connected,
            TunnelState::Stopping,
            TunnelState::Stopped,
        ] {
            transition(&mut runtime, next).expect("transition should be valid");
        }
    }

    #[test]
    fn rejects_connecting_directly_from_idle() {
        let mut runtime = TunnelRuntime::idle(Uuid::new_v4());
        assert!(transition(&mut runtime, TunnelState::Connecting).is_err());
        assert_eq!(runtime.state, TunnelState::Idle);
    }

    #[test]
    fn authentication_wait_can_resume_connecting_or_stop() {
        let mut runtime = TunnelRuntime::idle(Uuid::new_v4());
        transition(&mut runtime, TunnelState::Validating).unwrap();
        transition(&mut runtime, TunnelState::Connecting).unwrap();
        transition(&mut runtime, TunnelState::AwaitingAuthentication).unwrap();
        assert!(runtime.state.is_active());
        transition(&mut runtime, TunnelState::Connecting).unwrap();
        transition(&mut runtime, TunnelState::AwaitingAuthentication).unwrap();
        transition(&mut runtime, TunnelState::Stopping).unwrap();
        transition(&mut runtime, TunnelState::Stopped).unwrap();
    }
}
