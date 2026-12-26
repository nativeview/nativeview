//! Safe-polygon cascading submenu hover state machine for `nativeview-context-menu-web`.
//!
//! Pure-Rust (shared between host unit tests and `wasm32` live popovers), backed by
//! [`nativeview_layout::overlay::HoverCorridor`] (buffered safe polygon + 140ms dwell).

use nativeview_layout::overlay::{
    CorridorConfig, CorridorDecision, HoverCorridor, PointerSample, Rect,
};

/// Decision emitted by [`CascadeHoverState`] on row hover, dwell timeout, or click.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CascadeHoverAction {
    /// Keep the currently open cascading submenu alive (pointer is inside safe corridor).
    Hold {
        /// Remaining dwell budget in milliseconds before committing the pending row.
        dwell_ms: u32,
        /// `true` when the pointer made meaningful forward progress toward the submenu
        /// (caller should reset its dwell timer).
        reset_dwell: bool,
    },
    /// Open (or switch to) the cascading submenu with this ID.
    Open(u32),
    /// Close any open cascading submenu (hovered a non-submenu row outside corridor or dwell expired).
    Close,
    /// No state change (caller should cancel any pending dwell timer).
    None,
}

/// Tracks the open cascading submenu and [`HoverCorridor`] state for desktop Web context menus.
#[derive(Debug, Clone, Copy)]
pub struct CascadeHoverState {
    open_submenu_id: Option<u32>,
    corridor: HoverCorridor,
    last_trigger_sample: Option<PointerSample>,
    last_sample: Option<PointerSample>,
    pending: Option<Option<u32>>,
}

impl Default for CascadeHoverState {
    #[inline]
    fn default() -> Self {
        Self::new(CorridorConfig::default())
    }
}

impl CascadeHoverState {
    /// Creates a cascading submenu hover state with the given [`CorridorConfig`].
    #[inline]
    pub const fn new(config: CorridorConfig) -> Self {
        Self {
            open_submenu_id: None,
            corridor: HoverCorridor::new(config),
            last_trigger_sample: None,
            last_sample: None,
            pending: None,
        }
    }

    /// Returns the currently open cascading submenu ID, if any.
    #[inline]
    pub const fn open_submenu_id(&self) -> Option<u32> {
        self.open_submenu_id
    }

    /// Clears all cascading submenu state (e.g. on menu close or keyboard preemption).
    #[inline]
    pub fn reset(&mut self) {
        self.open_submenu_id = None;
        self.corridor.reset();
        self.last_trigger_sample = None;
        self.last_sample = None;
        self.pending = None;
    }

    /// Pointer entered the open cascading submenu panel; clears the corridor and pending commit.
    #[inline]
    pub fn on_enter_submenu_panel(&mut self) {
        self.corridor.on_enter_safe_surface();
        self.last_trigger_sample = None;
        self.pending = None;
    }

    /// Handles hovering a parent-panel row (`hovered_sub_id = Some(id)` for submenu triggers,
    /// `None` for leaf actions) with `sample` and the currently open submenu's `open_sub_rect`.
    pub fn on_row_hover(
        &mut self,
        hovered_sub_id: Option<u32>,
        sample: PointerSample,
        open_sub_rect: Option<Rect>,
    ) -> CascadeHoverAction {
        self.last_sample = Some(sample);

        if hovered_sub_id == self.open_submenu_id {
            self.corridor.on_enter_safe_surface();
            self.pending = None;
            if self.open_submenu_id.is_some() {
                self.last_trigger_sample = Some(sample);
            }
            return CascadeHoverAction::None;
        }

        if self.open_submenu_id.is_some()
            && let Some(rect) = open_sub_rect
        {
            if !self.corridor.is_active()
                && let Some(trig) = self.last_trigger_sample
            {
                let arm_sample = PointerSample {
                    pos: trig.pos,
                    pointer_id: sample.pointer_id,
                    pointer_type: sample.pointer_type,
                    timestamp_us: sample.timestamp_us,
                };
                self.corridor.arm(arm_sample, None, Some(rect));
            }
            if self.corridor.is_active() {
                match self.corridor.on_pointer_move(sample, None, Some(rect), &[]) {
                    CorridorDecision::Hold {
                        dwell_ms,
                        reset_dwell,
                    } => {
                        self.pending = Some(hovered_sub_id);
                        return CascadeHoverAction::Hold {
                            dwell_ms,
                            reset_dwell,
                        };
                    }
                    CorridorDecision::InsideTarget => {
                        self.pending = None;
                        return CascadeHoverAction::None;
                    }
                    CorridorDecision::CommitNow | CorridorDecision::Inactive => {}
                }
            }
        }

        self.commit(hovered_sub_id, Some(sample))
    }

    /// Dwell timer expiration callback (`now_us == 0` forces commit for wall-clock timers).
    pub fn on_dwell_timeout(&mut self, now_us: u64) -> CascadeHoverAction {
        match self.corridor.on_dwell_timeout(now_us) {
            CorridorDecision::CommitNow => {
                let Some(next) = self.pending.take() else {
                    return CascadeHoverAction::None;
                };
                self.commit(next, self.last_sample)
            }
            CorridorDecision::Hold {
                dwell_ms,
                reset_dwell,
            } => CascadeHoverAction::Hold {
                dwell_ms,
                reset_dwell,
            },
            CorridorDecision::Inactive | CorridorDecision::InsideTarget => CascadeHoverAction::None,
        }
    }

    /// Click priority: immediately switches to or closes the cascading submenu regardless of
    /// whether the pointer is inside an active safe polygon.
    pub fn on_row_click(&mut self, clicked_sub_id: Option<u32>) -> CascadeHoverAction {
        self.corridor.on_pointer_down(1);
        self.pending = None;
        self.commit(clicked_sub_id, None)
    }

    fn commit(
        &mut self,
        next_sub_id: Option<u32>,
        trigger_sample: Option<PointerSample>,
    ) -> CascadeHoverAction {
        self.corridor.reset();
        self.pending = None;
        self.open_submenu_id = next_sub_id;
        self.last_trigger_sample = next_sub_id.and(trigger_sample);
        match next_sub_id {
            Some(id) => CascadeHoverAction::Open(id),
            None => CascadeHoverAction::Close,
        }
    }
}
