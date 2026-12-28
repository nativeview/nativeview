//! Device authentication and WebAuthn ceremonies.
pub mod spec;
pub use spec::*;

use nativeview_abi::NvModStatus;
use std::sync::Mutex;

type Done<T> = Box<dyn FnOnce(Result<T, NvModStatus>) + Send>;

enum Completion {
    Local(Done<bool>),
    Passkey(Done<String>),
}

#[derive(Default)]
struct State {
    availability: [Availability; Authenticator::COUNT],
    conditional: bool,
    serial: u64,
    active: Option<(u64, Completion)>,
}

/// Headless test provider. No credential material is synthesized, and success
/// always requires an explicit completion from the test.
#[derive(Default)]
pub struct MemoryBiometrics(Mutex<State>);

impl MemoryBiometrics {
    fn state(&self) -> std::sync::MutexGuard<'_, State> {
        self.0
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    pub fn set_availability(&self, kind: Authenticator, value: Availability) {
        self.state().availability[kind as usize] = value;
    }

    pub fn set_conditional_mediation(&self, enabled: bool) {
        self.state().conditional = enabled;
    }

    fn begin<T>(&self, done: Done<T>, wrap: impl FnOnce(Done<T>) -> Completion) -> Option<u64> {
        let mut state = self.state();
        if state.active.is_some() {
            drop(state);
            done(Err(NvModStatus::InvalidArg));
            return None;
        }
        let id = state.serial.wrapping_add(1).max(1);
        state.serial = id;
        state.active = Some((id, wrap(done)));
        Some(id)
    }

    fn take(&self, id: u64, matches: impl FnOnce(&Completion) -> bool) -> Option<Completion> {
        let mut state = self.state();
        let (active, done) = state.active.as_ref()?;
        if *active != id || !matches(done) {
            return None;
        }
        state.active.take().map(|(_, done)| done)
    }

    pub fn complete_passkey(&self, id: u64, result: Result<String, NvModStatus>) -> bool {
        let Some(Completion::Passkey(done)) =
            self.take(id, |c| matches!(c, Completion::Passkey(_)))
        else {
            return false;
        };
        done(result);
        true
    }

    pub fn complete_local(&self, id: u64, result: Result<bool, NvModStatus>) -> bool {
        let Some(Completion::Local(done)) = self.take(id, |c| matches!(c, Completion::Local(_)))
        else {
            return false;
        };
        done(result);
        true
    }
}

impl BiometricsBackend for MemoryBiometrics {
    fn abort(&self) -> Result<(), NvModStatus> {
        let pending = self.state().active.take();
        match pending {
            Some((_, Completion::Local(done))) => done(Err(NvModStatus::Cancelled)),
            Some((_, Completion::Passkey(done))) => done(Err(NvModStatus::Cancelled)),
            None => (),
        }
        Ok(())
    }
}

impl BiometricsAsyncBackend for MemoryBiometrics {
    fn probe(&self, kind: Authenticator, done: Done<Availability>) -> Option<u64> {
        let value = self.state().availability[kind as usize];
        done(Ok(value));
        None
    }

    fn is_conditional_mediation_available(&self, done: Done<bool>) -> Option<u64> {
        let enabled = self.state().conditional;
        done(Ok(enabled));
        None
    }

    fn authenticate(&self, reason: &str, _: bool, done: Done<bool>) -> Option<u64> {
        if reason.trim().is_empty() {
            done(Err(NvModStatus::InvalidArg));
            return None;
        }
        self.begin(done, Completion::Local)
    }

    fn create_passkey(&self, _: PasskeyRegistration, done: Done<String>) -> Option<u64> {
        self.begin(done, Completion::Passkey)
    }

    fn authenticate_passkey(&self, _: PasskeyAssertion, done: Done<String>) -> Option<u64> {
        self.begin(done, Completion::Passkey)
    }

    fn cancel(&self, id: u64) {
        drop(self.take(id, |_| true));
    }
}
