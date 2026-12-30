//! Interprocedural constant-parameter and constant-return discovery on `IrFn`.

use std::collections::{BTreeMap, HashMap, HashSet};

use crate::ir::body::*;
use crate::ir::types::{ScalarKind, TypeKind};
use crate::ir::TypeTable;
use crate::item::{ItemKind, JsName, LinkItem};

use super::escape::{is_valid_bool_deref, is_zero_offset_projs};
use super::eval::{ConstVal, Lattice, eval_const_simple, eval_rvalue_simple};
use super::refs::reachable_blocks;

/// Pure single-argument helper classification for non-inlined pointer projections (such as
/// `UnsafeCell::get`) and bool-deref readers (such as `ptr::read` / `UsageWitness::is_used`).
#[derive(Default)]
pub(super) struct PurePtrHelpers {
    /// Functions `f(p)` that return a zero-offset pointer alias of `p` with no writes/escapes.
    pub(super) ptr_pass: HashSet<JsName>,
    /// Functions `f(p)` that read and return a zero-offset `bool` through `p` with no writes/escapes.
    pub(super) bool_reader: HashSet<JsName>,
}

pub(super) fn find_pure_ptr_helpers(
    table: &BTreeMap<JsName, LinkItem>,
    types: &TypeTable,
    reachable: &[JsName],
) -> PurePtrHelpers {
    let mut helpers = PurePtrHelpers::default();
    for _ in 0..4 {
        let prev = helpers.ptr_pass.len() + helpers.bool_reader.len();
        for name in reachable {
            if helpers.ptr_pass.contains(name) || helpers.bool_reader.contains(name) {
                continue;
            }
            let Some(item) = table.get(name) else { continue };
            if item.kind != ItemKind::Fn {
                continue;
            }
            let Some(IrItem::Fn(ir_fn)) = &item.ir else { continue };
            if ir_fn.arg_count != 1 || ir_fn.blocks.is_empty() {
                continue;
            }
            match classify_pure_ptr_helper(ir_fn, types, &helpers) {
                Some(true) => {
                    helpers.ptr_pass.insert(name.clone());
                }
                Some(false) => {
                    helpers.bool_reader.insert(name.clone());
                }
                None => {}
            }
        }
        if helpers.ptr_pass.len() + helpers.bool_reader.len() == prev {
            break;
        }
    }
    helpers
}

/// Returns `Some(true)` if `ir_fn` is a pure zero-offset pointer pass-through of arg `_1`,
/// `Some(false)` if it is a pure zero-offset `bool` deref reader of arg `_1`, or `None`.
fn classify_pure_ptr_helper(
    ir_fn: &IrFn,
    types: &TypeTable,
    known: &PurePtrHelpers,
) -> Option<bool> {
    #[derive(Clone, Copy, PartialEq, Eq)]
    enum Val {
        Ptr,
        BoolRead,
    }
    let mut env: HashMap<u32, Val> = HashMap::new();
    env.insert(1, Val::Ptr);
    let mut bb = 0usize;
    let mut steps = 0usize;
    while steps < 32 {
        steps += 1;
        let block = ir_fn.blocks.get(bb)?;
        for stmt in &block.stmts {
            match stmt {
                IrStmt::Loc(_) => {}
                IrStmt::Assign { place, rvalue } if place.projections.is_empty() => {
                    let v = match rvalue {
                        IrRvalue::Use(IrOperand::Copy(p) | IrOperand::Move(p)) => {
                            if p.projections.is_empty() {
                                env.get(&p.local).copied()
                            } else if env.get(&p.local) == Some(&Val::Ptr)
                                && is_valid_bool_deref(&ir_fn.locals, types, p)
                            {
                                Some(Val::BoolRead)
                            } else {
                                return None;
                            }
                        }
                        IrRvalue::CopyForDeref(p) if p.projections.is_empty() => {
                            env.get(&p.local).copied()
                        }
                        IrRvalue::Ref { place: p, .. }
                        | IrRvalue::RawPtr { place: p, .. }
                        | IrRvalue::Reborrow { place: p } => {
                            if env.get(&p.local) == Some(&Val::Ptr)
                                && is_zero_offset_projs(&ir_fn.locals, types, p.local, &p.projections)
                                    .is_some()
                            {
                                Some(Val::Ptr)
                            } else {
                                return None;
                            }
                        }
                        IrRvalue::Cast {
                            kind:
                                IrCastKind::PtrToPtr
                                | IrCastKind::MutToConstPointer
                                | IrCastKind::Transmute
                                | IrCastKind::Address,
                            operand: IrOperand::Copy(p) | IrOperand::Move(p),
                            ..
                        } if p.projections.is_empty() && env.get(&p.local) == Some(&Val::Ptr) => {
                            Some(Val::Ptr)
                        }
                        // Side-effect-free dead locals (e.g. caller location const) are fine if unused.
                        IrRvalue::Use(IrOperand::Const(_)) => None,
                        _ => return None,
                    };
                    if let Some(val) = v {
                        env.insert(place.local, val);
                    } else {
                        env.remove(&place.local);
                    }
                }
                _ => return None,
            }
        }
        match &block.term {
            IrTerm::Goto(next) => bb = *next as usize,
            IrTerm::Return => {
                return match env.get(&0) {
                    Some(Val::Ptr) => Some(true),
                    Some(Val::BoolRead) => Some(false),
                    None => None,
                };
            }
            IrTerm::Call { callee, args, dest, target: Some(next), .. }
                if dest.projections.is_empty() && args.len() == 1 =>
            {
                let arg_is_ptr = matches!(
                    &args[0],
                    IrOperand::Copy(p) | IrOperand::Move(p)
                        if p.projections.is_empty() && env.get(&p.local) == Some(&Val::Ptr)
                );
                if !arg_is_ptr {
                    return None;
                }
                let out_val = match callee {
                    IrCallee::Direct(f) if known.ptr_pass.contains(f) => Val::Ptr,
                    IrCallee::Direct(f) if known.bool_reader.contains(f) => Val::BoolRead,
                    IrCallee::Intrinsic { name, .. }
                        if matches!(name.as_str(), "read_via_copy" | "volatile_load") =>
                    {
                        Val::BoolRead
                    }
                    _ => return None,
                };
                env.insert(dest.local, out_val);
                bb = *next as usize;
            }
            _ => return None,
        }
    }
    None
}

pub(super) fn find_const_params(
    table: &BTreeMap<JsName, LinkItem>,
    types: &TypeTable,
    reachable: &[JsName],
) -> HashMap<JsName, Vec<Lattice>> {
    let mut eligible: HashSet<JsName> = HashSet::new();
    for name in reachable {
        if let Some(item) = table.get(name)
            && item.kind == ItemKind::Fn
            && !item.linkage.exported
            && !item.linkage.root
            && item.linkage.fixed_name.is_none()
            && let Some(IrItem::Fn(ir_fn)) = &item.ir
            && ir_fn.arg_count > 0
        {
            eligible.insert(name.clone());
        }
    }
    if eligible.is_empty() {
        return HashMap::new();
    }

    for name in reachable {
        let Some(item) = table.get(name) else { continue };
        let Some(IrItem::Fn(ir_fn)) = &item.ir else {
            for r in &item.refs {
                eligible.remove(r);
            }
            continue;
        };
        let live = reachable_blocks(&ir_fn.blocks);
        for (bb, block) in ir_fn.blocks.iter().enumerate() {
            if !live[bb] {
                continue;
            }
            for stmt in &block.stmts {
                if let IrStmt::Assign { rvalue, .. } = stmt {
                    disqualify_fn_ptrs_rvalue(rvalue, &mut eligible);
                } else if let IrStmt::CopyNonOverlapping { src, dst, count, .. } = stmt {
                    disqualify_fn_ptrs_op(src, &mut eligible);
                    disqualify_fn_ptrs_op(dst, &mut eligible);
                    disqualify_fn_ptrs_op(count, &mut eligible);
                }
            }
            match &block.term {
                IrTerm::Drop { drop_fn: Some(f), .. } => {
                    eligible.remove(f);
                }
                IrTerm::Call { callee, is_rust_call, args, .. } => {
                    if let Some(f) = callee.function()
                        && *is_rust_call
                    {
                        eligible.remove(f);
                    }
                    if let IrCallee::Indirect(op) = callee {
                        disqualify_fn_ptrs_op(op, &mut eligible);
                    }
                    for a in args {
                        disqualify_fn_ptrs_op(a, &mut eligible);
                    }
                }
                IrTerm::SwitchInt { discr, .. } => {
                    disqualify_fn_ptrs_op(discr, &mut eligible);
                }
                _ => {}
            }
        }
    }

    let mut param_states: HashMap<JsName, Vec<Lattice>> = HashMap::new();
    let mut call_counts: HashMap<JsName, usize> = HashMap::new();

    for name in reachable {
        let Some(item) = table.get(name) else { continue };
        let Some(IrItem::Fn(ir_fn)) = &item.ir else { continue };
        let live = reachable_blocks(&ir_fn.blocks);
        for (bb, block) in ir_fn.blocks.iter().enumerate() {
            if !live[bb] {
                continue;
            }
            let IrTerm::Call { callee, args, .. } = &block.term else { continue };
            let Some(target) = callee.function() else { continue };
            if !eligible.contains(target) {
                continue;
            }
            let Some(IrItem::Fn(target_fn)) = table.get(target).and_then(|it| it.ir.as_ref()) else {
                continue;
            };
            if args.len() != target_fn.arg_count {
                eligible.remove(target);
                continue;
            }
            *call_counts.entry(target.clone()).or_default() += 1;
            let entry = param_states
                .entry(target.clone())
                .or_insert_with(|| vec![Lattice::Bottom; target_fn.arg_count]);
            // Track simple intra-block constant local assignments right before this call.
            let mut blk_consts: HashMap<u32, ConstVal> = HashMap::new();
            for stmt in &block.stmts {
                if let IrStmt::Assign { place, rvalue } = stmt {
                    if place.projections.is_empty() {
                        if let Some(v) =
                            eval_rvalue_simple(rvalue, &ir_fn.locals, &blk_consts, types)
                        {
                            blk_consts.insert(place.local, v);
                        } else {
                            blk_consts.remove(&place.local);
                        }
                    } else {
                        blk_consts.remove(&place.local);
                    }
                }
            }
            for (i, arg) in args.iter().enumerate() {
                let arg_lat = match arg {
                    IrOperand::Const(c) => eval_const_simple(c, types)
                        .map_or(Lattice::Top, Lattice::Known),
                    IrOperand::Copy(p) | IrOperand::Move(p) if p.projections.is_empty() => {
                        blk_consts.get(&p.local).cloned().map_or(Lattice::Top, Lattice::Known)
                    }
                    _ => Lattice::Top,
                };
                entry[i] = entry[i].join(&arg_lat);
            }
        }
    }

    param_states.retain(|name, vals| {
        eligible.contains(name)
            && call_counts.get(name).copied().unwrap_or(0) > 0
            && vals.iter().any(|v| matches!(v, Lattice::Known(_)))
    });
    param_states
}

fn disqualify_fn_ptrs_const(c: &IrConst, eligible: &mut HashSet<JsName>) {
    match c {
        IrConst::FnPtr(f) | IrConst::ClosureOnceFnPtr(f) => {
            eligible.remove(f);
        }
        IrConst::RawAlloc { relocs, .. } => disqualify_fn_ptrs_relocs(relocs, eligible),
        _ => {}
    }
}

fn disqualify_fn_ptrs_relocs(relocs: &[IrReloc], eligible: &mut HashSet<JsName>) {
    for r in relocs {
        match &r.target {
            IrRelocTarget::Fn(f) | IrRelocTarget::ClosureOnceFn(f) => {
                eligible.remove(f);
            }
            IrRelocTarget::Alloc { relocs: sub, .. } => disqualify_fn_ptrs_relocs(sub, eligible),
            _ => {}
        }
    }
}

fn disqualify_fn_ptrs_op(op: &IrOperand, eligible: &mut HashSet<JsName>) {
    if let IrOperand::Const(c) = op {
        disqualify_fn_ptrs_const(c, eligible);
    }
}

fn disqualify_fn_ptrs_rvalue(rv: &IrRvalue, eligible: &mut HashSet<JsName>) {
    match rv {
        IrRvalue::Use(op)
        | IrRvalue::UnaryOp { operand: op, .. }
        | IrRvalue::Repeat { operand: op, .. } => disqualify_fn_ptrs_op(op, eligible),
        IrRvalue::BinaryOp { lhs, rhs, .. } => {
            disqualify_fn_ptrs_op(lhs, eligible);
            disqualify_fn_ptrs_op(rhs, eligible);
        }
        IrRvalue::Aggregate { operands, .. } => {
            for op in operands {
                disqualify_fn_ptrs_op(op, eligible);
            }
        }
        IrRvalue::Cast { kind, operand, .. } => {
            disqualify_fn_ptrs_op(operand, eligible);
            match kind {
                IrCastKind::ReifyFnPointer(f) | IrCastKind::ClosureFnPointer(f) => {
                    eligible.remove(f);
                }
                _ => {}
            }
        }
        _ => {}
    }
}

/// Constant return summary for pure functions that return a constant scalar/newtype value
/// regardless of their arguments (e.g. `box_shape_used() -> bool` or `capabilities(&self) -> TableCapabilities`).
#[derive(Clone, Debug)]
pub(super) struct ConstReturn {
    pub(super) val: ConstVal,
    /// When `Some`, the entire call (with 0 args) can be replaced by assigning this `IrConst`.
    pub(super) zero_arg_const: Option<IrConst>,
}

pub(super) fn find_const_returns(
    table: &BTreeMap<JsName, LinkItem>,
    types: &TypeTable,
    reachable: &[JsName],
) -> HashMap<JsName, ConstReturn> {
    let mut out = HashMap::new();
    for name in reachable {
        let Some(item) = table.get(name) else { continue };
        if item.kind != ItemKind::Fn {
            continue;
        }
        let Some(IrItem::Fn(ir_fn)) = &item.ir else { continue };
        if ir_fn.blocks.is_empty() {
            continue;
        }
        if let Some(ret) = eval_pure_const_return(ir_fn, types) {
            out.insert(name.clone(), ret);
        }
    }
    out
}

/// Evaluates a pure, loop-free function `callee` on concrete argument values (up to `depth` nested
/// pure calls, e.g. `EventEnum::bit` -> `EventEnum::event_id` -> `self as u16`).
pub(super) fn eval_pure_call(
    callee: &JsName,
    arg_vals: &[Option<ConstVal>],
    table: &BTreeMap<JsName, LinkItem>,
    types: &TypeTable,
    depth: usize,
) -> Option<ConstVal> {
    let item = table.get(callee)?;
    if item.kind != ItemKind::Fn {
        return None;
    }
    let Some(IrItem::Fn(ir_fn)) = &item.ir else { return None };
    if ir_fn.blocks.is_empty() || arg_vals.len() != ir_fn.arg_count {
        return None;
    }
    let mut env: HashMap<u32, ConstVal> = HashMap::new();
    for (i, v) in arg_vals.iter().enumerate() {
        if let Some(val) = v {
            env.insert((i + 1) as u32, val.clone());
        }
    }
    let mut bb = 0usize;
    let mut steps = 0usize;
    while steps < 32 {
        steps += 1;
        let block = ir_fn.blocks.get(bb)?;
        for stmt in &block.stmts {
            match stmt {
                IrStmt::Loc(_) => {}
                IrStmt::Assign { place, rvalue } if place.projections.is_empty() => {
                    let val = eval_rvalue_simple(rvalue, &ir_fn.locals, &env, types)?;
                    env.insert(place.local, val);
                }
                _ => return None,
            }
        }
        match &block.term {
            IrTerm::Goto(next) => bb = *next as usize,
            IrTerm::Return => return env.get(&0).cloned(),
            IrTerm::Call {
                callee: IrCallee::Direct(sub),
                args,
                dest,
                target: Some(next),
                ..
            } if depth > 0 && dest.projections.is_empty() => {
                let mut sub_args = Vec::with_capacity(args.len());
                for a in args {
                    let v = match a {
                        IrOperand::Const(c) => eval_const_simple(c, types),
                        IrOperand::Copy(p) | IrOperand::Move(p) if p.projections.is_empty() => {
                            env.get(&p.local).cloned()
                        }
                        _ => None,
                    };
                    sub_args.push(v);
                }
                let ret = eval_pure_call(sub, &sub_args, table, types, depth - 1)?;
                env.insert(dest.local, ret);
                bb = *next as usize;
            }
            _ => return None,
        }
    }
    None
}

fn eval_pure_const_return(ir_fn: &IrFn, types: &TypeTable) -> Option<ConstReturn> {
    let mut env: HashMap<u32, ConstVal> = HashMap::new();
    let mut bb = 0usize;
    let mut steps = 0usize;
    while steps < 32 {
        steps += 1;
        let block = ir_fn.blocks.get(bb)?;
        for stmt in &block.stmts {
            match stmt {
                IrStmt::Loc(_) => {}
                IrStmt::Assign { place, rvalue } if place.projections.is_empty() => {
                    let val = eval_rvalue_simple(rvalue, &ir_fn.locals, &env, types)?;
                    env.insert(place.local, val);
                }
                _ => return None,
            }
        }
        match &block.term {
            IrTerm::Goto(next) => bb = *next as usize,
            IrTerm::Return => {
                let val = env.get(&0)?.clone();
                let is_scalar_bool = ir_fn
                    .locals
                    .first()
                    .and_then(|l| types.get(l.ty))
                    .is_some_and(|i| matches!(i.kind, TypeKind::Scalar(ScalarKind::Bool)));
                let zero_arg_const = if ir_fn.arg_count == 0 && is_scalar_bool {
                    match &val {
                        ConstVal::Bool(b) => Some(IrConst::Bool(*b)),
                        _ => None,
                    }
                } else {
                    None
                };
                return Some(ConstReturn { val, zero_arg_const });
            }
            _ => return None,
        }
    }
    None
}
