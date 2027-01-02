//! Link-time analysis of functions that can transitively promote object-model storage to linear
//! memory (`__rt.to_linear` / `__rt.lin_from_addr`), used to gate deterministic `__rt._free_locals`
//! reclamation without bloating non-promoting functions (`P1-1`, `P1-2`).

use std::collections::{BTreeMap, BTreeSet, HashSet};

use crate::ir::body::{
    IrCallee, IrCastKind, IrConst, IrItem, IrOperand, IrReloc, IrRelocTarget, IrRvalue, IrStmt,
    IrTerm,
};
use crate::item::{ItemKind, JsName, LinkItem};

/// Extracts `(slot_index, fn_name)` pairs from a vtable constant's JS array literal, matching both
/// bare function identifiers and arrow-wrapped dispatch shims (`P1-2`).
fn parse_vtable_slots(js: &str, refs: &BTreeSet<JsName>) -> Vec<(usize, JsName)> {
    let Some((_, rhs)) = js.split_once('=') else { return Vec::new() };
    let Some(start) = rhs.find('[') else { return Vec::new() };
    let Some(end) = super::inline::find_matching_delim(rhs, start, b'[', b']') else {
        return Vec::new();
    };
    let body = &rhs[start + 1..end];
    let b = body.as_bytes();
    let (mut out, mut i, mut elem_start, mut depth, mut slot) = (Vec::new(), 0, 0, 0usize, 0usize);
    let mut push = |tok: &str, s: usize| {
        crate::minify::for_each_ident_kind(tok, |_, ident, kind| {
            if kind == crate::minify::IdentKind::Code
                && let Some(r) = refs.iter().find(|r| r.as_str() == ident)
            {
                out.push((s, r.clone()));
            }
        });
    };
    while i < b.len() {
        match b[i] {
            b'"' | b'\'' | b'`' => {
                let q = b[i];
                i += 1;
                while i < b.len() {
                    if b[i] == b'\\' {
                        i += 2;
                    } else if b[i] == q {
                        i += 1;
                        break;
                    } else {
                        i += 1;
                    }
                }
            }
            b'(' | b'[' | b'{' => {
                depth += 1;
                i += 1;
            }
            b')' | b']' | b'}' => {
                depth = depth.saturating_sub(1);
                i += 1;
            }
            b',' if depth == 0 => {
                push(&body[elem_start..i], slot);
                slot += 1;
                i += 1;
                elem_start = i;
            }
            _ => i += 1,
        }
    }
    if elem_start < body.len() {
        push(&body[elem_start..], slot);
    }
    out
}

fn collect_reloc_fns(relocs: &[IrReloc], out: &mut BTreeSet<JsName>) {
    for reloc in relocs {
        match &reloc.target {
            IrRelocTarget::Fn(f) | IrRelocTarget::ClosureOnceFn(f) => {
                out.insert(f.clone());
            }
            IrRelocTarget::Alloc { relocs: nested, .. } => collect_reloc_fns(nested, out),
            _ => {}
        }
    }
}

fn collect_op_fns(op: &IrOperand, out: &mut BTreeSet<JsName>) {
    let IrOperand::Const(c) = op else { return };
    match c {
        IrConst::FnPtr(f) | IrConst::ClosureOnceFnPtr(f) => {
            out.insert(f.clone());
        }
        IrConst::RawAlloc { relocs, .. } => collect_reloc_fns(relocs, out),
        _ => {}
    }
}

/// Computes reachable items that can transitively run `__rt.to_linear` / `__rt.lin_from_addr` along
/// non-diverging calls, per-slot vtable dispatches, or address-taken indirect calls (including
/// function pointers stored inside inline `IrConst::RawAlloc` relocs).
pub(super) fn collect_can_promote(
    table: &BTreeMap<JsName, LinkItem>,
    reachable: &[JsName],
) -> BTreeSet<JsName> {
    let mut can: BTreeSet<JsName> = reachable
        .iter()
        .filter(|n| {
            table.get(*n).is_some_and(|it| {
                it.js.contains("__rt.to_linear") || it.js.contains("__rt.lin_from_addr")
            })
        })
        .cloned()
        .collect();
    if can.is_empty() {
        return can;
    }
    let mut fn_ptr_taken: BTreeSet<JsName> = BTreeSet::new();
    let mut vtable_slots: Vec<(usize, JsName)> = Vec::new();
    for name in reachable {
        let Some(it) = table.get(name) else { continue };
        match it.kind {
            ItemKind::Vtable => vtable_slots.extend(parse_vtable_slots(&it.js, &it.refs)),
            ItemKind::Static | ItemKind::Const => fn_ptr_taken.extend(it.refs.iter().cloned()),
            _ => {
                if let Some(IrItem::Fn(ir_fn)) = &it.ir {
                    for b in &ir_fn.blocks {
                        for s in &b.stmts {
                            if let IrStmt::Assign { rvalue, .. } = s {
                                match rvalue {
                                    IrRvalue::Cast {
                                        kind:
                                            IrCastKind::ReifyFnPointer(f)
                                            | IrCastKind::ClosureFnPointer(f),
                                        ..
                                    } => {
                                        fn_ptr_taken.insert(f.clone());
                                    }
                                    IrRvalue::Cast { operand: op, .. }
                                    | IrRvalue::Use(op)
                                    | IrRvalue::Repeat { operand: op, .. } => {
                                        collect_op_fns(op, &mut fn_ptr_taken);
                                    }
                                    IrRvalue::Aggregate { operands, .. } => {
                                        for op in operands {
                                            collect_op_fns(op, &mut fn_ptr_taken);
                                        }
                                    }
                                    _ => {}
                                }
                            }
                        }
                        if let IrTerm::Call { args, .. } = &b.term {
                            for op in args {
                                collect_op_fns(op, &mut fn_ptr_taken);
                            }
                        }
                    }
                }
            }
        }
    }
    loop {
        let prom_slots: HashSet<usize> = vtable_slots
            .iter()
            .filter(|(_, f)| can.contains(f))
            .map(|(s, _)| *s)
            .collect();
        let ind = fn_ptr_taken.iter().any(|f| can.contains(f));
        let mut grew = false;
        for name in reachable {
            if can.contains(name) {
                continue;
            }
            let Some(it) = table.get(name) else { continue };
            let reaches = match &it.ir {
                Some(IrItem::Fn(ir_fn)) => ir_fn.blocks.iter().any(|b| match &b.term {
                    IrTerm::Call { callee, target: Some(_), .. } => {
                        callee.function().is_some_and(|f| can.contains(f))
                            || matches!(callee, IrCallee::Virtual { slot } if prom_slots.contains(slot))
                            || matches!(callee, IrCallee::Indirect(_) if ind)
                    }
                    IrTerm::Drop { drop_fn, is_dyn, .. } => {
                        drop_fn.as_ref().is_some_and(|f| can.contains(f))
                            || (*is_dyn && prom_slots.contains(&0))
                    }
                    _ => false,
                }),
                None => it.refs.iter().any(|r| can.contains(r)),
                _ => false,
            };
            if reaches {
                can.insert(name.clone());
                grew = true;
            }
        }
        if !grew {
            break;
        }
    }
    can
}
