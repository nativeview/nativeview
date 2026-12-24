//! CFG reachability, dead alias pruning, unsupported-IR checks, and exact reference extraction.

use std::collections::{BTreeSet, HashMap, HashSet, VecDeque};

use crate::ir::body::*;
use crate::item::JsName;

use super::super::SHIM_NAMESPACE;

pub(super) fn reachable_blocks(blocks: &[IrBlock]) -> Vec<bool> {
    let n = blocks.len();
    let mut seen = vec![false; n];
    if n == 0 {
        return seen;
    }
    let mut queue = VecDeque::new();
    seen[0] = true;
    queue.push_back(0usize);
    let visit = |t: u32, seen: &mut [bool], q: &mut VecDeque<usize>| {
        let idx = t as usize;
        if idx < n && !seen[idx] {
            seen[idx] = true;
            q.push_back(idx);
        }
    };
    while let Some(idx) = queue.pop_front() {
        match &blocks[idx].term {
            IrTerm::Goto(t) | IrTerm::Drop { target: t, .. } | IrTerm::Assert { target: t, .. } => {
                visit(*t, &mut seen, &mut queue);
            }
            IrTerm::Call { target: Some(t), .. } => visit(*t, &mut seen, &mut queue),
            IrTerm::SwitchInt { targets, otherwise, .. } => {
                for &(_, t) in targets {
                    visit(t, &mut seen, &mut queue);
                }
                visit(*otherwise, &mut seen, &mut queue);
            }
            IrTerm::Return | IrTerm::Unreachable | IrTerm::Call { target: None, .. } => {}
        }
    }
    seen
}

pub(super) fn prune_unused_static_aliases(ir_fn: &mut IrFn, bool_statics: &HashMap<JsName, bool>) {
    if bool_statics.is_empty() {
        return;
    }
    let live = reachable_blocks(&ir_fn.blocks);
    for _ in 0..4 {
        let mut read_locals: HashSet<u32> = HashSet::new();
        for (bb, block) in ir_fn.blocks.iter().enumerate() {
            if !live[bb] {
                continue;
            }
            for stmt in &block.stmts {
                match stmt {
                    IrStmt::Assign { place, rvalue } => {
                        if !place.projections.is_empty() {
                            read_locals.insert(place.local);
                        }
                        collect_rvalue_locals(rvalue, &mut read_locals);
                    }
                    IrStmt::SetDiscriminant { place, .. } => {
                        read_locals.insert(place.local);
                    }
                    IrStmt::CopyNonOverlapping { src, dst, count, .. } => {
                        collect_op_locals(src, &mut read_locals);
                        collect_op_locals(dst, &mut read_locals);
                        collect_op_locals(count, &mut read_locals);
                    }
                    IrStmt::Loc(_) => {}
                }
            }
            match &block.term {
                IrTerm::SwitchInt { discr, .. } | IrTerm::Assert { cond: discr, .. } => {
                    collect_op_locals(discr, &mut read_locals);
                }
                IrTerm::Drop { place, .. } => {
                    read_locals.insert(place.local);
                }
                IrTerm::Call { callee, args, dest, .. } => {
                    if !dest.projections.is_empty() {
                        read_locals.insert(dest.local);
                    }
                    if let IrCallee::Indirect(op) = callee {
                        collect_op_locals(op, &mut read_locals);
                    }
                    for a in args {
                        collect_op_locals(a, &mut read_locals);
                    }
                }
                IrTerm::Return => {
                    read_locals.insert(0);
                }
                IrTerm::Goto(_) | IrTerm::Unreachable => {}
            }
        }
        let mut dropped_any = false;
        for (bb, block) in ir_fn.blocks.iter_mut().enumerate() {
            if !live[bb] {
                continue;
            }
            let before = block.stmts.len();
            block.stmts.retain(|stmt| {
                let IrStmt::Assign { place, rvalue } = stmt else { return true };
                if !place.projections.is_empty() || read_locals.contains(&place.local) {
                    return true;
                }
                !matches!(
                    rvalue,
                    IrRvalue::Use(IrOperand::Const(IrConst::StaticRef { .. }))
                        | IrRvalue::Use(IrOperand::Copy(_) | IrOperand::Move(_))
                        | IrRvalue::CopyForDeref(_)
                        | IrRvalue::Ref { .. }
                        | IrRvalue::RawPtr { .. }
                        | IrRvalue::Reborrow { .. }
                        | IrRvalue::Cast {
                            kind: IrCastKind::PtrToPtr
                                | IrCastKind::MutToConstPointer
                                | IrCastKind::Transmute,
                            ..
                        }
                )
            });
            if block.stmts.len() != before {
                dropped_any = true;
            }
        }
        if !dropped_any {
            break;
        }
    }
}

fn collect_op_locals(op: &IrOperand, out: &mut HashSet<u32>) {
    if let IrOperand::Copy(p) | IrOperand::Move(p) = op {
        out.insert(p.local);
        for elem in &p.projections {
            if let IrPlaceElem::Index { local } = elem {
                out.insert(*local);
            }
        }
    }
}

fn collect_rvalue_locals(rv: &IrRvalue, out: &mut HashSet<u32>) {
    match rv {
        IrRvalue::Use(op)
        | IrRvalue::UnaryOp { operand: op, .. }
        | IrRvalue::Cast { operand: op, .. }
        | IrRvalue::Repeat { operand: op, .. } => collect_op_locals(op, out),
        IrRvalue::CopyForDeref(p)
        | IrRvalue::Ref { place: p, .. }
        | IrRvalue::RawPtr { place: p, .. }
        | IrRvalue::Reborrow { place: p }
        | IrRvalue::Discriminant { place: p, .. } => {
            out.insert(p.local);
        }
        IrRvalue::BinaryOp { lhs, rhs, .. } => {
            collect_op_locals(lhs, out);
            collect_op_locals(rhs, out);
        }
        IrRvalue::Aggregate { operands, .. } => {
            for op in operands {
                collect_op_locals(op, out);
            }
        }
        IrRvalue::Unsupported(_) => {}
    }
}

pub(super) fn ir_has_unsupported_live(ir_fn: &IrFn) -> bool {
    let live = reachable_blocks(&ir_fn.blocks);
    let op_bad = |op: &IrOperand| matches!(op, IrOperand::Const(IrConst::Unsupported(_)));
    for (bb, block) in ir_fn.blocks.iter().enumerate() {
        if !live[bb] {
            continue;
        }
        for stmt in &block.stmts {
            match stmt {
                IrStmt::Assign { rvalue, .. } => match rvalue {
                    IrRvalue::Unsupported(_) => return true,
                    IrRvalue::Cast { kind: IrCastKind::Unsupported(_), .. } => return true,
                    IrRvalue::Use(op)
                    | IrRvalue::UnaryOp { operand: op, .. }
                    | IrRvalue::Cast { operand: op, .. }
                    | IrRvalue::Repeat { operand: op, .. }
                        if op_bad(op) =>
                    {
                        return true;
                    }
                    IrRvalue::BinaryOp { lhs, rhs, .. } if op_bad(lhs) || op_bad(rhs) => {
                        return true;
                    }
                    IrRvalue::Aggregate { operands, .. } if operands.iter().any(op_bad) => {
                        return true;
                    }
                    _ => {}
                },
                IrStmt::CopyNonOverlapping { src, dst, count, .. }
                    if op_bad(src) || op_bad(dst) || op_bad(count) =>
                {
                    return true;
                }
                _ => {}
            }
        }
        match &block.term {
            IrTerm::Call { callee: IrCallee::Unsupported(_), .. } => return true,
            IrTerm::Call { callee, args, .. } => {
                if let IrCallee::Indirect(op) = callee
                    && op_bad(op)
                {
                    return true;
                }
                if args.iter().any(op_bad) {
                    return true;
                }
            }
            IrTerm::SwitchInt { discr, .. } | IrTerm::Assert { cond: discr, .. }
                if op_bad(discr) =>
            {
                return true;
            }
            _ => {}
        }
    }
    false
}

pub(super) fn collect_ir_fn_refs(
    ir_fn: &IrFn,
    own_name: &JsName,
    has_rt_import: bool,
) -> BTreeSet<JsName> {
    let mut refs = BTreeSet::new();
    if has_rt_import {
        refs.insert(JsName::new(SHIM_NAMESPACE.to_owned()));
    }
    let live = reachable_blocks(&ir_fn.blocks);
    let add_const = |c: &IrConst, refs: &mut BTreeSet<JsName>| collect_const_refs(c, refs);
    let add_op = |op: &IrOperand, refs: &mut BTreeSet<JsName>| {
        if let IrOperand::Const(c) = op {
            add_const(c, refs);
        }
    };
    for (bb, block) in ir_fn.blocks.iter().enumerate() {
        if !live[bb] {
            continue;
        }
        for stmt in &block.stmts {
            match stmt {
                IrStmt::Assign { rvalue, .. } => match rvalue {
                    IrRvalue::Use(op)
                    | IrRvalue::UnaryOp { operand: op, .. }
                    | IrRvalue::Repeat { operand: op, .. } => add_op(op, &mut refs),
                    IrRvalue::BinaryOp { lhs, rhs, .. } => {
                        add_op(lhs, &mut refs);
                        add_op(rhs, &mut refs);
                    }
                    IrRvalue::Aggregate { operands, .. } => {
                        for op in operands {
                            add_op(op, &mut refs);
                        }
                    }
                    IrRvalue::Cast { kind, operand, .. } => {
                        add_op(operand, &mut refs);
                        match kind {
                            IrCastKind::Unsize { vtable: Some(v) }
                            | IrCastKind::ReifyFnPointer(v)
                            | IrCastKind::ClosureFnPointer(v) => {
                                refs.insert(v.clone());
                            }
                            _ => {}
                        }
                    }
                    _ => {}
                },
                IrStmt::CopyNonOverlapping { src, dst, count, .. } => {
                    add_op(src, &mut refs);
                    add_op(dst, &mut refs);
                    add_op(count, &mut refs);
                }
                _ => {}
            }
        }
        match &block.term {
            IrTerm::Drop { drop_fn: Some(f), .. } => {
                refs.insert(f.clone());
            }
            IrTerm::Call { callee, args, .. } => {
                match callee {
                    IrCallee::Direct(f) => {
                        refs.insert(f.clone());
                    }
                    IrCallee::Indirect(op) => add_op(op, &mut refs),
                    _ => {}
                }
                for a in args {
                    add_op(a, &mut refs);
                }
            }
            IrTerm::SwitchInt { discr, .. } | IrTerm::Assert { cond: discr, .. } => {
                add_op(discr, &mut refs);
            }
            _ => {}
        }
    }
    refs.remove(own_name);
    refs
}

fn collect_const_refs(c: &IrConst, refs: &mut BTreeSet<JsName>) {
    match c {
        IrConst::FnPtr(n) | IrConst::ClosureOnceFnPtr(n) | IrConst::StaticRef { name: n, .. } => {
            refs.insert(n.clone());
        }
        IrConst::RawAlloc { relocs, .. } => collect_reloc_refs(relocs, refs),
        _ => {}
    }
}

fn collect_reloc_refs(relocs: &[IrReloc], refs: &mut BTreeSet<JsName>) {
    for r in relocs {
        match &r.target {
            IrRelocTarget::Static(n) | IrRelocTarget::Fn(n) | IrRelocTarget::ClosureOnceFn(n) => {
                refs.insert(n.clone());
            }
            IrRelocTarget::Alloc { relocs: sub, .. } => collect_reloc_refs(sub, refs),
        }
    }
}
