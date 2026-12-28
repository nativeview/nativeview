//! OSC 52 terminal clipboard transport, [`TextExchange`] adapter, and global Direct-FFI
//! [`ClipboardService`] registration for `nativeview-tui-shell`.

use std::io;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use nativeview_abi::{NvModStatus, OwnedHostOps};
use nativeview_backend_tui::terminal::input::{TerminalInput, VtInputDecoder};
use nativeview_backend_tui::terminal::tty::{TerminalSize, TtyDriver, TtyRead, TtyWakeHandle};
use nativeview_clipboard::osc52::{extract_query_target, target_matches};
use nativeview_clipboard::{
    ClipboardBackend, ClipboardService, NvModClipboardHostOps, Osc52Clipboard, Osc52Transport,
};
use nativeview_engine::TextExchange;

/// Shared single-threaded terminal I/O bundle owning the raw TTY driver, VT decoder, and buffered
/// input queue so synchronous OSC 52 clipboard reads can poll for replies without dropping
/// interleaved user input events.
pub(crate) struct TerminalIo {
    pub(crate) tty: TtyDriver,
    pub(crate) decoder: VtInputDecoder,
    pub(crate) pending: Vec<TerminalInput>,
}

impl TerminalIo {
    pub(crate) fn new(
        tty: TtyDriver,
        decoder: VtInputDecoder,
        pending: Vec<TerminalInput>,
    ) -> Self {
        Self {
            tty,
            decoder,
            pending,
        }
    }

    pub(crate) fn window_size(&self) -> io::Result<TerminalSize> {
        self.tty.window_size()
    }

    pub(crate) fn write_all(&mut self, bytes: &[u8]) -> io::Result<()> {
        self.tty.write_all(bytes)
    }

    pub(crate) fn drain_pending_into(&mut self, out: &mut Vec<TerminalInput>) {
        for ev in &self.pending {
            if matches!(ev, TerminalInput::Probe(_) | TerminalInput::Osc52 { .. }) {
                self.tty.note_query_reply();
            }
        }
        out.append(&mut self.pending);
    }
}

/// RAII counter guard incremented before waking the main loop and decremented right after
/// acquiring `TerminalIo` so the main loop never parks in `poll(-1)` while a caller waits on it.
struct IoWaiterGuard<'a>(&'a AtomicUsize);

impl<'a> IoWaiterGuard<'a> {
    fn new(counter: &'a AtomicUsize) -> Self {
        counter.fetch_add(1, Ordering::SeqCst);
        Self(counter)
    }
}

impl Drop for IoWaiterGuard<'_> {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::SeqCst);
    }
}

/// [`Osc52Transport`] backed by the live [`TerminalIo`] TTY + [`VtInputDecoder`].
pub(crate) struct TtyOsc52Transport {
    io: Arc<Mutex<TerminalIo>>,
    wake: TtyWakeHandle,
    io_waiters: Arc<AtomicUsize>,
}

impl TtyOsc52Transport {
    pub(crate) fn new(
        io: Arc<Mutex<TerminalIo>>,
        wake: TtyWakeHandle,
        io_waiters: Arc<AtomicUsize>,
    ) -> Self {
        Self {
            io,
            wake,
            io_waiters,
        }
    }

    fn lock_io(&self) -> std::sync::MutexGuard<'_, TerminalIo> {
        let _waiter = IoWaiterGuard::new(&self.io_waiters);
        self.wake.wake();
        self.io.lock().unwrap_or_else(|e| e.into_inner())
    }
}

impl Osc52Transport for TtyOsc52Transport {
    fn write_sequence(&self, seq: &[u8]) -> Result<(), NvModStatus> {
        let mut guard = self.lock_io();
        if guard.tty.is_linear() {
            return Err(NvModStatus::Unsupported);
        }
        guard.tty.write_all(seq).map_err(|_| NvModStatus::IoError)
    }

    fn query_sequence(
        &self,
        query: &[u8],
        timeout: Duration,
    ) -> Result<Option<String>, NvModStatus> {
        const STREAM_EXTEND: Duration = Duration::from_millis(40);
        const MAX_STREAM_WAIT: Duration = Duration::from_millis(250);

        let expected_target = extract_query_target(query);
        let mut guard = self.lock_io();
        if guard.tty.is_linear() {
            return Err(NvModStatus::Unsupported);
        }
        guard
            .tty
            .write_all(query)
            .map_err(|_| NvModStatus::IoError)?;

        let start = Instant::now();
        let mut deadline = start + timeout;
        let max_deadline = start + timeout.max(MAX_STREAM_WAIT);
        let mut read_buf = [0u8; 4096];
        let mut decoded = Vec::new();

        loop {
            let now = Instant::now();
            if now >= deadline {
                guard.tty.note_query();
                return Ok(None);
            }
            let rem_ms = (deadline - now).as_millis().clamp(1, 20) as i32;
            let n = match guard.tty.read_input(&mut read_buf, rem_ms) {
                Ok(TtyRead::Bytes(n)) => n,
                Ok(TtyRead::Timeout) => continue,
                Ok(TtyRead::Eof) => return Ok(None),
                Err(_) => return Err(NvModStatus::IoError),
            };
            guard.decoder.feed(&read_buf[..n]);
            decoded.clear();
            guard.decoder.drain_into(&mut decoded);

            let mut reply = None;
            for ev in decoded.drain(..) {
                if reply.is_none()
                    && let TerminalInput::Osc52 { ref target, .. } = ev
                    && target_matches(target, expected_target)
                    && let TerminalInput::Osc52 { payload, .. } = ev
                {
                    reply = Some(payload);
                    continue;
                }
                guard.pending.push(ev);
            }
            if let Some(payload) = reply {
                return Ok(Some(payload));
            }
            // Extend deadline in bounded chunks while a large OSC 52 reply is actively streaming.
            if guard.decoder.is_in_osc() {
                deadline = (Instant::now() + STREAM_EXTEND).min(max_deadline);
            }
        }
    }
}

/// [`TextExchange`] adapter forwarding editable-control copy/cut/paste to [`Osc52Clipboard`].
pub(crate) struct Osc52TextExchange<T: Osc52Transport = TtyOsc52Transport> {
    clipboard: Arc<Osc52Clipboard<T>>,
}

impl<T: Osc52Transport> Osc52TextExchange<T> {
    pub(crate) fn new(clipboard: Arc<Osc52Clipboard<T>>) -> Self {
        Self { clipboard }
    }

    /// Returns the wire target token (`"c"` or `"p"`) configured on the backing OSC 52 clipboard.
    #[inline]
    pub(crate) fn target_str(&self) -> &'static str {
        self.clipboard.target().as_str()
    }

    /// Ingests an asynchronous/delayed OSC 52 reply received in the main event loop.
    pub(crate) fn ingest_reply(&self, payload: &str) {
        let _ = self.clipboard.ingest_reply(payload);
    }
}

impl<T: Osc52Transport> TextExchange for Osc52TextExchange<T> {
    fn get_text(&mut self) -> Option<String> {
        self.clipboard.read_text().ok().flatten()
    }

    fn set_text(&mut self, text: &str) -> bool {
        self.clipboard.write_text(text).is_ok()
    }
}

/// RAII guard unregistering the global Direct-FFI [`ClipboardService`] ops table on exit.
pub(crate) struct ClipboardOpsGuard {
    ops: OwnedHostOps<NvModClipboardHostOps>,
}

impl Drop for ClipboardOpsGuard {
    fn drop(&mut self) {
        self.ops.unregister_global();
    }
}

/// Registers `clipboard` as the global Direct-FFI [`ClipboardService`] provider so app calls to
/// `DirectClipboardClient` / `nativeview-clipboard` use OSC 52 over the live terminal.
pub(crate) fn register_global_clipboard(
    clipboard: &Arc<Osc52Clipboard<TtyOsc52Transport>>,
) -> ClipboardOpsGuard {
    let service = ClipboardService::new(Arc::clone(clipboard));
    let ops = service.host_ops();
    let _ = ops.register_global();
    ClipboardOpsGuard { ops }
}
