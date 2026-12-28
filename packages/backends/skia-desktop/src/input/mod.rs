//! Focus/blur dispatch and scroll input for [`DesktopSession`]. Pointer lifecycle
//! (`PointerDown`/`Move`/`Up`/`Enter`/`Leave`/`Cancel`, declarative capture, and `Press`-on-release)
//! lives in [`crate::pointer`].

use nativeview_abi::{EventBatchBuf, EventFlags, NodeId, TimestampUs};
use nativeview_backend_skia::{FocusModality, InteractionState, RetainedEditHost};
use nativeview_engine::ext::input::{annotate_pointer_norms, PointerGeometry};
use nativeview_engine::LayoutRect;
use nativeview_store::NodeStore;

use crate::session::{now_us, DesktopSession, ShellSkiaBackend};
use crate::{DesktopApp, DesktopHostError};

pub(crate) mod ime;
pub(crate) mod selection;

#[cfg(test)]
pub(crate) fn format_keydown_shorthand(
    key: &str,
    meta: bool,
    ctrl: bool,
    shift: bool,
    alt: bool,
) -> String {
    let mut out = String::with_capacity(key.len() + 24);
    if meta { out.push_str("Cmd+"); }
    if ctrl { out.push_str("Ctrl+"); }
    if shift { out.push_str("Shift+"); }
    if alt { out.push_str("Alt+"); }
    out.push_str(key);
    out
}

/// Skia's [`PointerGeometry`]: live visual rects (scroll, transforms and running animations
/// applied), the layout box when a node has none.
struct SkiaPointerGeometry<'a> {
    store: &'a NodeStore,
    backend: &'a ShellSkiaBackend,
}

impl PointerGeometry for SkiaPointerGeometry<'_> {
    fn local_rect(&self, node: NodeId) -> Option<LayoutRect> {
        self.backend
            .visual_rect_of(self.store, node)
            .or_else(|| self.backend.layout_tree().layout_of(node))
    }
}

#[inline]
pub(crate) fn is_focusable(backend: &ShellSkiaBackend, store: &NodeStore, id: NodeId) -> bool {
    nativeview_engine::is_focusable_node(store, &backend.layout_tree().scene().style_cascade(), id)
}

/// Focus target of a primary press on press hit `hit` (the deepest painted node;
/// [`nativeview_engine::press_focus_target`]).
pub(crate) fn press_focus_at(
    store: &NodeStore,
    backend: &ShellSkiaBackend,
    hit: Option<NodeId>,
) -> Option<NodeId> {
    nativeview_engine::press_focus_target(
        store,
        &backend.layout_tree().scene().style_cascade(),
        hit,
        backend.focused_node(),
    )
}

impl<A: DesktopApp> DesktopSession<A> {
    pub(crate) fn reset_multi_click(&mut self) {
        self.replica.backend_mut().reset_click_count();
    }

    pub(crate) fn finalize_input_turn(
        &mut self,
        events: &mut EventBatchBuf,
        mut visual_changed: bool,
    ) -> Result<bool, DesktopHostError> {
        visual_changed |= self.end_closed_overlay_scrub(events);
        {
            let store = self.replica.store();
            let backend = self.replica.backend();
            let _ = nativeview_backend_skia::RetainedEditHost::sync_edit_geometry_events(
                backend,
                store,
                self.surface_id,
                TimestampUs(now_us()),
                events,
            );
        }
        if events.is_empty() && !visual_changed {
            return Ok(false);
        }
        let (store, backend) = (self.replica.store(), self.replica.backend());
        annotate_pointer_norms(store, events, &SkiaPointerGeometry { store, backend });
        let handled = if events.is_empty() {
            false
        } else {
            self.dispatch_app_events(events.as_validated())
        };
        if handled {
            self.render_and_rasterize()?;
        } else if visual_changed {
            self.rasterize_current();
        }
        Ok(handled || visual_changed)
    }

    /// Programmatically moves focus to `next_focus` (or blurs when `None`).
    pub fn focus_node(&mut self, next_focus: Option<NodeId>) -> Result<bool, DesktopHostError> {
        self.focus_node_with_modality(next_focus, FocusModality::Programmatic)
    }

    /// Moves focus to `next_focus` under `modality` (`Pointer` vs `Keyboard` for `:focus-visible`),
    /// cancelling any active IME composition before emitting `Blur`/`Focus` events and redrawing.
    pub fn focus_node_with_modality(
        &mut self,
        next_focus: Option<NodeId>,
        modality: FocusModality,
    ) -> Result<bool, DesktopHostError> {
        let prev_focus = self.replica.backend().focused_node();
        let prev_modality = self.replica.backend().interaction_tracker().focus_modality();
        let next_valid =
            next_focus.filter(|&id| is_focusable(self.replica.backend(), self.replica.store(), id));
        let ts = TimestampUs(now_us());
        let mut events = EventBatchBuf::with_capacity(3, 0);
        // Cancel any active composition on the outgoing node BEFORE `set_focused_node_with_modality`
        // clears the edit handler's focus state.
        if let Some(old_id) = prev_focus
            && next_valid != prev_focus
        {
            self.replica
                .backend()
                .cancel_focused_composition(old_id, self.surface_id, ts, &mut events);
        }
        {
            let (store, backend) = self.replica.store_and_backend_mut();
            backend.set_focused_node_with_modality(store, next_valid, modality);
        }
        let resolved_next = self.replica.backend().focused_node();
        let modality_changed = resolved_next.is_some() && prev_modality != modality;
        if resolved_next == prev_focus && !modality_changed {
            return Ok(false);
        }
        if resolved_next == prev_focus {
            self.rasterize_current();
            return Ok(true);
        }
        self.replica.backend().clear_focused_pointer_drag();
        self.reset_multi_click();
        if let Some(old_id) = prev_focus {
            events.push_blur(self.surface_id, old_id, ts);
        }
        if let Some(new_id) = resolved_next {
            let fv = self
                .replica
                .backend()
                .interaction_state(new_id)
                .contains(InteractionState::FOCUS_VISIBLE);
            events.push_focus_with_flags(
                self.surface_id,
                new_id,
                ts,
                if fv {
                    EventFlags::FOCUS_VISIBLE
                } else {
                    EventFlags::EMPTY
                },
            );
        }
        nativeview_backend_skia::RetainedEditHost::sync_edit_geometry_events(
            self.replica.backend(),
            self.replica.store(),
            self.surface_id,
            ts,
            &mut events,
        );
        self.dispatch_and_redraw(&events)?;
        if resolved_next.is_some() && self.maybe_reveal_focused_above_keyboard() {
            self.rasterize_current();
        }
        Ok(true)
    }

    /// Scrolls the `ScrollView` chain under logical `(x, y)` deterministically by `(delta_x, delta_y)`
    /// (positive `delta_y` scrolls down), enforcing `Scroll::axes` + `overscroll-behavior`,
    /// dispatching `ScrollEvent::Scroll` into the app, and re-rendering / re-rasterizing.
    pub fn handle_scroll_logical(
        &mut self,
        x: f32,
        y: f32,
        delta_x: f32,
        delta_y: f32,
    ) -> Result<bool, DesktopHostError> {
        self.handle_scroll_input_logical(
            x,
            y,
            delta_x,
            delta_y,
            nativeview_layout::ScrollInputKind::Instant,
        )
    }
}
