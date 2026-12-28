//! Headless jump-to-top scroll landmark with one-tap previous-offset restore.
//!
//! When a user scrolls deep into a feed and taps the landmark to jump to `0.0`, the previous
//! offset is recorded so tapping again returns them to the exact spot they left off. Manual
//! scrolling away from the top or interrupting a smooth jump clears stale state cleanly.

use nativeview_reactive::LocalSignal;

/// Threshold configuration for [`ScrollLandmarkState`].
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ScrollLandmarkConfig {
    /// Minimum scroll offset in logical pixels before the "Jump to top" landmark appears.
    pub show_threshold_px: f32,
    /// Offset tolerance (`<= top_epsilon_px`) considered "at top".
    pub top_epsilon_px: f32,
    /// Manual scroll distance past `top_epsilon_px` that clears an unused restore bookmark.
    pub clear_restore_on_manual_scroll_px: f32,
}

impl Default for ScrollLandmarkConfig {
    #[inline]
    fn default() -> Self {
        Self {
            show_threshold_px: 320.0,
            top_epsilon_px: 4.0,
            clear_restore_on_manual_scroll_px: 48.0,
        }
    }
}

/// Visible presentation mode of a scroll landmark control.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum ScrollLandmarkMode {
    /// Near the top with no saved return position: control stays hidden.
    Hidden,
    /// Scrolled past the threshold: tapping jumps to `0.0` and saves the current offset.
    JumpToTop,
    /// At top immediately after a jump-to-top: tapping restores `offset_px`.
    RestorePrevious {
        /// Saved vertical scroll offset in logical pixels.
        offset_px: f32,
    },
}

/// Command emitted by [`ScrollLandmarkState::activate`].
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum ScrollLandmarkAction {
    /// Landmark was hidden or had nothing to do.
    None,
    /// Caller should programmatically scroll the container to this vertical offset (`px`).
    ScrollTo(f32),
}

/// Pure, `Copy`, zero-allocation state machine for a jump-to-top / restore-position landmark.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ScrollLandmarkState {
    config: ScrollLandmarkConfig,
    current_offset_px: f32,
    saved_offset_px: Option<f32>,
    awaiting_jump_settle: bool,
    jump_min_seen_px: f32,
}

impl Default for ScrollLandmarkState {
    #[inline]
    fn default() -> Self {
        Self::new(ScrollLandmarkConfig::default())
    }
}

impl ScrollLandmarkState {
    /// Creates a new [`ScrollLandmarkState`] starting at offset `0.0`.
    #[inline]
    pub const fn new(config: ScrollLandmarkConfig) -> Self {
        Self {
            config,
            current_offset_px: 0.0,
            saved_offset_px: None,
            awaiting_jump_settle: false,
            jump_min_seen_px: 0.0,
        }
    }

    /// Returns the active configuration.
    #[inline]
    pub const fn config(&self) -> ScrollLandmarkConfig {
        self.config
    }

    /// Returns the latest sanitized scroll offset in logical pixels.
    #[inline]
    pub const fn current_offset_px(&self) -> f32 {
        self.current_offset_px
    }

    /// Returns the saved restore offset, if one is currently armed.
    #[inline]
    pub const fn saved_offset_px(&self) -> Option<f32> {
        self.saved_offset_px
    }

    /// Cancels an in-flight programmatic jump-to-top (e.g. user touched/wheeled the scroller),
    /// clearing the pending settle latch and stale restore bookmark.
    #[inline]
    pub fn cancel_pending_jump(&mut self) {
        if self.awaiting_jump_settle {
            self.awaiting_jump_settle = false;
            self.saved_offset_px = None;
        }
    }

    /// Feeds the container's live vertical scroll offset into the state machine (0-alloc).
    pub fn on_scroll(&mut self, offset_px: f32) {
        let y = if offset_px.is_finite() && offset_px > 0.0 {
            offset_px
        } else {
            0.0
        };
        let eps = if self.config.top_epsilon_px.is_finite() {
            self.config.top_epsilon_px.max(0.0)
        } else {
            4.0
        };
        let clear_dist = if self.config.clear_restore_on_manual_scroll_px.is_finite() {
            self.config.clear_restore_on_manual_scroll_px.max(eps)
        } else {
            48.0
        };

        if self.awaiting_jump_settle {
            if y <= eps {
                self.awaiting_jump_settle = false;
                self.jump_min_seen_px = 0.0;
            } else if y < self.jump_min_seen_px {
                // Smooth programmatic scroll is still travelling toward 0.0.
                self.jump_min_seen_px = y;
            } else if y > self.jump_min_seen_px + clear_dist {
                // User interrupted the smooth jump by scrolling downward again: clear latch & stale
                // bookmark so the control stays honest.
                self.awaiting_jump_settle = false;
                self.saved_offset_px = None;
            }
            self.current_offset_px = y;
            return;
        }

        if self.saved_offset_px.is_some() && y > clear_dist {
            self.saved_offset_px = None;
        }
        self.current_offset_px = y;
    }

    /// Computes the current visible [`ScrollLandmarkMode`] with zero allocations.
    #[inline]
    pub fn mode(&self) -> ScrollLandmarkMode {
        let eps = if self.config.top_epsilon_px.is_finite() {
            self.config.top_epsilon_px.max(0.0)
        } else {
            4.0
        };
        let threshold = if self.config.show_threshold_px.is_finite() {
            self.config.show_threshold_px.max(eps)
        } else {
            320.0
        };
        if let Some(saved) = self.saved_offset_px
            && (self.current_offset_px <= eps || self.awaiting_jump_settle)
        {
            return ScrollLandmarkMode::RestorePrevious { offset_px: saved };
        }
        if self.current_offset_px >= threshold {
            ScrollLandmarkMode::JumpToTop
        } else {
            ScrollLandmarkMode::Hidden
        }
    }

    /// Activates the landmark control (jump to top and remember offset, OR restore saved offset).
    pub fn activate(&mut self) -> ScrollLandmarkAction {
        match self.mode() {
            ScrollLandmarkMode::Hidden => ScrollLandmarkAction::None,
            ScrollLandmarkMode::JumpToTop => {
                let origin = self.current_offset_px;
                self.saved_offset_px = Some(origin);
                self.jump_min_seen_px = origin;
                self.current_offset_px = 0.0;
                self.awaiting_jump_settle = true;
                ScrollLandmarkAction::ScrollTo(0.0)
            }
            ScrollLandmarkMode::RestorePrevious { offset_px } => {
                self.saved_offset_px = None;
                self.awaiting_jump_settle = false;
                self.jump_min_seen_px = 0.0;
                self.current_offset_px = offset_px;
                ScrollLandmarkAction::ScrollTo(offset_px)
            }
        }
    }

    /// Clears any saved offset and resets state to top.
    #[inline]
    pub fn reset(&mut self) {
        self.current_offset_px = 0.0;
        self.saved_offset_px = None;
        self.awaiting_jump_settle = false;
        self.jump_min_seen_px = 0.0;
    }
}

/// Copyable reactive handle owning a [`ScrollLandmarkState`].
#[derive(Clone, Copy)]
pub struct ScrollLandmarkHandle {
    state: LocalSignal<ScrollLandmarkState>,
}

/// Creates a scope-owned [`ScrollLandmarkHandle`].
pub fn use_scroll_landmark(config: ScrollLandmarkConfig) -> ScrollLandmarkHandle {
    ScrollLandmarkHandle {
        state: LocalSignal::new(ScrollLandmarkState::new(config)),
    }
}

impl ScrollLandmarkHandle {
    /// Feeds a new vertical scroll offset without unnecessary invalidations when unchanged.
    pub fn on_scroll(self, offset_px: f32) {
        let mut next = self.state.peek();
        let prev = next;
        next.on_scroll(offset_px);
        if next != prev {
            self.state.set(next);
        }
    }

    /// Cancels an interrupted jump-to-top animation.
    pub fn cancel_pending_jump(self) {
        let mut next = self.state.peek();
        let prev = next;
        next.cancel_pending_jump();
        if next != prev {
            self.state.set(next);
        }
    }

    /// Activates the landmark and returns the target scroll offset command.
    pub fn activate(self) -> ScrollLandmarkAction {
        let mut next = self.state.peek();
        let action = next.activate();
        self.state.set(next);
        action
    }

    /// Tracks and returns the active [`ScrollLandmarkMode`].
    #[inline]
    pub fn mode(self) -> ScrollLandmarkMode {
        self.state.get().mode()
    }

    /// Tracks and returns the saved offset, if armed.
    #[inline]
    pub fn saved_offset_px(self) -> Option<f32> {
        self.state.get().saved_offset_px()
    }

    /// Resets the landmark state.
    pub fn reset(self) {
        let mut next = self.state.peek();
        next.reset();
        self.state.set(next);
    }
}
