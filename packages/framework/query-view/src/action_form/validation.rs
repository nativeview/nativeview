//! A validation owns a token until completion or cancellation, including scope disposal
//! before its first poll. Task cancellation can run user destructors and must stay outside
//! signal borrows.

use std::future::Future;

use nativeview_reactive::{LocalSignal, spawn};
use nativeview_rpc::{Action, CborCodec, DomainStatus, FormDecode, Procedure, RpcCodec};

use super::UseActionForm;
use super::state::{ActionFormState, Field};

struct ValidationGuard {
    state: LocalSignal<ActionFormState>,
    field: u64,
    token: u64,
    armed: bool,
}

impl ValidationGuard {
    fn current(&self, field: &Field) -> bool {
        field
            .validation
            .is_some_and(|(token, _)| token == self.token)
    }

    fn finish(&mut self, outcome: Option<Result<(), String>>) {
        self.armed = false;
        let _ = self.state.try_write(|st| {
            if let Some(f) = st.by_id_mut(self.field)
                && self.current(f)
            {
                f.validation = None;
                if let Some(result) = outcome {
                    f.async_error = result.err();
                    if f.message().is_none() {
                        st.clear_focus(self.field);
                    }
                }
            }
        });
    }
}

impl Drop for ValidationGuard {
    fn drop(&mut self) {
        if self.armed {
            self.finish(None);
        }
    }
}

impl<P> UseActionForm<P>
where
    P: Procedure<Effect = Action> + 'static,
    P::Args: FormDecode,
    P::Output: Clone,
    P::Error: DomainStatus + core::fmt::Debug,
    CborCodec: RpcCodec<P::Args> + RpcCodec<P::Output> + RpcCodec<P::Error>,
{
    /// Validates the current value after a debounce. Edits, replacement, reset, unregistration
    /// and disposal of the calling scope invalidate the check, including a running validator.
    pub fn validate_field_async_debounced<Fut, F>(
        &self,
        name: impl Into<String>,
        debounce_ms: u32,
        validate: F,
    ) where
        Fut: Future<Output = Result<(), String>> + 'static,
        F: FnOnce(String) -> Fut + 'static,
    {
        let name = name.into();
        let state = self.state;
        let Ok(Some((field, token, value, previous))) = state.try_write(|st| {
            let token = st.token();
            let f = st.ensure(&name)?;
            let previous = f.cancel();
            f.validation = Some((token, None));
            Some((f.id, token, f.current().to_owned(), previous))
        }) else {
            return;
        };
        if let Some(task) = previous {
            task.cancel();
        }
        let mut guard = ValidationGuard {
            state,
            field,
            token,
            armed: true,
        };
        let Some(task) = spawn(async move {
            if debounce_ms > 0 {
                nativeview_timer::sleep_ms(debounce_ms).await;
            }
            if state
                .try_with(|st| st.by_id(field).is_some_and(|f| guard.current(f)))
                .unwrap_or(false)
            {
                let result = validate(value).await;
                guard.finish(Some(result));
            }
        }) else {
            return;
        };
        let stored = state.try_write(|st| {
            if let Some(f) = st.by_id_mut(field)
                && let Some((id, slot)) = &mut f.validation
                && *id == token
            {
                *slot = Some(task);
                return true;
            }
            false
        });
        if !matches!(stored, Ok(true)) {
            task.cancel();
        }
    }
}
