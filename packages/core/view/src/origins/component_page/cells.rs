//! Isolated per-cell preview mounts, per-cell panic containment, forced pseudo-state cells,
//! inert focus/Tab stripping, and preview `id`/`test_id` sanitization for the Component Page.

use core::cell::{Cell, RefCell};
use std::rc::Rc;

use nativeview_abi::{ColorRgba, InteractionEvent};
use nativeview_engine::devtools::{
    ComponentPageSurroundings, PSEUDO_ACTIVE, PSEUDO_DISABLED, PSEUDO_FOCUS, PSEUDO_FOCUS_VISIBLE,
    PSEUDO_HOVER,
};
use nativeview_reactive::{
    create_child_scope, create_effect_with_payload_in_scope, current_scope_id, in_scope,
    is_scope_alive, on_node_cleanup_in_scope, try_use_context, untrack, ErrorContext, ReadSignal,
    ScopeId,
};
use nativeview_store::{FlatResource, NodeId, RowPatch, RowPatchView, Transaction};
use nativeview_style::TypedStyle;
use nativeview_tables::interaction::{
    style_rules_of, visit_state_style_rules_in_cascade, InteractionState,
};
use nativeview_tables::tables::{Accessibility, AriaRole, DebugId, Interaction, PointerEvents};

use super::super::capture::ComponentPageMountGuard;
use super::ui::MONO_FONT;
use crate::context::{with_mount_cx, ChildTarget, MountCx};
use crate::node::{Node, Text};
use crate::view::{AnyView, View};

#[derive(Default)]
struct CellRegistryInner {
    wrappers: Vec<NodeId>,
    forced: Vec<(NodeId, u8)>,
}

/// Per-overlay registry of mounted preview wrappers and forced pseudo-state cells, synced at the
/// end of every `reconcile` pass so dynamic `Show` children get sanitized and reactive signal
/// updates inside previewed components never wipe forced pseudo-states.
#[derive(Clone, Default)]
pub(super) struct ComponentPageCellRegistry(Rc<RefCell<CellRegistryInner>>);

impl ComponentPageCellRegistry {
    fn register(&self, wrapper: NodeId, pseudo_mask: u8) {
        let mut inner = self.0.borrow_mut();
        if !inner.wrappers.contains(&wrapper) {
            inner.wrappers.push(wrapper);
        }
        if pseudo_mask != 0 && !inner.forced.iter().any(|&(w, _)| w == wrapper) {
            inner.forced.push((wrapper, pseudo_mask));
        }
    }

    fn unregister(&self, wrapper: NodeId) {
        let mut inner = self.0.borrow_mut();
        inner.wrappers.retain(|&w| w != wrapper);
        inner.forced.retain(|&(w, _)| w != wrapper);
    }
}

/// Re-sanitizes all active preview wrappers (catching dynamically mounted `Show`/`For` children)
/// and re-applies forced pseudo-states on top of any signal/theme/edit style rewrites from the
/// current reconcile pass.
pub(super) fn sync_active_cells(
    tx: &mut Transaction<'_>,
    registry: &ComponentPageCellRegistry,
    interactive: bool,
) {
    let (wrappers, forced) = {
        let inner = registry.0.borrow();
        (inner.wrappers.clone(), inner.forced.clone())
    };
    for wrapper in wrappers {
        if tx.store().is_live(wrapper) {
            sanitize_preview_subtree(tx, wrapper, interactive);
        }
    }
    for (wrapper, mask) in forced {
        if tx.store().is_live(wrapper) {
            apply_forced_pseudo_subtree(tx, wrapper, mask, pseudo_mask_to_interaction_state(mask));
        }
    }
}

/// Marker `test_id` on an inert preview cell wrapper so [`crate::events::EventRegistry`]
/// suppresses pointer/press events targeting nodes inside non-interactive preview cells even
/// if an inner widget explicitly sets `PointerEvents::Auto`.
pub(crate) const INERT_PREVIEW_TEST_ID: &str = "nv-comp-page-preview-inert";

/// Prefix applied to any user `test_id` inside a Component Page preview cell so real-app
/// `find_by_test_id` lookups and DOM queries never collide with preview clones.
pub(crate) const PREVIEW_TEST_ID_PREFIX: &str = "nv-comp-page-preview::";

/// Mounts a component factory output inside its own dedicated child reactive scope
/// (preventing `provide_context(...)` from leaking into sibling cells), guarded by
/// [`ComponentPageMountGuard`] and per-cell `catch_unwind` panic containment, with inert-by-default
/// pointer/keyboard/Tab gating and preview `id`/`test_id` sanitization.
pub(super) struct GuardedMount {
    factory: Rc<dyn Fn() -> AnyView>,
    surroundings: ReadSignal<ComponentPageSurroundings>,
}

impl GuardedMount {
    pub(super) fn new(
        surroundings: ReadSignal<ComponentPageSurroundings>,
        factory: impl Fn() -> AnyView + 'static,
    ) -> Self {
        Self {
            factory: Rc::new(factory),
            surroundings,
        }
    }
}

impl View for GuardedMount {
    fn mount(self, cx: &mut MountCx<'_>, target: &mut ChildTarget<'_>) {
        mount_managed_preview_cell(cx, target, self.surroundings, self.factory, 0);
    }
}

/// Mounts a component instance in its own isolated child scope under a forced pseudo-state
/// (`PSEUDO_HOVER`, `PSEUDO_ACTIVE`, `PSEUDO_FOCUS`, `PSEUDO_DISABLED`) with per-cell panic
/// containment and end-of-reconcile re-application so forced states survive theme switches, live
/// edits, and the component's own reactive signal updates.
pub(super) struct ForcedPseudoCell {
    pub(super) pseudo_mask: u8,
    pub(super) surroundings: ReadSignal<ComponentPageSurroundings>,
    pub(super) factory: Rc<dyn Fn(&[(usize, usize)]) -> AnyView>,
}

impl View for ForcedPseudoCell {
    fn mount(self, cx: &mut MountCx<'_>, target: &mut ChildTarget<'_>) {
        let f = self.factory;
        mount_managed_preview_cell(
            cx,
            target,
            self.surroundings,
            Rc::new(move || (f)(&[])),
            self.pseudo_mask,
        );
    }
}

fn mount_managed_preview_cell(
    cx: &mut MountCx<'_>,
    target: &mut ChildTarget<'_>,
    surroundings: ReadSignal<ComponentPageSurroundings>,
    factory: Rc<dyn Fn() -> AnyView>,
    pseudo_mask: u8,
) {
    let Some(wrapper_scope) = create_child_scope(current_scope_id()) else {
        return;
    };
    let wrapper = cx.tx.create();
    cx.set_node_scope(wrapper, wrapper_scope);
    TypedStyle::new().flex_col().apply_to_tx(&mut cx.tx, wrapper);
    target.push_node(cx, wrapper);

    if let Some(reg) = in_scope(wrapper_scope, try_use_context::<ComponentPageCellRegistry>) {
        reg.register(wrapper, pseudo_mask);
        let reg_cleanup = reg.clone();
        on_node_cleanup_in_scope(wrapper_scope, wrapper_scope, move |_, _| {
            reg_cleanup.unregister(wrapper);
        });
    }

    let initial_interactive = untrack(|| surroundings.get().interactive);
    let body_scope_slot: Rc<Cell<Option<ScopeId>>> = Rc::new(Cell::new(None));
    let last_interactive: Rc<Cell<bool>> = Rc::new(Cell::new(initial_interactive));
    // Dedicated per-cell `ErrorContext` so panics / `throw_error` calls inside `Show`, effects,
    // or event handlers are isolated to this cell and never trip the live app's `ErrorBoundary`.
    let error_ctx = ErrorContext::provide_in_scope(wrapper_scope);

    remount_cell_body(
        cx,
        wrapper,
        wrapper_scope,
        &error_ctx,
        &body_scope_slot,
        &factory,
        initial_interactive,
        pseudo_mask,
    );

    // Observe `error_ctx` in `wrapper_scope` so reactive panics/errors (e.g. a `Show` arm or
    // effect panicking after initial mount) swap only this cell to its error card.
    let slot_err = Rc::clone(&body_scope_slot);
    let err_ctx_eff = error_ctx.clone();
    create_effect_with_payload_in_scope(wrapper_scope, move |payload| {
        if !err_ctx_eff.is_tripped() {
            return;
        }
        let Some(active_body) = slot_err.take() else {
            return;
        };
        let msg = err_ctx_eff
            .take_pending_error()
            .map(|e| {
                let raw = e.to_string();
                raw.strip_prefix("Encountered panic: ").unwrap_or(&raw).to_owned()
            })
            .unwrap_or_else(|| "component errored during preview render".to_owned());
        let _ = with_mount_cx(payload, |mcx| {
            if is_scope_alive(active_body) {
                mcx.dispose_scope(active_body);
            }
            if mcx.tx.store().is_live(wrapper) {
                destroy_children(mcx, wrapper, &[]);
                mount_cell_panic_card(mcx, wrapper, wrapper_scope, msg);
            }
        });
    });

    // Remount ONLY when the `interactive` flag itself flips (so toggling Interactive ON restores
    // untouched focusability/Tab order/roles cleanly, while dark/contrast/text_scale/width changes
    // perform zero cell remounts).
    let slot_eff = Rc::clone(&body_scope_slot);
    let last_eff = Rc::clone(&last_interactive);
    let err_ctx_remount = error_ctx;
    create_effect_with_payload_in_scope(wrapper_scope, move |payload| {
        let interactive = surroundings.get().interactive;
        if interactive == last_eff.get() {
            return;
        }
        last_eff.set(interactive);
        let _ = with_mount_cx(payload, |mcx| {
            if mcx.tx.store().is_live(wrapper) {
                remount_cell_body(
                    mcx,
                    wrapper,
                    wrapper_scope,
                    &err_ctx_remount,
                    &slot_eff,
                    &factory,
                    interactive,
                    pseudo_mask,
                );
            }
        });
    });
}

#[allow(clippy::too_many_arguments)]
fn remount_cell_body(
    cx: &mut MountCx<'_>,
    wrapper: NodeId,
    wrapper_scope: ScopeId,
    error_ctx: &ErrorContext,
    body_scope_slot: &Cell<Option<ScopeId>>,
    factory: &Rc<dyn Fn() -> AnyView>,
    interactive: bool,
    pseudo_mask: u8,
) {
    if let Some(prev_scope) = body_scope_slot.take()
        && is_scope_alive(prev_scope)
    {
        cx.dispose_scope(prev_scope);
    }
    error_ctx.clear_errors();
    destroy_children(cx, wrapper, &[]);
    apply_wrapper_interactivity(&mut cx.tx, wrapper, interactive);

    let Some(body_scope) = create_child_scope(wrapper_scope) else {
        return;
    };
    body_scope_slot.set(Some(body_scope));

    let mut buf = smallvec::SmallVec::<[NodeId; 8]>::new();
    let mut promoted = None;
    let outcome = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        in_scope(body_scope, || {
            let _guard = ComponentPageMountGuard::enter();
            let mut child_target = ChildTarget::direct(wrapper, &mut buf, &mut promoted);
            (factory)().mount(cx, &mut child_target);
        });
    }));

    match outcome {
        Ok(()) if !error_ctx.is_tripped_untracked() => {
            finish_preview_children(cx, wrapper, &buf, promoted.is_some());
            let forced = pseudo_mask_to_interaction_state(pseudo_mask);
            cx.on_node_post_mount(wrapper, move |tx| {
                sanitize_preview_subtree(tx, wrapper, interactive);
                if pseudo_mask != 0 {
                    apply_forced_pseudo_subtree(tx, wrapper, pseudo_mask, forced);
                }
            });
        }
        Ok(()) => {
            let msg = error_ctx
                .take_pending_error()
                .map(|e| {
                    let raw = e.to_string();
                    raw.strip_prefix("Encountered panic: ").unwrap_or(&raw).to_owned()
                })
                .unwrap_or_else(|| "component errored during preview render".to_owned());
            if is_scope_alive(body_scope) {
                cx.dispose_scope(body_scope);
            }
            body_scope_slot.set(None);
            destroy_children(cx, wrapper, &buf);
            mount_cell_panic_card(cx, wrapper, wrapper_scope, msg);
        }
        Err(payload) => {
            let msg = extract_panic_message(&*payload);
            if is_scope_alive(body_scope) {
                cx.dispose_scope(body_scope);
            }
            body_scope_slot.set(None);
            destroy_children(cx, wrapper, &buf);
            mount_cell_panic_card(cx, wrapper, wrapper_scope, msg);
        }
    }
}

fn extract_panic_message(payload: &(dyn core::any::Any + Send)) -> String {
    if let Some(s) = payload.downcast_ref::<&str>() {
        (*s).to_owned()
    } else if let Some(s) = payload.downcast_ref::<String>() {
        s.clone()
    } else {
        "component panicked during preview render".to_owned()
    }
}

fn mount_cell_panic_card(
    cx: &mut MountCx<'_>,
    wrapper: NodeId,
    wrapper_scope: ScopeId,
    message: String,
) {
    let mut buf = smallvec::SmallVec::<[NodeId; 8]>::new();
    let mut promoted = None;
    in_scope(wrapper_scope, || {
        let mut child_target = ChildTarget::direct(wrapper, &mut buf, &mut promoted);
        Node::new()
            .test_id("nv-comp-page-cell-error")
            .style(
                TypedStyle::new()
                    .flex_col()
                    .gap(4.0)
                    .padding_xy(10.0, 8.0)
                    .border_radius(6.0)
                    .border_width(1.0)
                    .border_color(ColorRgba::rgb(220, 38, 38))
                    .bg(ColorRgba::rgba(220, 38, 38, 24))
                    .font_family(MONO_FONT)
                    .font_size(11.0)
                    .text_color(ColorRgba::rgb(220, 38, 38)),
            )
            .child(Text(format!("Render panic: {message}")))
            .mount(cx, &mut child_target);
    });
    finish_preview_children(cx, wrapper, &buf, promoted.is_some());
}

fn destroy_children(cx: &mut MountCx<'_>, wrapper: NodeId, extra: &[NodeId]) {
    let mut roots: Vec<NodeId> = if cx.tx.store().is_live(wrapper) {
        let existing = cx.tx.store().children(wrapper).to_vec();
        if !existing.is_empty() {
            cx.tx.set_children(wrapper, &[]);
        }
        existing
    } else {
        Vec::new()
    };
    for &id in extra {
        if !roots.contains(&id) {
            roots.push(id);
        }
    }
    let mut to_destroy = Vec::new();
    while let Some(id) = roots.pop() {
        if !cx.tx.store().is_live(id) {
            continue;
        }
        for &ch in cx.tx.store().children(id) {
            roots.push(ch);
        }
        to_destroy.push(id);
    }
    for id in to_destroy.into_iter().rev() {
        if cx.tx.store().is_live(id) {
            cx.destroy_node(id);
        }
    }
}

fn apply_wrapper_interactivity(tx: &mut Transaction<'_>, wrapper: NodeId, interactive: bool) {
    tx.edit::<Interaction>(wrapper).pointer_events(Some(if interactive {
        PointerEvents::Auto
    } else {
        PointerEvents::None
    }));
    tx.edit::<DebugId>(wrapper).test_id(if interactive {
        "nv-comp-page-preview-live"
    } else {
        INERT_PREVIEW_TEST_ID
    });
}

fn finish_preview_children(
    cx: &mut MountCx<'_>,
    wrapper: NodeId,
    buf: &[NodeId],
    promoted: bool,
) {
    if promoted {
        cx.regions_mut().mark_parent_dirty(wrapper);
    } else if !buf.is_empty() {
        cx.tx.set_children(wrapper, buf);
    }
}

/// Strips `DebugId::id`, prefixes non-empty user `DebugId::test_id`, and (when `!interactive`)
/// takes every descendant out of focus / Tab order so inert previews can never collide with app
/// DOM IDs or be activated via keyboard navigation.
fn sanitize_preview_subtree(tx: &mut Transaction<'_>, wrapper: NodeId, interactive: bool) {
    let mut stack: Vec<NodeId> = tx.store().children(wrapper).to_vec();
    let mut nodes: Vec<NodeId> = Vec::new();
    while let Some(id) = stack.pop() {
        if !tx.store().is_live(id) {
            continue;
        }
        nodes.push(id);
        for &child in tx.store().children(id) {
            stack.push(child);
        }
    }
    for id in nodes {
        let is_error_card = tx
            .store()
            .try_row::<DebugId>(id)
            .is_some_and(|d| d.test_id() == "nv-comp-page-cell-error");
        if is_error_card {
            continue;
        }
        if let Some(dbg) = tx.store().try_row::<DebugId>(id) {
            let has_dom_id = !dbg.id().is_empty();
            let tid = dbg.test_id();
            let needs_tid_prefix = !tid.is_empty()
                && !tid.starts_with(PREVIEW_TEST_ID_PREFIX)
                && !tid.starts_with("nv-comp-page-");
            if has_dom_id || needs_tid_prefix {
                let next_tid = needs_tid_prefix.then(|| format!("{PREVIEW_TEST_ID_PREFIX}{tid}"));
                let mut ed = tx.edit::<DebugId>(id);
                if has_dom_id {
                    ed = ed.id("");
                }
                if let Some(ref prefixed) = next_tid {
                    let _ = ed.test_id(prefixed.as_str());
                }
            }
        }
        if !interactive {
            if let Some(inter) = tx.store().try_row::<Interaction>(id) {
                let listeners = inter.listeners();
                let had_focus = listeners.contains(InteractionEvent::Focus);
                let had_blur = listeners.contains(InteractionEvent::Blur);
                if inter.focusable()
                    || inter.tab_index().is_some()
                    || inter.autofocus()
                    || inter.captures_text_keys()
                    || had_focus
                    || had_blur
                {
                    let mut ed = tx
                        .edit::<Interaction>(id)
                        .focusable(false)
                        .tab_index(None)
                        .autofocus(false)
                        .captures_text_keys(false);
                    if had_focus {
                        ed = ed.unlisten(InteractionEvent::Focus);
                    }
                    if had_blur {
                        ed = ed.unlisten(InteractionEvent::Blur);
                    }
                    let _ = ed;
                }
            }
            if tx
                .store()
                .try_row::<Accessibility>(id)
                .is_some_and(|a| a.role() == Some(AriaRole::Button))
            {
                tx.edit::<Accessibility>(id).role(None);
            }
        }
    }
}

fn pseudo_mask_to_interaction_state(mask: u8) -> InteractionState {
    let mut state = InteractionState::NONE;
    if mask & PSEUDO_HOVER != 0 {
        state |= InteractionState::HOVER;
    }
    if mask & PSEUDO_ACTIVE != 0 {
        state |= InteractionState::ACTIVE;
    }
    if mask & PSEUDO_FOCUS != 0 {
        state |= InteractionState::FOCUS;
    }
    if mask & PSEUDO_FOCUS_VISIBLE != 0 {
        state |= InteractionState::FOCUS_VISIBLE;
    }
    if mask & PSEUDO_DISABLED != 0 {
        state |= InteractionState::DISABLED;
    }
    state
}

fn apply_forced_pseudo_subtree(
    tx: &mut Transaction<'_>,
    wrapper: NodeId,
    pseudo_mask: u8,
    forced: InteractionState,
) {
    let mut stack: Vec<NodeId> = tx.store().children(wrapper).to_vec();
    let mut nodes: Vec<NodeId> = Vec::new();
    while let Some(id) = stack.pop() {
        if !tx.store().is_live(id) {
            continue;
        }
        nodes.push(id);
        for &child in tx.store().children(id) {
            stack.push(child);
        }
    }

    let mut words_buf: Vec<u32> = Vec::new();
    for id in nodes {
        if pseudo_mask & PSEUDO_DISABLED != 0
            && (tx.store().has::<Interaction>(id) || style_rules_of(tx.store(), id).is_some())
        {
            tx.edit::<Interaction>(id).disabled(true);
        }
        let mut merged = RowPatch::new();
        if let Some(rules) = style_rules_of(tx.store(), id) {
            visit_state_style_rules_in_cascade(rules, forced, |patch| {
                merged.merge_view(patch);
            });
        }
        if !merged.is_empty() {
            words_buf.clear();
            if merged.write_words(&mut words_buf)
                && let Some(view) = RowPatchView::from_words(&words_buf)
            {
                tx.apply_row_patch(id, view);
            }
        }
    }
}
