//! Shared dock state used by library and copied sheet components.

use std::borrow::Cow;

use nativeview_abi::NV_HOST_CAP_NATIVE_DOCKED_SHEET;
use nativeview_interop::traits::{RealizedTables, try_use_trait};
use nativeview_primitives::sheet::{SheetDockRect, SheetEdge};
use nativeview_reactive::{Callback, LocalSignal, StoredValue, on_cleanup, untrack};
use nativeview_tables::LayoutDirection;
use nativeview_tables::tables::HeroTransitionMode;
use nativeview_view::{NodeRef, use_node_ref};

use nativeview_primitives::pan::PanPhase;

/// Zero-allocation pan event forwarded from [`crate::SheetDock`] to its linked [`crate::Sheet`].
#[doc(hidden)]
#[derive(Debug, Clone, Copy)]
pub struct DockDragEvent {
    pub phase: PanPhase,
    pub total_dx: f32,
    pub total_dy: f32,
    pub vx: f32,
    pub vy: f32,
}

/// Returns `true` when the active host advertises [`NV_HOST_CAP_NATIVE_DOCKED_SHEET`]
/// (iOS UIKit / SwiftUI with runtime-probed `_UISheetAnimationController`).
#[inline]
pub fn host_supports_native_docked_sheet() -> bool {
    try_use_trait::<RealizedTables>()
        .is_some_and(|t| t.realizes(NV_HOST_CAP_NATIVE_DOCKED_SHEET.0) == Some(true))
}

/// Reactive `Copy` handle linking a [`crate::SheetDock`] anchor lip/bar with its [`crate::Sheet`].
///
/// Created via [`use_sheet_dock`]. Tracks the shared transition tag, live unscaled viewport
/// rectangle, resting corner radius, docked/minimized state, active drag-up gesture state, and
/// source visibility during flight.
#[derive(Clone, Copy)]
pub struct SheetDockHandle {
    tag: StoredValue<Cow<'static, str>>,
    node_ref: NodeRef,
    resting_rect: LocalSignal<Option<SheetDockRect>>,
    hide_source: LocalSignal<bool>,
    dragging_up: LocalSignal<bool>,
    docked: LocalSignal<bool>,
    mounted: LocalSignal<bool>,
    minimize_nonce: LocalSignal<u32>,
    transition_mode: LocalSignal<HeroTransitionMode>,
    edge: LocalSignal<SheetEdge>,
    direction: LocalSignal<LayoutDirection>,
    drag_handler: StoredValue<Option<Callback<DockDragEvent>>>,
}

/// Creates a reactive [`SheetDockHandle`] identified by `tag` (matching `nv.shared_transition.tag`
/// across [`crate::SheetDock`] and [`crate::Sheet`]).
pub fn use_sheet_dock(tag: impl Into<Cow<'static, str>>) -> SheetDockHandle {
    SheetDockHandle {
        tag: StoredValue::new(tag.into()),
        node_ref: use_node_ref(),
        resting_rect: LocalSignal::new(None),
        hide_source: LocalSignal::new(false),
        dragging_up: LocalSignal::new(false),
        docked: LocalSignal::new(false),
        mounted: LocalSignal::new(false),
        minimize_nonce: LocalSignal::new(0),
        transition_mode: LocalSignal::new(HeroTransitionMode::Native),
        edge: LocalSignal::new(SheetEdge::Bottom),
        direction: LocalSignal::new(LayoutDirection::Ltr),
        drag_handler: StoredValue::new(None),
    }
}

impl SheetDockHandle {
    /// Tie the source rectangle and drag state to this anchor's mounted lifetime.
    pub fn mount(self) {
        self.mounted.set(true);
        on_cleanup(move || {
            let _ = self.mounted.try_set(false);
            let _ = self.resting_rect.try_set(None);
            let _ = self.dragging_up.try_set(false);
        });
    }

    /// Keep the last unscaled rectangle while an inline anchor is hidden during a morph.
    pub fn measure(self, rect: SheetDockRect, floating: bool) {
        if floating || !self.is_source_hidden() || self.rect_untracked().is_none() {
            self.resting_rect.set_if_changed(Some(rect));
        }
    }

    /// Returns the shared transition tag identifying this dock target.
    pub fn tag(self) -> Cow<'static, str> {
        self.tag.try_with(Clone::clone).unwrap_or(Cow::Borrowed(""))
    }

    /// Returns the [`NodeRef`] attached to the [`crate::SheetDock`] root node.
    #[inline]
    pub fn node_ref(self) -> NodeRef {
        self.node_ref
    }

    /// Returns the latest resting (unscaled) viewport rectangle of the mounted [`crate::SheetDock`].
    #[inline]
    pub fn rect(self) -> Option<SheetDockRect> {
        self.resting_rect.get()
    }

    /// Returns the latest resting viewport rectangle without subscribing to reactive updates.
    #[inline]
    pub fn rect_untracked(self) -> Option<SheetDockRect> {
        untrack(|| self.resting_rect.get())
    }

    /// Returns `true` while a [`crate::SheetDock`] component using this handle is currently mounted.
    #[inline]
    pub fn is_mounted(self) -> bool {
        self.mounted.get()
    }

    /// Returns `true` when the linked sheet is currently minimized into this dock.
    #[inline]
    pub fn is_docked(self) -> bool {
        self.docked.get()
    }

    /// Returns `true` while the user is actively dragging this dock to scrub the sheet open.
    #[inline]
    pub fn is_dragging(self) -> bool {
        self.dragging_up.get()
    }

    /// Updates the logical docked flag (`true` when minimized into this dock, `false` when
    /// open or fully discarded).
    #[inline]
    pub fn set_docked(self, docked: bool) {
        if untrack(|| self.docked.get()) != docked {
            self.docked.set(docked);
        }
    }

    /// Returns `true` while the real [`crate::SheetDock`] visual chrome should stay hidden because the
    /// Layer 1 morphing sheet is open or in flight over it.
    #[inline]
    pub fn is_source_hidden(self) -> bool {
        self.hide_source.get()
    }

    /// Requests the linked [`crate::Sheet`] to minimize/dock smoothly into this anchor.
    #[inline]
    pub fn minimize(self) {
        self.minimize_nonce.with_mut(|n| *n = n.wrapping_add(1));
    }

    /// Returns `true` when the linked sheet should use native OS docked-sheet presentation
    /// (`NV_HOST_CAP_NATIVE_DOCKED_SHEET` advertised and `mode == HeroTransitionMode::Native`).
    #[inline]
    pub fn uses_native_transition(self, mode: HeroTransitionMode) -> bool {
        mode == HeroTransitionMode::Native && host_supports_native_docked_sheet()
    }

    #[doc(hidden)]
    #[inline]
    pub fn minimize_nonce(self) -> u32 {
        self.minimize_nonce.get()
    }

    #[doc(hidden)]
    #[inline]
    pub fn set_source_hidden(self, hidden: bool) {
        if untrack(|| self.hide_source.get()) != hidden {
            self.hide_source.set(hidden);
        }
    }

    #[doc(hidden)]
    #[inline]
    pub fn set_dragging_up(self, active: bool) {
        if untrack(|| self.dragging_up.get()) != active {
            self.dragging_up.set(active);
        }
    }

    #[doc(hidden)]
    #[inline]
    pub fn set_transition_mode(self, mode: HeroTransitionMode) {
        if untrack(|| self.transition_mode.get()) != mode {
            self.transition_mode.set(mode);
        }
    }

    #[doc(hidden)]
    #[inline]
    pub fn transition_mode(self) -> HeroTransitionMode {
        self.transition_mode.get()
    }

    #[doc(hidden)]
    #[inline]
    pub fn set_edge_and_direction(self, edge: SheetEdge, dir: LayoutDirection) {
        if untrack(|| self.edge.get()) != edge {
            self.edge.set(edge);
        }
        if untrack(|| self.direction.get()) != dir {
            self.direction.set(dir);
        }
    }

    #[doc(hidden)]
    #[inline]
    pub fn edge_untracked(self) -> SheetEdge {
        untrack(|| self.edge.get())
    }

    #[doc(hidden)]
    #[inline]
    pub fn direction_untracked(self) -> LayoutDirection {
        untrack(|| self.direction.get())
    }

    #[doc(hidden)]
    #[inline]
    pub fn set_drag_handler(self, handler: Option<Callback<DockDragEvent>>) {
        let _ = self.drag_handler.try_write(|slot| *slot = handler);
    }

    #[doc(hidden)]
    #[inline]
    pub fn dispatch_drag(self, ev: DockDragEvent) -> bool {
        let cb = self.drag_handler.try_with(|slot| *slot).ok().flatten();
        if let Some(cb) = cb {
            let _ = cb.try_call(ev);
            true
        } else {
            false
        }
    }
}
