//! Windows console input polling (`PeekConsoleInputW` / `ReadConsoleInputW` + UTF-16 decoding)
//! and stdout writing for [`super::TtyDriver`].

use std::io::{self, Write};
use std::os::windows::io::AsRawHandle;
use std::sync::atomic::Ordering;

use windows_sys::Win32::Foundation::{
    ERROR_BROKEN_PIPE, ERROR_INVALID_HANDLE, WAIT_FAILED, WAIT_OBJECT_0,
};
use windows_sys::Win32::Storage::FileSystem::ReadFile;
use windows_sys::Win32::System::Console::{
    PeekConsoleInputW, ReadConsoleInputW, INPUT_RECORD, KEY_EVENT, STD_INPUT_HANDLE,
    WINDOW_BUFFER_SIZE_EVENT,
};
use windows_sys::Win32::System::Threading::{WaitForMultipleObjects, INFINITE};

use super::super::{TtyRead, SIG_RESIZE};
use super::{standard_handle, TtyDriver};

impl TtyDriver {
    fn drain_pending(&mut self, buf: &mut [u8]) -> usize {
        let avail = self.pending_bytes.len().saturating_sub(self.pending_off);
        if avail == 0 {
            return 0;
        }
        let n = avail.min(buf.len());
        buf[..n].copy_from_slice(&self.pending_bytes[self.pending_off..self.pending_off + n]);
        self.pending_off += n;
        if self.pending_off >= self.pending_bytes.len() {
            self.pending_bytes.clear();
            self.pending_off = 0;
        }
        n
    }

    /// Polls console input for up to `timeout_ms` milliseconds, draining `INPUT_RECORD`s via
    /// `PeekConsoleInputW`/`ReadConsoleInputW` (handling `WINDOW_BUFFER_SIZE_EVENT` ->
    /// `SIG_RESIZE` and UTF-16 `KEY_EVENT` bytes without dropping repeats or small buffers).
    pub fn read_input(&mut self, buf: &mut [u8], timeout_ms: i32) -> io::Result<TtyRead> {
        if buf.is_empty() {
            return Ok(TtyRead::Timeout);
        }
        let buffered = self.drain_pending(buf);
        if buffered > 0 {
            return Ok(TtyRead::Bytes(buffered));
        }

        let wait_ms = if timeout_ms < 0 { INFINITE } else { timeout_ms as u32 };
        // SAFETY: Win32 console wait + non-blocking Peek/ReadConsoleInputW (with ReadFile fallback for pipes).
        unsafe {
            let h_in = standard_handle(STD_INPUT_HANDLE)?;
            let handles = [h_in, self.wake.event.as_raw_handle()];
            let wait_res = WaitForMultipleObjects(2, handles.as_ptr(), 0, wait_ms);
            if wait_res == WAIT_FAILED {
                return Err(io::Error::last_os_error());
            }
            if wait_res != WAIT_OBJECT_0 {
                return Ok(TtyRead::Timeout);
            }

            let mut records: [INPUT_RECORD; 64] = core::mem::zeroed();
            let mut avail = 0u32;
            if PeekConsoleInputW(h_in, records.as_mut_ptr(), records.len() as u32, &mut avail)
                == 0
            {
                let err = io::Error::last_os_error();
                let raw = err.raw_os_error().unwrap_or(0) as u32;
                if raw == ERROR_BROKEN_PIPE {
                    return Ok(TtyRead::Eof);
                }
                if raw == ERROR_INVALID_HANDLE {
                    let mut read = 0u32;
                    if ReadFile(
                        h_in,
                        buf.as_mut_ptr(),
                        buf.len().min(u32::MAX as usize) as u32,
                        &mut read,
                        core::ptr::null_mut(),
                    ) == 0
                    {
                        let rerr = io::Error::last_os_error();
                        if rerr.raw_os_error() == Some(ERROR_BROKEN_PIPE as i32) {
                            return Ok(TtyRead::Eof);
                        }
                        return Err(rerr);
                    }
                    return Ok(if read == 0 { TtyRead::Eof } else { TtyRead::Bytes(read as usize) });
                }
                return Err(err);
            }
            if avail == 0 {
                return Ok(TtyRead::Timeout);
            }

            let max_recs = avail.min(records.len() as u32);
            let mut count = 0u32;
            if ReadConsoleInputW(h_in, records.as_mut_ptr(), max_recs, &mut count) == 0 {
                return Err(io::Error::last_os_error());
            }

            let mut written = 0usize;
            for rec in &records[..count as usize] {
                match u32::from(rec.EventType) {
                    WINDOW_BUFFER_SIZE_EVENT => {
                        SIG_RESIZE.store(true, Ordering::Release);
                    }
                    KEY_EVENT => {
                        let ke = rec.Event.KeyEvent;
                        if ke.bKeyDown == 0 {
                            continue;
                        }
                        let code_unit = ke.uChar.UnicodeChar;
                        if code_unit == 0 {
                            continue;
                        }
                        let repeat = usize::from(ke.wRepeatCount.max(1));
                        let ch = if (0xD800..=0xDBFF).contains(&code_unit) {
                            self.pending_high_surrogate = Some(code_unit);
                            continue;
                        } else if (0xDC00..=0xDFFF).contains(&code_unit) {
                            if let Some(hi) = self.pending_high_surrogate.take() {
                                let combined = 0x10000
                                    + ((u32::from(hi - 0xD800) << 10)
                                        | u32::from(code_unit - 0xDC00));
                                char::from_u32(combined)
                            } else {
                                None
                            }
                        } else {
                            self.pending_high_surrogate = None;
                            char::from_u32(u32::from(code_unit))
                        };
                        if let Some(c) = ch {
                            let mut tmp = [0u8; 4];
                            let encoded = c.encode_utf8(&mut tmp).as_bytes();
                            for _ in 0..repeat {
                                if self.pending_bytes.is_empty()
                                    && written + encoded.len() <= buf.len()
                                {
                                    buf[written..written + encoded.len()].copy_from_slice(encoded);
                                    written += encoded.len();
                                } else {
                                    self.pending_bytes.extend_from_slice(encoded);
                                }
                            }
                        }
                    }
                    _ => {}
                }
            }
            if written == 0 && !self.pending_bytes.is_empty() {
                written = self.drain_pending(buf);
            }
            if written > 0 {
                Ok(TtyRead::Bytes(written))
            } else {
                Ok(TtyRead::Timeout)
            }
        }
    }

    /// Writes all bytes to stdout and flushes.
    pub fn write_all(&mut self, bytes: &[u8]) -> io::Result<()> {
        let mut out = io::stdout().lock();
        out.write_all(bytes)?;
        out.flush()
    }
}
