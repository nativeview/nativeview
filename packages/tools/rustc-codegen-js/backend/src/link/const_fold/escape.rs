//! Alias/escape analysis for write-never boolean statics and interprocedural constant discovery.

use std::collections::{BTreeMap, HashMap, HashSet};

use crate::ir::body::*;
use crate::ir::types::ScalarKind;
use crate::ir::{TypeId, TypeKind, TypeTable};
use crate::item::{ItemKind, JsName, LinkItem};

use super::interproc::PurePtrHelpers;
use super::refs::reachable_blocks;

#[derive(Clone, PartialEq, Eq)]
pub(super) enum AliasState {
    Static(JsName),
    NonAlias,
}

enum DeriveOutcome {
    Static(JsName),
    Pending,
    NonAlias,
}

pub(super) fn peel_single_field_bool(types: &TypeTable, mut ty: TypeId) -> bool {
    for _ in 0..8 {
        let Some(info) = types.get(ty) else { return false };
        match &info.kind {
            TypeKind::Scalar(ScalarKind::Bool) => return true,
            TypeKind::Struct { fields, transparent_field, .. } => {
                if let Some(idx) = transparent_field {
                    if let Some(f) = fields.get(*idx) {
                        ty = f.ty;
                        continue;
                    }
                    return false;
                }
                let mut live =
                    fields.iter().filter(|f| types.get(f.ty).is_some_and(|fi| !fi.is_zst));
                let Some(first) = live.next() else { return false };
                if live.next().is_some() || first.offset != 0 {
                    return false;
                }
                ty = first.ty;
            }
            _ => return false,
        }
    }
    false
}

fn static_init_bool(ir_static: &IrStatic, types: &TypeTable) -> Option<bool> {
    if !peel_single_field_bool(types, ir_static.ty) {
        return None;
    }
    match &ir_static.init {
        IrConst::Bool(b) => Some(*b),
        IrConst::RawAlloc { bytes, relocs, .. }
            if relocs.is_empty() && bytes.len() == 1 && (bytes[0] == 0 || bytes[0] == 1) =>
        {
            Some(bytes[0] != 0)
        }
        _ => None,
    }
}

pub(super) fn is_zero_offset_projs(
    locals: &[IrLocal],
    types: &TypeTable,
    local: u32,
    projs: &[IrPlaceElem],
) -> Option<TypeId> {
    if !matches!(projs.first(), Some(IrPlaceElem::Deref)) {
        return None;
    }
    let mut cur = locals.get(local as usize)?.ty;
    for elem in projs {
        match elem {
            IrPlaceElem::Deref => {
                cur = match types.get(cur).map(|i| &i.kind) {
                    Some(TypeKind::Ptr { pointee, .. }) => *pointee,
                    _ => return None,
                };
            }
            IrPlaceElem::Field { index, ty } => {
                let info = types.get(cur)?;
                let offset = match &info.kind {
                    TypeKind::Struct { fields, .. } | TypeKind::Tuple { fields } => {
                        fields.get(*index as usize)?.offset
                    }
                    _ => return None,
                };
                if offset != 0 {
                    return None;
                }
                cur = *ty;
            }
            _ => return None,
        }
    }
    Some(cur)
}

pub(super) fn is_valid_bool_deref(locals: &[IrLocal], types: &TypeTable, place: &IrPlace) -> bool {
    is_zero_offset_projs(locals, types, place.local, &place.projections)
        .is_some_and(|ty| peel_single_field_bool(types, ty))
}

pub(super) fn find_write_never_bool_statics(
    table: &BTreeMap<JsName, LinkItem>,
    types: &TypeTable,
    reachable: &[JsName],
    helpers: &PurePtrHelpers,
) -> HashMap<JsName, bool> {
    let mut candidates: HashMap<JsName, bool> = HashMap::new();
    for name in reachable {
        let Some(item) = table.get(name) else { continue };
        if item.kind != ItemKind::Static
            || item.linkage.exported
            || item.linkage.root
            || item.linkage.fixed_name.is_some()
        {
            continue;
        }
        if let Some(IrItem::Static(ir_static)) = &item.ir
            && let Some(init_val) = static_init_bool(ir_static, types)
        {
            candidates.insert(name.clone(), init_val);
        }
    }
    if candidates.is_empty() {
        return candidates;
    }

    let mut escaped: HashSet<JsName> = HashSet::new();

    for name in reachable {
        let Some(item) = table.get(name) else { continue };
        if candidates.contains_key(name) {
            continue;
        }
        if !item.refs.iter().any(|r| candidates.contains_key(r)) {
            continue;
        }
        let Some(IrItem::Fn(ir_fn)) = &item.ir else {
            for r in &item.refs {
                if candidates.contains_key(r) {
                    escaped.insert(r.clone());
                }
            }
            continue;
        };
        analyze_fn_static_escapes(ir_fn, types, &candidates, helpers, &mut escaped);
    }

    candidates.retain(|name, _| !escaped.contains(name));
    candidates
}

pub(super) fn collect_all_bool_static_candidates(
    table: &BTreeMap<JsName, LinkItem>,
    types: &TypeTable,
    reachable: &[JsName],
) -> HashSet<JsName> {
    let mut out = HashSet::new();
    for name in reachable {
        let Some(item) = table.get(name) else { continue };
        if item.kind != ItemKind::Static
            || item.linkage.exported
            || item.linkage.root
            || item.linkage.fixed_name.is_some()
        {
            continue;
        }
        if let Some(IrItem::Static(ir_static)) = &item.ir
            && static_init_bool(ir_static, types).is_some()
        {
            out.insert(name.clone());
        }
    }
    out
}

pub(super) fn compute_fn_static_aliases(
    ir_fn: &IrFn,
    types: &TypeTable,
    live: &[bool],
    candidates: &HashMap<JsName, bool>,
    helpers: &PurePtrHelpers,
    escaped: &mut HashSet<JsName>,
) -> HashMap<u32, AliasState> {
    let mut aliases: HashMap<u32, AliasState> = HashMap::new();
    for (idx, local) in ir_fn.locals.iter().enumerate() {
        if idx == 0 || local.is_param || local.bare_borrowed {
            aliases.insert(idx as u32, AliasState::NonAlias);
        }
    }
    for (bb, block) in ir_fn.blocks.iter().enumerate() {
        if !live[bb] {
            continue;
        }
        for stmt in &block.stmts {
            if let IrStmt::Assign { rvalue, .. } = stmt {
                let target_place = match rvalue {
                    IrRvalue::Ref { place, .. }
                    | IrRvalue::RawPtr { place, .. }
                    | IrRvalue::Reborrow { place } => Some(place),
                    _ => None,
                };
                if let Some(p) = target_place
                    && !matches!(p.projections.first(), Some(IrPlaceElem::Deref))
                {
                    aliases.insert(p.local, AliasState::NonAlias);
                }
            }
        }
    }

    let mut changed = true;
    while changed {
        changed = false;
        for (bb, block) in ir_fn.blocks.iter().enumerate() {
            if !live[bb] {
                continue;
            }
            for stmt in &block.stmts {
                let IrStmt::Assign { place, rvalue } = stmt else { continue };
                if !place.projections.is_empty() {
                    continue;
                }
                let derived =
                    derive_static_alias(&ir_fn.locals, types, rvalue, &aliases, candidates);
                let l = place.local;
                match (aliases.get(&l).cloned(), derived) {
                    (_, DeriveOutcome::Pending) => {}
                    (None, DeriveOutcome::Static(s)) => {
                        aliases.insert(l, AliasState::Static(s));
                        changed = true;
                    }
                    (Some(AliasState::Static(prev)), DeriveOutcome::Static(s)) if prev == s => {}
                    (Some(AliasState::Static(prev)), DeriveOutcome::Static(s)) => {
                        escaped.insert(prev);
                        escaped.insert(s);
                        aliases.insert(l, AliasState::NonAlias);
                        changed = true;
                    }
                    (Some(AliasState::Static(prev)), DeriveOutcome::NonAlias) => {
                        escaped.insert(prev);
                        aliases.insert(l, AliasState::NonAlias);
                        changed = true;
                    }
                    (Some(AliasState::NonAlias), DeriveOutcome::Static(s)) => {
                        escaped.insert(s);
                    }
                    (None, DeriveOutcome::NonAlias) => {
                        aliases.insert(l, AliasState::NonAlias);
                        changed = true;
                    }
                    (Some(AliasState::NonAlias), DeriveOutcome::NonAlias) => {}
                }
            }
            if let IrTerm::Call { callee, args, dest, .. } = &block.term
                && dest.projections.is_empty()
            {
                let l = dest.local;
                let pass_outcome = if let IrCallee::Direct(f) = callee
                    && helpers.ptr_pass.contains(f)
                    && args.len() == 1
                {
                    match &args[0] {
                        IrOperand::Const(IrConst::StaticRef { name, .. })
                            if candidates.contains_key(name) =>
                        {
                            DeriveOutcome::Static(name.clone())
                        }
                        IrOperand::Copy(p) | IrOperand::Move(p) if p.projections.is_empty() => {
                            match aliases.get(&p.local) {
                                Some(AliasState::Static(s)) => DeriveOutcome::Static(s.clone()),
                                None => DeriveOutcome::Pending,
                                Some(AliasState::NonAlias) => DeriveOutcome::NonAlias,
                            }
                        }
                        _ => DeriveOutcome::NonAlias,
                    }
                } else {
                    DeriveOutcome::NonAlias
                };
                match (aliases.get(&l).cloned(), pass_outcome) {
                    (_, DeriveOutcome::Pending) => {}
                    (None, DeriveOutcome::Static(s)) => {
                        aliases.insert(l, AliasState::Static(s));
                        changed = true;
                    }
                    (Some(AliasState::Static(prev)), DeriveOutcome::Static(s)) if prev == s => {}
                    (Some(AliasState::Static(prev)), DeriveOutcome::Static(s)) => {
                        escaped.insert(prev);
                        escaped.insert(s);
                        aliases.insert(l, AliasState::NonAlias);
                        changed = true;
                    }
                    (Some(AliasState::NonAlias), DeriveOutcome::Static(s)) => {
                        escaped.insert(s);
                    }
                    (Some(AliasState::Static(prev)), DeriveOutcome::NonAlias) => {
                        escaped.insert(prev);
                        aliases.insert(l, AliasState::NonAlias);
                        changed = true;
                    }
                    (None, DeriveOutcome::NonAlias) => {
                        aliases.insert(l, AliasState::NonAlias);
                        changed = true;
                    }
                    (Some(AliasState::NonAlias), DeriveOutcome::NonAlias) => {}
                }
            }
        }
    }
    aliases
}

fn derive_static_alias(
    locals: &[IrLocal],
    types: &TypeTable,
    rvalue: &IrRvalue,
    aliases: &HashMap<u32, AliasState>,
    candidates: &HashMap<JsName, bool>,
) -> DeriveOutcome {
    let op_static = |op: &IrOperand| -> DeriveOutcome {
        match op {
            IrOperand::Const(IrConst::StaticRef { name, .. }) if candidates.contains_key(name) => {
                DeriveOutcome::Static(name.clone())
            }
            IrOperand::Copy(p) | IrOperand::Move(p) if p.projections.is_empty() => {
                match aliases.get(&p.local) {
                    Some(AliasState::Static(s)) => DeriveOutcome::Static(s.clone()),
                    None => DeriveOutcome::Pending,
                    Some(AliasState::NonAlias) => DeriveOutcome::NonAlias,
                }
            }
            _ => DeriveOutcome::NonAlias,
        }
    };
    match rvalue {
        IrRvalue::Use(op) => op_static(op),
        IrRvalue::CopyForDeref(p) if p.projections.is_empty() => match aliases.get(&p.local) {
            Some(AliasState::Static(s)) => DeriveOutcome::Static(s.clone()),
            None => DeriveOutcome::Pending,
            Some(AliasState::NonAlias) => DeriveOutcome::NonAlias,
        },
        IrRvalue::Ref { place, .. }
        | IrRvalue::RawPtr { place, .. }
        | IrRvalue::Reborrow { place } => {
            if is_zero_offset_projs(locals, types, place.local, &place.projections).is_some() {
                match aliases.get(&place.local) {
                    Some(AliasState::Static(s)) => DeriveOutcome::Static(s.clone()),
                    None => DeriveOutcome::Pending,
                    Some(AliasState::NonAlias) => DeriveOutcome::NonAlias,
                }
            } else {
                DeriveOutcome::NonAlias
            }
        }
        IrRvalue::Cast {
            kind: IrCastKind::PtrToPtr | IrCastKind::MutToConstPointer | IrCastKind::Transmute,
            operand,
            ..
        } => op_static(operand),
        _ => DeriveOutcome::NonAlias,
    }
}

fn analyze_fn_static_escapes(
    ir_fn: &IrFn,
    types: &TypeTable,
    candidates: &HashMap<JsName, bool>,
    helpers: &PurePtrHelpers,
    escaped: &mut HashSet<JsName>,
) {
    let live = reachable_blocks(&ir_fn.blocks);
    let aliases = compute_fn_static_aliases(ir_fn, types, &live, candidates, helpers, escaped);

    let mark_place_escape = |place: &IrPlace, escaped: &mut HashSet<JsName>| {
        if let Some(AliasState::Static(s)) = aliases.get(&place.local) {
            escaped.insert(s.clone());
        }
    };
    let mark_operand_escape = |op: &IrOperand, escaped: &mut HashSet<JsName>| match op {
        IrOperand::Copy(p) | IrOperand::Move(p) => mark_place_escape(p, escaped),
        IrOperand::Const(c) => scan_const_static_refs(c, candidates, escaped),
    };

    for (bb, block) in ir_fn.blocks.iter().enumerate() {
        if !live[bb] {
            continue;
        }
        for stmt in &block.stmts {
            match stmt {
                IrStmt::Assign { place, rvalue } => {
                    if !place.projections.is_empty() {
                        mark_place_escape(place, escaped);
                    }
                    if place.projections.is_empty()
                        && let Some(AliasState::Static(_)) = aliases.get(&place.local)
                        && matches!(
                            derive_static_alias(&ir_fn.locals, types, rvalue, &aliases, candidates),
                            DeriveOutcome::Static(_)
                        )
                    {
                        continue;
                    }
                    if let IrRvalue::Use(IrOperand::Copy(p) | IrOperand::Move(p)) = rvalue
                        && let Some(AliasState::Static(_)) = aliases.get(&p.local)
                        && is_valid_bool_deref(&ir_fn.locals, types, p)
                    {
                        continue;
                    }
                    scan_rvalue_escapes(rvalue, &aliases, candidates, escaped);
                }
                IrStmt::SetDiscriminant { place, .. } => mark_place_escape(place, escaped),
                IrStmt::CopyNonOverlapping { src, dst, count, .. } => {
                    mark_operand_escape(src, escaped);
                    mark_operand_escape(dst, escaped);
                    mark_operand_escape(count, escaped);
                }
                IrStmt::Loc(_) => {}
            }
        }
        match &block.term {
            IrTerm::Goto(_) | IrTerm::Return | IrTerm::Unreachable => {}
            IrTerm::Drop { place, .. } => mark_place_escape(place, escaped),
            IrTerm::SwitchInt { discr, .. } | IrTerm::Assert { cond: discr, .. } => {
                let is_safe_read = matches!(
                    discr,
                    IrOperand::Copy(p) | IrOperand::Move(p)
                        if matches!(aliases.get(&p.local), Some(AliasState::Static(_)))
                            && is_valid_bool_deref(&ir_fn.locals, types, p)
                );
                if !is_safe_read {
                    mark_operand_escape(discr, escaped);
                }
            }
            IrTerm::Call { callee, args, dest, .. } => {
                if !dest.projections.is_empty() {
                    mark_place_escape(dest, escaped);
                }
                if let IrCallee::Indirect(op) = callee {
                    mark_operand_escape(op, escaped);
                }
                let is_pure_read_or_pass = args.len() == 1
                    && match callee {
                        IrCallee::Intrinsic { name, .. } => {
                            matches!(name.as_str(), "read_via_copy" | "volatile_load")
                        }
                        IrCallee::Direct(f) => {
                            helpers.bool_reader.contains(f)
                                || (helpers.ptr_pass.contains(f)
                                    && dest.projections.is_empty()
                                    && matches!(aliases.get(&dest.local), Some(AliasState::Static(_))))
                        }
                        _ => false,
                    };
                if is_pure_read_or_pass {
                    let arg0_ok = match &args[0] {
                        IrOperand::Const(IrConst::StaticRef { .. }) => true,
                        IrOperand::Copy(p) | IrOperand::Move(p) => p.projections.is_empty(),
                        _ => false,
                    };
                    if arg0_ok {
                        continue;
                    }
                }
                for arg in args {
                    mark_operand_escape(arg, escaped);
                }
            }
        }
    }
}

fn scan_const_static_refs(
    c: &IrConst,
    candidates: &HashMap<JsName, bool>,
    escaped: &mut HashSet<JsName>,
) {
    match c {
        IrConst::StaticRef { name, .. } => {
            if candidates.contains_key(name) {
                escaped.insert(name.clone());
            }
        }
        IrConst::RawAlloc { relocs, .. } => scan_relocs_static_refs(relocs, candidates, escaped),
        _ => {}
    }
}

fn scan_relocs_static_refs(
    relocs: &[IrReloc],
    candidates: &HashMap<JsName, bool>,
    escaped: &mut HashSet<JsName>,
) {
    for r in relocs {
        match &r.target {
            IrRelocTarget::Static(name) => {
                if candidates.contains_key(name) {
                    escaped.insert(name.clone());
                }
            }
            IrRelocTarget::Alloc { relocs: sub, .. } => {
                scan_relocs_static_refs(sub, candidates, escaped);
            }
            _ => {}
        }
    }
}

fn scan_rvalue_escapes(
    rvalue: &IrRvalue,
    aliases: &HashMap<u32, AliasState>,
    candidates: &HashMap<JsName, bool>,
    escaped: &mut HashSet<JsName>,
) {
    let check_place = |p: &IrPlace, escaped: &mut HashSet<JsName>| {
        if let Some(AliasState::Static(s)) = aliases.get(&p.local) {
            escaped.insert(s.clone());
        }
    };
    let check_op = |op: &IrOperand, escaped: &mut HashSet<JsName>| match op {
        IrOperand::Copy(p) | IrOperand::Move(p) => check_place(p, escaped),
        IrOperand::Const(c) => scan_const_static_refs(c, candidates, escaped),
    };
    match rvalue {
        IrRvalue::Use(op)
        | IrRvalue::UnaryOp { operand: op, .. }
        | IrRvalue::Cast { operand: op, .. }
        | IrRvalue::Repeat { operand: op, .. } => check_op(op, escaped),
        IrRvalue::CopyForDeref(p)
        | IrRvalue::Ref { place: p, .. }
        | IrRvalue::RawPtr { place: p, .. }
        | IrRvalue::Reborrow { place: p }
        | IrRvalue::Discriminant { place: p, .. } => check_place(p, escaped),
        IrRvalue::BinaryOp { lhs, rhs, .. } => {
            check_op(lhs, escaped);
            check_op(rhs, escaped);
        }
        IrRvalue::Aggregate { operands, .. } => {
            for op in operands {
                check_op(op, escaped);
            }
        }
        IrRvalue::Unsupported(_) => {}
    }
}
