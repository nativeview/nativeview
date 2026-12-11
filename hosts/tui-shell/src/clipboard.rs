//! OSC 52 terminal clipboard transport, [`TextExchange`] adapter, and global Direct-FFI
//! [`ClipboardService`] registration for `nativeview-tui-shell`.

use std::io;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use nativeview_abi::{NvModStatus, OwnedHostOps};
use nativeview_backend_tui::terminal::input::{TerminalInput, VtInputDecoder};
use nativeview_backend_tui::terminal::tty::{TerminalSize, TtyDriver, TtyRead};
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
        out.append(&mut self.pending);
    }
}

/// [`Osc52Transport`] backed by the live [`TerminalIo`] TTY + [`VtInputDecoder`].
pub(crate) struct TtyOsc52Transport {
    io: Arc<Mutex<TerminalIo>>,
}

impl TtyOsc52Transport {
    pub(crate) fn new(io: Arc<Mutex<TerminalIo>>) -> Self {
        Self { io }
    }
}

impl Osc52Transport for TtyOsc52Transport {
    fn write_sequence(&self, seq: &[u8]) -> Result<(), NvModStatus> {
        let mut guard = self.io.lock().unwrap_or_else(|e| e.into_inner());
        guard.tty.write_all(seq).map_err(|_| NvModStatus::IoError)
    }

    fn query_sequence(
        &self,
        query: &[u8],
        timeout: Duration,
    ) -> Result<Option<String>, NvModStatus> {
        let mut guard = self.io.lock().unwrap_or_else(|e| e.into_inner());
        guard
            .tty
            .write_all(query)
            .map_err(|_| NvModStatus::IoError)?;

        let deadline = Instant::now() + timeout;
        let mut read_buf = [0u8; 4096];
        let mut decoded = Vec::new();

        loop {
            let now = Instant::now();
            if now >= deadline {
                return Ok(None);
            }
            let rem_ms = (deadline - now).as_millis().min(20) as i32;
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
        }
    }
}

/// [`TextExchange`] adapter forwarding editable-control copy/cut/paste to [`Osc52Clipboard`].
pub(crate) struct Osc52TextExchange {
    clipboard: Arc<Osc52Clipboard<TtyOsc52Transport>>,
}

impl Osc52TextExchange {
    pub(crate) fn new(clipboard: Arc<Osc52Clipboard<TtyOsc52Transport>>) -> Self {
        Self { clipboard }
    }

    /// Ingests an asynchronous/delayed OSC 52 reply received in the main event loop.
    pub(crate) fn ingest_reply(&self, payload: &str) {
        let _ = self.clipboard.ingest_reply(payload);
    }
}

impl TextExchange for Osc52TextExchange {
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
