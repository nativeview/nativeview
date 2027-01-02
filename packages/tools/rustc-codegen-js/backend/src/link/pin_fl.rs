//! Link-time stripping of unused parent-layout (`fl` / `leaves$*`) metadata.
//!
//! `__rt._pin(buf, off, fo, fs, fl[, aes])` calls, `{ ..., fl: leaves$... }` field slots, and
//! `__rt.erase(..., leaves$...)` layout annotations are only needed when reachable code inspects
//! them (`to_linear`, `expose` + `from_addr`, `thin`, or `liftFieldOf` via `offset` / `unscale` /
//! `recast` / `wrap` / `window`). In non-ByteSet crates that only use `liftFieldOf`, an IR upward
//! type closure from escaping raw pointers keeps only the parent `leaves$*` tables reachable from
//! `container_of`, avoiding dead `core`/`alloc` layout tables.

use std::collections::{BTreeMap, HashMap, HashSet, VecDeque};

use crate::ir::body::{
    IrBinOp, IrBlock, IrCallee, IrCastKind, IrConst, IrFn, IrItem, IrOperand, IrPlace, IrPlaceElem,
    IrRvalue, IrStmt, IrTerm,
};
use crate::ir::types::{Int, ScalarKind};
use crate::ir::{TypeId, TypeKind, TypeTable};
use crate::item::{ItemKind, JsName, LinkItem};
use crate::jsast;

/// Reachable `leaves$*` constant names that can be walked by `liftFieldOf` in a non-ByteSet
/// program (`!keep_all_fl && keep_field_fl`): `pin` for `__rt._pin` / `__rt._pin_made` calls,
/// and `field` for `{ ..., fl: leaves$... }` raw field slots.
pub(super) struct KeepLiftLeaves {
    pub(super) pin: HashSet<String>,
    pub(super) field: HashSet<String>,
}

/// Computes the reachable `leaves$*` constant names that can be walked by `liftFieldOf`
/// in a non-ByteSet program (`!keep_all_fl && keep_field_fl`).
pub(super) fn collect_lift_parent_leaves(
    types: &TypeTable,
    table: &BTreeMap<JsName, LinkItem>,
    reachable: &[JsName],
) -> KeepLiftLeaves {
    collect_lift_parent_leaves_inner(types, table, reachable)
}

fn peel_transparent(types: &TypeTable, mut ty: TypeId) -> TypeId {
    for _ in 0..16 {
        let next = match types.get(ty).map(|i| &i.kind) {
            Some(TypeKind::Struct { fields, transparent_field: Some(i), .. })
            | Some(TypeKind::Union { fields, transparent_field: Some(i) }) => {
                fields.get(*i).map(|f| f.ty)
            }
            _ => None,
        };
        match next {
            Some(n) if n != ty => ty = n,
            _ => break,
        }
    }
    ty
}

fn is_aggregate_kind(types: &TypeTable, ty: TypeId) -> bool {
    matches!(
        types.get(ty).map(|i| &i.kind),
        Some(
            TypeKind::Struct { .. }
                | TypeKind::Tuple { .. }
                | TypeKind::Union { .. }
                | TypeKind::Enum { .. }
                | TypeKind::Closure { .. }
                | TypeKind::Array { .. }
        )
    )
}

fn step_place_elem(types: &TypeTable, cur: TypeId, elem: &IrPlaceElem) -> TypeId {
    match elem {
        IrPlaceElem::Deref => match types.get(peel_transparent(types, cur)).map(|i| &i.kind) {
            Some(TypeKind::Ptr { pointee, .. }) => *pointee,
            _ => cur,
        },
        IrPlaceElem::Field { ty, .. }
        | IrPlaceElem::Subslice { ty, .. }
        | IrPlaceElem::OpaqueCast { ty } => *ty,
        IrPlaceElem::Index { .. } | IrPlaceElem::ConstantIndex { .. } => {
            match types.get(peel_transparent(types, cur)).map(|i| &i.kind) {
                Some(TypeKind::Array { elem, .. } | TypeKind::Slice(elem)) => *elem,
                _ => cur,
            }
        }
        IrPlaceElem::Downcast { .. } => cur,
    }
}

fn reachable_blocks(ir_fn: &IrFn) -> Vec<usize> {
    if ir_fn.blocks.is_empty() { return Vec::new(); }
    let mut seen = vec![false; ir_fn.blocks.len()];
    let mut q = VecDeque::from([0usize]);
    let mut out = Vec::new();
    seen[0] = true;
    while let Some(bi) = q.pop_front() {
        out.push(bi);
        let term = &ir_fn.blocks[bi].term;
        let push = |next: u32, seen: &mut [bool], q: &mut VecDeque<usize>| {
            let idx = next as usize;
            if idx < seen.len() && !seen[idx] { seen[idx] = true; q.push_back(idx); }
        };
        if let IrTerm::SwitchInt { discr: IrOperand::Const(c), targets, otherwise, .. } = term
            && let Some(val) = match c {
                IrConst::Bool(b) => Some(u128::from(*b)),
                IrConst::Int { value, .. } => Some(*value),
                IrConst::Char(ch) => Some(u128::from(*ch)),
                _ => None,
            }
        {
            let next = targets.iter().find(|&&(v, _)| v == val).map_or(*otherwise, |&(_, t)| t);
            push(next, &mut seen, &mut q);
        } else {
            for next in term.successors() { push(next, &mut seen, &mut q); }
        }
    }
    out
}

fn is_same_ptr_repr(types: &TypeTable, a: TypeId, b: TypeId) -> bool {
    let (a, b) = (peel_transparent(types, a), peel_transparent(types, b));
    if a == b { return true; }
    matches!(
        (types.get(a).map(|i| &i.kind), types.get(b).map(|i| &i.kind)),
        (Some(TypeKind::Ptr { pointee: fp, .. }), Some(TypeKind::Ptr { pointee: tp, .. }))
            if peel_transparent(types, *fp) == peel_transparent(types, *tp)
    )
}

/// True iff `local` (and any bare copy / `CopyForDeref` / representation-preserving pointer cast /
/// single-`Deref` reborrow alias of it) is neither the return place nor a parameter, and every
/// non-alias use is exclusively `*l` (deref read/write) or `&**l`, never escaping to a real cast,
/// offset, call, or aggregate.
fn local_is_deref_only(types: &TypeTable, ir_fn: &IrFn, local: u32) -> bool {
    let is_alias_rv = |rvalue: &IrRvalue, group: &HashSet<u32>| -> bool {
        match rvalue {
            IrRvalue::CopyForDeref(p) | IrRvalue::Use(IrOperand::Copy(p) | IrOperand::Move(p)) => {
                p.projections.is_empty() && group.contains(&p.local)
            }
            IrRvalue::Cast {
                kind: IrCastKind::PtrToPtr | IrCastKind::MutToConstPointer,
                operand: IrOperand::Copy(p) | IrOperand::Move(p),
                from_ty,
                to_ty,
            } if p.projections.is_empty() && group.contains(&p.local) => {
                matches!(
                    (
                        types.get(peel_transparent(types, *from_ty)).map(|i| &i.kind),
                        types.get(peel_transparent(types, *to_ty)).map(|i| &i.kind),
                    ),
                    (Some(TypeKind::Ptr { pointee: f, .. }), Some(TypeKind::Ptr { pointee: t, .. }))
                        if is_same_ptr_repr(types, *f, *t)
                )
            }
            IrRvalue::Ref { place: p, .. } | IrRvalue::Reborrow { place: p } => {
                group.contains(&p.local)
                    && matches!(p.projections.as_slice(), [IrPlaceElem::Deref])
            }
            _ => false,
        }
    };
    let live_blocks = reachable_blocks(ir_fn);
    let mut group: HashSet<u32> = HashSet::from([local]);
    loop {
        let prev = group.len();
        for &bi in &live_blocks {
            let IrBlock { stmts, .. } = &ir_fn.blocks[bi];
            for stmt in stmts {
                if let IrStmt::Assign { place: dst, rvalue } = stmt
                    && dst.projections.is_empty()
                    && is_alias_rv(rvalue, &group)
                {
                    group.insert(dst.local);
                }
            }
        }
        if group.len() == prev { break; }
    }
    if group.iter().any(|&l| l == 0 || ir_fn.locals.get(l as usize).is_none_or(|m| m.is_param)) {
        return false;
    }
    let idx_ok = |p: &IrPlace| {
        p.projections.iter().all(|e| !matches!(e, IrPlaceElem::Index { local: idx } if group.contains(idx)))
    };
    let place_ok = |p: &IrPlace| {
        if !group.contains(&p.local) { return idx_ok(p); }
        matches!(p.projections.first(), Some(IrPlaceElem::Deref)) && idx_ok(p)
    };
    // Borrowing `**local` (two+ `Deref`s, e.g. `&**end_ptr` in `slice::Iter::next_back`) only
    // reads the pointer value stored in `*local` and borrows its pointee; `local` never escapes.
    let ref_place_ok = |p: &IrPlace| {
        if !group.contains(&p.local) { return idx_ok(p); }
        matches!(p.projections.first(), Some(IrPlaceElem::Deref))
            && p.projections[1..].iter().any(|e| matches!(e, IrPlaceElem::Deref))
            && idx_ok(p)
    };
    let op_ok = |op: &IrOperand| match op {
        IrOperand::Copy(p) | IrOperand::Move(p) => place_ok(p),
        IrOperand::Const(_) => true,
    };
    for &bi in &live_blocks {
        let IrBlock { stmts, term } = &ir_fn.blocks[bi];
        for stmt in stmts {
            match stmt {
                IrStmt::Assign { place, rvalue } => {
                    let is_group_def = place.projections.is_empty() && group.contains(&place.local);
                    if is_group_def {
                        let def_ok = is_alias_rv(rvalue, &group)
                            || matches!(
                                rvalue,
                                IrRvalue::RawPtr { place: p, .. } | IrRvalue::Ref { place: p, .. }
                                if ref_place_ok(p)
                            );
                        if !def_ok { return false; }
                        continue;
                    }
                    if !place_ok(place) { return false; }
                    let rv_ok = match rvalue {
                        IrRvalue::Use(op) | IrRvalue::UnaryOp { operand: op, .. }
                        | IrRvalue::Cast { operand: op, .. } | IrRvalue::Repeat { operand: op, .. } => op_ok(op),
                        IrRvalue::CopyForDeref(p) | IrRvalue::Discriminant { place: p, .. } => place_ok(p),
                        IrRvalue::Ref { place: p, .. }
                        | IrRvalue::RawPtr { place: p, .. }
                        | IrRvalue::Reborrow { place: p } => ref_place_ok(p),
                        IrRvalue::BinaryOp { lhs, rhs, .. } => op_ok(lhs) && op_ok(rhs),
                        IrRvalue::Aggregate { operands, .. } => operands.iter().all(op_ok),
                        IrRvalue::Unsupported(_) => true,
                    };
                    if !rv_ok { return false; }
                }
                IrStmt::SetDiscriminant { place, .. } => if !place_ok(place) { return false; },
                IrStmt::CopyNonOverlapping { src, dst, count, .. } => {
                    if !op_ok(src) || !op_ok(dst) || !op_ok(count) { return false; }
                }
                IrStmt::Loc(_) => {}
            }
        }
        let term_ok = match term {
            IrTerm::Goto(_) | IrTerm::Return | IrTerm::Unreachable => true,
            IrTerm::SwitchInt { discr, .. } => op_ok(discr),
            IrTerm::Drop { place, .. } => place_ok(place),
            IrTerm::Call { callee, args, dest, .. } => {
                let c_ok = !matches!(callee, IrCallee::Indirect(op) if !op_ok(op));
                c_ok && args.iter().all(op_ok) && place_ok(dest)
            }
        };
        if !term_ok { return false; }
    }
    true
}

fn seed_place_aggregates(
    types: &TypeTable,
    ir_fn: &IrFn,
    place: &IrPlace,
    parent_seeds: &mut HashSet<TypeId>,
    child_seeds: &mut HashSet<TypeId>,
    field_owners: &mut HashSet<TypeId>,
    raw_scalars: Option<&mut HashSet<TypeId>>,
) {
    let Some(local) = ir_fn.locals.get(place.local as usize) else { return };
    let mut cur = local.ty;
    let mut chain: Vec<TypeId> = Vec::new();
    let mut push_agg = |ty: TypeId| {
        let p = peel_transparent(types, ty);
        if is_aggregate_kind(types, p) { chain.push(p); }
    };
    push_agg(cur);
    let mut last_field_owner = None;
    for elem in &place.projections {
        if matches!(elem, IrPlaceElem::Field { .. }) {
            let p = peel_transparent(types, cur);
            if is_aggregate_kind(types, p) { last_field_owner = Some(p); }
        }
        cur = step_place_elem(types, cur, elem);
        push_agg(cur);
    }
    if let Some(owner) = last_field_owner {
        field_owners.insert(owner);
    }
    // Every aggregate strictly enclosing the final leaf is already a pinned parent along `place`;
    // the final aggregate itself (if any) only requires its strict parents in `TypeTable`.
    if let Some((&last, parents_in_place)) = chain.split_last() {
        child_seeds.insert(last);
        for &p in parents_in_place {
            parent_seeds.insert(p);
            child_seeds.insert(p);
        }
    }
    if let Some(scalars) = raw_scalars {
        let final_ty = peel_transparent(types, cur);
        if matches!(types.get(final_ty).map(|i| &i.kind), Some(TypeKind::Scalar(_) | TypeKind::Ptr { .. })) {
            scalars.insert(final_ty);
        }
    }
}

fn place_derefs_slice(types: &TypeTable, ir_fn: &IrFn, place: &IrPlace) -> bool {
    let Some(local) = ir_fn.locals.get(place.local as usize) else { return false };
    let mut cur = local.ty;
    for elem in &place.projections {
        if matches!(elem, IrPlaceElem::Deref)
            && let Some(TypeKind::Ptr { pointee, .. }) = types.get(peel_transparent(types, cur)).map(|i| &i.kind)
            && matches!(types.get(peel_transparent(types, *pointee)).map(|i| &i.kind), Some(TypeKind::Slice(_)))
        {
            return true;
        }
        cur = step_place_elem(types, cur, elem);
    }
    false
}

fn ty_contains_raw_ptr(types: &TypeTable, root: TypeId) -> bool {
    let mut seen = HashSet::new();
    let mut stack = vec![root];
    while let Some(ty) = stack.pop() {
        let p = peel_transparent(types, ty);
        if !seen.insert(p) { continue; }
        let Some(info) = types.get(p) else { continue };
        match &info.kind {
            TypeKind::Ptr { is_raw: true, .. } => return true,
            TypeKind::Struct { fields, .. }
            | TypeKind::Tuple { fields }
            | TypeKind::Closure { upvars: fields, .. }
            | TypeKind::Union { fields, .. } => stack.extend(fields.iter().map(|f| f.ty)),
            TypeKind::Array { elem, .. } | TypeKind::Slice(elem) => stack.push(*elem),
            TypeKind::Enum { variants, .. } => {
                for v in variants { stack.extend(v.fields.iter().map(|f| f.ty)); }
            }
            _ => {}
        }
    }
    false
}

fn place_final_ty(types: &TypeTable, ir_fn: &IrFn, place: &IrPlace) -> Option<TypeId> {
    let mut cur = ir_fn.locals.get(place.local as usize)?.ty;
    for elem in &place.projections { cur = step_place_elem(types, cur, elem); }
    Some(peel_transparent(types, cur))
}

fn collect_active_pointees(
    types: &TypeTable,
    table: &BTreeMap<JsName, LinkItem>,
    reachable: &[JsName],
) -> HashSet<TypeId> {
    let is_struct_like = |ty: TypeId| {
        matches!(
            types.get(ty).map(|i| &i.kind),
            Some(TypeKind::Struct { .. } | TypeKind::Tuple { .. } | TypeKind::Closure { .. })
        )
    };
    let is_byte_int = |ty: TypeId| {
        matches!(
            types.get(ty).map(|i| &i.kind),
            Some(TypeKind::Scalar(ScalarKind::Int(Int { bits: 8, .. })))
        )
    };
    let mut active: HashSet<TypeId> = HashSet::new();
    let mut rev_cast: HashMap<TypeId, Vec<TypeId>> = HashMap::new();
    let mut offset_fns: HashSet<&JsName> = HashSet::new();
    let mut zst_to_byte_fns: Vec<(&JsName, TypeId)> = Vec::new();
    for name in reachable {
        let Some(IrItem::Fn(ir_fn)) = table.get(name).and_then(|it| it.ir.as_ref()) else { continue };
        for bi in reachable_blocks(ir_fn) {
            let block = &ir_fn.blocks[bi];
            for stmt in &block.stmts {
                let IrStmt::Assign { rvalue, .. } = stmt else { continue };
                match rvalue {
                    IrRvalue::BinaryOp { op: IrBinOp::Offset, lhs_ty, .. } => {
                        offset_fns.insert(name);
                        if let Some(TypeKind::Ptr { pointee, .. }) =
                            types.get(peel_transparent(types, *lhs_ty)).map(|i| &i.kind)
                        {
                            active.insert(peel_transparent(types, *pointee));
                        }
                    }
                    IrRvalue::Cast { kind: IrCastKind::PtrToPtr | IrCastKind::Transmute, from_ty, to_ty, .. } => {
                        let (fp, tp) = (peel_transparent(types, *from_ty), peel_transparent(types, *to_ty));
                        if let (
                            Some(TypeKind::Ptr { pointee: f, .. }),
                            Some(TypeKind::Ptr { pointee: t, .. }),
                        ) = (types.get(fp).map(|i| &i.kind), types.get(tp).map(|i| &i.kind))
                        {
                            let (f, t) = (peel_transparent(types, *f), peel_transparent(types, *t));
                            if f != t {
                                let f_zst = types.get(f).is_some_and(|i| i.is_zst);
                                let t_zst = types.get(t).is_some_and(|i| i.is_zst);
                                let same_sz = t_zst
                                    || is_same_ptr_repr(types, f, t)
                                    || (is_struct_like(f)
                                        && is_struct_like(t)
                                        && types.get(f).map(|i| i.size) == types.get(t).map(|i| i.size));
                                if same_sz {
                                    rev_cast.entry(t).or_default().push(f);
                                } else if f_zst {
                                    // `*const () -> *const u8/i8` activates `()` only when used
                                    // alongside pointer arithmetic (`byte_add`/`byte_sub`/`add`),
                                    // not pure type-erased derefs (`with::<u8>`).
                                    if is_byte_int(t) {
                                        zst_to_byte_fns.push((name, f));
                                    }
                                } else {
                                    active.insert(f);
                                }
                            }
                        }
                    }
                    _ => {}
                }
            }
            if let IrTerm::Call { callee: IrCallee::Intrinsic { name: iname, type_args, .. }, .. } = &block.term
                && matches!(iname.as_str(), "offset" | "arith_offset")
                && let Some(&t) = type_args.first()
            {
                offset_fns.insert(name);
                active.insert(peel_transparent(types, t));
            }
        }
    }
    if !zst_to_byte_fns.is_empty() && !offset_fns.is_empty() {
        let mut reaches_offset: HashSet<&JsName> = offset_fns.clone();
        loop {
            let mut grew = false;
            for c in reachable {
                if reaches_offset.contains(c) { continue; }
                if table.get(c).is_some_and(|it| it.refs.iter().any(|r| reaches_offset.contains(r))) {
                    reaches_offset.insert(c);
                    grew = true;
                }
            }
            if !grew { break; }
        }
        let passes_ptr_up = |fn_name: &JsName| -> bool {
            let Some(IrItem::Fn(ir_fn)) = table.get(fn_name).and_then(|it| it.ir.as_ref()) else {
                return true;
            };
            ir_fn.locals.first().is_some_and(|ret| ty_contains_raw_ptr(types, ret.ty))
                || ir_fn.locals.iter().skip(1).take(ir_fn.arg_count).any(|arg| {
                    matches!(
                        types.get(peel_transparent(types, arg.ty)).map(|i| &i.kind),
                        Some(TypeKind::Ptr { is_mut: true, pointee, .. }) if ty_contains_raw_ptr(types, *pointee)
                    )
                })
        };
        for (fn_name, zst_ty) in zst_to_byte_fns {
            let mut seen: HashSet<&JsName> = HashSet::from([fn_name]);
            let mut work: VecDeque<&JsName> = VecDeque::from([fn_name]);
            let mut hit = reaches_offset.contains(fn_name);
            while !hit && let Some(cur) = work.pop_front() {
                if !passes_ptr_up(cur) { continue; }
                for c in reachable {
                    if !table.get(c).is_some_and(|it| it.refs.contains(cur)) { continue; }
                    if reaches_offset.contains(c) { hit = true; break; }
                    if seen.insert(c) { work.push_back(c); }
                }
            }
            if hit { active.insert(zst_ty); }
        }
    }
    let mut q: VecDeque<TypeId> = active.iter().copied().collect();
    while let Some(cur) = q.pop_front() {
        if let Some(prevs) = rev_cast.get(&cur) {
            for &p in prevs {
                if active.insert(p) { q.push_back(p); }
            }
        }
    }
    active
}

fn collect_lift_parent_leaves_inner(
    types: &TypeTable,
    table: &BTreeMap<JsName, LinkItem>,
    reachable: &[JsName],
) -> KeepLiftLeaves {
    let empty = || KeepLiftLeaves { pin: HashSet::new(), field: HashSet::new() };
    let active = collect_active_pointees(types, table, reachable);
    if active.is_empty() { return empty(); }
    let mut parent_seeds: HashSet<TypeId> = HashSet::new();
    let mut child_seeds: HashSet<TypeId> = HashSet::new();
    let mut field_owners: HashSet<TypeId> = HashSet::new();
    let mut raw_scalars: HashSet<TypeId> = HashSet::new();
    let mut unsized_arrays: Vec<TypeId> = Vec::new();
    let mut has_slice_to_raw = false;

    for name in reachable {
        let Some(IrItem::Fn(ir_fn)) = table.get(name).and_then(|it| it.ir.as_ref()) else { continue };
        for bi in reachable_blocks(ir_fn) {
            let block = &ir_fn.blocks[bi];
            for stmt in &block.stmts {
                let IrStmt::Assign { place: dst, rvalue } = stmt else { continue };
                match rvalue {
                    IrRvalue::RawPtr { place, .. } => {
                        if dst.projections.is_empty() && local_is_deref_only(types, ir_fn, dst.local) {
                            continue;
                        }
                        if place_final_ty(types, ir_fn, place).is_some_and(|t| active.contains(&t)) {
                            if place_derefs_slice(types, ir_fn, place) {
                                has_slice_to_raw = true;
                            }
                            seed_place_aggregates(
                                types, ir_fn, place, &mut parent_seeds, &mut child_seeds, &mut field_owners, Some(&mut raw_scalars),
                            );
                        }
                    }
                    IrRvalue::Cast { kind, from_ty, to_ty, .. } => {
                        let (from_p, to_p) = (peel_transparent(types, *from_ty), peel_transparent(types, *to_ty));
                        let (fk, tk) = (types.get(from_p).map(|i| &i.kind), types.get(to_p).map(|i| &i.kind));
                        if matches!(kind, IrCastKind::Unsize { .. })
                            && let (Some(TypeKind::Ptr { pointee: fp, .. }), Some(TypeKind::Ptr { pointee: tp, .. })) = (fk, tk)
                            && matches!(types.get(peel_transparent(types, *fp)).map(|i| &i.kind), Some(TypeKind::Array { .. }))
                            && matches!(types.get(peel_transparent(types, *tp)).map(|i| &i.kind), Some(TypeKind::Slice(_)))
                        {
                            unsized_arrays.push(peel_transparent(types, *fp));
                        }
                        let to_is_raw = matches!(tk, Some(TypeKind::Ptr { is_raw: true, .. }));
                        if to_is_raw && let Some(TypeKind::Ptr { pointee, is_raw: false, .. }) = fk {
                            let p = peel_transparent(types, *pointee);
                            if !active.contains(&p) { continue; }
                            if is_aggregate_kind(types, p) {
                                child_seeds.insert(p);
                            } else if matches!(types.get(p).map(|i| &i.kind), Some(TypeKind::Scalar(_) | TypeKind::Ptr { .. })) {
                                raw_scalars.insert(p);
                            } else if matches!(types.get(p).map(|i| &i.kind), Some(TypeKind::Slice(_))) {
                                has_slice_to_raw = true;
                            }
                        } else if matches!(kind, IrCastKind::Transmute)
                            && to_is_raw
                            && let Some(TypeKind::Ptr { pointee, .. }) = fk
                        {
                            let p = peel_transparent(types, *pointee);
                            if active.contains(&p) && is_aggregate_kind(types, p) { child_seeds.insert(p); }
                        }
                    }
                    _ => {}
                }
            }
        }
    }
    if has_slice_to_raw {
        child_seeds.extend(unsized_arrays);
    }
    if !raw_scalars.is_empty() {
        for name in reachable {
            let Some(IrItem::Fn(ir_fn)) = table.get(name).and_then(|it| it.ir.as_ref()) else { continue };
            for bi in reachable_blocks(ir_fn) {
                let block = &ir_fn.blocks[bi];
                for stmt in &block.stmts {
                    let IrStmt::Assign { place: dst, rvalue: IrRvalue::Ref { place, .. } } = stmt else { continue };
                    if dst.projections.is_empty() && local_is_deref_only(types, ir_fn, dst.local) { continue; }
                    if place_final_ty(types, ir_fn, place).is_some_and(|t| raw_scalars.contains(&t)) {
                        seed_place_aggregates(
                            types, ir_fn, place, &mut parent_seeds, &mut child_seeds, &mut field_owners, None,
                        );
                    }
                }
            }
        }
    }

    // Reverse containment graph `child -> parents` and upward BFS closure.
    let mut parents: HashMap<TypeId, Vec<TypeId>> = HashMap::new();
    let mut add_edge = |child: TypeId, parent: TypeId| {
        parents.entry(child).or_default().push(parent);
        let peeled = peel_transparent(types, child);
        if peeled != child { parents.entry(peeled).or_default().push(parent); }
    };
    for (&parent_id, info) in &types.types {
        match &info.kind {
            TypeKind::Struct { fields, .. } | TypeKind::Union { fields, .. } | TypeKind::Tuple { fields } => {
                for f in fields { add_edge(f.ty, parent_id); }
            }
            TypeKind::Closure { upvars } => for f in upvars { add_edge(f.ty, parent_id); },
            TypeKind::Enum { variants, .. } | TypeKind::Coroutine { variants, .. } => {
                for v in variants { for f in &v.fields { add_edge(f.ty, parent_id); } }
            }
            TypeKind::Array { elem, .. } => add_edge(*elem, parent_id),
            _ => {}
        }
    }
    let mut needed: HashSet<TypeId> = parent_seeds;
    let mut queue: VecDeque<TypeId> = child_seeds.into_iter().collect();
    let mut visited_child: HashSet<TypeId> = queue.iter().copied().collect();
    while let Some(cur) = queue.pop_front() {
        if let Some(ps) = parents.get(&cur) {
            for &p in ps {
                needed.insert(p);
                if visited_child.insert(p) { queue.push_back(p); }
                let pp = peel_transparent(types, p);
                needed.insert(pp);
                if visited_child.insert(pp) { queue.push_back(pp); }
            }
        }
    }

    // Map `needed` and `field_owners` to reachable `leaves$*` constant item names (both print
    // styles), skipping pure-opaque single-entry layouts (`[[0, [], "", N]]`).
    let mut rhs_to_names: HashMap<String, Vec<String>> = HashMap::new();
    for name in reachable {
        if !name.as_str().starts_with("leaves$") { continue; }
        let Some(item) = table.get(name) else { continue };
        if item.kind != ItemKind::Const { continue; }
        if let Some((_, rhs)) = item.js.split_once('=') {
            let rhs = rhs.trim().trim_end_matches(';').trim().to_owned();
            if rhs.starts_with("[[0, [], \"\",") || rhs.starts_with("[[0,[],\"\",") {
                continue;
            }
            rhs_to_names.entry(rhs).or_default().push(name.as_str().to_owned());
        }
    }
    if rhs_to_names.is_empty() { return empty(); }
    let map_ids = |ids: HashSet<TypeId>| -> HashSet<String> {
        let mut out = HashSet::new();
        for id in ids {
            let (_, Some(leaves)) = crate::ptr::address_layout(types, id, &mut |t| {
                crate::ptr::elem_kind(types, None, t, &mut |_, v| v)
            }) else {
                continue;
            };
            for style in [jsast::Style::Readable, jsast::Style::Compact] {
                if let Some(names) = rhs_to_names.get(&jsast::expr_to_string_styled(&leaves, style)) {
                    out.extend(names.iter().cloned());
                }
            }
        }
        out
    };
    let pin = map_ids(needed);
    let mut field = map_ids(field_owners);
    field.extend(pin.iter().cloned());
    KeepLiftLeaves { pin, field }
}
