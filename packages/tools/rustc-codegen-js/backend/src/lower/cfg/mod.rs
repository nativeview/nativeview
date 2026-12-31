//! Structured control-flow lowering and shared expression-queue simplification for the link-time
//! hybrid lowerer.

use std::cell::LazyCell;
use std::collections::{HashMap, HashSet};

use nativeview_structurizer::{Block, BlockId, Cfg, Flow, Options as StructureOptions, Term};

use crate::body::queue::{IrQueueConfig, ScrutExpr, analyze_flow_uses, run_ir};
use crate::ir::body::*;
use crate::ir::types::{Int, ScalarKind};
use crate::ir::TypeId;
use crate::jsast::{self, BinOp, Expr, Stmt};
use crate::opts::Structure;

use super::operand::{elem_type, lower_operand, peel_scalar_kind, ptr_pointee};
use super::place::{addr_of_place, read_place};
use super::{LowerCx, call, lower_block_stmts};

pub(in crate::lower) mod emit;
pub(in crate::lower) mod frame;

pub(super) use frame::TOP;
pub(crate) use frame::reachable_blocks;

/// A branching scrutinee in the hybrid lowerer's CFG.
pub(crate) struct IrScrutinee {
    pub(crate) value: Expr,
    pub(crate) scalar: Option<ScalarKind>,
}

impl ScrutExpr for IrScrutinee {
    fn expr(&self) -> &Expr {
        &self.value
    }

    fn expr_mut(&mut self) -> &mut Expr {
        &mut self.value
    }
}

/// A structured region tree for a hybrid-lowered function body.
pub(super) type IrFlow = Flow<Vec<Stmt>, IrScrutinee>;

/// Lowers `cx.ir_fn`'s basic blocks into structured JS statements, returning `(body, struct_temps,
/// has_sp_frame)`.
pub(super) fn lower_body(cx: &LowerCx<'_>) -> (Vec<Stmt>, Vec<String>, bool) {
    let n_blocks = cx.ir_fn.blocks.len();
    if n_blocks == 0 {
        return (Vec::new(), Vec::new(), false);
    }

    let reachable = reachable_blocks(&cx.ir_fn.blocks);
    let cfg = build_cfg(cx, &reachable);
    let opts = crate::opts::get();
    let force_dispatch = matches!(opts.structure, Structure::Trampoline);
    let structure_opts = StructureOptions { force_dispatch, ..StructureOptions::default() };

    let structured = match nativeview_structurizer::structure(cfg, &structure_opts) {
        Ok(s) => s,
        Err(_) => {
            let fallback_cfg = build_cfg(cx, &reachable);
            let fallback_opts =
                StructureOptions { force_dispatch: true, ..StructureOptions::default() };
            nativeview_structurizer::structure(fallback_cfg, &fallback_opts)
                .expect("dispatch fallback cannot fail on valid CFG")
        }
    };

    let mut region = structured.region;
    let (reads, bare_assigns, total_writes) = analyze_flow_uses(&region);
    let has_sp_frame = frame::has_frame(cx, &reachable, &region, &reads, &total_writes);
    let (free_locals, free_ret) = emit::promoted_stack_locals(cx, &total_writes);

    if opts.queue {
        let config = build_queue_config(
            cx,
            has_sp_frame,
            &free_locals,
            free_ret,
            &reads,
            &bare_assigns,
            &total_writes,
        );
        region = run_ir(config, region);
    }

    let (mut body, struct_temps) = emit::emit_flow(cx, has_sp_frame, free_locals, free_ret, region);
    let mut local_names: HashSet<String> = cx
        .ir_fn
        .locals
        .iter()
        .filter(|l| !l.is_param)
        .map(|l| l.name.clone())
        .collect();
    local_names.extend(cx.temps.borrow().iter().cloned());
    local_names.extend(struct_temps.iter().cloned());
    jsast::simplify_body(&mut body, &local_names, opts.source_map);
    if let Some(last) = body.iter().rposition(|stmt| !matches!(stmt, Stmt::Loc(_)))
        && matches!(body[last], Stmt::Return(None))
    {
        body.truncate(last);
    }
    (body, struct_temps, has_sp_frame)
}

fn build_cfg(cx: &LowerCx<'_>, reachable: &[bool]) -> Cfg<Vec<Stmt>, IrScrutinee> {
    let n = cx.ir_fn.blocks.len();
    let repeats = LazyCell::new(|| frame::repeated_blocks(&cx.ir_fn.blocks));
    let mut blocks = Vec::with_capacity(n);
    for (idx, block) in cx.ir_fn.blocks.iter().enumerate() {
        if !reachable[idx] {
            blocks.push(Block { stmts: Vec::new(), term: Term::Unreachable, unwind: None });
            continue;
        }
        let mut stmts = lower_block_stmts(cx, block);
        let term = lower_term_into(cx, &block.term, n, &mut stmts);
        if frame::takes_stack(cx, block, &stmts) && repeats[idx] {
            stmts.push(jsast::expr_stmt(jsast::rt_call("sp_restore", vec![jsast::id(TOP)])));
        }
        blocks.push(Block { stmts, term, unwind: None });
    }
    Cfg { blocks, entry: BlockId(0) }
}

fn lower_term_into(
    cx: &LowerCx<'_>,
    term: &IrTerm,
    n_blocks: usize,
    stmts: &mut Vec<Stmt>,
) -> Term<IrScrutinee> {
    let goto = |target: u32| -> Term<IrScrutinee> {
        if (target as usize) < n_blocks { Term::Goto(BlockId(target)) } else { Term::Throw }
    };
    match term {
        IrTerm::Goto(target) => goto(*target),
        IrTerm::Return => Term::Return,
        IrTerm::Unreachable => Term::Unreachable,
        IrTerm::Drop { place, drop_fn, is_dyn, target, .. } => {
            if *is_dyn {
                let (mut pre, val) = read_place(cx, place);
                stmts.append(&mut pre);
                let (bind, recv) = cx.temp(val);
                stmts.push(bind);
                let slot = jsast::index(jsast::member(recv.clone(), "meta"), jsast::num(0));
                stmts.push(jsast::if_(
                    jsast::binary(BinOp::StrictNe, slot.clone(), jsast::null()),
                    vec![jsast::expr_stmt(jsast::call(
                        slot,
                        vec![jsast::member(recv, "ptr")],
                    ))],
                ));
            } else if let Some(drop_name) = drop_fn {
                let (mut pre, ptr) = addr_of_place(cx, place, false);
                stmts.append(&mut pre);
                stmts.push(jsast::expr_stmt(jsast::call(jsast::id(drop_name.as_str()), vec![ptr])));
            }
            goto(*target)
        }
        IrTerm::Call { callee, is_rust_call, args, dest, target, caller_loc } => {
            stmts.extend(call::lower_call(
                cx,
                callee,
                *is_rust_call,
                args,
                dest,
                target.is_none(),
                caller_loc.as_ref(),
            ));
            match target {
                Some(next) => goto(*next),
                None => Term::Unreachable,
            }
        }
        IrTerm::SwitchInt { discr, discr_ty, targets, otherwise } => {
            let (mut pre, val) = lower_operand(cx, discr);
            stmts.append(&mut pre);
            let scalar = peel_scalar_kind(cx.types, *discr_ty);
            let on = IrScrutinee { value: val, scalar };
            if matches!(scalar, Some(ScalarKind::Bool)) {
                let target_for = |wanted: u128| {
                    targets
                        .iter()
                        .find(|(v, _)| *v == wanted)
                        .map_or(*otherwise, |(_, bb)| *bb)
                };
                let t1 = target_for(1);
                let t0 = target_for(0);
                if (t1 as usize) < n_blocks && (t0 as usize) < n_blocks {
                    return Term::Cond { on, then_: BlockId(t1), else_: BlockId(t0) };
                }
                return Term::Throw;
            }
            let b = scalar.and_then(ScalarKind::int).map_or(0, Int::bias);
            let mut cases = Vec::with_capacity(targets.len());
            for &(v, target) in targets {
                if (target as usize) >= n_blocks {
                    return Term::Throw;
                }
                cases.push((v ^ b, BlockId(target)));
            }
            if (*otherwise as usize) >= n_blocks {
                return Term::Throw;
            }
            Term::Switch { on, cases, default: BlockId(*otherwise) }
        }
    }
}

pub(in crate::lower) fn place_ty(cx: &LowerCx<'_>, place: &IrPlace) -> TypeId {
    let mut cur = cx.local_info(place.local).ty;
    for elem in &place.projections {
        match elem {
            IrPlaceElem::Deref => cur = ptr_pointee(cx.types, cur).unwrap_or(cur),
            IrPlaceElem::Field { ty, .. }
            | IrPlaceElem::OpaqueCast { ty }
            | IrPlaceElem::Subslice { ty, .. } => cur = *ty,
            IrPlaceElem::Index { .. } | IrPlaceElem::ConstantIndex { .. } => {
                cur = elem_type(cx.types, cur).unwrap_or(cur);
            }
            IrPlaceElem::Downcast { .. } => {}
        }
    }
    cur
}

fn build_queue_config(
    cx: &LowerCx<'_>,
    has_sp_frame: bool,
    free_locals: &[String],
    free_ret: bool,
    reads: &HashMap<String, usize>,
    bare_assigns: &HashMap<String, usize>,
    total_writes: &HashMap<String, usize>,
) -> IrQueueConfig {
    let mut protected: HashSet<String> = HashSet::new();
    let mut declared: HashSet<String> = HashSet::new();
    let mut immutable: HashSet<String> = HashSet::new();
    protected.insert("$sp".to_owned());
    protected.insert(TOP.to_owned());
    protected.insert("$caller".to_owned());
    protected.extend(free_locals.iter().cloned());

    let unit_return = cx.ir_fn.locals.is_empty() || cx.is_zst(cx.ir_fn.locals[0].ty);
    let ret_name = cx.ir_fn.locals.first().map_or_else(|| "_0".to_owned(), |l| l.name.clone());
    let ret_linear = !cx.ir_fn.locals.is_empty() && cx.is_linear_local(0);
    let ret_boxed = !cx.ir_fn.locals.is_empty() && cx.is_js_boxed(0);

    for (idx, local) in cx.ir_fn.locals.iter().enumerate() {
        let idx = idx as u32;
        declared.insert(local.name.clone());
        let is_lin = cx.is_linear_local(idx);
        let is_box = cx.is_js_boxed(idx);
        let w = total_writes.get(&local.name).copied().unwrap_or(0);
        if is_lin || is_box || local.is_param || idx == 0 {
            protected.insert(local.name.clone());
        }
        if (local.is_param && !is_lin && !is_box && w == 0) || (is_lin && w == 0) {
            immutable.insert(local.name.clone());
        }
    }
    for temp in cx.temps.borrow().iter() {
        declared.insert(temp.clone());
    }

    let mut inlinable = HashSet::new();
    let mut dead = HashSet::new();
    for name in &declared {
        let r = reads.get(name).copied().unwrap_or(0);
        let ba = bare_assigns.get(name).copied().unwrap_or(0);
        let tw = total_writes.get(name).copied().unwrap_or(0);
        if !protected.contains(name) {
            if ba == 1 && tw == 1 && r == 1 {
                inlinable.insert(name.clone());
            } else if r == 0 {
                dead.insert(name.clone());
            }
        } else if name == &ret_name && unit_return && !ret_linear && !ret_boxed && r == 0 {
            dead.insert(name.clone());
        }
    }

    let ret_read = if ret_boxed {
        jsast::index(jsast::id(ret_name.clone()), jsast::num(0))
    } else {
        jsast::id(ret_name.clone())
    };

    IrQueueConfig {
        immutable,
        inlinable,
        dead,
        ret: ret_name,
        ret_read,
        ret_boxed,
        unit_return,
        rewrite_return: !has_sp_frame && !ret_linear && free_locals.is_empty() && !free_ret,
    }
}
