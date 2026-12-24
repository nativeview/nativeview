//! Link-time write-never static boolean folding & interprocedural constant propagation on `IrFn`.
//!
//! Mirrors LLVM fat-LTO `GlobalOpt` for `UsageWitness` (`UnsafeCell<bool>` initialized to `false`)
//! and similar internal 1-byte boolean statics:
//!
//! 1. Finds reachable internal `ItemKind::Static` items whose type peels to `bool` and whose
//!    initializer is a constant boolean (`false` / `true`).
//! 2. Proves via alias/escape analysis over all reachable items and live `IrBlock`s which
//!    candidates have zero writes and zero escapes.
//! 3. Propagates interprocedural constant scalar arguments (and small constant integer sets) into
//!    non-escaping internal functions (e.g. `on_event` / `mark_interaction_events`), plus constant
//!    returns of pure zero-arg functions.
//! 4. Folds write-never static reads, scalar ops, `SwitchInt`, and `Assert` terminators inside
//!    `IrFn`s, pruning unreachable basic blocks and recomputing reachability until fixpoint.

mod escape;
mod eval;
mod interproc;
mod refs;
#[cfg(test)]
mod tests;

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet, VecDeque};

use crate::ir::body::*;
use crate::ir::TypeTable;
use crate::item::{ItemKind, JsName, LinkItem};

use escape::{
    AliasState, collect_all_bool_static_candidates, compute_fn_static_aliases,
    find_write_never_bool_statics, is_valid_bool_deref,
};
use eval::{
    ConstVal, Lattice, eval_operand_lattice, eval_rvalue_lattice, resolve_switch_target,
};
use interproc::{
    ConstReturn, PurePtrHelpers, eval_pure_call, find_const_params, find_const_returns,
    find_pure_ptr_helpers,
};
use refs::{
    collect_ir_fn_refs, ir_has_unsupported_live, prune_unused_static_aliases, reachable_blocks,
};

const MAX_ROUNDS: usize = 6;
const MAX_BLOCK_VISITS: usize = 16;

/// Runs multi-round write-never boolean static folding and constant propagation on `table`.
///
/// Updates `item.ir` and `item.refs` for every modified `IrFn`, recomputes `reachable`, `parents`,
/// and `wbg_referenced_shims` via `recompute_reach`, and returns the set of surviving `JsName`s
/// whose `IrFn` changed and must be re-lowered by [`crate::lower::lower_item`].
pub(super) fn fold_program<F>(
    table: &mut BTreeMap<JsName, LinkItem>,
    types: &TypeTable,
    reachable: &mut Vec<JsName>,
    parents: &mut HashMap<JsName, JsName>,
    mut recompute_reach: F,
) -> BTreeSet<JsName>
where
    F: FnMut(
        &BTreeMap<JsName, LinkItem>,
        &BTreeSet<JsName>,
        &mut Vec<JsName>,
        &mut HashMap<JsName, JsName>,
    ),
{
    let mut folded_fns: BTreeSet<JsName> = BTreeSet::new();
    let all_candidates = collect_all_bool_static_candidates(table, types, reachable);
    if all_candidates.is_empty() {
        return folded_fns;
    }
    let import_names: HashSet<JsName> = table
        .iter()
        .filter(|(k, v)| v.kind == ItemKind::Import && k.as_str() != super::SHIM_NAMESPACE)
        .map(|(k, _)| k.clone())
        .collect();
    let has_rt_import = table.contains_key(&JsName::new(super::SHIM_NAMESPACE.to_owned()));

    for _ in 0..MAX_ROUNDS {
        let round_candidates = collect_all_bool_static_candidates(table, types, reachable);
        if round_candidates.is_empty() {
            break;
        }
        let helpers = find_pure_ptr_helpers(table, types, reachable);
        let bool_statics = find_write_never_bool_statics(table, types, reachable, &helpers);
        let const_params = find_const_params(table, types, reachable);
        let const_returns = find_const_returns(table, types, reachable);

        // Compute the small set of functions relevant to boolean statics:
        // 1. Any function referencing a candidate boolean static or a const-return bool helper.
        // 2. Callers up to 2 hops up from witness-referencing functions (e.g.
        //    `on_event` -> `Interaction::mark_events` -> `mark_interaction_events`), so constant
        //    enum/bitmask arguments propagate through thin trait wrappers into witness writers
        //    without touching unrelated `core`/`alloc` functions.
        let mut relevant_fns: HashSet<JsName> = HashSet::new();
        for name in reachable.iter() {
            let Some(item) = table.get(name) else { continue };
            if item.kind != ItemKind::Fn {
                continue;
            }
            if item.refs.iter().any(|r| {
                round_candidates.contains(r)
                    || const_returns.get(r).is_some_and(|c| c.zero_arg_const.is_some())
            }) {
                relevant_fns.insert(name.clone());
            }
        }
        let mut call_arg_targets = relevant_fns.clone();
        for hop in 0..2 {
            let frontier = relevant_fns.clone();
            for name in reachable.iter() {
                let Some(item) = table.get(name) else { continue };
                if item.kind == ItemKind::Fn
                    && item.refs.iter().any(|r| frontier.contains(r))
                {
                    relevant_fns.insert(name.clone());
                    if hop == 0 {
                        call_arg_targets.insert(name.clone());
                    }
                }
            }
        }

        let mut changed_this_round = false;
        let snapshot: Vec<JsName> = reachable.clone();

        for name in &snapshot {
            if !relevant_fns.contains(name) {
                continue;
            }
            let Some(mut ir_fn) = table.get(name).and_then(|item| {
                if item.kind != ItemKind::Fn
                    || item.refs.iter().any(|r| import_names.contains(r))
                {
                    return None;
                }
                let Some(IrItem::Fn(f)) = &item.ir else { return None };
                if ir_has_unsupported_live(f) {
                    return None;
                }
                Some(f.clone())
            }) else {
                continue;
            };
            let fn_params = const_params.get(name);
            let changed = fold_fn_ir(
                &mut ir_fn,
                table,
                types,
                &bool_statics,
                &helpers,
                fn_params,
                &const_returns,
                &call_arg_targets,
            );
            if changed {
                changed_this_round = true;
                folded_fns.insert(name.clone());
                if let Some(item) = table.get_mut(name) {
                    item.refs = collect_ir_fn_refs(&ir_fn, name, has_rt_import);
                    item.ir = Some(IrItem::Fn(ir_fn));
                }
            }
        }

        if !changed_this_round {
            break;
        }
        recompute_reach(table, &folded_fns, reachable, parents);
    }

    let live: HashSet<JsName> = reachable.iter().cloned().collect();
    folded_fns.retain(|n| live.contains(n));
    folded_fns
}

/// Collects `__wbg_*` / `__wbindgen_*` runtime calls from live blocks of an `IrFn`.
pub(super) fn collect_ir_wbg_calls(ir_fn: &IrFn, out: &mut HashSet<String>) {
    let live = reachable_blocks(&ir_fn.blocks);
    for (idx, block) in ir_fn.blocks.iter().enumerate() {
        if !live[idx] {
            continue;
        }
        if let IrTerm::Call { callee: IrCallee::Runtime(sym), .. } = &block.term
            && sym.starts_with("__wb")
        {
            out.insert(sym.clone());
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn fold_fn_ir(
    ir_fn: &mut IrFn,
    table: &BTreeMap<JsName, LinkItem>,
    types: &TypeTable,
    bool_statics: &HashMap<JsName, bool>,
    helpers: &PurePtrHelpers,
    const_params: Option<&Vec<Lattice>>,
    const_returns: &HashMap<JsName, ConstReturn>,
    call_arg_targets: &HashSet<JsName>,
) -> bool {
    if ir_fn.blocks.is_empty() {
        return false;
    }
    let live_before = reachable_blocks(&ir_fn.blocks);
    let mut dummy_escaped = HashSet::new();
    let aliases = compute_fn_static_aliases(
        ir_fn,
        types,
        &live_before,
        bool_statics,
        helpers,
        &mut dummy_escaped,
    );

    let mut addr_taken: HashSet<u32> = HashSet::new();
    for (idx, local) in ir_fn.locals.iter().enumerate() {
        if local.bare_borrowed {
            addr_taken.insert(idx as u32);
        }
    }
    for (bb, block) in ir_fn.blocks.iter().enumerate() {
        if !live_before[bb] {
            continue;
        }
        for stmt in &block.stmts {
            if let IrStmt::Assign { rvalue, .. } = stmt {
                let p = match rvalue {
                    IrRvalue::Ref { place, .. }
                    | IrRvalue::RawPtr { place, .. }
                    | IrRvalue::Reborrow { place } => Some(place),
                    _ => None,
                };
                if let Some(p) = p
                    && !matches!(p.projections.first(), Some(IrPlaceElem::Deref))
                {
                    addr_taken.insert(p.local);
                }
            }
        }
    }

    let n_blocks = ir_fn.blocks.len();
    let n_locals = ir_fn.locals.len();
    let mut entry_states: Vec<Option<Vec<Lattice>>> = vec![None; n_blocks];
    let mut init_state = vec![Lattice::Bottom; n_locals];
    for (idx, local) in ir_fn.locals.iter().enumerate() {
        if local.is_param {
            let p_idx = idx.saturating_sub(1);
            let lat = const_params
                .and_then(|ps| ps.get(p_idx))
                .filter(|_| !addr_taken.contains(&(idx as u32)) && local.spread_arity.is_none())
                .cloned()
                .unwrap_or(Lattice::Top);
            init_state[idx] = lat;
        }
    }
    entry_states[0] = Some(init_state);

    let mut worklist = VecDeque::new();
    let mut visits = vec![0usize; n_blocks];
    worklist.push_back(0usize);

    while let Some(bb) = worklist.pop_front() {
        let Some(mut state) = entry_states[bb].clone() else { continue };
        visits[bb] += 1;
        let widen_to_top = visits[bb] > MAX_BLOCK_VISITS;

        let block = &ir_fn.blocks[bb];
        for stmt in &block.stmts {
            match stmt {
                IrStmt::Assign { place, rvalue } => {
                    if place.projections.is_empty() {
                        let l = place.local as usize;
                        if l < n_locals {
                            state[l] = if addr_taken.contains(&place.local) || widen_to_top {
                                Lattice::Top
                            } else {
                                eval_rvalue_lattice(
                                    &ir_fn.locals,
                                    types,
                                    rvalue,
                                    &state,
                                    &aliases,
                                    bool_statics,
                                )
                            };
                        }
                    } else if (place.local as usize) < n_locals {
                        state[place.local as usize] = Lattice::Top;
                    }
                }
                IrStmt::SetDiscriminant { place, .. } => {
                    if (place.local as usize) < n_locals {
                        state[place.local as usize] = Lattice::Top;
                    }
                }
                IrStmt::CopyNonOverlapping { .. } | IrStmt::Loc(_) => {}
            }
        }

        let mut succs: Vec<usize> = Vec::new();
        match &block.term {
            IrTerm::Goto(t) | IrTerm::Drop { target: t, .. } | IrTerm::Assert { target: t, .. } => {
                succs.push(*t as usize);
            }
            IrTerm::Call { callee, args, dest, target, .. } => {
                let dest_lat = if let IrCallee::Direct(f) = callee
                    && let Some(ret) = const_returns.get(f)
                {
                    Lattice::Known(ret.val.clone())
                } else if is_bool_read_call(callee, args, helpers)
                    && let Some(b) = read_bool_static_ptr(&args[0], &aliases, bool_statics)
                {
                    Lattice::Known(ConstVal::Bool(b))
                } else if let IrCallee::Direct(f) = callee
                    && !args.is_empty()
                    && args.len() <= 4
                {
                    let arg_vals: Vec<Option<ConstVal>> = args
                        .iter()
                        .map(|a| {
                            match eval_operand_lattice(
                                &ir_fn.locals,
                                types,
                                a,
                                &state,
                                &aliases,
                                bool_statics,
                            ) {
                                Lattice::Known(v) => Some(v),
                                _ => None,
                            }
                        })
                        .collect();
                    if arg_vals.iter().any(Option::is_some)
                        && let Some(v) = eval_pure_call(f, &arg_vals, table, types, 3)
                    {
                        Lattice::Known(v)
                    } else {
                        Lattice::Top
                    }
                } else {
                    Lattice::Top
                };
                if dest.projections.is_empty() && (dest.local as usize) < n_locals {
                    state[dest.local as usize] = if addr_taken.contains(&dest.local) {
                        Lattice::Top
                    } else {
                        dest_lat
                    };
                } else if (dest.local as usize) < n_locals {
                    state[dest.local as usize] = Lattice::Top;
                }
                if let Some(t) = target {
                    succs.push(*t as usize);
                }
            }
            IrTerm::SwitchInt { discr, targets, otherwise, .. } => {
                let discr_val = eval_operand_lattice(
                    &ir_fn.locals,
                    types,
                    discr,
                    &state,
                    &aliases,
                    bool_statics,
                );
                if let Some(target) = resolve_switch_target(&discr_val, targets, *otherwise) {
                    succs.push(target as usize);
                } else {
                    for &(_, t) in targets {
                        succs.push(t as usize);
                    }
                    succs.push(*otherwise as usize);
                }
            }
            IrTerm::Return | IrTerm::Unreachable => {}
        }

        for succ in succs {
            if succ >= n_blocks {
                continue;
            }
            let merged_changed = match &mut entry_states[succ] {
                None => {
                    entry_states[succ] = Some(state.clone());
                    true
                }
                Some(existing) => {
                    let mut diff = false;
                    for i in 0..n_locals {
                        let next = existing[i].join(&state[i]);
                        if next != existing[i] {
                            existing[i] = next;
                            diff = true;
                        }
                    }
                    diff
                }
            };
            if merged_changed {
                worklist.push_back(succ);
            }
        }
    }

    let mut changed = false;
    let locals = &ir_fn.locals;
    for (bb, block) in ir_fn.blocks.iter_mut().enumerate() {
        let Some(mut state) = entry_states[bb].clone() else {
            if !block.stmts.is_empty() || !matches!(block.term, IrTerm::Unreachable) {
                block.stmts.clear();
                block.term = IrTerm::Unreachable;
                changed = true;
            }
            continue;
        };

        let mut new_stmts = Vec::with_capacity(block.stmts.len());
        let old_stmts = std::mem::take(&mut block.stmts);
        for mut stmt in old_stmts {
            match &mut stmt {
                IrStmt::Assign { place, rvalue } => {
                    if let IrRvalue::Use(IrOperand::Copy(p) | IrOperand::Move(p)) = rvalue
                        && let Some(AliasState::Static(s)) = aliases.get(&p.local)
                        && let Some(&val) = bool_statics.get(s)
                        && is_valid_bool_deref(locals, types, p)
                    {
                        *rvalue = IrRvalue::Use(IrOperand::Const(IrConst::Bool(val)));
                        changed = true;
                    }
                    if place.projections.is_empty() {
                        let l = place.local as usize;
                        if l < n_locals {
                            state[l] = if addr_taken.contains(&place.local) {
                                Lattice::Top
                            } else {
                                eval_rvalue_lattice(
                                    locals,
                                    types,
                                    rvalue,
                                    &state,
                                    &aliases,
                                    bool_statics,
                                )
                            };
                        }
                    } else if (place.local as usize) < n_locals {
                        state[place.local as usize] = Lattice::Top;
                    }
                }
                IrStmt::SetDiscriminant { place, .. } => {
                    if (place.local as usize) < n_locals {
                        state[place.local as usize] = Lattice::Top;
                    }
                }
                IrStmt::CopyNonOverlapping { .. } | IrStmt::Loc(_) => {}
            }
            new_stmts.push(stmt);
        }

        match &mut block.term {
            IrTerm::SwitchInt { discr, targets, otherwise, .. } => {
                let discr_val =
                    eval_operand_lattice(locals, types, discr, &state, &aliases, bool_statics);
                if let Some(target) = resolve_switch_target(&discr_val, targets, *otherwise) {
                    block.term = IrTerm::Goto(target);
                    changed = true;
                }
            }
            IrTerm::Assert { .. } => {}
            IrTerm::Call { callee, args, dest, target: Some(next), .. } => {
                if let IrCallee::Direct(f) = callee
                    && call_arg_targets.contains(f)
                {
                    for arg in args.iter_mut() {
                        if let IrOperand::Copy(p) | IrOperand::Move(p) = arg
                            && p.projections.is_empty()
                            && let Some(c) = eval::single_const_for_local(
                                locals,
                                types,
                                p.local,
                                state.get(p.local as usize),
                            )
                        {
                            *arg = IrOperand::Const(c);
                            changed = true;
                        }
                    }
                }
                let folded_const = if let IrCallee::Direct(f) = callee
                    && args.is_empty()
                    && let Some(ret) = const_returns.get(f)
                    && let Some(c) = &ret.zero_arg_const
                {
                    Some(c.clone())
                } else if is_bool_read_call(callee, args, helpers)
                    && let Some(b) = read_bool_static_ptr(&args[0], &aliases, bool_statics)
                {
                    Some(IrConst::Bool(b))
                } else {
                    None
                };
                if let Some(c) = folded_const {
                    let dst = dest.clone();
                    let next_bb = *next;
                    new_stmts.push(IrStmt::Assign {
                        place: dst,
                        rvalue: IrRvalue::Use(IrOperand::Const(c)),
                    });
                    block.term = IrTerm::Goto(next_bb);
                    changed = true;
                }
            }
            _ => {}
        }

        block.stmts = new_stmts;
    }

    if changed {
        prune_unused_static_aliases(ir_fn, bool_statics);
    }

    changed
}

fn is_bool_read_call(callee: &IrCallee, args: &[IrOperand], helpers: &PurePtrHelpers) -> bool {
    if args.len() != 1 {
        return false;
    }
    match callee {
        IrCallee::Intrinsic { name, .. } => {
            matches!(name.as_str(), "read_via_copy" | "volatile_load")
        }
        IrCallee::Direct(f) => helpers.bool_reader.contains(f),
        _ => false,
    }
}

fn read_bool_static_ptr(
    op: &IrOperand,
    aliases: &HashMap<u32, AliasState>,
    bool_statics: &HashMap<JsName, bool>,
) -> Option<bool> {
    match op {
        IrOperand::Const(IrConst::StaticRef { name, .. }) => bool_statics.get(name).copied(),
        IrOperand::Copy(p) | IrOperand::Move(p) if p.projections.is_empty() => {
            if let Some(AliasState::Static(s)) = aliases.get(&p.local) {
                bool_statics.get(s).copied()
            } else {
                None
            }
        }
        _ => None,
    }
}
