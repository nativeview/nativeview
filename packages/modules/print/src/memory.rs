//! Headless / Skia in-memory [`MemoryPrint`] provider for deterministic unit tests, preview
//! tooling, and non-OS-dialog environments.

use std::sync::{Mutex, MutexGuard};

use nativeview_abi::NvModStatus;

use crate::spec::{
    PrintAsyncBackend, PrintBackend, PrintCapabilities, PrintOptions, PrintOutcome, PrintResult,
};
use crate::validate::{validate_html, validate_options, validate_pdf_bytes};

type Done = Box<dyn FnOnce(Result<PrintResult, NvModStatus>) + Send>;

/// Recorded payload kind submitted to [`MemoryPrint`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PrintJobKind {
    Current,
    Pdf(Vec<u8>),
    Html(String),
}

/// Snapshot of a print job submitted to [`MemoryPrint`].
#[derive(Debug, Clone, PartialEq)]
pub struct RecordedPrintJob {
    pub id: u64,
    pub kind: PrintJobKind,
    pub options: PrintOptions,
}

struct State {
    capabilities: PrintCapabilities,
    auto_complete: Option<PrintOutcome>,
    serial: u64,
    active: Option<(u64, Done)>,
    jobs: Vec<RecordedPrintJob>,
}

impl Default for State {
    fn default() -> Self {
        Self {
            capabilities: PrintCapabilities {
                can_print: true,
                supports_pdf: true,
                supports_html: true,
                supports_current_page: true,
                supports_duplex: true,
                supports_color_mode: true,
            },
            auto_complete: None,
            serial: 0,
            active: None,
            jobs: Vec::new(),
        }
    }
}

/// Headless / Skia test provider recording every submitted print job and enforcing single-active
/// dialog exclusivity, input validation, and explicit completion or cancellation.
#[derive(Default)]
pub struct MemoryPrint(Mutex<State>);

impl MemoryPrint {
    fn state(&self) -> MutexGuard<'_, State> {
        self.0
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    /// Creates a [`MemoryPrint`] that immediately settles every valid print job with `outcome`.
    pub fn auto_completing(outcome: PrintOutcome) -> Self {
        let host = Self::default();
        host.state().auto_complete = Some(outcome);
        host
    }

    /// Overrides the reported [`PrintCapabilities`].
    pub fn set_capabilities(&self, capabilities: PrintCapabilities) {
        self.state().capabilities = capabilities;
    }

    /// Returns a snapshot of all print jobs accepted so far.
    pub fn recorded_jobs(&self) -> Vec<RecordedPrintJob> {
        self.state().jobs.clone()
    }

    // Both invoking and destroying an arbitrary completion can reenter this host.
    fn take_completion(&self, id: u64) -> Option<Done> {
        let mut state = self.state();
        if state.active.as_ref()?.0 != id {
            return None;
        }
        state.active.take().map(|(_, done)| done)
    }

    /// Completes the active job `id` with `result`. Returns `false` if `id` is stale or inactive.
    pub fn complete(&self, id: u64, result: Result<PrintResult, NvModStatus>) -> bool {
        let done = self.take_completion(id);
        if let Some(cb) = done {
            cb(result);
            true
        } else {
            false
        }
    }

    fn enqueue(&self, kind: PrintJobKind, options: PrintOptions, done: Done) -> Option<u64> {
        if let Err(status) = validate_options(&options) {
            done(Err(status));
            return None;
        }
        let mut st = self.state();
        if !st.capabilities.can_print {
            drop(st);
            done(Err(NvModStatus::Unsupported));
            return None;
        }
        let supported = match &kind {
            PrintJobKind::Current => st.capabilities.supports_current_page,
            PrintJobKind::Pdf(_) => st.capabilities.supports_pdf,
            PrintJobKind::Html(_) => st.capabilities.supports_html,
        };
        if !supported {
            drop(st);
            done(Err(NvModStatus::Unsupported));
            return None;
        }
        if st.active.is_some() {
            drop(st);
            done(Err(NvModStatus::InvalidArg));
            return None;
        }
        let id = st.serial.wrapping_add(1).max(1);
        st.serial = id;
        st.jobs.push(RecordedPrintJob { id, kind, options });
        if let Some(outcome) = st.auto_complete {
            drop(st);
            done(Ok(PrintResult {
                outcome,
                job_id: Some(format!("memory-job-{id}")),
            }));
            return None;
        }
        st.active = Some((id, done));
        Some(id)
    }
}

impl PrintBackend for MemoryPrint {
    fn capabilities(&self) -> Result<PrintCapabilities, NvModStatus> {
        Ok(self.state().capabilities)
    }

    fn cancel_active(&self) -> Result<(), NvModStatus> {
        let pending = self.state().active.take();
        if let Some((_, done)) = pending {
            done(Err(NvModStatus::Cancelled));
        }
        Ok(())
    }
}

impl PrintAsyncBackend for MemoryPrint {
    fn print_current(&self, options: PrintOptions, done: Done) -> Option<u64> {
        self.enqueue(PrintJobKind::Current, options, done)
    }

    fn print_pdf(&self, pdf_bytes: &[u8], options: PrintOptions, done: Done) -> Option<u64> {
        if let Err(status) = validate_pdf_bytes(pdf_bytes) {
            done(Err(status));
            return None;
        }
        self.enqueue(PrintJobKind::Pdf(pdf_bytes.to_vec()), options, done)
    }

    fn print_html(&self, html: &str, options: PrintOptions, done: Done) -> Option<u64> {
        if let Err(status) = validate_html(html) {
            done(Err(status));
            return None;
        }
        self.enqueue(PrintJobKind::Html(html.to_owned()), options, done)
    }

    fn cancel(&self, id: u64) {
        drop(self.take_completion(id));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;

    #[test]
    fn cancelled_callback_captures_are_dropped_outside_the_state_lock() {
        struct Capture {
            host: Arc<MemoryPrint>,
        }
        impl Drop for Capture {
            fn drop(&mut self) {
                assert!(
                    self.host.0.try_lock().is_ok(),
                    "reentrant cancellation would deadlock"
                );
            }
        }
        let host = Arc::new(MemoryPrint::default());
        let capture = Capture {
            host: Arc::clone(&host),
        };
        let id = host
            .print_current(PrintOptions::new(""), Box::new(move |_| drop(capture)))
            .expect("queued");
        host.cancel(id);
    }
}
