//! Per-surface Component Page lifecycle controller (`origins` feature).
//!
//! Mounts the Component Page overlay inside the selected component use's reactive [`ScopeId`]
//! (creating a dedicated child scope so ambient contexts resolve identically and closing disposes
//! only the overlay), attaches its visual root to `NodeId::ROOT`, and drives surroundings updates
//! reactively without remounting.

mod cells;
mod data;
mod focus;
mod sections;
mod theme;
mod ui;

use core::cell::RefCell;
use std::rc::Rc;

use nativeview_engine::devtools::{
    ComponentInfo, ComponentPageRequest, ComponentPageStatus, ComponentPageSurroundings,
    SourcePlace,
};
use nativeview_reactive::{
    create_child_scope, in_scope, is_scope_alive, on_node_cleanup_in_scope, provide_context,
    untrack, LocalSignal, ScopeId,
};
use nativeview_store::NodeId;
use smallvec::SmallVec;

use super::capture::{CapturedComponentUse, InComponentPagePreview};
use crate::context::{with_mount_cx, ChildTarget, MountCx};
use crate::devtools::{ComponentFrame, ComponentTrace};
use crate::region::RegionId;
use crate::view::View;
use cells::{sync_active_cells, ComponentPageCellRegistry};
use focus::{apply_pending_overlay_focus, OverlayFocusState};
use ui::{build_component_page_view, ComponentPageViewSpec};

pub(crate) use cells::INERT_PREVIEW_TEST_ID;
pub use theme::SurroundingsWrapper;

/// Live mounted Component Page overlay state owned by [`ComponentTrace`].
pub(crate) struct ActiveComponentPage {
    /// Dedicated child scope created inside the selected component use's [`ScopeId`].
    overlay_scope: ScopeId,
    /// Root overlay node attached as the last child of `NodeId::ROOT`.
    overlay_node: NodeId,
    /// Reactive surroundings signal updated in place with zero remounts.
    surroundings: LocalSignal<ComponentPageSurroundings>,
    /// Registry of active preview wrappers & forced pseudo-state cells for end-of-reconcile sync.
    cell_registry: ComponentPageCellRegistry,
    /// Shared Tab focus-trap state for programmatic focus moves inside the overlay.
    focus_state: Rc<OverlayFocusState>,
    /// Captured component use (kept for live `active_case` refresh on `Status` queries).
    captured: Option<CapturedComponentUse>,
    /// Current status reported back to DevTools.
    status: ComponentPageStatus,
}

/// Pending Component Page command queued via `&self` (`NvApp::inspect`) and applied during the
/// next [`crate::ReactiveSurface::reconcile`] pass.
#[derive(Debug, Clone)]
pub(crate) enum PendingPageCmd {
    Open {
        node: Option<NodeId>,
        defined: Option<SourcePlace>,
        stack_index: Option<u16>,
        surroundings: ComponentPageSurroundings,
        meta: Option<ComponentInfo>,
    },
    UpdateSurroundings(ComponentPageSurroundings),
    ToggleInteractive,
    Close,
}

/// Per-surface Component Page state embedded in [`ComponentTrace`] under `feature = "origins"`.
#[derive(Default)]
pub(crate) struct ComponentPageHost {
    active: Option<ActiveComponentPage>,
    pending: RefCell<Vec<PendingPageCmd>>,
    close_flag: Rc<core::cell::Cell<bool>>,
    toggle_interactive_flag: Rc<core::cell::Cell<bool>>,
    /// Cached latest status so `&self` queries (`NvApp::inspect`) return an immediate accurate
    /// snapshot even before the next `reconcile` tick drains `pending`.
    cached_status: RefCell<ComponentPageStatus>,
    /// Last mount error from `open_overlay`, surfaced on the next `Status` query if an open
    /// failed during reconcile.
    last_error: RefCell<Option<String>>,
}

impl core::fmt::Debug for ComponentPageHost {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_struct("ComponentPageHost")
            .field("open", &self.active.is_some())
            .finish()
    }
}

fn clear_status(st: &mut ComponentPageStatus) {
    st.open = false;
    st.component = None;
    st.defined = None;
    st.active_uses = 0;
    st.repeatable = false;
    st.missing_inputs.clear();
    st.axes.clear();
    st.overlay_root = None;
}

impl ComponentPageHost {
    /// Returns `true` when there is a pending open/close/surroundings command or user header click.
    pub(crate) fn has_pending(&self) -> bool {
        self.close_flag.get()
            || self.toggle_interactive_flag.get()
            || !self.pending.borrow().is_empty()
    }

    /// Returns the latest status snapshot, refreshing live `active_case` readings if open.
    pub(crate) fn status(&self) -> ComponentPageStatus {
        let mut st = self.cached_status.borrow().clone();
        if st.open
            && let Some(active) = self.active.as_ref()
            && let Some(cap) = active.captured.as_ref()
        {
            st.axes = cap.axes.iter().map(|a| a.to_wire()).collect();
        }
        st
    }

    /// Handles a [`ComponentPageRequest`] from `&self` (e.g. `NvApp::inspect` or DevTools RPC),
    /// computing the expected status immediately and queuing the mount/update/close work for the
    /// next `reconcile` pass.
    pub(crate) fn enqueue_request(
        &self,
        trace: &ComponentTrace,
        req: &ComponentPageRequest,
    ) -> Result<ComponentPageStatus, String> {
        match req {
            ComponentPageRequest::Status => {
                if let Some(err) = self.last_error.borrow_mut().take() {
                    return Err(err);
                }
                Ok(self.status())
            }
            ComponentPageRequest::Close => {
                *self.last_error.borrow_mut() = None;
                self.pending.borrow_mut().push(PendingPageCmd::Close);
                let mut st = self.cached_status.borrow_mut();
                clear_status(&mut st);
                Ok(st.clone())
            }
            ComponentPageRequest::UpdateSurroundings(surr) => {
                let sanitized = surr.sanitized();
                self.pending
                    .borrow_mut()
                    .push(PendingPageCmd::UpdateSurroundings(sanitized));
                let mut st = self.cached_status.borrow_mut();
                st.surroundings = sanitized;
                Ok(st.clone())
            }
            ComponentPageRequest::Open {
                node_id,
                defined,
                stack_index,
                surroundings,
                meta,
            } => {
                *self.last_error.borrow_mut() = None;
                let node = node_id.and_then(NodeId::from_raw);
                let sanitized = surroundings.sanitized();
                let resolved =
                    resolve_target(trace, node, defined.as_ref(), *stack_index, meta.as_deref())?;
                if !is_scope_alive(resolved.parent_scope) && !is_scope_alive(ScopeId::ROOT) {
                    return Err("target reactive scope is no longer alive".to_owned());
                }
                let status = build_status(&resolved, sanitized, None);
                *self.cached_status.borrow_mut() = status.clone();
                self.pending.borrow_mut().push(PendingPageCmd::Open {
                    node,
                    defined: defined.clone(),
                    stack_index: *stack_index,
                    surroundings: sanitized,
                    meta: meta.as_deref().cloned(),
                });
                Ok(status)
            }
        }
    }

    /// Drains any pending Component Page commands inside an active [`MountCx`] transaction.
    pub(crate) fn flush(cx: &mut MountCx<'_>) {
        let should_close_click = cx
            .component_trace
            .as_deref()
            .is_some_and(|t| t.component_page.close_flag.replace(false));
        let should_toggle_int = cx
            .component_trace
            .as_deref()
            .is_some_and(|t| t.component_page.toggle_interactive_flag.replace(false));
        let mut cmds: Vec<PendingPageCmd> = cx
            .component_trace
            .as_deref()
            .map(|t| core::mem::take(&mut *t.component_page.pending.borrow_mut()))
            .unwrap_or_default();
        if should_toggle_int {
            cmds.push(PendingPageCmd::ToggleInteractive);
        }
        if should_close_click {
            cmds.push(PendingPageCmd::Close);
        }
        if cmds.is_empty() {
            return;
        }
        for cmd in cmds {
            match cmd {
                PendingPageCmd::Close => close_overlay(cx),
                PendingPageCmd::UpdateSurroundings(surr) => update_overlay_surroundings(cx, surr),
                PendingPageCmd::ToggleInteractive => {
                    let next = cx.component_trace.as_deref().map(|t| {
                        let mut s = t.component_page.cached_status.borrow().surroundings;
                        s.interactive = !s.interactive;
                        s
                    });
                    if let Some(next) = next {
                        update_overlay_surroundings(cx, next);
                    }
                }
                PendingPageCmd::Open {
                    node,
                    defined,
                    stack_index,
                    surroundings,
                    meta,
                } => {
                    if let Err(err) =
                        open_overlay(cx, node, defined.as_ref(), stack_index, surroundings, meta)
                        && let Some(trace) = cx.component_trace.as_deref_mut()
                    {
                        clear_status(&mut trace.component_page.cached_status.borrow_mut());
                        *trace.component_page.last_error.borrow_mut() = Some(err);
                    }
                }
            }
        }
    }

    /// Re-attaches the active overlay node as the last child of `NodeId::ROOT` in case dynamic
    /// root regions (`Show`/`Match`/`For`) committed `NodeId::ROOT`'s children during reconcile,
    /// applies pending Tab focus-trap moves, re-sanitizes dynamic preview children, and re-applies
    /// forced pseudo-states on top of any reactive style writes from this pass.
    pub(crate) fn ensure_overlay_attached(cx: &mut MountCx<'_>) {
        let active_info = cx.component_trace.as_deref().and_then(|t| {
            let a = t.component_page.active.as_ref()?;
            let interactive = t.component_page.cached_status.borrow().surroundings.interactive;
            Some((
                a.overlay_node,
                a.cell_registry.clone(),
                Rc::clone(&a.focus_state),
                interactive,
            ))
        });
        let Some((overlay_node, cell_registry, focus_state, interactive)) = active_info else {
            return;
        };
        if !cx.tx.store().is_live(overlay_node) {
            return;
        }
        let children = cx.tx.store().children(NodeId::ROOT);
        if children.last().copied() != Some(overlay_node) {
            let mut next: Vec<NodeId> = children
                .iter()
                .copied()
                .filter(|&c| c != overlay_node)
                .collect();
            next.push(overlay_node);
            cx.tx.set_children(NodeId::ROOT, &next);
        }
        apply_pending_overlay_focus(&mut cx.tx, overlay_node, &focus_state);
        sync_active_cells(&mut cx.tx, &cell_registry, interactive);
    }
}

struct ResolvedTarget {
    parent_scope: ScopeId,
    name: String,
    defined: Option<SourcePlace>,
    active_uses: u32,
    captured: Option<CapturedComponentUse>,
    meta: Option<ComponentInfo>,
}

fn resolve_target(
    trace: &ComponentTrace,
    node: Option<NodeId>,
    defined: Option<&SourcePlace>,
    stack_index: Option<u16>,
    meta: Option<&ComponentInfo>,
) -> Result<ResolvedTarget, String> {
    let frame: Option<&ComponentFrame> = if let Some(nid) = node {
        let stack = trace.frames_of(nid);
        if let Some(idx) = stack_index
            && let Some(&f) = stack.get(idx as usize)
            && defined.is_none_or(|def| frame_matches_defined(f, def))
        {
            Some(f)
        } else if let Some(def) = defined {
            stack
                .iter()
                .rev()
                .copied()
                .find(|f| frame_matches_defined(f, def))
                .or_else(|| stack.last().copied())
        } else {
            stack.last().copied()
        }
    } else {
        None
    }
    .or_else(|| {
        if let Some(def) = defined {
            trace
                .live_frames()
                .into_iter()
                .find(|f| frame_matches_defined(f, def))
        } else {
            None
        }
    })
    .or_else(|| {
        let wanted = meta.map(|m| m.name.as_str())?;
        trace.live_frames().into_iter().find(|f| f.name == wanted)
    });

    if let Some(frame) = frame {
        let captured = trace.captured_use(frame.id).cloned();
        let def_place = frame
            .places
            .as_ref()
            .map(|p| SourcePlace::from(p.defined))
            .or_else(|| defined.cloned());
        let active_uses = count_active_uses(trace, frame.name, def_place.as_ref());
        return Ok(ResolvedTarget {
            parent_scope: frame.scope,
            name: frame.name.to_owned(),
            defined: def_place,
            active_uses,
            captured,
            meta: meta.cloned(),
        });
    }

    if let Some(info) = meta {
        let def_place = SourcePlace {
            file: info.file.clone(),
            line: info.line,
            col: info.col,
            ..SourcePlace::default()
        };
        return Ok(ResolvedTarget {
            parent_scope: ScopeId::ROOT,
            name: info.name.clone(),
            defined: Some(def_place),
            active_uses: 0,
            captured: None,
            meta: Some(info.clone()),
        });
    }

    Err("no mounted component or metadata found for Component Page".to_owned())
}

fn frame_matches_defined(frame: &ComponentFrame, def: &SourcePlace) -> bool {
    let Some(places) = frame.places.as_ref() else {
        return false;
    };
    let (line, col) = def.now.filter(|_| def.line == 0).unwrap_or((def.line, def.col));
    places.defined.line() == line
        && places.defined.column() == col
        && (places.defined.file() == def.file
            || places.defined.file().ends_with(&def.file)
            || def.file.ends_with(places.defined.file()))
}

fn count_active_uses(
    trace: &ComponentTrace,
    name: &str,
    defined: Option<&SourcePlace>,
) -> u32 {
    trace
        .live_frames()
        .into_iter()
        .filter(|f| {
            if let Some(def) = defined {
                frame_matches_defined(f, def)
            } else {
                f.name == name
            }
        })
        .count() as u32
}

fn build_status(
    resolved: &ResolvedTarget,
    surroundings: ComponentPageSurroundings,
    overlay_root: Option<u32>,
) -> ComponentPageStatus {
    let (repeatable, missing_inputs, axes) = match resolved.captured.as_ref() {
        Some(cap) => (
            cap.factory.is_some(),
            cap.missing_inputs.iter().map(|&s| s.to_owned()).collect(),
            cap.axes.iter().map(|a| a.to_wire()).collect(),
        ),
        None => (false, Vec::new(), Vec::new()),
    };
    ComponentPageStatus {
        open: true,
        component: Some(resolved.name.clone()),
        defined: resolved.defined.clone(),
        active_uses: resolved.active_uses,
        repeatable,
        missing_inputs,
        axes,
        surroundings,
        overlay_root,
    }
}

fn open_overlay(
    cx: &mut MountCx<'_>,
    node: Option<NodeId>,
    defined: Option<&SourcePlace>,
    stack_index: Option<u16>,
    surroundings: ComponentPageSurroundings,
    meta: Option<ComponentInfo>,
) -> Result<(), String> {
    close_overlay(cx);

    let resolved = {
        let Some(trace) = cx.component_trace.as_deref() else {
            return Err("component tracing is disabled on this surface".to_owned());
        };
        resolve_target(trace, node, defined, stack_index, meta.as_ref())?
    };

    let parent_scope = if is_scope_alive(resolved.parent_scope) {
        resolved.parent_scope
    } else {
        ScopeId::ROOT
    };
    let Some(overlay_scope) = create_child_scope(parent_scope) else {
        return Err("failed to allocate Component Page reactive scope".to_owned());
    };

    let (close_flag, toggle_int_flag) = cx
        .component_trace
        .as_deref()
        .map(|t| {
            (
                Rc::clone(&t.component_page.close_flag),
                Rc::clone(&t.component_page.toggle_interactive_flag),
            )
        })
        .unwrap_or_else(|| {
            (
                Rc::new(core::cell::Cell::new(false)),
                Rc::new(core::cell::Cell::new(false)),
            )
        });
    close_flag.set(false);
    toggle_int_flag.set(false);
    let close_for_cb = Rc::clone(&close_flag);
    let toggle_for_cb = Rc::clone(&toggle_int_flag);

    let cell_registry = ComponentPageCellRegistry::default();
    let focus_state = Rc::new(OverlayFocusState::default());
    let surr_sig = in_scope(overlay_scope, || {
        provide_context(InComponentPagePreview);
        provide_context(cell_registry.clone());
        LocalSignal::new(surroundings)
    });
    let wake_sig = in_scope(overlay_scope, || LocalSignal::new(0u32));
    let on_wake: Rc<dyn Fn()> = Rc::new(move || {
        let _ = wake_sig.try_set(wake_sig.with_untracked(|n| n.wrapping_add(1)));
    });
    let wake_close = Rc::clone(&on_wake);
    let wake_toggle = Rc::clone(&on_wake);
    let view = in_scope(overlay_scope, || {
        build_component_page_view(ComponentPageViewSpec {
            name: resolved.name.clone(),
            defined: resolved.defined.clone(),
            active_uses: resolved.active_uses,
            captured: resolved.captured.clone(),
            meta: resolved.meta.clone(),
            surroundings: surr_sig,
            focus_state: Rc::clone(&focus_state),
            on_wake: Rc::clone(&on_wake),
            on_close: Rc::new(move || {
                close_for_cb.set(true);
                (wake_close)();
            }),
            on_toggle_interactive: Rc::new(move || {
                toggle_for_cb.set(true);
                (wake_toggle)();
            }),
        })
    });

    let mut mounted_nodes: SmallVec<[NodeId; 8]> = SmallVec::new();
    let mut promoted: Option<RegionId> = None;
    in_scope(overlay_scope, || {
        let mut target = ChildTarget::direct(NodeId::ROOT, &mut mounted_nodes, &mut promoted);
        view.mount(cx, &mut target);
    });
    let Some(&overlay_node) = mounted_nodes.first() else {
        cx.dispose_scope(overlay_scope);
        return Err("Component Page overlay produced no root node".to_owned());
    };
    let status = build_status(&resolved, surroundings, Some(overlay_node.raw()));

    let mut root_children: Vec<NodeId> = cx.tx.store().children(NodeId::ROOT).to_vec();
    if !root_children.contains(&overlay_node) {
        root_children.push(overlay_node);
        cx.tx.set_children(NodeId::ROOT, &root_children);
    }

    // Disposing `overlay_scope` (on Close or when the selected use unmounts) tears down the
    // overlay and clears all stale status fields.
    on_node_cleanup_in_scope(overlay_scope, overlay_scope, move |payload, _| {
        let _ = with_mount_cx(payload, |mcx| {
            detach_and_destroy_overlay(mcx, overlay_node);
            if let Some(trace) = mcx.component_trace.as_deref_mut()
                && trace
                    .component_page
                    .active
                    .as_ref()
                    .is_some_and(|a| a.overlay_node == overlay_node)
            {
                trace.component_page.active = None;
                clear_status(&mut trace.component_page.cached_status.borrow_mut());
            }
        });
    });

    if let Some(trace) = cx.component_trace.as_deref_mut() {
        *trace.component_page.cached_status.borrow_mut() = status.clone();
        trace.component_page.active = Some(ActiveComponentPage {
            overlay_scope,
            overlay_node,
            surroundings: surr_sig,
            cell_registry,
            focus_state,
            captured: resolved.captured,
            status,
        });
    }
    Ok(())
}

fn update_overlay_surroundings(cx: &mut MountCx<'_>, surr: ComponentPageSurroundings) {
    let surr = surr.sanitized();
    if let Some(trace) = cx.component_trace.as_deref_mut() {
        trace.component_page.cached_status.borrow_mut().surroundings = surr;
        if let Some(active) = trace.component_page.active.as_mut() {
            active.status.surroundings = surr;
            let sig = active.surroundings;
            untrack(|| {
                let _ = sig.try_set(surr);
            });
        }
    }
}

fn close_overlay(cx: &mut MountCx<'_>) {
    let active = cx
        .component_trace
        .as_deref_mut()
        .and_then(|t| t.component_page.active.take());
    if let Some(trace) = cx.component_trace.as_deref() {
        clear_status(&mut trace.component_page.cached_status.borrow_mut());
    }
    if let Some(active) = active {
        if is_scope_alive(active.overlay_scope) {
            cx.dispose_scope(active.overlay_scope);
        }
        detach_and_destroy_overlay(cx, active.overlay_node);
    }
}

fn detach_and_destroy_overlay(cx: &mut MountCx<'_>, overlay_node: NodeId) {
    if cx.tx.store().is_live(NodeId::ROOT) {
        let children = cx.tx.store().children(NodeId::ROOT);
        if children.contains(&overlay_node) {
            let next: Vec<NodeId> = children
                .iter()
                .copied()
                .filter(|&c| c != overlay_node)
                .collect();
            cx.tx.set_children(NodeId::ROOT, &next);
        }
    }
    if cx.tx.store().is_live(overlay_node) {
        let mut to_destroy = Vec::new();
        let mut stack = vec![overlay_node];
        while let Some(id) = stack.pop() {
            if !cx.tx.store().is_live(id) {
                continue;
            }
            for &ch in cx.tx.store().children(id) {
                stack.push(ch);
            }
            to_destroy.push(id);
        }
        for id in to_destroy.into_iter().rev() {
            cx.destroy_node(id);
        }
    }
}
