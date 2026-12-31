//! The linear stack frame of a function: whether it has one, and what a loop gives back of it.
//!
//! The prologue takes a slot for every local that lives in linear memory. A block may take more: a
//! callee returns an aggregate on top of the frame that called it, and a value may be put together in
//! a temporary. By the end of the block it has been copied to where it belongs, since what lives on is
//! a local. For a block that runs once it is soon enough that the epilogue takes it all back. One
//! that repeats does so itself, down to [`TOP`], or a loop would use up the stack.

use std::collections::HashMap;

use rustc_data_structures::graph::scc::Sccs;
use rustc_data_structures::graph::{DirectedGraph, Successors, depth_first_search};

use nativeview_structurizer::{Flow, Scrut};

use super::super::LowerCx;
use super::super::mem::is_linear_aggregate;
use super::{IrFlow, IrScrutinee, place_ty};
use crate::ir::body::*;
use crate::jsast::{self, Expr, Stmt};

/// The variable that holds the stack pointer as the prologue left it, declared if a block uses it.
pub(in crate::lower) const TOP: &str = "$fp";

/// The control flow between the blocks of a function.
struct Blocks<'a>(&'a [IrBlock]);

impl DirectedGraph for Blocks<'_> {
    type Node = usize;

    fn num_nodes(&self) -> usize {
        self.0.len()
    }
}

impl Successors for Blocks<'_> {
    fn successors(&self, node: usize) -> impl Iterator<Item = usize> {
        self.0[node].term.successors().map(|to| to as usize).filter(|to| *to < self.0.len())
    }
}

/// Whether each block can run at all.
pub(crate) fn reachable_blocks(blocks: &[IrBlock]) -> Vec<bool> {
    let mut seen = vec![false; blocks.len()];
    if !blocks.is_empty() {
        for idx in depth_first_search(Blocks(blocks), 0) {
            seen[idx] = true;
        }
    }
    seen
}

/// Whether each block can run more than once in one call of the function.
pub(in crate::lower) fn repeated_blocks(blocks: &[IrBlock]) -> Vec<bool> {
    let graph = Blocks(blocks);
    let cycles = Sccs::<usize, usize>::new(&graph);
    let mut sizes = vec![0_usize; cycles.num_sccs()];
    for idx in 0..blocks.len() {
        sizes[cycles.scc(idx)] += 1;
    }
    let repeats = |idx| sizes[cycles.scc(idx)] > 1 || graph.successors(idx).any(|to| to == idx);
    (0..blocks.len()).map(repeats).collect()
}

/// Whether `block`, lowered to `stmts`, takes linear stack beyond the slots of the prologue.
pub(super) fn takes_stack(cx: &LowerCx<'_>, block: &IrBlock, stmts: &[Stmt]) -> bool {
    returns_on_stack(cx, &block.term) || stmts.iter().any(stmt_calls_sp_alloc)
}

/// Whether `term` calls a function that returns an aggregate in linear memory.
fn returns_on_stack(cx: &LowerCx<'_>, term: &IrTerm) -> bool {
    let IrTerm::Call { callee, dest, .. } = term else { return false };
    (callee.function().is_some()
        || matches!(callee, IrCallee::Indirect(_) | IrCallee::Virtual { .. }))
        && is_linear_aggregate(cx.types, cx.byte_set, place_ty(cx, dest))
}

/// Whether the function takes linear stack that it has to give back when it returns. The slot of an
/// aggregate it returns is not its own: that one belongs to the caller.
pub(super) fn has_frame(
    cx: &LowerCx<'_>,
    reachable: &[bool],
    region: &IrFlow,
    reads: &HashMap<String, usize>,
    total_writes: &HashMap<String, usize>,
) -> bool {
    let mut live = cx.ir_fn.blocks.iter().zip(reachable).filter(|(_, live)| **live);
    if live.any(|(block, _)| returns_on_stack(cx, &block.term)) || flow_calls_sp_alloc(region) {
        return true;
    }
    let ret_is_lin_agg = cx
        .ir_fn
        .locals
        .first()
        .is_some_and(|ret| is_linear_aggregate(cx.types, cx.byte_set, ret.ty));
    for (idx, local) in cx.ir_fn.locals.iter().enumerate() {
        let idx = idx as u32;
        if !cx.is_linear_local(idx) {
            continue;
        }
        if idx == 0 && ret_is_lin_agg {
            continue;
        }
        if reads.get(&local.name).copied().unwrap_or(0) > 0
            || total_writes.get(&local.name).copied().unwrap_or(0) > 0
        {
            return true;
        }
    }
    false
}

fn flow_calls_sp_alloc(region: &IrFlow) -> bool {
    match region {
        Flow::Seq(children) => children.iter().any(flow_calls_sp_alloc),
        Flow::Block(stmts) => stmts.iter().any(stmt_calls_sp_alloc),
        Flow::LetTmp { value, .. } => expr_calls_sp_alloc(&value.value),
        Flow::If { scrut, then_, else_, .. } => {
            scrut_calls_sp_alloc(scrut) || flow_calls_sp_alloc(then_) || flow_calls_sp_alloc(else_)
        }
        Flow::Switch { scrut, arms, default, .. } => {
            scrut_calls_sp_alloc(scrut)
                || arms.iter().any(|(_, b)| flow_calls_sp_alloc(b))
                || flow_calls_sp_alloc(default)
        }
        Flow::Labeled { body, .. } | Flow::Loop { body, .. } => flow_calls_sp_alloc(body),
        Flow::Dispatch { cases, .. } => cases.iter().any(|(_, b)| flow_calls_sp_alloc(b)),
        Flow::SetSel(..)
        | Flow::Break(_)
        | Flow::Continue(_)
        | Flow::Return
        | Flow::Unreachable
        | Flow::Throw => false,
    }
}

fn scrut_calls_sp_alloc(scrut: &Scrut<IrScrutinee>) -> bool {
    matches!(scrut, Scrut::Payload(s) if expr_calls_sp_alloc(&s.value))
}

fn stmt_calls_sp_alloc(stmt: &Stmt) -> bool {
    match stmt {
        Stmt::Expr(e) | Stmt::Throw(e) | Stmt::Const(_, e) => expr_calls_sp_alloc(e),
        Stmt::Let(_, Some(e)) | Stmt::Return(Some(e)) => expr_calls_sp_alloc(e),
        Stmt::Lets(decls) => decls.iter().any(|(_, e)| e.as_ref().is_some_and(expr_calls_sp_alloc)),
        Stmt::If(test, then_, els) => {
            expr_calls_sp_alloc(test)
                || then_.iter().any(stmt_calls_sp_alloc)
                || els.as_ref().is_some_and(|e| e.iter().any(stmt_calls_sp_alloc))
        }
        Stmt::Switch(disc, cases) => {
            expr_calls_sp_alloc(disc)
                || cases.iter().any(|c| {
                    c.tests.iter().any(expr_calls_sp_alloc) || c.body.iter().any(stmt_calls_sp_alloc)
                })
        }
        Stmt::Labeled(_, inner) => stmt_calls_sp_alloc(inner),
        Stmt::LoopForever(_, body) | Stmt::Block(body) | Stmt::FunctionDecl { body, .. } => {
            body.iter().any(stmt_calls_sp_alloc)
        }
        Stmt::While(test, body) => expr_calls_sp_alloc(test) || body.iter().any(stmt_calls_sp_alloc),
        _ => false,
    }
}

fn expr_calls_sp_alloc(expr: &Expr) -> bool {
    match expr {
        Expr::Call(callee, args) => {
            let is_sp = matches!(
                &**callee,
                Expr::Member(obj, method)
                    if matches!(&**obj, Expr::Ident(n) if n == "__rt")
                        && method == "sp_alloc"
            );
            is_sp || expr_calls_sp_alloc(callee) || args.iter().any(expr_calls_sp_alloc)
        }
        Expr::New(callee, args) => {
            expr_calls_sp_alloc(callee) || args.iter().any(expr_calls_sp_alloc)
        }
        Expr::Member(obj, _) | Expr::Unary(_, obj) => expr_calls_sp_alloc(obj),
        Expr::Index(a, b) | Expr::Binary(_, a, b) | Expr::Assign(a, b) => {
            expr_calls_sp_alloc(a) || expr_calls_sp_alloc(b)
        }
        Expr::Cond(a, b, c) => {
            expr_calls_sp_alloc(a) || expr_calls_sp_alloc(b) || expr_calls_sp_alloc(c)
        }
        Expr::Object(entries) => entries.iter().any(|(_, v)| expr_calls_sp_alloc(v)),
        Expr::Array(items) | Expr::Seq(items) => items.iter().any(expr_calls_sp_alloc),
        Expr::Arrow(_, jsast::ArrowBody::Expr(b)) => expr_calls_sp_alloc(b),
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn blocks(terms: Vec<IrTerm>) -> Vec<IrBlock> {
        terms.into_iter().map(|term| IrBlock { stmts: Vec::new(), term }).collect()
    }

    fn branch(targets: &[u32], otherwise: u32) -> IrTerm {
        IrTerm::SwitchInt {
            discr: IrOperand::Const(IrConst::Int { bits: 32, signed: false, value: 0 }),
            discr_ty: crate::ir::TypeId(1),
            targets: targets.iter().map(|to| (u128::from(*to), *to)).collect(),
            otherwise,
        }
    }

    #[test]
    fn a_block_repeats_if_a_path_leads_back_to_it() {
        // 0 -> 1 -> 2 -> {1, 3}, 3 -> 3 or 4, 4 -> return, 5 unreachable, 6 <-> 7 unreachable
        let flow = blocks(vec![
            IrTerm::Goto(1),
            IrTerm::Goto(2),
            branch(&[1], 3),
            branch(&[3], 4),
            IrTerm::Return,
            IrTerm::Goto(4),
            IrTerm::Goto(7),
            IrTerm::Goto(6),
        ]);
        assert_eq!(repeated_blocks(&flow), [false, true, true, true, false, false, true, true]);
        assert_eq!(reachable_blocks(&flow), [true, true, true, true, true, false, false, false]);

        // Two ways into one cycle, and a target the function does not have.
        let flow = blocks(vec![branch(&[1], 2), IrTerm::Goto(2), branch(&[1], 9)]);
        assert_eq!(repeated_blocks(&flow), [false, true, true]);
        assert_eq!(repeated_blocks(&[]), [false; 0]);
        assert_eq!(reachable_blocks(&[]), [false; 0]);
    }
}
