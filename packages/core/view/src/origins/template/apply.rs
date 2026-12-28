//! Element literal prop application and O(affected subtree) live template reconciliation
//! (`apply_live_template` & `restore_built_template`).

use core::cell::RefCell;
use core::ops::Range;
use std::rc::Rc;

use nativeview_abi::xxh64;
use nativeview_reactive::{
    ScopeActivity, create_keyed_child_scope, in_scope, is_scope_alive, set_scope_activity,
};
use nativeview_store::{NodeId, TokenPaletteId};
use nativeview_style_live::{LiveTemplate, TemplateOp};
use smallvec::SmallVec;

use super::instance::{BuiltChildRef, LiveTemplateInstance, template_needs_synthetic_scope};
use super::registry::lookup_dev_component;
use super::validate::{apply_leaf_props, apply_node_props, apply_text_props, prop_slice};
pub(super) use super::validate::{collect_active_slots, validate_template_for_built};
use crate::context::{ChildTarget, MountCx};
use crate::node::{LeafNode, Node, text_child};
use crate::origins::{Place, WrittenBy, enter_at};
use crate::region::RegionId;
use crate::view::{AnyView, View, ViewFn};

const SYNTHETIC_SCOPE_KEY: u64 = xxh64(b"nv.live_template.synthetic", 0);

#[inline]
fn synthetic_scope_key(instance_id: u64, revision: u64) -> u64 {
    let mut buf = [0u8; 16];
    buf[..8].copy_from_slice(&instance_id.to_le_bytes());
    buf[8..].copy_from_slice(&revision.to_le_bytes());
    xxh64(&buf, SYNTHETIC_SCOPE_KEY)
}

#[inline]
fn bind_promoted_region_palette(
    cx: &mut MountCx<'_>,
    wrapper: RegionId,
    palette: Option<TokenPaletteId>,
) {
    let Some(pid) = palette else {
        return;
    };
    let mut nodes: Vec<NodeId> = Vec::new();
    cx.regions.collect_nodes(cx.tx.store(), wrapper, &mut nodes);
    for node in nodes {
        cx.tx.bind_node_token_palette(node, pid);
    }
}

/// Finds the matching `CloseNode` or `CloseComponent` index for an opening frame at `open_idx`.
fn find_matching_close(ops: &[TemplateOp], open_idx: usize) -> usize {
    let mut depth = 1usize;
    let mut idx = open_idx + 1;
    while idx < ops.len() {
        match ops[idx] {
            TemplateOp::OpenNode { .. } | TemplateOp::OpenSlotNode(_) => depth += 1,
            TemplateOp::NewComponent {
                has_children: true, ..
            } => depth += 1,
            TemplateOp::CloseNode | TemplateOp::CloseComponent => {
                depth -= 1;
                if depth == 0 {
                    return idx;
                }
            }
            _ => {}
        }
        idx += 1;
    }
    ops.len()
}

/// Detaches all compiled static and slot wrapper regions from their current owners and clears all
/// template container regions (preserving compiled nodes/slots before synthetic scope disposal).
fn rescue_and_clear_regions(inst: &LiveTemplateInstance, cx: &mut MountCx<'_>) {
    for st in &inst.statics {
        let _ = cx.regions.detach_group(st.wrapper_region);
    }
    for sl in &inst.slots {
        let _ = cx.regions.detach_group(sl.wrapper_region);
    }
    cx.regions.clear_region(inst.active_region);
    cx.regions.clear_region(inst.parking_region);
    for st in &inst.statics {
        if let Some(children_region) = st.children_region {
            cx.regions.clear_region(children_region);
        }
    }
    for sl in &inst.slots {
        if let Some((_, children_region, _)) = sl.open_node {
            cx.regions.clear_region(children_region);
        }
    }
}

/// Shared execution context passed into recursive `NewComponent` child closures without holding a
/// long-lived `RefMut` borrow on `LiveTemplateInstance`.
#[derive(Clone)]
struct ApplyExec {
    inst: Rc<RefCell<LiveTemplateInstance>>,
    tpl: Rc<LiveTemplate>,
    site_place: Place,
    explicit_keeps: Rc<Vec<bool>>,
    explicit_slots: Rc<Vec<bool>>,
    placed_statics: Rc<RefCell<Vec<bool>>>,
    placed_slots: Rc<RefCell<Vec<bool>>>,
    child_err: Rc<RefCell<Option<String>>>,
}

impl ApplyExec {
    fn execute_range(
        &self,
        cx: &mut MountCx<'_>,
        root_target_region: RegionId,
        root_palette: Option<TokenPaletteId>,
        range: Range<usize>,
    ) -> Result<(), String> {
        let mut stack: SmallVec<[RegionId; 8]> = SmallVec::new();
        let mut idx = range.start;
        while idx < range.end {
            let parent_region = stack.last().copied().unwrap_or(root_target_region);
            let node_palette = if stack.is_empty() { root_palette } else { None };
            match &self.tpl.ops[idx] {
                TemplateOp::Keep(static_idx) => {
                    let s = usize::from(*static_idx);
                    self.reparent_keep_subtree(cx, s, parent_region);
                    let wrapper = self.inst.borrow().statics[s].wrapper_region;
                    bind_promoted_region_palette(cx, wrapper, node_palette);
                    idx += 1;
                }
                TemplateOp::Slot(slot_idx) => {
                    let s = usize::from(*slot_idx);
                    let wrapper = self.inst.borrow().slots[s].wrapper_region;
                    let _ = cx.regions.reparent_group_to_end(wrapper, parent_region);
                    bind_promoted_region_palette(cx, wrapper, node_palette);
                    self.placed_slots.borrow_mut()[s] = true;
                    idx += 1;
                }
                TemplateOp::OpenSlotNode(slot_idx) => {
                    let s = usize::from(*slot_idx);
                    let (wrapper, children_region) = {
                        let inst = self.inst.borrow();
                        let sl = &inst.slots[s];
                        let (_, ch_reg, _) = sl
                            .open_node
                            .as_ref()
                            .ok_or_else(|| format!("slot {s} is not an OpenSlotNode"))?;
                        (sl.wrapper_region, *ch_reg)
                    };
                    let _ = cx.regions.reparent_group_to_end(wrapper, parent_region);
                    bind_promoted_region_palette(cx, wrapper, node_palette);
                    self.placed_slots.borrow_mut()[s] = true;
                    stack.push(children_region);
                    idx += 1;
                }
                TemplateOp::OpenNode {
                    style,
                    props_start,
                    props_len,
                    ..
                } => {
                    let style_expr = style.map(|i| &self.tpl.styles[usize::from(i)]);
                    let props = prop_slice(&self.tpl, *props_start, *props_len);
                    let _at = enter_at(self.site_place);
                    let node_view =
                        apply_node_props(Node::added(WrittenBy::now()), style_expr, props)?;
                    let mut target = ChildTarget::region(parent_region, node_palette);
                    let opened = node_view.mount_open(cx, &mut target);
                    let root = cx.regions.create_root_group(opened);
                    let children_region = cx.regions.create_child_group(root);
                    stack.push(children_region);
                    idx += 1;
                }
                TemplateOp::CloseNode => {
                    let _ = stack.pop();
                    idx += 1;
                }
                TemplateOp::Leaf {
                    style,
                    props_start,
                    props_len,
                    ..
                } => {
                    let style_expr = style.map(|i| &self.tpl.styles[usize::from(i)]);
                    let props = prop_slice(&self.tpl, *props_start, *props_len);
                    let _at = enter_at(self.site_place);
                    let leaf_view =
                        apply_leaf_props(LeafNode::added(WrittenBy::now()), style_expr, props)?;
                    let mut target = ChildTarget::region(parent_region, node_palette);
                    leaf_view.mount(cx, &mut target);
                    idx += 1;
                }
                TemplateOp::Text {
                    text,
                    style,
                    props_start,
                    props_len,
                    ..
                } => {
                    let content = self.tpl.texts[usize::from(*text)].clone();
                    let style_expr = style.map(|i| &self.tpl.styles[usize::from(i)]);
                    let props = prop_slice(&self.tpl, *props_start, *props_len);
                    let _at = enter_at(self.site_place);
                    let text_view = apply_text_props(text_child(content), style_expr, props)?;
                    let mut target = ChildTarget::region(parent_region, node_palette);
                    text_view.mount(cx, &mut target);
                    idx += 1;
                }
                TemplateOp::NewComponent {
                    name,
                    props_start,
                    props_len,
                    has_children,
                    ..
                } => {
                    let entry = lookup_dev_component(name)?;
                    let props = prop_slice(&self.tpl, *props_start, *props_len);
                    let (children_view, next_idx) = if *has_children {
                        let close_idx = find_matching_close(&self.tpl.ops, idx);
                        let child_range = (idx + 1)..close_idx;
                        let exec_clone = self.clone();
                        let view = AnyView::passed_on(ViewFn::new(
                            move |cx: &mut MountCx<'_>, target: &mut ChildTarget<'_>| {
                                let child_reg = target.push_group(cx);
                                if let Err(err) = exec_clone.execute_range(
                                    cx,
                                    child_reg,
                                    target.token_palette(),
                                    child_range,
                                ) {
                                    let mut slot = exec_clone.child_err.borrow_mut();
                                    if slot.is_none() {
                                        *slot = Some(err);
                                    }
                                }
                            },
                        ));
                        (Some(view), close_idx + 1)
                    } else {
                        (None, idx + 1)
                    };
                    let comp_view = (entry.build)(props, children_view)?;
                    let mut target = ChildTarget::region(parent_region, node_palette);
                    comp_view.mount(cx, &mut target);
                    if let Some(err) = self.child_err.borrow_mut().take() {
                        return Err(err);
                    }
                    idx = next_idx;
                }
                TemplateOp::CloseComponent => {
                    idx += 1;
                }
            }
        }
        Ok(())
    }

    fn reparent_keep_subtree(
        &self,
        cx: &mut MountCx<'_>,
        static_idx: usize,
        parent_region: RegionId,
    ) {
        let (wrapper, children_region, built_children) = {
            let inst = self.inst.borrow();
            let st = &inst.statics[static_idx];
            (
                st.wrapper_region,
                st.children_region,
                st.built_children.clone(),
            )
        };
        let _ = cx.regions.reparent_group_to_end(wrapper, parent_region);
        self.placed_statics.borrow_mut()[static_idx] = true;

        let Some(ch_reg) = children_region else {
            return;
        };
        for child in built_children {
            match child {
                BuiltChildRef::Static(child_s) => {
                    let cs = usize::from(child_s);
                    if !self.explicit_keeps[cs] {
                        self.reparent_keep_subtree(cx, cs, ch_reg);
                    }
                }
                BuiltChildRef::Slot(child_sl) => {
                    let csl = usize::from(child_sl);
                    if !self.explicit_slots[csl] {
                        self.reparent_built_slot_subtree(cx, csl, ch_reg);
                    }
                }
            }
        }
    }

    fn reparent_built_slot_subtree(
        &self,
        cx: &mut MountCx<'_>,
        slot_idx: usize,
        parent_region: RegionId,
    ) {
        let (wrapper, open_children) = {
            let inst = self.inst.borrow();
            let sl = &inst.slots[slot_idx];
            let open = sl
                .open_node
                .as_ref()
                .map(|(_, ch_reg, kids)| (*ch_reg, kids.clone()));
            (sl.wrapper_region, open)
        };
        let _ = cx.regions.reparent_group_to_end(wrapper, parent_region);
        self.placed_slots.borrow_mut()[slot_idx] = true;

        if let Some((ch_reg, kids)) = open_children {
            for child in kids {
                match child {
                    BuiltChildRef::Static(child_s) => {
                        let cs = usize::from(child_s);
                        if !self.explicit_keeps[cs] {
                            self.reparent_keep_subtree(cx, cs, ch_reg);
                        }
                    }
                    BuiltChildRef::Slot(child_sl) => {
                        let csl = usize::from(child_sl);
                        if !self.explicit_slots[csl] {
                            self.reparent_built_slot_subtree(cx, csl, ch_reg);
                        }
                    }
                }
            }
        }
    }
}

/// Applies `tpl` atomically onto `inst_rc` in O(affected subtree) time.
///
/// Validates `tpl` completely before mutating any region or `NodeStore` node, rescues all
/// surviving compiled static nodes and dynamic slots before disposing the prior synthetic scope,
/// rolls back cleanly to the prior applied layout (or built layout) if execution or
/// `try_commit_dirty_parents` fails, and suspends omitted slot scopes for instant Undo.
pub(super) fn apply_live_template(
    inst_rc: &Rc<RefCell<LiveTemplateInstance>>,
    cx: &mut MountCx<'_>,
    tpl: &LiveTemplate,
    revision: u64,
) -> Result<(), String> {
    apply_live_template_inner(inst_rc, cx, tpl, revision, true)
}

fn apply_live_template_inner(
    inst_rc: &Rc<RefCell<LiveTemplateInstance>>,
    cx: &mut MountCx<'_>,
    tpl: &LiveTemplate,
    revision: u64,
    allow_rollback: bool,
) -> Result<(), String> {
    let (
        instance_id,
        site_place,
        built,
        owner_scope,
        active_region,
        parking_region,
        palette,
        prev_syn,
        prev_rev,
        prev_tpl,
        static_count,
        slot_count,
    ) = {
        let inst = inst_rc.borrow();
        if !is_scope_alive(inst.owner_scope) {
            return Ok(());
        }
        (
            inst.instance_id,
            inst.site_place,
            inst.built,
            inst.owner_scope,
            inst.active_region,
            inst.parking_region,
            inst.palette,
            inst.synthetic_scope,
            inst.applied_revision,
            inst.applied_template.clone(),
            inst.statics.len(),
            inst.slots.len(),
        )
    };

    // Phase 0: Atomic pre-validation (ZERO mutation on error).
    validate_template_for_built(tpl, built)?;

    // Build explicit-reference bitmasks so `Keep(open_node)` excludes moved descendants.
    let mut explicit_keeps = vec![false; static_count];
    let mut explicit_slots = vec![false; slot_count];
    for op in &tpl.ops {
        match *op {
            TemplateOp::Keep(k) => explicit_keeps[usize::from(k)] = true,
            TemplateOp::Slot(s) | TemplateOp::OpenSlotNode(s) => {
                explicit_slots[usize::from(s)] = true;
            }
            _ => {}
        }
    }

    // Allocate the fresh synthetic scope upfront using a monotonic per-instance epoch (never
    // colliding with `prev_syn` on rollback and never falling back to `owner_scope`).
    let next_syn = if template_needs_synthetic_scope(tpl) {
        let epoch = {
            let mut inst = inst_rc.borrow_mut();
            inst.syn_epoch = inst.syn_epoch.wrapping_add(1);
            inst.syn_epoch
        };
        let key = synthetic_scope_key(instance_id, epoch);
        Some(
            create_keyed_child_scope(owner_scope, key)
                .ok_or_else(|| "owner scope is dead; cannot allocate synthetic scope".to_owned())?,
        )
    } else {
        None
    };

    // Phase 1: Rescue ALL compiled static & slot wrapper regions before clearing or disposing!
    rescue_and_clear_regions(&inst_rc.borrow(), cx);

    // Phase 2: Build the new region layout inside `next_syn` (entered ONCE at top level so
    // `NewComponent` children stay in their component's own scope).
    let placed_statics = Rc::new(RefCell::new(vec![false; static_count]));
    let placed_slots = Rc::new(RefCell::new(vec![false; slot_count]));
    let exec = ApplyExec {
        inst: Rc::clone(inst_rc),
        tpl: Rc::new(tpl.clone()),
        site_place,
        explicit_keeps: Rc::new(explicit_keeps),
        explicit_slots: Rc::new(explicit_slots),
        placed_statics: Rc::clone(&placed_statics),
        placed_slots: Rc::clone(&placed_slots),
        child_err: Rc::new(RefCell::new(None)),
    };

    let exec_result = match next_syn {
        Some(syn_scope) => in_scope(syn_scope, || {
            exec.execute_range(cx, active_region, palette, 0..tpl.ops.len())
        }),
        None => exec.execute_range(cx, active_region, palette, 0..tpl.ops.len()),
    };

    // Park omitted compiled static nodes & slots into `parking_region` before atomic commit.
    let commit_result = exec_result.and_then(|()| {
        let inst = inst_rc.borrow();
        let ps = placed_statics.borrow();
        let psl = placed_slots.borrow();
        for (i, st) in inst.statics.iter().enumerate() {
            if !ps[i] {
                let _ = cx
                    .regions
                    .reparent_group_to_end(st.wrapper_region, parking_region);
            }
        }
        for (i, sl) in inst.slots.iter().enumerate() {
            if !psl[i] {
                let _ = cx
                    .regions
                    .reparent_group_to_end(sl.wrapper_region, parking_region);
            }
        }
        drop(inst);
        cx.regions
            .try_commit_dirty_parents(&mut cx.tx)
            .map_err(|err| format!("atomic region commit rejected: {err}"))
    });

    if let Err(err) = commit_result {
        // Atomic rollback: rescue compiled nodes using resilient `commit_dirty_parents` before
        // disposing `next_syn` so unrelated dirty parents can never prevent rescue commits.
        rescue_and_clear_regions(&inst_rc.borrow(), cx);
        cx.regions.commit_dirty_parents(&mut cx.tx);
        if let Some(bad_syn) = next_syn
            && is_scope_alive(bad_syn)
        {
            cx.dispose_scope(bad_syn);
        }
        if allow_rollback {
            if let Some(prior) = prev_tpl {
                if let Some(old_syn) = prev_syn
                    && is_scope_alive(old_syn)
                {
                    cx.dispose_scope(old_syn);
                }
                inst_rc.borrow_mut().synthetic_scope = None;
                if apply_live_template_inner(inst_rc, cx, &prior, prev_rev, false).is_err() {
                    restore_built_template(inst_rc, cx);
                }
            } else {
                restore_built_template(inst_rc, cx);
            }
        }
        return Err(err);
    }

    // Phase 3: Commit succeeded — now synchronize slot suspension and commit instance metadata.
    {
        let mut inst = inst_rc.borrow_mut();
        let psl = placed_slots.borrow();
        for (i, sl) in inst.slots.iter_mut().enumerate() {
            if psl[i] {
                if sl.suspended {
                    set_scope_activity(sl.scope, ScopeActivity::Active);
                    sl.suspended = false;
                }
            } else if !sl.suspended {
                set_scope_activity(sl.scope, ScopeActivity::Suspended);
                sl.suspended = true;
            }
        }
        inst.synthetic_scope = next_syn;
        inst.applied_revision = revision;
        inst.applied_template = Some(tpl.clone());
    }

    // Phase 4: Safely dispose old synthetic scope now that zero rescued nodes remain under it.
    if let Some(old_syn) = prev_syn
        && is_scope_alive(old_syn)
    {
        cx.dispose_scope(old_syn);
    }

    Ok(())
}

/// Restores `inst_rc` back to its compiled built template hierarchy (e.g. on Undo), reactivating
/// all suspended slots and disposing any synthetic nodes cleanly.
pub(super) fn restore_built_template(
    inst_rc: &Rc<RefCell<LiveTemplateInstance>>,
    cx: &mut MountCx<'_>,
) {
    let (owner_scope, active_region, prev_syn, top_children) = {
        let inst = inst_rc.borrow();
        if !is_scope_alive(inst.owner_scope) {
            return;
        }
        (
            inst.owner_scope,
            inst.active_region,
            inst.synthetic_scope,
            inst.built_top_children.clone(),
        )
    };
    let _ = owner_scope;

    // Phase 1: Rescue all compiled regions before clearing or disposing synthetic nodes.
    rescue_and_clear_regions(&inst_rc.borrow(), cx);

    // Phase 2: Reparent every compiled static node & compiled slot into its built position.
    fn restore_children(
        inst: &LiveTemplateInstance,
        cx: &mut MountCx<'_>,
        children: &[BuiltChildRef],
        parent_region: RegionId,
    ) {
        for &child in children {
            match child {
                BuiltChildRef::Static(s_idx) => {
                    let st = &inst.statics[usize::from(s_idx)];
                    let _ = cx
                        .regions
                        .reparent_group_to_end(st.wrapper_region, parent_region);
                    if let Some(ch_reg) = st.children_region {
                        restore_children(inst, cx, &st.built_children, ch_reg);
                    }
                }
                BuiltChildRef::Slot(sl_idx) => {
                    let sl = &inst.slots[usize::from(sl_idx)];
                    let _ = cx
                        .regions
                        .reparent_group_to_end(sl.wrapper_region, parent_region);
                    if let Some((_, ch_reg, ref kids)) = sl.open_node {
                        restore_children(inst, cx, kids, ch_reg);
                    }
                }
            }
        }
    }

    {
        let mut inst = inst_rc.borrow_mut();
        restore_children(&inst, cx, &top_children, active_region);
        for sl in &mut inst.slots {
            if sl.suspended {
                set_scope_activity(sl.scope, ScopeActivity::Active);
                sl.suspended = false;
            }
        }
        inst.synthetic_scope = None;
        inst.applied_revision = 0;
        inst.applied_template = None;
    }

    // Phase 3: Commit in `NodeStore` using resilient per-parent fallback BEFORE disposing `prev_syn`.
    cx.regions.commit_dirty_parents(&mut cx.tx);

    // Phase 4: Safely dispose old synthetic scope.
    if let Some(old_syn) = prev_syn
        && is_scope_alive(old_syn)
    {
        cx.dispose_scope(old_syn);
    }
}
