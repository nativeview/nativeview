//! Orthogonal, composable input affordances ([`ScrollAffordance`]) for single-axis scroll
//! containers such as chromeless (`Scrollbars::Never`) filter strips, tab bars, carousels, tag
//! rows, and toolbars.
//!
//! Desktop users with a 1-axis vertical mouse wheel and no visible scrollbar track can scroll
//! horizontal strips via both:
//! - **Vertical-wheel redirect**: vertical-only wheel deltas (`dx == 0, dy != 0`, no
//!   `ctrl`/`meta`/`alt`/`shift`) advance horizontal scroll when room remains, and chain
//!   naturally to ancestor vertical scroll containers at the left/right boundaries unless
//!   `OverscrollBehavior::{Contain, None}` is configured.
//! - **Primary mouse/pen click-drag**: primary-button (`button == 0`) non-touch drags scroll
//!   horizontally 1:1 once displacement exceeds `drag_slop_px`, acquire pointer capture, update
//!   the container cursor (`CursorKind::Grab` / `CursorKind::Grabbing`), and suppress the trailing
//!   child `Press` event so dragging across interactive pills never triggers an accidental click.
//!
//! Steady-state `Wheel` and `PointerMove` handling performs zero heap allocations.

mod handlers;

use std::cell::Cell;
use std::rc::Rc;

use nativeview_abi::{InteractionEvent, Key64, ValidatedEvent};
use nativeview_engine::ext::input::{Disposition, InputInterceptor};
use nativeview_engine::{is_subtree_disabled, is_within_subtree};
use nativeview_store::{NodeId, NodeStore};
use nativeview_tables::interaction::CursorKind;
use nativeview_tables::tables::{Layout, OverscrollBehavior, Scroll};
use nativeview_view::ViewInputCtx;

/// Default pointer-drag slop threshold in logical pixels before click-drag scrolling activates.
pub const DEFAULT_SCROLL_DRAG_SLOP_PX: f32 = 4.0;

pub(super) const DELTA_EPS: f32 = 1e-4;
pub(super) const SCROLL_AFFORDANCE_PRESS_KEY: u64 =
    Key64::of("nv.primitives.scroll_affordance.press_suppress").0;
const MAX_SUPPRESSED_STRIPS: usize = 8;
/// Maximum timestamp gap (`us`) between a drag-ending `PointerUp` and its trailing `Press`.
const PRESS_SUPPRESS_WINDOW_US: u64 = 150_000;

/// Orthogonal input affordance modifier for single-axis scroll containers.
///
/// Compose via `.with(ScrollAffordance::horizontal())` on any horizontally scrollable node
/// (independent of widget styling or child structure).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ScrollAffordance {
    pub(super) wheel_redirect: bool,
    pub(super) pointer_drag: bool,
    pub(super) drag_slop_px: f32,
    pub(super) drag_cursor: bool,
}

impl ScrollAffordance {
    /// Creates a horizontal scroll affordance with vertical-wheel redirect, primary mouse/pen
    /// click-drag, `4.0` px drag slop, and grab/grabbing cursor enabled.
    #[inline]
    pub const fn horizontal() -> Self {
        Self {
            wheel_redirect: true,
            pointer_drag: true,
            drag_slop_px: DEFAULT_SCROLL_DRAG_SLOP_PX,
            drag_cursor: true,
        }
    }

    /// Enables or disables redirecting vertical-only wheel deltas to horizontal scrolling.
    #[inline]
    pub const fn wheel_redirect(mut self, enabled: bool) -> Self {
        self.wheel_redirect = enabled;
        self
    }

    /// Enables or disables primary mouse/pen click-drag horizontal scrolling.
    #[inline]
    pub const fn pointer_drag(mut self, enabled: bool) -> Self {
        self.pointer_drag = enabled;
        self
    }

    /// Sets the pointer movement threshold in logical pixels before click-drag activates
    /// (default: [`DEFAULT_SCROLL_DRAG_SLOP_PX`], clamped `>= 0.0`; non-finite keeps default).
    #[inline]
    pub const fn drag_slop(mut self, px: f32) -> Self {
        self.drag_slop_px = if px.is_finite() {
            if px < 0.0 { 0.0 } else { px }
        } else {
            DEFAULT_SCROLL_DRAG_SLOP_PX
        };
        self
    }

    /// Enables or disables setting `CursorKind::Grab` / `CursorKind::Grabbing` during pointer drag.
    #[inline]
    pub const fn drag_cursor(mut self, enabled: bool) -> Self {
        self.drag_cursor = enabled;
        self
    }

    /// Returns whether vertical-wheel-to-horizontal redirect is enabled.
    #[inline]
    pub const fn is_wheel_redirect(self) -> bool {
        self.wheel_redirect
    }

    /// Returns whether primary mouse/pen click-drag is enabled.
    #[inline]
    pub const fn is_pointer_drag(self) -> bool {
        self.pointer_drag
    }

    /// Returns the configured drag slop threshold in logical pixels.
    #[inline]
    pub const fn drag_slop_px(self) -> f32 {
        self.drag_slop_px
    }

    /// Returns whether `CursorKind::Grab` / `CursorKind::Grabbing` management is enabled.
    #[inline]
    pub const fn is_drag_cursor(self) -> bool {
        self.drag_cursor
    }
}

/// Inline, zero-alloc per-node state for [`ScrollAffordance`] (`Copy`, lives in `Rc<Cell<_>>`).
#[derive(Debug, Clone, Copy, Default)]
pub(super) struct AffordanceState {
    pub(super) scroll_x: f32,
    pub(super) content_width: f32,
    pub(super) viewport_width: f32,
    pub(super) tracking: bool,
    pub(super) dragging: bool,
    pub(super) pointer_id: u32,
    pub(super) start_x: f32,
    pub(super) start_y: f32,
    pub(super) last_x: f32,
    pub(super) applied_cursor: Option<CursorKind>,
    pub(super) pending_scroll_x: Option<f32>,
    pub(super) pending_cursor: Option<CursorKind>,
}

impl AffordanceState {
    #[inline]
    pub(super) fn scroll_policy(store: &NodeStore, node: NodeId) -> (bool, bool, OverscrollBehavior) {
        match store.try_row::<Scroll>(node) {
            Some(sc) => {
                let (ax, ay) = sc.axes().allow();
                (ax, ay, sc.overscroll_behavior_x())
            }
            None => (true, false, OverscrollBehavior::Auto),
        }
    }

    #[inline]
    pub(super) fn max_scroll_x(&self, store: &NodeStore, node: NodeId) -> Option<f32> {
        let cw = if self.content_width > 0.0 {
            Some(self.content_width)
        } else {
            store
                .try_row::<Scroll>(node)
                .and_then(|sc| sc.virtual_total_width())
                .filter(|v| v.is_finite() && *v > 0.0)
        }?;
        let vw = if self.viewport_width > 0.0 {
            Some(self.viewport_width)
        } else {
            store.try_row::<Layout>(node).and_then(|l| {
                let w = l.width();
                (w.is_points() && w.value().is_finite() && w.value() > 0.0).then_some(w.value())
            })
        }?;
        Some((cw - vw).max(0.0))
    }

    #[inline]
    fn clamp_x(x: f32, max_x: f32, rtl: bool) -> f32 {
        if rtl {
            x.clamp(-max_x, 0.0)
        } else {
            x.clamp(0.0, max_x)
        }
    }

    #[inline]
    pub(super) fn apply_scroll_delta(
        &mut self,
        store: &NodeStore,
        node: NodeId,
        signed_delta: f32,
        rtl: bool,
    ) -> bool {
        let Some(max_x) = self.max_scroll_x(store, node).filter(|&m| m > DELTA_EPS) else {
            return false;
        };
        let cur = Self::clamp_x(self.scroll_x, max_x, rtl);
        let next = Self::clamp_x(cur + signed_delta, max_x, rtl);
        self.scroll_x = next;
        if (next - cur).abs() > DELTA_EPS {
            self.pending_scroll_x = Some(next);
            true
        } else {
            false
        }
    }

    #[inline]
    pub(super) fn sync_idle_cursor(&mut self, store: &NodeStore, node: NodeId, manage_cursor: bool) -> bool {
        if !manage_cursor || self.dragging {
            return false;
        }
        let (allow_x, allow_y, _) = Self::scroll_policy(store, node);
        let can_drag = allow_x
            && !allow_y
            && !is_subtree_disabled(store, node)
            && self
                .max_scroll_x(store, node)
                .is_some_and(|m| m > DELTA_EPS);
        let desired = if can_drag {
            CursorKind::Grab
        } else {
            CursorKind::Auto
        };
        if self.applied_cursor != Some(desired) {
            self.applied_cursor = Some(desired);
            self.pending_cursor = Some(desired);
            true
        } else {
            false
        }
    }

    #[inline]
    pub(super) fn abort_tracking(&mut self, store: &NodeStore, node: NodeId, manage_cursor: bool) -> bool {
        let was_dragging = self.dragging;
        self.tracking = false;
        self.dragging = false;
        if was_dragging && manage_cursor {
            self.applied_cursor = None;
            self.sync_idle_cursor(store, node, manage_cursor)
        } else {
            false
        }
    }
}

/// Fixed-capacity, zero-allocation surface-shared tracker suppressing the single trailing child
/// `Press` event immediately following a completed click-drag on a [`ScrollAffordance`] container.
#[derive(Clone, Copy, Default)]
struct SuppressedStrip {
    node: NodeId,
    up_timestamp_us: u64,
}

#[derive(Default)]
pub(super) struct PressSuppressionState {
    entries: Cell<[SuppressedStrip; MAX_SUPPRESSED_STRIPS]>,
    len: Cell<u8>,
}

impl PressSuppressionState {
    pub(super) fn arm(&self, node: NodeId, up_timestamp_us: u64) {
        if node.is_null() {
            return;
        }
        let (mut entries, mut len) = (self.entries.get(), self.len.get() as usize);
        for slot in &mut entries[..len] {
            if slot.node == node {
                slot.up_timestamp_us = up_timestamp_us;
                self.entries.set(entries);
                return;
            }
        }
        if len == MAX_SUPPRESSED_STRIPS {
            entries.copy_within(1..len, 0);
            len -= 1;
        }
        entries[len] = SuppressedStrip {
            node,
            up_timestamp_us,
        };
        self.entries.set(entries);
        self.len.set((len + 1) as u8);
    }

    pub(super) fn disarm(&self, node: NodeId) {
        let len = self.len.get() as usize;
        if len == 0 {
            return;
        }
        let mut entries = self.entries.get();
        if let Some(pos) = entries[..len].iter().position(|e| e.node == node) {
            entries.copy_within(pos + 1..len, pos);
            entries[len - 1] = SuppressedStrip::default();
            self.entries.set(entries);
            self.len.set((len - 1) as u8);
        }
    }

    fn clear(&self) {
        if self.len.get() == 0 {
            return;
        }
        self.entries
            .set([SuppressedStrip::default(); MAX_SUPPRESSED_STRIPS]);
        self.len.set(0);
    }

    fn consume_if_suppressed(&self, store: &NodeStore, target: NodeId, press_ts_us: u64) -> bool {
        let len = self.len.get() as usize;
        if len == 0 || target.is_null() {
            return false;
        }
        let mut entries = self.entries.get();
        let (mut write, mut suppressed) = (0usize, false);
        for read in 0..len {
            let entry = entries[read];
            if entry.node.is_null() || !store.is_live(entry.node) {
                continue;
            }
            if !suppressed && is_within_subtree(store, target, entry.node) {
                let fresh = entry.up_timestamp_us == 0
                    || press_ts_us == 0
                    || press_ts_us.saturating_sub(entry.up_timestamp_us)
                        <= PRESS_SUPPRESS_WINDOW_US;
                if fresh {
                    suppressed = true;
                }
                continue;
            }
            entries[write] = entry;
            write += 1;
        }
        entries[write..len].fill(SuppressedStrip::default());
        self.entries.set(entries);
        self.len.set(write as u8);
        suppressed
    }
}

pub(super) struct DragPressSuppressor(pub(super) Rc<PressSuppressionState>);

impl InputInterceptor<ViewInputCtx<'_>> for DragPressSuppressor {
    fn intercept(&mut self, ev: &ValidatedEvent<'_>, cx: &mut ViewInputCtx<'_>) -> Disposition {
        match ev.interaction() {
            Some(InteractionEvent::Press)
                if self
                    .0
                    .consume_if_suppressed(cx.store(), ev.node(), ev.timestamp().0) =>
            {
                Disposition::Consumed
            }
            Some(InteractionEvent::KeyDown | InteractionEvent::PointerDown) => {
                // Any fresh keyboard or pointer interaction invalidates an armed post-drag click
                // suppression window so rapid follow-up taps or Enter/Space are never dropped.
                self.0.clear();
                Disposition::PassThrough
            }
            _ => Disposition::PassThrough,
        }
    }
}
