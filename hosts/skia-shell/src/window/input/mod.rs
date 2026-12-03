//! Focus/blur dispatch, `TextInput` click/multi-click selection, and scroll input for
//! [`DesktopSession`]. Pointer lifecycle (`PointerDown`/`Move`/`Up`/`Enter`/`Leave`/`Cancel`,
//! declarative capture, and `Press`-on-release) lives in [`super::pointer`].

use std::time::{Duration, Instant};

use nve_abi::{EventBatchBuf, EventFlags, NodeId, TextInputEvent, TimestampUs};
use nve_backend_skia::{FocusModality, InteractionState};
use nve_engine::ext::input::{annotate_pointer_norms, PointerGeometry};
use nve_engine::LayoutRect;
use nve_store::NodeStore;

pub mod clipboard;
mod ime;
pub mod text_edit;
#[cfg(test)]
mod selection_tests;
#[cfg(test)]
mod tests;
#[cfg(test)]
mod text_maturity_tests;

use super::session::{now_us, DesktopSession, ShellSkiaBackend};
pub(super) use text_edit::{paragraph_bounds_at, word_bounds_at};
#[cfg(test)]
pub(crate) use text_edit::{
    format_keydown_shorthand, normalize_line_endings, sanitize_pasted_multiline,
    sanitize_pasted_single_line,
};
use super::{DesktopApp, DesktopHostError};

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

const MULTI_CLICK_MAX_INTERVAL: Duration = Duration::from_millis(400);
const MULTI_CLICK_MAX_DIST_SQ: f32 = 36.0; // 6.0 logical px

#[inline]
pub(super) fn is_focusable(backend: &ShellSkiaBackend, store: &NodeStore, id: NodeId) -> bool {
    nve_engine::is_focusable_node(store, &backend.layout_tree().scene().style_cascade(), id)
}

/// Focus target of a primary press on press hit `hit` (the deepest painted node;
/// [`nve_engine::press_focus_target`]).
pub(super) fn press_focus_at(
    store: &NodeStore,
    backend: &ShellSkiaBackend,
    hit: Option<NodeId>,
) -> Option<NodeId> {
    nve_engine::press_focus_target(
        store,
        &backend.layout_tree().scene().style_cascade(),
        hit,
        backend.focused_node(),
    )
}

impl<A: DesktopApp> DesktopSession<A> {
    pub(super) fn reset_multi_click(&mut self) {
        self.last_click_time = None;
        self.last_click_node = None;
        self.last_click_count = 0;
    }

    pub(super) fn finalize_input_turn(
        &mut self,
        events: &mut EventBatchBuf,
        visual_changed: bool,
    ) -> Result<bool, DesktopHostError> {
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
    /// emitting balanced `CompositionEnd` + `Blur`/`Focus` events and re-rendering/rasterizing.
    pub fn focus_node_with_modality(
        &mut self,
        next_focus: Option<NodeId>,
        modality: FocusModality,
    ) -> Result<bool, DesktopHostError> {
        let prev_focus = self.replica.backend().focused_node();
        let prev_modality = self.replica.backend().interaction_tracker().focus_modality();
        let had_preedit = self.replica.backend().focus_state().ime_preedit.is_some();
        let next_valid = next_focus.filter(|&id| is_focusable(self.replica.backend(), self.replica.store(), id));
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
        self.dragging_text_node = None;
        self.reset_multi_click();
        let ts = TimestampUs(now_us());
        let mut events = EventBatchBuf::with_capacity(3, 0);
        if let Some(old_id) = prev_focus {
            if had_preedit {
                self.push_composition_event(
                    &mut events,
                    old_id,
                    ts,
                    TextInputEvent::CompositionEnd,
                    "",
                );
            }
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
        self.dispatch_and_redraw(&events)?;
        Ok(true)
    }

    pub(super) fn update_text_click_selection(
        &mut self,
        x: f32,
        y: f32,
        next_focus: Option<NodeId>,
    ) -> bool {
        let Some(text_id) = self
            .replica
            .backend()
            .focused_node()
            .filter(|&id| {
                self.replica
                    .backend()
                    .is_text_input(self.replica.store(), id)
            })
            .filter(|&id| next_focus == Some(id))
        else {
            self.dragging_text_node = None;
            self.reset_multi_click();
            return false;
        };

        let now = Instant::now();
        let dx = x - self.last_click_pos.0;
        let dy = y - self.last_click_pos.1;
        let in_chain = self.last_click_node == Some(text_id)
            && self
                .last_click_time
                .is_some_and(|t| now.duration_since(t) <= MULTI_CLICK_MAX_INTERVAL)
            && (dx * dx + dy * dy) <= MULTI_CLICK_MAX_DIST_SQ;

        let click_count = if in_chain {
            match self.last_click_count {
                1 => 2,
                2 => 3,
                _ => 1,
            }
        } else {
            1
        };

        let hit_idx = self
            .replica
            .backend()
            .cursor_index_at_x(self.replica.store(), text_id, x)
            .unwrap_or_else(|| self.replica.backend().focus_state().caret_byte_index);
        let prev_sel = (
            self.replica.backend().focus_state().selection_anchor,
            self.replica.backend().focus_state().caret_byte_index,
        );

        match click_count {
            2 => {
                let val = self
                    .replica
                    .backend()
                    .text_input_value(self.replica.store(), text_id)
                    .unwrap_or_default();
                let (w_start, w_end) = word_bounds_at(&val, hit_idx);
                let (store, backend) = self.replica.store_and_backend_mut();
                backend.set_caret_and_selection(store, w_end, w_start);
                self.dragging_text_node = None;
            }
            3 => {
                let val = self
                    .replica
                    .backend()
                    .text_input_value(self.replica.store(), text_id)
                    .unwrap_or_default();
                let (p_start, p_end) = paragraph_bounds_at(&val, hit_idx);
                let (store, backend) = self.replica.store_and_backend_mut();
                backend.set_caret_and_selection(store, p_end, p_start);
                self.dragging_text_node = None;
            }
            _ => {
                let (store, backend) = self.replica.store_and_backend_mut();
                backend.set_caret_and_selection(store, hit_idx, hit_idx);
                self.dragging_text_node = Some(text_id);
            }
        }
        self.last_click_time = Some(now);
        self.last_click_pos = (x, y);
        self.last_click_node = Some(text_id);
        self.last_click_count = click_count;

        let next_sel = (
            self.replica.backend().focus_state().selection_anchor,
            self.replica.backend().focus_state().caret_byte_index,
        );
        if next_sel != prev_sel {
            self.mark_a11y_dirty(text_id);
            true
        } else {
            false
        }
    }

    /// Scrolls the `ScrollView` chain under logical `(x, y)` deterministically by `(delta_x, delta_y)`
    /// (positive `delta_y` scrolls down), enforcing `Scroll::axes` + `overscroll-behavior`,
    /// dispatching `ScrollEvent::Scroll` into the app, and re-rendering / re-rasterizing.
    #[cfg(test)]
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
            nve_layout::ScrollInputKind::Instant,
        )
    }
}
