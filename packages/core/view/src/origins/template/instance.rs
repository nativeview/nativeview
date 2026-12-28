//! Mounted live-template instance state, non-destructive static-node & slot parking, and initial
//! mount (`origins` feature).

use core::cell::{Cell, RefCell};
use std::rc::Rc;
use std::sync::atomic::{AtomicU64, Ordering};

use nativeview_reactive::{ChildPlace, ScopeActivity, ScopeId, in_scope, set_scope_activity};
use nativeview_store::{NodeId, TokenPaletteId};
use nativeview_style_live::LiveTemplate;
use smallvec::SmallVec;

use super::apply::{apply_live_template, collect_active_slots, validate_template_for_built};
use super::live_slot::LiveTemplateSlotGuard;
use super::{BuiltOp, BuiltTemplate};
use crate::context::{ChildTarget, MountCx};
use crate::node::template::{NO_STYLE, mount_bare_node};
use crate::origins::{Place, enter_at, template_at, template_revision};
use crate::region::RegionId;

static NEXT_INSTANCE_ID: AtomicU64 = AtomicU64::new(1);

/// Result of mounting a [`LiveTemplateInstance`].
pub(super) enum MountOutcome {
    /// Mounted cleanly; `standing_refusal` is `Some(err)` if a standing template at `site_place`
    /// failed validation or application and fell back to the built layout.
    Mounted {
        inst: Rc<RefCell<LiveTemplateInstance>>,
        standing_refusal: Option<String>,
    },
    /// Mounting aborted early (e.g. `ErrorBoundary` caught a panic inside a slot) leaving
    /// incomplete static/slot tables — never registered for live updates.
    Faulted,
}

/// Reference to one compiled child inside the built hierarchy (used for O(local) Undo and
/// `Keep(open_node)` subtree restoration).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum BuiltChildRef {
    Static(u16),
    Slot(u16),
}

/// One compiled static node (`OpenNode`, `Leaf`, or `Text`) owned by a [`LiveTemplateInstance`].
///
/// Never destroyed during Tier-1 structural updates: omitted static nodes move into the
/// instance's inactive `Switch` branch (`parking_region`) and reparent back on `Keep(idx)` or
/// Undo, preserving DOM identity, focus, and scroll state.
pub(super) struct CompiledStatic {
    pub(super) wrapper_region: RegionId,
    pub(super) children_region: Option<RegionId>,
    pub(super) built_children: Vec<BuiltChildRef>,
}

/// One compiled dynamic slot (`Slot` or `OpenSlotNode`) owned by a [`LiveTemplateInstance`].
pub(super) struct CompiledSlot {
    pub(super) scope: ScopeId,
    pub(super) wrapper_region: RegionId,
    /// For `OpenSlotNode`: `(opened_node_id, template_children_region, built_children)`.
    pub(super) open_node: Option<(NodeId, RegionId, Vec<BuiltChildRef>)>,
    pub(super) suspended: bool,
}

/// One live mounted `view!` block instance tracked for O(affected subtree) structural hot-reload.
pub(crate) struct LiveTemplateInstance {
    pub(super) instance_id: u64,
    pub(super) site_place: Place,
    pub(super) owner_scope: ScopeId,
    pub(super) palette: Option<TokenPaletteId>,
    pub(super) built: &'static BuiltTemplate,
    pub(super) active_region: RegionId,
    pub(super) parking_region: RegionId,
    pub(super) statics: Vec<CompiledStatic>,
    pub(super) slots: Vec<CompiledSlot>,
    pub(super) built_top_children: Vec<BuiltChildRef>,
    pub(super) synthetic_scope: Option<ScopeId>,
    pub(super) syn_epoch: u64,
    pub(super) applied_revision: u64,
    pub(super) applied_template: Option<LiveTemplate>,
    pub(super) site_registered: Rc<Cell<bool>>,
}

impl LiveTemplateInstance {
    /// Mounts `built` at `site_place`, reserving every compiled slot's `ChildPlace` directly on
    /// `owner_scope` (no extra per-instance template scope) and applying any already-standing
    /// [`LiveTemplate`] at `site_place`.
    pub(super) fn mount(
        cx: &mut MountCx<'_>,
        target: &mut ChildTarget<'_>,
        site_place: Place,
        owner_scope: ScopeId,
        built: &'static BuiltTemplate,
        slots: &mut [&mut dyn FnMut(&mut MountCx<'_>, &mut ChildTarget<'_>)],
        open_slots: &mut [&mut dyn FnMut(&mut MountCx<'_>, &mut ChildTarget<'_>) -> NodeId],
    ) -> MountOutcome {
        let palette = target.token_palette();
        let (_, [active_region, parking_region]) = target.push_switch(cx, 0);

        // Check whether a `LiveTemplate` already stands at `site_place` (e.g. newly mounted `For`
        // row or `Show` branch opening after a structural edit), capturing any validation refusal.
        let mut standing_refusal: Option<String> = None;
        let standing = template_at(site_place).and_then(|tpl| {
            let rev = template_revision(site_place);
            match validate_template_for_built(&tpl, built) {
                Ok(()) => Some((tpl, rev)),
                Err(why) => {
                    standing_refusal = Some(format!(
                        "{}:{}:{}: {why}",
                        site_place.file(),
                        site_place.line(),
                        site_place.column()
                    ));
                    None
                }
            }
        });

        let slot_count = usize::from(built.slot_count);
        let static_count = usize::from(built.static_count);
        let active_slots = standing
            .as_ref()
            .map(|(tpl, _)| collect_active_slots(tpl, built));

        // 1. Reserve every compiled slot's `ChildPlace` ONCE directly on `owner_scope` in
        //    canonical `0..slot_count` order so StateSlab `path_hash` matches release builds.
        let mut slot_scopes = Vec::with_capacity(slot_count);
        for i in 0..slot_count {
            let scope = ChildPlace::reserve_at(owner_scope, built.slot_places[i])
                .create_scope()
                .unwrap_or(owner_scope);
            slot_scopes.push(scope);
        }

        // 2. Mount all compiled static nodes and compiled slots once into their own wrapper
        //    regions while recording the exact built parent-child hierarchy.
        let mut compiled_statics: Vec<Option<CompiledStatic>> =
            (0..static_count).map(|_| None).collect();
        let mut compiled_slots: Vec<Option<CompiledSlot>> = (0..slot_count).map(|_| None).collect();
        let mut built_top_children: Vec<BuiltChildRef> = Vec::new();

        enum Frame {
            Static(u16, RegionId, Vec<BuiltChildRef>),
            OpenSlot(u16, RegionId, Vec<BuiltChildRef>),
        }

        let mut stack: SmallVec<[Frame; 8]> = SmallVec::new();
        let attach_to_built = standing.is_none();

        let attach_ref = |stack: &mut SmallVec<[Frame; 8]>,
                          top: &mut Vec<BuiltChildRef>,
                          child: BuiltChildRef|
         -> RegionId {
            match stack.last_mut() {
                Some(Frame::Static(_, r, kids) | Frame::OpenSlot(_, r, kids)) => {
                    kids.push(child);
                    *r
                }
                None => {
                    top.push(child);
                    active_region
                }
            }
        };

        for &op in built.ops {
            if cx.scope_is_faulted() {
                break;
            }
            match op {
                BuiltOp::OpenNode {
                    static_idx,
                    style_idx,
                    place_idx,
                } => {
                    let parent_region = attach_ref(
                        &mut stack,
                        &mut built_top_children,
                        BuiltChildRef::Static(static_idx),
                    );
                    let wrapper = if attach_to_built {
                        cx.regions.create_child_group(parent_region)
                    } else {
                        cx.regions.create_detached_group(parking_region)
                    };
                    let node_palette = if stack.is_empty() { palette } else { None };
                    let node = {
                        let _at = enter_at(built.places[usize::from(place_idx)]);
                        let style =
                            (style_idx != NO_STYLE).then(|| built.styles[usize::from(style_idx)]);
                        let mut sub = ChildTarget::region(wrapper, node_palette);
                        mount_bare_node(cx, &mut sub, style, None)
                    };
                    let root = cx.regions.create_root_group(node);
                    let children_region = cx.regions.create_child_group(root);
                    compiled_statics[usize::from(static_idx)] = Some(CompiledStatic {
                        wrapper_region: wrapper,
                        children_region: Some(children_region),
                        built_children: Vec::new(),
                    });
                    stack.push(Frame::Static(static_idx, children_region, Vec::new()));
                }
                BuiltOp::OpenSlotNode {
                    slot_idx,
                    open_fn_idx,
                } => {
                    let parent_region = attach_ref(
                        &mut stack,
                        &mut built_top_children,
                        BuiltChildRef::Slot(slot_idx),
                    );
                    let is_active_initially = active_slots
                        .as_ref()
                        .is_none_or(|mask| mask[usize::from(slot_idx)]);
                    let wrapper = if attach_to_built {
                        cx.regions.create_child_group(parent_region)
                    } else {
                        cx.regions.create_detached_group(parking_region)
                    };
                    let scope = slot_scopes[usize::from(slot_idx)];
                    if !is_active_initially {
                        set_scope_activity(scope, ScopeActivity::Suspended);
                    }
                    let node_palette = if stack.is_empty() { palette } else { None };
                    let node = in_scope(scope, || {
                        let mut sub = ChildTarget::region(wrapper, node_palette);
                        (open_slots[usize::from(open_fn_idx)])(cx, &mut sub)
                    });
                    // Allocate template children group AFTER any builder `.child(...)` group created
                    // by `Node::mount_open`.
                    let root = cx.regions.create_root_group(node);
                    let children_region = cx.regions.create_child_group(root);
                    compiled_slots[usize::from(slot_idx)] = Some(CompiledSlot {
                        scope,
                        wrapper_region: wrapper,
                        open_node: Some((node, children_region, Vec::new())),
                        suspended: !is_active_initially,
                    });
                    stack.push(Frame::OpenSlot(slot_idx, children_region, Vec::new()));
                }
                BuiltOp::CloseNode => {
                    if let Some(frame) = stack.pop() {
                        match frame {
                            Frame::Static(s_idx, _, kids) => {
                                if let Some(st) = compiled_statics[usize::from(s_idx)].as_mut() {
                                    st.built_children = kids;
                                }
                            }
                            Frame::OpenSlot(sl_idx, _, kids) => {
                                if let Some(sl) = compiled_slots[usize::from(sl_idx)].as_mut()
                                    && let Some((_, _, ref mut built_kids)) = sl.open_node
                                {
                                    *built_kids = kids;
                                }
                            }
                        }
                    }
                }
                BuiltOp::Leaf {
                    static_idx,
                    style_idx,
                    place_idx,
                } => {
                    let parent_region = attach_ref(
                        &mut stack,
                        &mut built_top_children,
                        BuiltChildRef::Static(static_idx),
                    );
                    let wrapper = if attach_to_built {
                        cx.regions.create_child_group(parent_region)
                    } else {
                        cx.regions.create_detached_group(parking_region)
                    };
                    let node_palette = if stack.is_empty() { palette } else { None };
                    let _node = {
                        let _at = enter_at(built.places[usize::from(place_idx)]);
                        let style =
                            (style_idx != NO_STYLE).then(|| built.styles[usize::from(style_idx)]);
                        let mut sub = ChildTarget::region(wrapper, node_palette);
                        mount_bare_node(cx, &mut sub, style, None)
                    };
                    compiled_statics[usize::from(static_idx)] = Some(CompiledStatic {
                        wrapper_region: wrapper,
                        children_region: None,
                        built_children: Vec::new(),
                    });
                }
                BuiltOp::Text {
                    static_idx,
                    text_idx,
                    style_idx,
                    place_idx,
                } => {
                    let parent_region = attach_ref(
                        &mut stack,
                        &mut built_top_children,
                        BuiltChildRef::Static(static_idx),
                    );
                    let wrapper = if attach_to_built {
                        cx.regions.create_child_group(parent_region)
                    } else {
                        cx.regions.create_detached_group(parking_region)
                    };
                    let node_palette = if stack.is_empty() { palette } else { None };
                    let _node = {
                        let _at = enter_at(built.places[usize::from(place_idx)]);
                        let text = Some(built.texts[usize::from(text_idx)]);
                        let style =
                            (style_idx != NO_STYLE).then(|| built.styles[usize::from(style_idx)]);
                        let mut sub = ChildTarget::region(wrapper, node_palette);
                        mount_bare_node(cx, &mut sub, style, text)
                    };
                    compiled_statics[usize::from(static_idx)] = Some(CompiledStatic {
                        wrapper_region: wrapper,
                        children_region: None,
                        built_children: Vec::new(),
                    });
                }
                BuiltOp::Slot {
                    slot_idx,
                    slot_fn_idx,
                } => {
                    let parent_region = attach_ref(
                        &mut stack,
                        &mut built_top_children,
                        BuiltChildRef::Slot(slot_idx),
                    );
                    let is_active_initially = active_slots
                        .as_ref()
                        .is_none_or(|mask| mask[usize::from(slot_idx)]);
                    let wrapper = if attach_to_built {
                        cx.regions.create_child_group(parent_region)
                    } else {
                        cx.regions.create_detached_group(parking_region)
                    };
                    let scope = slot_scopes[usize::from(slot_idx)];
                    if !is_active_initially {
                        set_scope_activity(scope, ScopeActivity::Suspended);
                    }
                    let node_palette = if stack.is_empty() { palette } else { None };
                    in_scope(scope, || {
                        let _slot_guard = LiveTemplateSlotGuard::enter(owner_scope);
                        let mut sub = ChildTarget::region(wrapper, node_palette);
                        (slots[usize::from(slot_fn_idx)])(cx, &mut sub);
                    });
                    compiled_slots[usize::from(slot_idx)] = Some(CompiledSlot {
                        scope,
                        wrapper_region: wrapper,
                        open_node: None,
                        suspended: !is_active_initially,
                    });
                }
            }
        }

        // Close any frames left open on early fault exit.
        while let Some(frame) = stack.pop() {
            match frame {
                Frame::Static(s_idx, _, kids) => {
                    if let Some(st) = compiled_statics[usize::from(s_idx)].as_mut() {
                        st.built_children = kids;
                    }
                }
                Frame::OpenSlot(sl_idx, _, kids) => {
                    if let Some(sl) = compiled_slots[usize::from(sl_idx)].as_mut()
                        && let Some((_, _, ref mut built_kids)) = sl.open_node
                    {
                        *built_kids = kids;
                    }
                }
            }
        }

        let statics: Vec<CompiledStatic> = compiled_statics.into_iter().flatten().collect();
        let slots_vec: Vec<CompiledSlot> = compiled_slots.into_iter().flatten().collect();

        // If an `ErrorBoundary` caught a panic mid-mount leaving partial static/slot tables, do
        // not apply any standing template or register this incomplete instance.
        if cx.scope_is_faulted() || statics.len() != static_count || slots_vec.len() != slot_count {
            return MountOutcome::Faulted;
        }

        let inst = Rc::new(RefCell::new(Self {
            instance_id: NEXT_INSTANCE_ID.fetch_add(1, Ordering::Relaxed),
            site_place,
            owner_scope,
            palette,
            built,
            active_region,
            parking_region,
            statics,
            slots: slots_vec,
            built_top_children,
            synthetic_scope: None,
            syn_epoch: 0,
            applied_revision: 0,
            applied_template: None,
            site_registered: Rc::new(Cell::new(false)),
        }));

        if let Some((tpl, rev)) = standing
            && let Err(err) = apply_live_template(&inst, cx, &tpl, rev)
        {
            standing_refusal = Some(err);
            super::apply::restore_built_template(&inst, cx);
        }

        MountOutcome::Mounted {
            inst,
            standing_refusal,
        }
    }

    /// Returns the revision currently applied to this instance (`0` = built template).
    #[inline]
    pub(super) fn applied_revision(&self) -> u64 {
        self.applied_revision
    }
}

/// Checks whether `tpl` references any synthetic op (`OpenNode`, `Leaf`, `Text`, `NewComponent`).
pub(super) fn template_needs_synthetic_scope(tpl: &LiveTemplate) -> bool {
    tpl.ops.iter().any(|op| {
        matches!(
            op,
            nativeview_style_live::TemplateOp::OpenNode { .. }
                | nativeview_style_live::TemplateOp::Leaf { .. }
                | nativeview_style_live::TemplateOp::Text { .. }
                | nativeview_style_live::TemplateOp::NewComponent { .. }
        )
    })
}
