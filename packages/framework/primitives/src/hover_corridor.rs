//! Zero-allocation safe-polygon hover corridor state machine and reactive dwell controller.
//!
//! Shared across cascading submenus (`context_menu::Sub`, `menu::Sub`, `DropdownMenu`),
//! `HoverCard`, `Tooltip`, and custom-rendered desktop menus so diagonal pointer movement
//! across sibling triggers or gaps stays open while leaving the corridor switches immediately,
//! pausing inside commits after a brief dwell, and clicking or keyboard navigation takes
//! immediate priority.

use nativeview_engine::LayoutRect;
use nativeview_layout::overlay::Rect;
use nativeview_reactive::{Callback, StoredValue, Task, on_cleanup};

pub use nativeview_layout::overlay::{
    CorridorConfig, CorridorDecision, DEFAULT_CORRIDOR_BUFFER_PX, DEFAULT_CORRIDOR_DWELL_MS,
    DEFAULT_CORRIDOR_PEN_SLOP_PX, DEFAULT_CORRIDOR_SLOP_PX, HoverCorridor, PointerSample,
};

/// Converts an engine [`LayoutRect`] into an overlay [`Rect`].
#[inline]
pub const fn layout_to_rect(r: LayoutRect) -> Rect {
    Rect::new(r.x, r.y, r.width, r.height)
}

/// Reactive cancellable dwell-timer controller wrapping [`HoverCorridor`].
///
/// Automatically cancels any pending timer when the owning reactive scope disposes.
#[derive(Clone, Copy)]
pub struct HoverCorridorController {
    corridor: StoredValue<HoverCorridor>,
    dwell_task: StoredValue<Option<Task>>,
    dwell_gen: StoredValue<u64>,
}

impl HoverCorridorController {
    /// Creates a new scope-bound controller with automatic cleanup on unmount.
    pub fn new(config: CorridorConfig) -> Self {
        let corridor = StoredValue::new(HoverCorridor::new(config));
        let dwell_task = StoredValue::new(Option::<Task>::None);
        let dwell_gen = StoredValue::new(0u64);
        on_cleanup(move || {
            let _ = dwell_task.try_write(|slot| {
                if let Some(t) = slot.take() {
                    t.cancel();
                }
            });
        });
        Self {
            corridor,
            dwell_task,
            dwell_gen,
        }
    }

    /// Returns `true` when the corridor is currently active.
    #[inline]
    pub fn is_active(&self) -> bool {
        self.corridor.with(|c| c.is_active())
    }

    /// Cancels any active corridor and pending dwell timer.
    pub fn cancel(&self) {
        self.cancel_timer();
        let _ = self.corridor.try_write(HoverCorridor::reset);
    }

    /// Arms the corridor and schedules the initial dwell timer invoking `on_commit` on expiry.
    pub fn arm(
        &self,
        sample: PointerSample,
        trigger_rect: Option<Rect>,
        target_rect: Option<Rect>,
        on_commit: Callback<()>,
    ) -> bool {
        self.cancel_timer();
        let dwell_ms = self.corridor.with(|c| c.config().dwell_ms.raw());
        if dwell_ms == 0 {
            let _ = self.corridor.try_write(HoverCorridor::reset);
            return false;
        }
        let armed = self
            .corridor
            .with_mut(|c| c.arm(sample, trigger_rect, target_rect));
        if armed {
            self.schedule_dwell(dwell_ms, on_commit);
        }
        armed
    }

    /// Arms the corridor for an open submenu matching `sub_id`, querying `(trigger, content)`
    /// geometry lazily only when `open_sub` currently equals `Some(sub_id)`.
    pub fn arm_for_open_submenu(
        &self,
        open_sub: &nativeview_reactive::LocalSignal<Option<String>>,
        sub_id: &str,
        sample: PointerSample,
        rects: impl FnOnce() -> (Option<Rect>, Option<Rect>),
        on_commit: Callback<()>,
    ) -> bool {
        if nativeview_reactive::untrack(|| open_sub.get()).as_deref() != Some(sub_id) {
            return false;
        }
        let (trig, cont) = rects();
        self.arm(sample, trig, cont, on_commit)
    }

    /// Feeds a pointer movement sample and manages the dwell timer automatically.
    pub fn on_pointer_move(
        &self,
        sample: PointerSample,
        trigger_rect: Option<Rect>,
        target_rect: Option<Rect>,
        descendant_rects: &[Rect],
        on_commit: Callback<()>,
    ) -> CorridorDecision {
        let decision = self
            .corridor
            .with_mut(|c| c.on_pointer_move(sample, trigger_rect, target_rect, descendant_rects));
        match decision {
            CorridorDecision::Hold {
                dwell_ms,
                reset_dwell: true,
            } => {
                self.schedule_dwell(dwell_ms, on_commit);
            }
            CorridorDecision::InsideTarget | CorridorDecision::CommitNow => {
                self.cancel_timer();
            }
            CorridorDecision::Inactive
            | CorridorDecision::Hold {
                reset_dwell: false, ..
            } => {}
        }
        decision
    }

    /// Click / `PointerDown` preemption.
    pub fn on_pointer_down(&self, pointer_id: u32) -> CorridorDecision {
        self.cancel_timer();
        self.corridor.with_mut(|c| c.on_pointer_down(pointer_id))
    }

    /// Keyboard navigation preemption.
    pub fn on_key_down(&self) -> CorridorDecision {
        self.cancel_timer();
        self.corridor.with_mut(HoverCorridor::on_key_down)
    }

    fn cancel_timer(&self) {
        let _ = self.dwell_gen.try_write(|g| *g = g.wrapping_add(1));
        let _ = self.dwell_task.try_write(|slot| {
            if let Some(t) = slot.take() {
                t.cancel();
            }
        });
    }

    fn schedule_dwell(&self, dwell_ms: u32, on_commit: Callback<()>) {
        self.cancel_timer();
        if dwell_ms == 0 {
            let _ = self.corridor.try_write(HoverCorridor::reset);
            let _ = on_commit.try_call(());
            return;
        }
        let expected_gen = self.dwell_gen.with(|g| *g);
        let corridor = self.corridor;
        let dwell_task = self.dwell_task;
        let dwell_gen = self.dwell_gen;
        let task = nativeview_reactive::spawn(async move {
            nativeview_timer::sleep_ms(dwell_ms).await;
            let current_gen = dwell_gen
                .try_with(|g| *g)
                .unwrap_or(expected_gen.wrapping_add(1));
            if current_gen != expected_gen {
                return;
            }
            let _ = dwell_task.try_write(|slot| {
                slot.take();
            });
            let should_commit = corridor
                .try_write(|c| c.on_dwell_timeout(0) == CorridorDecision::CommitNow)
                .unwrap_or(false);
            if should_commit {
                let _ = on_commit.try_call(());
            }
        });
        let _ = self.dwell_task.try_write(|slot| {
            *slot = task;
        });
    }
}
