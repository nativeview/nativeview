//! Module-free desktop accessibility adapter seam ([`A11yWindowAdapter`]) and
//! [`DesktopSession`] assistive-technology action dispatch.
//!
//! Runnable shells (such as `hosts/skia-shell`) implement [`A11yWindowAdapter`] over
//! `nativeview-accessibility` + `accesskit_winit`, while module-free embedders and headless tests use
//! [`NoopA11yAdapter`].

use std::any::Any;

use nativeview_abi::{EventBatchBuf, NodeId, TimestampUs};
use nativeview_engine::focus_query::is_subtree_disabled;
use nativeview_store::{ChangeSet, NodeStore};
use nativeview_backend_skia::{A11yEditOp, RetainedEditHost};
use winit::event::WindowEvent;
use winit::window::{Window, WindowId};

use super::input::is_focusable;
use super::multi_window::SurfaceWindow;
use super::session::{now_us, DesktopSession, ShellSkiaBackend};
use super::window::DesktopWindowHost;
use super::{DesktopApp, DesktopHostError};

pub use nativeview_abi::a11y_action::{A11yAction, ResolvedA11yAction};

/// Outcome of delivering an asynchronous OS accessibility event to an [`A11yWindowAdapter`].
#[derive(Debug, Clone, PartialEq)]
pub enum A11yEventOutcome {
    /// Event required no host action.
    None,
    /// Assistive technology connected and initial tree was pushed.
    Activated,
    /// Assistive technology disconnected; clear pending dirty sets.
    Deactivated,
    /// Assistive technology requested an action on a live node.
    Action(ResolvedA11yAction),
}

/// Per-window OS accessibility adapter owned by [`SurfaceWindow`] (dropped strictly before
/// `winit::Window` per `[INV:gpu-context-loss-drop-order]`).
pub trait A11yWindowAdapter {
    /// Forwards a `winit` [`WindowEvent`] to the underlying OS accessibility adapter.
    fn process_window_event(&mut self, window: &Window, event: &WindowEvent);
    /// Returns `true` when an OS assistive technology client is actively attached.
    fn is_active(&self) -> bool;
    /// Advances the adapter's store epoch (e.g. after a keyframe reset or hot reload).
    fn advance_epoch(&mut self);
    /// Pushes incremental (or forced geometry/scroll) semantic tree updates to the OS adapter.
    #[allow(clippy::too_many_arguments)]
    fn sync_incremental(
        &mut self,
        store: &NodeStore,
        changes: &ChangeSet,
        backend: &ShellSkiaBackend,
        scale_factor: f32,
        window_title: &str,
        dirty_nodes: &[NodeId],
        force_geometry_or_scroll: bool,
    );
    /// Handles an asynchronous adapter payload delivered through the event loop proxy.
    fn handle_event(
        &mut self,
        payload: Box<dyn Any + Send>,
        store: &NodeStore,
        backend: &ShellSkiaBackend,
        scale_factor: f32,
        window_title: &str,
        store_generation_changed: bool,
    ) -> A11yEventOutcome;
}

/// Zero-overhead no-op adapter when no accessibility module is attached.
#[derive(Debug, Default)]
pub struct NoopA11yAdapter;

impl A11yWindowAdapter for NoopA11yAdapter {
    fn process_window_event(&mut self, _window: &Window, _event: &WindowEvent) {}
    fn is_active(&self) -> bool {
        false
    }
    fn advance_epoch(&mut self) {}
    fn sync_incremental(
        &mut self,
        _store: &NodeStore,
        _changes: &ChangeSet,
        _backend: &ShellSkiaBackend,
        _scale_factor: f32,
        _window_title: &str,
        _dirty_nodes: &[NodeId],
        _force_geometry_or_scroll: bool,
    ) {
    }
    fn handle_event(
        &mut self,
        _payload: Box<dyn Any + Send>,
        _store: &NodeStore,
        _backend: &ShellSkiaBackend,
        _scale_factor: f32,
        _window_title: &str,
        _store_generation_changed: bool,
    ) -> A11yEventOutcome {
        A11yEventOutcome::None
    }
}

pub use nativeview_abi::a11y_action::char_index_to_byte_offset;

/// Returns `true` when `id` is live, attached to `NodeId::ROOT`, not inert under an open modal,
/// not inside a closed overlay, not effectively `display: none` or `visibility: hidden`, and not
/// `aria-hidden`.
pub fn is_a11y_target_reachable(
    store: &NodeStore,
    backend: &ShellSkiaBackend,
    id: NodeId,
) -> bool {
    nativeview_engine::focus_query::is_a11y_target_reachable(
        store,
        &backend.layout_tree().scene().style_cascade(),
        id,
    )
}

impl<A: DesktopApp> DesktopSession<A> {
    /// Marks `id` for incremental accessibility tree synchronization on the next sync pass.
    #[inline]
    pub fn mark_a11y_dirty(&mut self, id: NodeId) {
        if !self.a11y_dirty_nodes.contains(&id) {
            self.a11y_dirty_nodes.push(id);
        }
    }

    /// Returns `true` when accessibility state has unsynced wire frames, dirty nodes, or a pending full sync.
    #[inline]
    pub fn has_pending_a11y_dirty(&self) -> bool {
        self.a11y_needs_full_sync
            || !self.a11y_dirty_nodes.is_empty()
            || self.replica.last_changes().frame != self.a11y_synced_wire_frame
    }

    /// Returns the number of queued dirty node IDs awaiting accessibility synchronization.
    #[inline]
    pub fn a11y_dirty_nodes_len(&self) -> usize {
        self.a11y_dirty_nodes.len()
    }

    /// Clears local dirty tracking and marks the current wire frame synchronized.
    pub fn mark_a11y_full_synced(&mut self) {
        self.a11y_dirty_nodes.clear();
        self.a11y_needs_full_sync = false;
        self.a11y_synced_wire_frame = self.replica.last_changes().frame;
    }

    /// Runs an incremental accessibility sync callback with the drained dirty set and wire diff.
    pub fn sync_a11y_with<R>(
        &mut self,
        active: bool,
        force_geometry_or_scroll: bool,
        f: impl FnOnce(&NodeStore, &ChangeSet, &ShellSkiaBackend, f32, &[NodeId], bool) -> R,
    ) -> Option<R> {
        if !active {
            self.mark_a11y_full_synced();
            return None;
        }
        let mut dirty = std::mem::take(&mut self.a11y_dirty_nodes);
        let force = force_geometry_or_scroll || std::mem::take(&mut self.a11y_needs_full_sync);
        let empty = ChangeSet::default();
        let last_changes = self.replica.last_changes();
        let has_fresh_wire = last_changes.frame != self.a11y_synced_wire_frame;
        let changes = if has_fresh_wire { last_changes } else { &empty };
        let res = f(
            self.replica.store(),
            changes,
            self.replica.backend(),
            self.viewport.scale_factor,
            &dirty,
            force,
        );
        if has_fresh_wire {
            self.a11y_synced_wire_frame = last_changes.frame;
        }
        dirty.clear();
        self.a11y_dirty_nodes = dirty;
        Some(res)
    }

    /// Dispatches a translated assistive-technology [`ResolvedA11yAction`] into the app and
    /// backend, returning `Ok(true)` when state or pixels changed.
    pub fn dispatch_a11y_action(
        &mut self,
        resolved: ResolvedA11yAction,
    ) -> Result<bool, DesktopHostError> {
        let target = resolved.target;
        if !self.replica.store().is_live(target) {
            return Ok(false);
        }
        if !matches!(resolved.action, A11yAction::Blur)
            && !is_a11y_target_reachable(self.replica.store(), self.replica.backend(), target)
        {
            return Ok(false);
        }
        let is_disabled = is_subtree_disabled(self.replica.store(), target);

        match resolved.action {
            A11yAction::Click | A11yAction::Expand | A11yAction::Collapse => {
                if is_disabled {
                    return Ok(false);
                }
                if matches!(resolved.action, A11yAction::Expand | A11yAction::Collapse) {
                    let expanded = self
                        .replica
                        .store()
                        .try_row::<nativeview_tables::tables::Accessibility>(target)
                        .and_then(|a| a.expanded());
                    let should_toggle = matches!(
                        (resolved.action, expanded),
                        (
                            A11yAction::Expand,
                            Some(nativeview_tables::tables::AriaTriState::False)
                        ) | (
                            A11yAction::Collapse,
                            Some(
                                nativeview_tables::tables::AriaTriState::True
                                    | nativeview_tables::tables::AriaTriState::Mixed
                            )
                        )
                    );
                    if !should_toggle {
                        return Ok(false);
                    }
                }
                let store = self.replica.store();
                let backend = self.replica.backend();
                let rect = if store.is_inline(target) {
                    backend.owner_paragraph(target).and_then(|p| {
                        backend
                            .inline_node_bounds(store, p, target)
                            .or_else(|| backend.visual_rect_of(store, p))
                    })
                } else {
                    backend
                        .visual_rect_of(store, target)
                        .or_else(|| backend.layout_tree().layout_of(target))
                };
                let (cx, cy) =
                    rect.map_or((0.0, 0.0), |r| (r.x + r.width * 0.5, r.y + r.height * 0.5));
                let mut events = std::mem::take(&mut self.event_batch_scratch);
                events.clear();
                events.push_press(self.surface_id, target, TimestampUs(now_us()), cx, cy);
                let res = self.dispatch_and_redraw(&events);
                self.event_batch_scratch = events;
                res?;
                Ok(true)
            }
            A11yAction::Focus => {
                if is_disabled {
                    return Ok(false);
                }
                self.replica
                    .backend_mut()
                    .record_input_modality(nativeview_backend_skia::FocusModality::Keyboard);
                self.focus_node_with_modality(
                    Some(target),
                    nativeview_backend_skia::FocusModality::Programmatic,
                )
            }
            A11yAction::Blur => {
                if self.replica.backend().focused_node() == Some(target) {
                    self.focus_node(None)
                } else {
                    Ok(false)
                }
            }
            A11yAction::SetValue(raw_val) => {
                if is_disabled {
                    return Ok(false);
                }
                if self.replica.backend().is_editable_node(self.replica.store(), target) {
                    if self.replica.backend().focused_node() != Some(target) {
                        let _ = self.focus_node(Some(target))?;
                    }
                    let mut events = EventBatchBuf::with_capacity(1, raw_val.len());
                    let ts = TimestampUs(now_us());
                    let sid = self.surface_id;
                    let outcome = {
                        let (store, backend) = self.replica.store_and_backend_mut();
                        backend.handle_a11y_edit(
                            store,
                            sid,
                            ts,
                            target,
                            A11yEditOp::SetValue(&raw_val),
                            &mut events,
                        )
                    };
                    if let Some(outcome) = outcome {
                        if !outcome.handled {
                            return Ok(false);
                        }
                        if outcome.visual_changed {
                            self.mark_a11y_dirty(target);
                        }
                        if !events.is_empty() {
                            self.dispatch_and_redraw(&events)?;
                        } else if outcome.visual_changed {
                            self.rasterize_current();
                        }
                        return Ok(true);
                    }
                }
                Ok(false)
            }
            A11yAction::SetNumericValue(val) => {
                if is_disabled || !val.is_finite() {
                    return Ok(false);
                }
                // Custom `setnumericvalue` (f64 LE payload, target-only) for numeric value controls.
                const NAME: &str = "setnumericvalue";
                let bytes = val.to_le_bytes();
                let mut events = EventBatchBuf::with_capacity(1, NAME.len() + bytes.len());
                events.push_custom_with_flags(
                    self.surface_id,
                    target,
                    TimestampUs(now_us()),
                    NAME,
                    &bytes,
                    nativeview_abi::EventFlags::NO_BUBBLE,
                );
                self.dispatch_and_redraw(&events)?;
                Ok(true)
            }
            A11yAction::ReplaceSelectedText(raw_val) => {
                if is_disabled
                    || !self.replica.backend().is_editable_node(self.replica.store(), target)
                {
                    return Ok(false);
                }
                if self.replica.backend().focused_node() != Some(target) {
                    let _ = self.focus_node(Some(target))?;
                }
                let mut events = EventBatchBuf::with_capacity(1, raw_val.len());
                let ts = TimestampUs(now_us());
                let sid = self.surface_id;
                let Some(outcome) = ({
                    let (store, backend) = self.replica.store_and_backend_mut();
                    backend.handle_a11y_edit(
                        store,
                        sid,
                        ts,
                        target,
                        A11yEditOp::ReplaceSelectedText(&raw_val),
                        &mut events,
                    )
                }) else {
                    return Ok(false);
                };
                if !outcome.handled {
                    return Ok(false);
                }
                if outcome.visual_changed {
                    self.mark_a11y_dirty(target);
                }
                if !events.is_empty() {
                    self.dispatch_and_redraw(&events)?;
                } else if outcome.visual_changed {
                    self.rasterize_current();
                }
                Ok(true)
            }
            A11yAction::SetTextSelection {
                anchor_char,
                focus_char,
            } => {
                if is_disabled
                    || !self.replica.backend().is_editable_node(self.replica.store(), target)
                {
                    return Ok(false);
                }
                if self.replica.backend().focused_node() != Some(target) {
                    let _ = self.focus_node(Some(target))?;
                }
                let mut events = EventBatchBuf::new();
                let ts = TimestampUs(now_us());
                let sid = self.surface_id;
                let Some(outcome) = ({
                    let (store, backend) = self.replica.store_and_backend_mut();
                    backend.handle_a11y_edit(
                        store,
                        sid,
                        ts,
                        target,
                        A11yEditOp::SetSelectionChars {
                            anchor_char,
                            focus_char,
                        },
                        &mut events,
                    )
                }) else {
                    return Ok(false);
                };
                if outcome.visual_changed {
                    self.mark_a11y_dirty(target);
                }
                if !events.is_empty() {
                    self.dispatch_and_redraw(&events)?;
                } else if outcome.visual_changed {
                    self.rasterize_current();
                }
                Ok(outcome.handled)
            }
            A11yAction::ScrollIntoView => {
                let mut scrolled = Vec::new();
                let changed = {
                    let (store, backend) = self.replica.store_and_backend_mut();
                    backend.scroll_into_view_collecting(store, target, Some(&mut scrolled))
                };
                if !changed {
                    return Ok(false);
                }
                let ts = TimestampUs(now_us());
                let mut batch = EventBatchBuf::with_capacity(scrolled.len(), 0);
                for &scroll_id in &scrolled {
                    self.mark_a11y_dirty(scroll_id);
                    let (new_x, new_y) = self.replica.backend().scroll_offset(scroll_id);
                    let (cw, ch) = self
                        .replica
                        .backend()
                        .scroll_content_size(self.replica.store(), scroll_id)
                        .unwrap_or((self.viewport.width, self.viewport.height));
                    batch.push_scroll(nativeview_abi::ScrollEventInput { surface: self.surface_id, node: scroll_id, timestamp: ts, x: new_x, y: new_y, content_width: cw, content_height: ch });
                }
                let handled = self.dispatch_app_events(batch.as_validated());
                if handled {
                    self.render_and_rasterize()?;
                } else {
                    self.rasterize_current();
                }
                Ok(true)
            }
            A11yAction::ScrollBy { dx, dy } => self.apply_a11y_scroll(target, dx, dy, false),
            A11yAction::SetScrollOffset { x, y } => self.apply_a11y_scroll(target, x, y, true),
            A11yAction::Increment => self.dispatch_a11y_target_key(target, is_disabled, "ArrowUp"),
            A11yAction::Decrement => {
                self.dispatch_a11y_target_key(target, is_disabled, "ArrowDown")
            }
            A11yAction::ShowContextMenu => {
                self.dispatch_a11y_target_key(target, is_disabled, "ContextMenu")
            }
        }
    }

    fn dispatch_a11y_target_key(
        &mut self,
        target: NodeId,
        is_disabled: bool,
        key: &str,
    ) -> Result<bool, DesktopHostError> {
        if is_disabled {
            return Ok(false);
        }
        let mut changed = false;
        if self.replica.backend().focused_node() != Some(target)
            && is_focusable(self.replica.backend(), self.replica.store(), target)
        {
            changed |= self.focus_node(Some(target))?;
        }
        changed |= self.handle_keydown_for_target(target, key, false, false, false, false)?;
        Ok(changed)
    }

    fn apply_a11y_scroll(
        &mut self,
        target: NodeId,
        a: f32,
        b: f32,
        absolute: bool,
    ) -> Result<bool, DesktopHostError> {
        let prev = self.replica.backend().scroll_offset(target);
        let (store, backend) = self.replica.store_and_backend_mut();
        let (new_x, new_y) = if absolute {
            backend.set_scroll_offset(store, target, a, b)
        } else {
            backend.apply_scroll_delta(store, target, a, b)
        };
        let offset_changed = (prev.0 - new_x).abs() > 1e-4 || (prev.1 - new_y).abs() > 1e-4;
        let (cw, ch) = backend
            .scroll_content_size(store, target)
            .unwrap_or((self.viewport.width, self.viewport.height));
        if offset_changed {
            self.mark_a11y_dirty(target);
        }
        let mut batch = EventBatchBuf::with_capacity(1, 0);
        batch.push_scroll(nativeview_abi::ScrollEventInput { surface: self.surface_id, node: target, timestamp: TimestampUs(now_us()), x: new_x, y: new_y, content_width: cw, content_height: ch });
        let handled = self.dispatch_app_events(batch.as_validated());
        if handled {
            self.render_and_rasterize()?;
        } else if offset_changed {
            self.rasterize_current();
        }
        Ok(handled || offset_changed)
    }
}

impl<A: DesktopApp> SurfaceWindow<A> {
    /// Pushes an incremental (or post-reload full) accessibility update to the OS adapter if an
    /// assistive technology is currently active. Zero work & zero allocations when inactive.
    pub(crate) fn sync_a11y_state(&mut self, force_geometry_or_scroll: bool) {
        let cur_gen = self.session.store_generation();
        if self.a11y_synced_store_gen != cur_gen {
            self.a11y_synced_store_gen = cur_gen;
            self.a11y_adapter.advance_epoch();
        }
        let active = self.a11y_adapter.is_active();
        let title = &self.base_title;
        let adapter = &mut self.a11y_adapter;
        let _ = self.session.sync_a11y_with(
            active,
            force_geometry_or_scroll,
            |store, changes, backend, scale, dirty, force| {
                adapter.sync_incremental(store, changes, backend, scale, title, dirty, force);
            },
        );
    }
}

impl<A: DesktopApp> DesktopWindowHost<A> {
    /// Handles an asynchronous accessibility event delivered through `EventLoopProxy`.
    pub(crate) fn handle_a11y_event(&mut self, window_id: WindowId, payload: Box<dyn Any + Send>) {
        let mut reschedule = false;
        if let Some(sw) = self.windows.get_mut(&window_id) {
            if self.host_services.active_modal_blocker(sw.surface_id).is_some() {
                return;
            }
            let cur_gen = sw.session.store_generation();
            let gen_changed = sw.a11y_synced_store_gen != cur_gen;
            if gen_changed {
                sw.a11y_synced_store_gen = cur_gen;
                sw.a11y_adapter.advance_epoch();
            }
            let outcome = sw.a11y_adapter.handle_event(
                payload,
                sw.session.store(),
                sw.session.backend(),
                sw.session.viewport().scale_factor,
                &sw.base_title,
                gen_changed,
            );
            match outcome {
                A11yEventOutcome::None => {}
                A11yEventOutcome::Activated => {
                    sw.session.mark_a11y_full_synced();
                }
                A11yEventOutcome::Deactivated => {
                    sw.sync_a11y_state(false);
                }
                A11yEventOutcome::Action(resolved) => {
                    if gen_changed {
                        sw.sync_a11y_state(true);
                        return;
                    }
                    match sw.session.dispatch_a11y_action(resolved) {
                        Ok(true) => {
                            let (_, exhausted) = Self::pump_window_async(sw, false);
                            reschedule = exhausted;
                            sw.sync_ime_state();
                            sw.sync_cursor_state();
                            sw.request_redraw();
                        }
                        Ok(false) => {}
                        Err(err) => {
                            eprintln!("[nativeview-backend-skia-desktop] a11y action error: {err}");
                        }
                    }
                }
            }
        }
        if reschedule {
            self.host_services.request_frame_wake();
        }
    }
}
