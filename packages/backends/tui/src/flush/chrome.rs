//! Declarative, dirty-masked terminal chrome (`OSC 0`, `OSC 9;4`, `OSC 7501`, `OSC 7577`) and
//! [`TuiBackend`] chrome accessors.
//!
//! All state transitions set bits in a `dirty_mask: u8` only when a value mutates, so steady-state
//! frames perform zero heap allocations and zero environment lookups. Low-level zero-allocation
//! wire encoders live in [`super::osc_wire`].

use std::time::{SystemTime, UNIX_EPOCH};

use nativeview_layout::StoreLayoutEngine;

use super::osc_wire::write_osc7501_clear_id;
pub use super::osc_wire::{
    write_osc0_title, write_osc7501_status, write_osc7577_clear, write_osc7577_resume,
    write_osc94_indicator,
};
use crate::TuiBackend;

/// Environment variable set by terminals supporting the Program Resume Protocol (`OSC 7577`).
pub const OSC7577_TOKEN_ENV: &str = "OSC7577_TOKEN";

const DIRTY_TITLE: u8 = 1 << 0;
const DIRTY_INDICATOR: u8 = 1 << 1;
const DIRTY_STATUS: u8 = 1 << 2;
const DIRTY_RESUME: u8 = 1 << 3;

/// Terminal taskbar/tab indicator state emitted via `OSC 9;4`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Osc94Indicator {
    /// Normal active indicator (`OSC 9;4;1;<0..=100> ST`).
    Normal(u8),
    /// Error indicator (`OSC 9;4;2;<0..=100> ST`).
    Error(u8),
    /// Indeterminate busy indicator (`OSC 9;4;3 ST`).
    Indeterminate,
    /// Warning / paused indicator (`OSC 9;4;4;<0..=100> ST`).
    Warning(u8),
}

impl Osc94Indicator {
    /// Clamps any percentage payload to `0..=100`.
    #[inline]
    pub const fn clamped(self) -> Self {
        match self {
            Self::Normal(p) => Self::Normal(if p > 100 { 100 } else { p }),
            Self::Error(p) => Self::Error(if p > 100 { 100 } else { p }),
            Self::Indeterminate => Self::Indeterminate,
            Self::Warning(p) => Self::Warning(if p > 100 { 100 } else { p }),
        }
    }
}

/// Kind of user intervention a [`ProgramStatusState::Blocked`] program is waiting for (`OSC 7501`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ProgramStatusKind {
    /// Waiting for user approval (`kind=permission`).
    Permission,
    /// Waiting for a user-typed answer (`kind=question`).
    Question,
    /// Waiting for login, token, or credential (`kind=auth`).
    Auth,
}

impl ProgramStatusKind {
    /// Wire value for the `kind=` key.
    #[inline]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Permission => "permission",
            Self::Question => "question",
            Self::Auth => "auth",
        }
    }
}

/// Lifecycle state reported via the Program Status Protocol (`OSC 7501`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ProgramStatusState {
    /// At rest, waiting for the next user instruction (`state=idle`).
    Idle,
    /// Actively executing work (`state=working`).
    Working,
    /// Finished work; survives process exit (`state=done`).
    Done,
    /// Waiting on user input (`state=blocked[:kind=<kind>]`).
    Blocked(Option<ProgramStatusKind>),
    /// Failed and stopped; survives process exit (`state=error`).
    Error,
    /// Removes the addressed record (`state=clear`).
    Clear,
}

impl ProgramStatusState {
    /// Wire value for the `state=` key.
    #[inline]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Idle => "idle",
            Self::Working => "working",
            Self::Done => "done",
            Self::Blocked(_) => "blocked",
            Self::Error => "error",
            Self::Clear => "clear",
        }
    }

    /// Returns `true` when this state should remain visible on the terminal after clean exit.
    #[inline]
    pub const fn persists_on_exit(self) -> bool {
        matches!(self, Self::Done | Self::Error)
    }
}

/// Declarative Program Status Protocol (`OSC 7501`) report.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProgramStatus {
    /// Required lifecycle state.
    pub state: ProgramStatusState,
    /// Optional `/`-separated record ID (`[A-Za-z0-9_.+-]{1,32}`, max 8 segments / 128 bytes).
    pub id: Option<String>,
    /// Optional stable machine-readable app identifier (`[A-Za-z0-9_.+-]{1,32}`).
    pub app: Option<String>,
    /// Optional completion percentage (`0..=100`), emitted only for `Working`/`Blocked`.
    pub percent: Option<u8>,
    /// Optional short human-readable record title (`title=<base64>`, max 192 decoded bytes).
    pub title: Option<String>,
    /// Optional single-line human-readable status message (`msg=<base64>`, max 2048 decoded bytes).
    pub message: Option<String>,
}

impl ProgramStatus {
    /// Creates a [`ProgramStatus`] with `state` and all optional fields unset.
    #[inline]
    pub const fn new(state: ProgramStatusState) -> Self {
        Self {
            state,
            id: None,
            app: None,
            percent: None,
            title: None,
            message: None,
        }
    }

    /// Creates an [`ProgramStatusState::Idle`] status report.
    #[inline]
    pub const fn idle() -> Self {
        Self::new(ProgramStatusState::Idle)
    }

    /// Creates a [`ProgramStatusState::Working`] status report.
    #[inline]
    pub const fn working() -> Self {
        Self::new(ProgramStatusState::Working)
    }

    /// Creates a [`ProgramStatusState::Done`] status report.
    #[inline]
    pub const fn done() -> Self {
        Self::new(ProgramStatusState::Done)
    }

    /// Creates a [`ProgramStatusState::Blocked`] status report.
    #[inline]
    pub const fn blocked(kind: Option<ProgramStatusKind>) -> Self {
        Self::new(ProgramStatusState::Blocked(kind))
    }

    /// Creates a [`ProgramStatusState::Error`] status report.
    #[inline]
    pub const fn error() -> Self {
        Self::new(ProgramStatusState::Error)
    }

    /// Creates a [`ProgramStatusState::Clear`] status report.
    #[inline]
    pub const fn clear() -> Self {
        Self::new(ProgramStatusState::Clear)
    }

    /// Attaches a record `id` path.
    #[must_use]
    pub fn with_id(mut self, id: impl Into<String>) -> Self {
        self.id = Some(id.into());
        self
    }

    /// Attaches a machine-readable `app` identifier.
    #[must_use]
    pub fn with_app(mut self, app: impl Into<String>) -> Self {
        self.app = Some(app.into());
        self
    }

    /// Attaches a completion percentage (`0..=100`).
    #[must_use]
    pub const fn with_percent(mut self, percent: u8) -> Self {
        self.percent = Some(if percent > 100 { 100 } else { percent });
        self
    }

    /// Attaches a short record `title`.
    #[must_use]
    pub fn with_title(mut self, title: impl Into<String>) -> Self {
        self.title = Some(title.into());
        self
    }

    /// Attaches a single-line status `message`.
    #[must_use]
    pub fn with_message(mut self, message: impl Into<String>) -> Self {
        self.message = Some(message.into());
        self
    }
}

/// Declarative Program Resume Protocol (`OSC 7577`) descriptor.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProgramResume {
    /// Command and arguments to resume this program (`args[0]` must be a bare command name not
    /// starting with `-` or an absolute path).
    pub args: Vec<String>,
    /// Optional absolute working directory to resume in (`cwd=<base64>`).
    pub dir: Option<String>,
}

impl ProgramResume {
    /// Creates a [`ProgramResume`] with the given command arguments and no explicit directory.
    pub fn new(args: impl IntoIterator<Item = impl Into<String>>) -> Self {
        Self {
            args: args.into_iter().map(Into::into).collect(),
            dir: None,
        }
    }

    /// Attaches an absolute working directory to resume in.
    #[must_use]
    pub fn with_dir(mut self, dir: impl Into<String>) -> Self {
        self.dir = Some(dir.into());
        self
    }
}

/// Retained, dirty-masked terminal chrome state attached to [`super::AnsiFlusher`].
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct TerminalChrome {
    title: Option<String>,
    indicator: Option<Osc94Indicator>,
    status: Option<ProgramStatus>,
    resume: Option<ProgramResume>,
    dirty_mask: u8,
}

impl TerminalChrome {
    /// Creates a clean [`TerminalChrome`] with all fields unset and zero dirty bits.
    #[inline]
    pub const fn new() -> Self {
        Self {
            title: None,
            indicator: None,
            status: None,
            resume: None,
            dirty_mask: 0,
        }
    }

    /// Current declared window title (`OSC 0`), if any.
    #[inline]
    pub fn title(&self) -> Option<&str> {
        self.title.as_deref()
    }

    /// Current declared `OSC 9;4` indicator, if any.
    #[inline]
    pub const fn indicator(&self) -> Option<Osc94Indicator> {
        self.indicator
    }

    /// Current declared `OSC 7501` program status, if any.
    #[inline]
    pub fn status(&self) -> Option<&ProgramStatus> {
        self.status.as_ref()
    }

    /// Current declared `OSC 7577` program resume command, if any.
    #[inline]
    pub fn resume(&self) -> Option<&ProgramResume> {
        self.resume.as_ref()
    }

    /// Returns `true` when at least one chrome field has pending unflushed escape updates.
    #[inline]
    pub const fn is_dirty(&self) -> bool {
        self.dirty_mask != 0
    }

    /// Updates the declared window title (`OSC 0`), marking dirty only on actual mutation.
    pub fn set_title(&mut self, title: Option<String>) -> bool {
        if self.title == title {
            return false;
        }
        self.title = title;
        self.dirty_mask |= DIRTY_TITLE;
        true
    }

    /// Updates the declared `OSC 9;4` indicator (clamping percentages to `0..=100`), marking dirty
    /// only on actual mutation.
    pub fn set_indicator(&mut self, indicator: Option<Osc94Indicator>) -> bool {
        let normalized = indicator.map(Osc94Indicator::clamped);
        if self.indicator == normalized {
            return false;
        }
        self.indicator = normalized;
        self.dirty_mask |= DIRTY_INDICATOR;
        true
    }

    /// Updates the declared `OSC 7501` program status, marking dirty only on actual mutation.
    pub fn set_status(&mut self, status: Option<ProgramStatus>) -> bool {
        if self.status == status {
            return false;
        }
        self.status = status;
        self.dirty_mask |= DIRTY_STATUS;
        true
    }

    /// Updates the declared `OSC 7577` program resume descriptor, marking dirty only on mutation.
    pub fn set_resume(&mut self, resume: Option<ProgramResume>) -> bool {
        if self.resume == resume {
            return false;
        }
        self.resume = resume;
        self.dirty_mask |= DIRTY_RESUME;
        true
    }

    /// Marks every currently-active (`Some`) chrome field dirty so the next flush re-emits them
    /// (e.g. after TTY suspend/resume or subprocess handoff).
    #[inline]
    pub fn mark_all_active_dirty(&mut self) {
        if self.title.is_some() {
            self.dirty_mask |= DIRTY_TITLE;
        }
        if self.indicator.is_some() {
            self.dirty_mask |= DIRTY_INDICATOR;
        }
        if self.status.is_some() {
            self.dirty_mask |= DIRTY_STATUS;
        }
        if self.resume.is_some() {
            self.dirty_mask |= DIRTY_RESUME;
        }
    }

    /// Emits escape sequences for all dirty chrome fields into `out` and clears `dirty_mask`.
    ///
    /// Performs zero heap allocations and zero environment reads when `dirty_mask == 0`.
    pub fn flush_dirty(&mut self, out: &mut Vec<u8>) -> bool {
        if self.dirty_mask == 0 {
            return false;
        }
        if (self.dirty_mask & DIRTY_RESUME) != 0 {
            let token = std::env::var(OSC7577_TOKEN_ENV).ok();
            let pid = std::process::id();
            let unix_secs = current_unix_secs();
            return self.flush_dirty_with_resume_env(out, token.as_deref(), pid, unix_secs);
        }
        self.flush_dirty_with_resume_env(out, None, 0, 0)
    }

    /// Deterministic flush helper parameterized by `OSC 7577` token, PID, and Unix timestamp.
    pub fn flush_dirty_with_resume_env(
        &mut self,
        out: &mut Vec<u8>,
        resume_token: Option<&str>,
        pid: u32,
        unix_secs: u64,
    ) -> bool {
        let mask = self.dirty_mask;
        if mask == 0 {
            return false;
        }
        self.dirty_mask = 0;
        let before = out.len();

        if (mask & DIRTY_TITLE) != 0 {
            write_osc0_title(out, self.title.as_deref());
        }
        if (mask & DIRTY_INDICATOR) != 0 {
            write_osc94_indicator(out, self.indicator);
        }
        if (mask & DIRTY_STATUS) != 0 {
            write_osc7501_status(out, self.status.as_ref());
        }
        if (mask & DIRTY_RESUME) != 0
            && let Some(token) = resume_token
            && !token.is_empty()
        {
            match self.resume.as_ref() {
                Some(resume) => {
                    write_osc7577_resume(out, token, pid, unix_secs, resume);
                }
                None => {
                    write_osc7577_clear(out, token, pid, unix_secs);
                }
            }
        }

        out.len() > before
    }

    /// Emits clean-exit chrome teardown into `out`:
    /// - Clears active window title (`OSC 0; ST`) when previously set or when a clear is pending.
    /// - Clears active `OSC 9;4` indicator (`OSC 9;4;0 ST`) when previously set or when a clear is
    ///   pending.
    /// - Clears active `OSC 7501` status (`state=clear`) for `Working`/`Blocked`/`Idle`, while
    ///   preserving `Done`/`Error` (flushing any pending un-emitted `Done`/`Error` first).
    /// - Preserves any active `OSC 7577` resume descriptor (flushing any pending explicit clear).
    pub fn flush_exit(&mut self, out: &mut Vec<u8>) {
        if (self.dirty_mask & DIRTY_RESUME) != 0 {
            let token = std::env::var(OSC7577_TOKEN_ENV).ok();
            let pid = std::process::id();
            let unix_secs = current_unix_secs();
            self.flush_exit_with_resume_env(out, token.as_deref(), pid, unix_secs);
        } else {
            self.flush_exit_with_resume_env(out, None, 0, 0);
        }
    }

    /// Deterministic clean-exit chrome teardown parameterized by `OSC 7577` signing inputs.
    pub fn flush_exit_with_resume_env(
        &mut self,
        out: &mut Vec<u8>,
        resume_token: Option<&str>,
        pid: u32,
        unix_secs: u64,
    ) {
        let mask = self.dirty_mask;
        self.dirty_mask = 0;

        if self.title.is_some() || (mask & DIRTY_TITLE) != 0 {
            write_osc0_title(out, None);
        }
        if self.indicator.is_some() || (mask & DIRTY_INDICATOR) != 0 {
            write_osc94_indicator(out, None);
        }
        match self.status.as_ref() {
            Some(status) if status.state.persists_on_exit() => {
                if (mask & DIRTY_STATUS) != 0 {
                    write_osc7501_status(out, Some(status));
                }
            }
            Some(status)
                if matches!(
                    status.state,
                    ProgramStatusState::Working
                        | ProgramStatusState::Blocked(_)
                        | ProgramStatusState::Idle
                ) =>
            {
                write_osc7501_clear_id(out, status.id.as_deref());
            }
            Some(status) => {
                if (mask & DIRTY_STATUS) != 0 {
                    write_osc7501_status(out, Some(status));
                }
            }
            None => {
                if (mask & DIRTY_STATUS) != 0 {
                    write_osc7501_status(out, None);
                }
            }
        }
        if (mask & DIRTY_RESUME) != 0
            && let Some(token) = resume_token
            && !token.is_empty()
        {
            match self.resume.as_ref() {
                Some(resume) => {
                    write_osc7577_resume(out, token, pid, unix_secs, resume);
                }
                None => {
                    write_osc7577_clear(out, token, pid, unix_secs);
                }
            }
        }
    }
}

#[inline]
fn current_unix_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs())
}

impl<L: StoreLayoutEngine> TuiBackend<L> {
    /// Returns the retained declarative [`TerminalChrome`] state for this backend.
    #[inline]
    pub fn chrome(&self) -> &TerminalChrome {
        self.flusher.chrome()
    }

    /// Sets or clears the terminal window title (`OSC 0`), returning `true` when changed.
    #[inline]
    pub fn set_window_title(&mut self, title: Option<String>) -> bool {
        self.flusher.chrome_mut().set_title(title)
    }

    /// Sets or clears the `OSC 9;4` terminal indicator, returning `true` when changed.
    #[inline]
    pub fn set_indicator(&mut self, indicator: Option<Osc94Indicator>) -> bool {
        self.flusher.chrome_mut().set_indicator(indicator)
    }

    /// Sets or clears the `OSC 7501` program status report, returning `true` when changed.
    #[inline]
    pub fn set_program_status(&mut self, status: Option<ProgramStatus>) -> bool {
        self.flusher.chrome_mut().set_status(status)
    }

    /// Sets or clears the `OSC 7577` program resume descriptor, returning `true` when changed.
    #[inline]
    pub fn set_program_resume(&mut self, resume: Option<ProgramResume>) -> bool {
        self.flusher.chrome_mut().set_resume(resume)
    }

    /// Returns `true` when any declarative terminal chrome update is waiting to flush.
    #[inline]
    pub const fn has_pending_chrome(&self) -> bool {
        self.flusher.has_pending_chrome()
    }

    /// Flushes only pending declarative terminal chrome updates into `out` without touching the
    /// double-buffered cell grid (zero allocations once `out` has capacity).
    #[inline]
    pub fn flush_pending_chrome(&mut self, out: &mut Vec<u8>) -> bool {
        self.flusher.chrome_mut().flush_dirty(out)
    }

    /// Emits clean-exit terminal chrome teardown into `out` (clearing `OSC 0` title, `OSC 9;4`
    /// indicator, and non-persistent `Working`/`Blocked`/`Idle` `OSC 7501` status while preserving
    /// `Done`/`Error` and active `OSC 7577` resume commands).
    #[inline]
    pub fn flush_exit_chrome(&mut self, out: &mut Vec<u8>) {
        self.flusher.chrome_mut().flush_exit(out);
    }
}
