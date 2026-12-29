//! Windows ConPTY / VT console driver with lock-free panic restoration and UTF-16 input buffering.

mod input;

use std::io::{self, Write};
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use std::sync::atomic::Ordering;
use std::sync::{Arc, Mutex};

use windows_sys::Win32::Foundation::{HANDLE, INVALID_HANDLE_VALUE};
use windows_sys::Win32::Storage::FileSystem::WriteFile;
use windows_sys::Win32::System::Console::{
    GetConsoleMode, GetConsoleScreenBufferInfo, GetStdHandle, SetConsoleCtrlHandler,
    SetConsoleMode, CONSOLE_SCREEN_BUFFER_INFO, CTRL_BREAK_EVENT, CTRL_CLOSE_EVENT, CTRL_C_EVENT,
    ENABLE_ECHO_INPUT, ENABLE_EXTENDED_FLAGS, ENABLE_LINE_INPUT, ENABLE_PROCESSED_INPUT,
    ENABLE_PROCESSED_OUTPUT, ENABLE_QUICK_EDIT_MODE, ENABLE_VIRTUAL_TERMINAL_INPUT,
    ENABLE_VIRTUAL_TERMINAL_PROCESSING, ENABLE_WINDOW_INPUT, STD_HANDLE, STD_INPUT_HANDLE,
    STD_OUTPUT_HANDLE,
};
use windows_sys::Win32::System::Threading::{CreateEventW, SetEvent};

use super::{
    install_panic_hook_once, QueryTracker, TerminalSize, ALT_SCREEN_ACTIVE, ENTER_TUI_MODES,
    ENTER_TUI_MODES_NO_ALT, GUARD_ACTIVE, KITTY_KB_ACTIVE, KITTY_KB_POP, LEAVE_TUI_MODES,
    LEAVE_TUI_MODES_NO_ALT, MAX_TERMINAL_DIM, SIG_EXIT, SIG_RESIZE,
};

#[inline]
fn is_valid_handle(h: HANDLE) -> bool {
    !h.is_null() && h != INVALID_HANDLE_VALUE
}

pub(super) fn standard_handle(kind: STD_HANDLE) -> io::Result<HANDLE> {
    // SAFETY: GetStdHandle borrows a process handle. The caller must not close it.
    let handle = unsafe { GetStdHandle(kind) };
    if handle == INVALID_HANDLE_VALUE {
        Err(io::Error::last_os_error())
    } else if handle.is_null() {
        Err(io::Error::new(
            io::ErrorKind::NotConnected,
            "missing standard console handle",
        ))
    } else {
        Ok(handle)
    }
}

/// Thread-safe handle that wakes a blocked [`TtyDriver::read_input`] call immediately.
#[derive(Clone)]
pub struct TtyWakeHandle {
    pub(super) event: Arc<OwnedHandle>,
}

impl TtyWakeHandle {
    fn new() -> io::Result<Self> {
        // SAFETY: No name or security attributes. The event auto-resets after one wait.
        let raw = unsafe { CreateEventW(core::ptr::null(), 0, 0, core::ptr::null()) };
        if raw.is_null() {
            return Err(io::Error::last_os_error());
        }
        // SAFETY: CreateEventW transferred a fresh handle that must be closed once with CloseHandle.
        let event = unsafe { OwnedHandle::from_raw_handle(raw) };
        Ok(Self { event: Arc::new(event) })
    }

    /// Signals the TTY wait loop to wake up immediately.
    pub fn wake(&self) {
        // SAFETY: The shared owner keeps the event alive through SetEvent.
        unsafe {
            let _ = SetEvent(self.event.as_raw_handle());
        }
    }
}

static SAVED_MODES: Mutex<Option<(u32, u32)>> = Mutex::new(None);
static ACTIVE_WAKE_EVENT: Mutex<Option<TtyWakeHandle>> = Mutex::new(None);

unsafe extern "system" fn ctrl_handler(ctrl_type: u32) -> i32 {
    if matches!(ctrl_type, CTRL_C_EVENT | CTRL_BREAK_EVENT | CTRL_CLOSE_EVENT) {
        SIG_EXIT.store(true, Ordering::Release);
        if let Some(ev) = ACTIVE_WAKE_EVENT
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .as_ref()
        {
            ev.wake();
        }
        return 1;
    }
    0
}

unsafe extern "system" fn child_wait_ctrl_handler(ctrl_type: u32) -> i32 {
    if matches!(ctrl_type, CTRL_C_EVENT | CTRL_BREAK_EVENT) {
        return 1;
    }
    0
}

pub(super) struct ChildWaitSignalGuard;

impl ChildWaitSignalGuard {
    pub(super) fn install() -> Self {
        // SAFETY: installs a parent-only no-op CTRL_C/CTRL_BREAK handler after child spawn so
        // break events sent to the shared console group do not terminate the parent while waiting.
        unsafe {
            SetConsoleCtrlHandler(Some(child_wait_ctrl_handler), 1);
        }
        Self
    }
}

impl Drop for ChildWaitSignalGuard {
    fn drop(&mut self) {
        // SAFETY: removes the temporary child-wait ctrl handler before `unpark()`.
        unsafe {
            SetConsoleCtrlHandler(Some(child_wait_ctrl_handler), 0);
        }
    }
}

#[inline]
const fn raw_console_modes(orig_in: u32, orig_out: u32) -> (u32, u32) {
    let raw_in = (orig_in
        & !(ENABLE_ECHO_INPUT
            | ENABLE_LINE_INPUT
            | ENABLE_PROCESSED_INPUT
            | ENABLE_QUICK_EDIT_MODE))
        | ENABLE_EXTENDED_FLAGS
        | ENABLE_WINDOW_INPUT
        | ENABLE_VIRTUAL_TERMINAL_INPUT;
    let raw_out = orig_out | ENABLE_PROCESSED_OUTPUT | ENABLE_VIRTUAL_TERMINAL_PROCESSING;
    (raw_in, raw_out)
}

/// Writes `bytes` directly to `STD_OUTPUT_HANDLE` via Win32 `WriteFile`, avoiding
/// `io::stdout().lock()` so panic-hook restoration never deadlocks when stdout's mutex is held.
fn write_all_raw_stdout(mut bytes: &[u8]) {
    // SAFETY: queries current standard output handle and writes directly via `WriteFile`.
    unsafe {
        let h_out = GetStdHandle(STD_OUTPUT_HANDLE);
        if !is_valid_handle(h_out) {
            return;
        }
        while !bytes.is_empty() {
            let chunk = bytes.len().min(u32::MAX as usize) as u32;
            let mut written = 0u32;
            if WriteFile(h_out, bytes.as_ptr(), chunk, &mut written, core::ptr::null_mut()) == 0
                || written == 0
            {
                break;
            }
            bytes = &bytes[written as usize..];
        }
    }
}

pub(super) fn restore_terminal_global() {
    if !GUARD_ACTIVE.swap(false, Ordering::AcqRel) {
        return;
    }
    if KITTY_KB_ACTIVE.swap(false, Ordering::AcqRel) {
        write_all_raw_stdout(KITTY_KB_POP);
    }
    let leave_seq = if ALT_SCREEN_ACTIVE.swap(false, Ordering::AcqRel) {
        LEAVE_TUI_MODES
    } else {
        LEAVE_TUI_MODES_NO_ALT
    };
    if !super::LINEAR_ACTIVE.swap(false, Ordering::AcqRel) {
        write_all_raw_stdout(leave_seq);
    }

    // SAFETY: Unregistering our ctrl handler and restoring previously captured console modes.
    unsafe {
        SetConsoleCtrlHandler(Some(ctrl_handler), 0);
        *ACTIVE_WAKE_EVENT.lock().unwrap_or_else(|e| e.into_inner()) = None;

        let mut guard = SAVED_MODES.lock().unwrap_or_else(|e| e.into_inner());
        if let Some((in_mode, out_mode)) = guard.take() {
            let h_in = GetStdHandle(STD_INPUT_HANDLE);
            let h_out = GetStdHandle(STD_OUTPUT_HANDLE);
            if is_valid_handle(h_in) {
                SetConsoleMode(h_in, in_mode);
            }
            if is_valid_handle(h_out) {
                SetConsoleMode(h_out, out_mode);
            }
        }
    }
}

/// RAII Windows ConPTY / VT console driver. Only the wake event belongs to the driver.
/// Borrow the process standard handles for each operation, as in panic restoration.
pub struct TtyDriver {
    pub(super) wake: TtyWakeHandle,
    pub(super) pending_high_surrogate: Option<u16>,
    pub(super) pending_bytes: Vec<u8>,
    pub(super) pending_off: usize,
    pub(super) alt_screen: bool,
    pub(super) parked: bool,
    pub(super) queries: QueryTracker,
}

impl TtyDriver {
    /// Enters raw VT console mode (disabling QuickEdit, enabling `ENABLE_WINDOW_INPUT` and VT
    /// input/output) + alternate screen, installing a ctrl handler and one-shot panic hook.
    pub fn enter() -> io::Result<Self> {
        Self::enter_with_mode(true)
    }

    /// Enters raw VT console mode in either alternate screen (`alt_screen == true`) or inline
    /// scrollback mode (`alt_screen == false`, no `\x1b[?1049h`, SGR mouse reporting disabled),
    /// installing a ctrl handler and one-shot panic hook.
    pub fn enter_with_mode(alt_screen: bool) -> io::Result<Self> {
        Self::enter_raw(alt_screen, false)
    }

    pub(super) fn enter_raw(alt_screen: bool, linear: bool) -> io::Result<Self> {
        SIG_EXIT.store(false, Ordering::Relaxed);
        SIG_RESIZE.store(false, Ordering::Relaxed);

        let wake = TtyWakeHandle::new()?;

        // SAFETY: Standard Win32 console mode setup for raw VT I/O with rollback on partial failure.
        unsafe {
            let h_in = standard_handle(STD_INPUT_HANDLE)?;
            let h_out = standard_handle(STD_OUTPUT_HANDLE)?;
            let mut orig_in = 0u32;
            let mut orig_out = 0u32;
            if GetConsoleMode(h_in, &mut orig_in) == 0 || GetConsoleMode(h_out, &mut orig_out) == 0
            {
                return Err(io::Error::last_os_error());
            }

            {
                let mut guard = SAVED_MODES.lock().unwrap_or_else(|e| e.into_inner());
                *guard = Some((orig_in, orig_out));
            }

            let (raw_in, raw_out) = raw_console_modes(orig_in, orig_out);
            if SetConsoleMode(h_in, raw_in) == 0 {
                let err = io::Error::last_os_error();
                *SAVED_MODES.lock().unwrap_or_else(|e| e.into_inner()) = None;
                return Err(err);
            }
            if SetConsoleMode(h_out, raw_out) == 0 {
                let err = io::Error::last_os_error();
                SetConsoleMode(h_in, orig_in);
                *SAVED_MODES.lock().unwrap_or_else(|e| e.into_inner()) = None;
                return Err(err);
            }
            *ACTIVE_WAKE_EVENT.lock().unwrap_or_else(|e| e.into_inner()) = Some(wake.clone());
            SetConsoleCtrlHandler(Some(ctrl_handler), 1);
        }

        super::LINEAR_ACTIVE.store(linear, Ordering::Release);
        ALT_SCREEN_ACTIVE.store(alt_screen, Ordering::Release);
        GUARD_ACTIVE.store(true, Ordering::Release);
        install_panic_hook_once();

        let enter_seq = if linear {
            &[][..]
        } else if alt_screen {
            ENTER_TUI_MODES
        } else {
            ENTER_TUI_MODES_NO_ALT
        };
        let write_res = {
            let mut out = io::stdout().lock();
            out.write_all(enter_seq).and_then(|()| out.flush())
        };
        if let Err(e) = write_res {
            restore_terminal_global();
            return Err(e);
        }

        Ok(Self {
            wake,
            pending_high_surrogate: None,
            pending_bytes: Vec::new(),
            pending_off: 0,
            alt_screen,
            parked: false,
            queries: QueryTracker::default(),
        })
    }

    pub(super) fn park_platform(&mut self) -> io::Result<()> {
        let (orig_in, orig_out) = SAVED_MODES
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .ok_or_else(|| io::Error::other("missing saved console modes for TTY park"))?;
        let (raw_in, _) = raw_console_modes(orig_in, orig_out);
        // SAFETY: restoring previously captured console modes (without consuming `SAVED_MODES`)
        // with rollback of `h_in` if `h_out` fails, then unregistering `ctrl_handler` while parked.
        unsafe {
            let h_in = standard_handle(STD_INPUT_HANDLE)?;
            let h_out = standard_handle(STD_OUTPUT_HANDLE)?;
            if SetConsoleMode(h_in, orig_in) == 0 {
                return Err(io::Error::last_os_error());
            }
            if SetConsoleMode(h_out, orig_out) == 0 {
                let err = io::Error::last_os_error();
                SetConsoleMode(h_in, raw_in);
                return Err(err);
            }
            SetConsoleCtrlHandler(Some(ctrl_handler), 0);
        }
        self.pending_high_surrogate = None;
        self.pending_bytes.clear();
        self.pending_off = 0;
        Ok(())
    }

    pub(super) fn unpark_platform(&mut self) -> io::Result<()> {
        let (orig_in, orig_out) = SAVED_MODES
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .ok_or_else(|| io::Error::other("missing saved console modes for TTY unpark"))?;
        let (raw_in, raw_out) = raw_console_modes(orig_in, orig_out);
        // SAFETY: re-fetching standard console handles, re-applying raw VT console modes before
        // emitting escapes, and re-registering our ctrl handler.
        unsafe {
            let h_in = standard_handle(STD_INPUT_HANDLE)?;
            let h_out = standard_handle(STD_OUTPUT_HANDLE)?;
            if SetConsoleMode(h_in, raw_in) == 0 {
                return Err(io::Error::last_os_error());
            }
            if SetConsoleMode(h_out, raw_out) == 0 {
                let err = io::Error::last_os_error();
                SetConsoleMode(h_in, orig_in);
                return Err(err);
            }
            SetConsoleCtrlHandler(Some(ctrl_handler), 1);
        }
        Ok(())
    }

    /// Returns a cloneable [`TtyWakeHandle`] that interrupts [`Self::read_input`] immediately.
    pub fn wake_handle(&self) -> TtyWakeHandle {
        self.wake.clone()
    }

    /// Queries current console screen buffer columns and rows, clamped to plausible bounds.
    pub fn window_size(&self) -> io::Result<TerminalSize> {
        // SAFETY: Queries active screen buffer window dimensions.
        unsafe {
            let mut info: CONSOLE_SCREEN_BUFFER_INFO = core::mem::zeroed();
            if GetConsoleScreenBufferInfo(standard_handle(STD_OUTPUT_HANDLE)?, &mut info) == 0 {
                return Err(io::Error::last_os_error());
            }
            let cols = (i32::from(info.srWindow.Right) - i32::from(info.srWindow.Left) + 1)
                .clamp(1, i32::from(MAX_TERMINAL_DIM)) as u16;
            let rows = (i32::from(info.srWindow.Bottom) - i32::from(info.srWindow.Top) + 1)
                .clamp(1, i32::from(MAX_TERMINAL_DIM)) as u16;
            Ok(TerminalSize { cols, rows, pixel_width: 0, pixel_height: 0 }.clamp_plausible())
        }
    }
}

impl Drop for TtyDriver {
    fn drop(&mut self) {
        if self.parked {
            ALT_SCREEN_ACTIVE.store(false, Ordering::Release);
            // SAFETY: unregistering ctrl handler and releasing saved console state on final Drop.
            unsafe {
                SetConsoleCtrlHandler(Some(ctrl_handler), 0);
            }
            *ACTIVE_WAKE_EVENT.lock().unwrap_or_else(|e| e.into_inner()) = None;
            let _ = SAVED_MODES
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .take();
        } else {
            restore_terminal_global();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wake_handle_can_share_the_driver_and_wake_one_wait_from_another_thread() {
        use windows_sys::Win32::Foundation::{WAIT_OBJECT_0, WAIT_TIMEOUT};
        use windows_sys::Win32::System::Threading::WaitForSingleObject;

        fn assert_send<T: Send>() {}
        assert_send::<TtyDriver>();

        let receiver = TtyWakeHandle::new().expect("create wake event");
        let sender = receiver.clone();
        std::thread::spawn(move || sender.wake())
            .join()
            .expect("wake thread");
        // SAFETY: The receiver owns the event through both nonblocking waits.
        unsafe {
            let event = receiver.event.as_raw_handle();
            assert_eq!(WaitForSingleObject(event, 0), WAIT_OBJECT_0);
            assert_eq!(WaitForSingleObject(event, 0), WAIT_TIMEOUT);
        }
    }
}
