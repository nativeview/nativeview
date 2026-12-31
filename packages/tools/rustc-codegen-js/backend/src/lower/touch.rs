//! Reachability check for link-time hybrid lowering: decides whether an [`IrItem`] touches any
//! type in [`ByteSet`].

use std::collections::HashSet;

use crate::classify::ByteSet;
use crate::ir::body::*;
use crate::ir::{TypeId, TypeKind, TypeTable};
use crate::ptr::DstLayout;

/// The unsized-tail struct types (e.g. `RcInner<dyn Trait>`, `ArcInner<dyn Trait>`,
/// `RcInner<[T]>`) that are produced by an `IrCastKind::Unsize` coercion from a `ByteSet`
/// pointee. Even though the unsized-tail struct itself is outside `ByteSet`, any function
/// dereferencing it (such as `Rc::<dyn Trait>::drop`, `drop_slow`, or `clone`) may receive a
/// linear-memory address at runtime and must therefore be lowered by Pass 2 in dual mode.
///
/// So may one dereferencing a struct inside it: a reference to the tail of an
/// `RcInner<RefCell<dyn Trait>>` is a wide pointer into the same bytes. And so may one that takes
/// the same allocation under another name, as `Rc<[u8]>` and `Rc<str>` do.
pub(crate) fn linear_unsized_targets<'a>(
    items: impl Iterator<Item = &'a IrItem>,
    types: &TypeTable,
    byte_set: &ByteSet,
) -> HashSet<TypeId> {
    let mut targets = HashSet::new();
    for ir in items {
        let IrItem::Fn(f) = ir else { continue };
        for stmt in f.blocks.iter().flat_map(|block| &block.stmts) {
            if let IrStmt::Assign {
                rvalue: IrRvalue::Cast { kind: IrCastKind::Unsize { .. }, from_ty, to_ty, .. },
                ..
            } = stmt
                && let Some(from_p) = super::cast::smart_ptr_pointee(types, *from_ty)
                && let Some(to_p) = super::cast::smart_ptr_pointee(types, *to_ty)
                && byte_set.contains(from_p)
            {
                insert_unsized_chain(types, byte_set, to_p, &mut targets);
            }
        }
    }
    let storages: Vec<DstLayout> = targets
        .iter()
        .filter_map(|&ty| DstLayout::get(types, ty))
        .filter(|layout| layout.has_header() && !layout.is_dyn())
        .collect();
    if !storages.is_empty() {
        targets.extend(types.types.keys().copied().filter(|&ty| {
            !byte_set.contains(ty)
                && DstLayout::get(types, ty)
                    .is_some_and(|layout| storages.iter().any(|s| s.same_storage(&layout)))
        }));
    }
    targets
}

/// `ty` and every struct reached through its unsized tail, down to the slice, `str` or trait object
/// at the end, with the transparent wrappers on the way.
fn insert_unsized_chain(
    types: &TypeTable,
    byte_set: &ByteSet,
    mut ty: TypeId,
    out: &mut HashSet<TypeId>,
) {
    while let Some(info) = types.get(ty)
        && !info.is_sized
        && let TypeKind::Struct { fields, transparent_field, unsized_tail, .. } = &info.kind
        && let Some(tail) = transparent_field.or(*unsized_tail).and_then(|index| fields.get(index))
    {
        if !byte_set.contains(ty) && !out.insert(ty) {
            return;
        }
        ty = tail.ty;
    }
}

/// The types that live in linear memory, or may.
struct Hit<'a> {
    types: &'a TypeTable,
    byte_set: &'a ByteSet,
    linear_unsized: &'a HashSet<TypeId>,
}

impl Hit<'_> {
    fn is_linear(&self, ty: TypeId) -> bool {
        self.byte_set.contains(ty) || self.linear_unsized.contains(&ty)
    }

    /// Whether `ty` is such a type or leads to one. It is followed through every pointer, element and
    /// wrapper, because a place can be: `**p` and `(*s[i]).field` dereference the inner pointer
    /// without a local of its type.
    fn ty(&self, mut ty: TypeId) -> bool {
        for _ in 0..16 {
            if self.is_linear(ty) {
                return true;
            }
            ty = match self.types.get(ty).map(|info| &info.kind) {
                Some(
                    TypeKind::Ptr { pointee: inner, .. }
                    | TypeKind::Slice(inner)
                    | TypeKind::Array { elem: inner, .. },
                ) => *inner,
                Some(
                    TypeKind::Struct { fields, transparent_field: Some(idx), .. }
                    | TypeKind::Union { fields, transparent_field: Some(idx) },
                ) => match fields.get(*idx) {
                    Some(field) => field.ty,
                    None => return false,
                },
                _ => return false,
            };
        }
        false
    }

    fn stat(&self, stat: &IrStatic) -> bool {
        self.ty(stat.ty) || self.konst(&stat.init)
    }

    /// Whether `konst` is one, or holds a pointer to one. The code around it need not mention any type
    /// between the two.
    fn konst(&self, konst: &IrConst) -> bool {
        match konst {
            IrConst::StaticRef { ty, of, .. } => self.ty(*ty) || self.ty(*of),
            IrConst::RawAlloc { ty, relocs, .. } => {
                self.ty(*ty) || !relocs.is_empty() && (self.is_behind(*ty) || self.is_named(relocs))
            }
            _ => false,
        }
    }

    /// Whether a value of type `ty` can lead to such a type, through any field and pointer.
    fn is_behind(&self, ty: TypeId) -> bool {
        let mut seen = HashSet::new();
        let mut todo = vec![ty];
        while let Some(ty) = todo.pop() {
            if !seen.insert(ty) {
                continue;
            }
            if self.is_linear(ty) {
                return true;
            }
            if let Some(info) = self.types.get(ty) {
                todo.extend(crate::classify::inline_children(info));
                if let TypeKind::Ptr { pointee, .. } = info.kind {
                    todo.push(pointee);
                }
            }
        }
        false
    }

    /// Whether a static or a trait object among `relocs` is one, which the type of the constant does
    /// not say.
    fn is_named(&self, relocs: &[IrReloc]) -> bool {
        relocs.iter().any(|reloc| match &reloc.target {
            IrRelocTarget::Static { ty, .. } | IrRelocTarget::Vtable { ty, .. } => self.ty(*ty),
            IrRelocTarget::Alloc { relocs, .. } => self.is_named(relocs),
            _ => false,
        })
    }
}

/// Whether `ir` mentions any non-scalar type in `byte_set` or any unsized-tail struct in
/// `linear_unsized`, directly or behind pointers, slices and arrays.
pub(crate) fn touches_byte_set(
    ir: &IrItem,
    types: &TypeTable,
    byte_set: &ByteSet,
    linear_unsized: &HashSet<TypeId>,
) -> bool {
    if byte_set.is_empty() && linear_unsized.is_empty() {
        return false;
    }
    let hit = Hit { types, byte_set, linear_unsized };
    match ir {
        IrItem::Static(one) => hit.stat(one),
        IrItem::Ring(all) => all.iter().any(|(_, one)| hit.stat(one)),
        IrItem::Fn(f) => {
            if f.locals.iter().any(|l| hit.ty(l.ty)) {
                return true;
            }
            for block in &f.blocks {
                for stmt in &block.stmts {
                    match stmt {
                        IrStmt::Assign { place, rvalue } => {
                            if place_hits(place, &hit) || rvalue_hits(rvalue, &hit) {
                                return true;
                            }
                        }
                        IrStmt::SetDiscriminant { place, ty, .. } => {
                            if place_hits(place, &hit) || hit.ty(*ty) {
                                return true;
                            }
                        }
                        IrStmt::CopyNonOverlapping { src, dst, count, pointee } => {
                            if operand_hits(src, &hit)
                                || operand_hits(dst, &hit)
                                || operand_hits(count, &hit)
                                || hit.ty(*pointee)
                            {
                                return true;
                            }
                        }
                        IrStmt::Loc(_) => {}
                    }
                }
                if term_hits(&block.term, &hit) {
                    return true;
                }
            }
            false
        }
    }
}

fn place_hits(place: &IrPlace, hit: &Hit<'_>) -> bool {
    place.projections.iter().any(|elem| match elem {
        IrPlaceElem::Field { ty, .. }
        | IrPlaceElem::OpaqueCast { ty }
        | IrPlaceElem::Subslice { ty, .. } => hit.ty(*ty),
        _ => false,
    })
}

fn operand_hits(op: &IrOperand, hit: &Hit<'_>) -> bool {
    match op {
        IrOperand::Copy(p) | IrOperand::Move(p) => place_hits(p, hit),
        IrOperand::Const(konst) => hit.konst(konst),
    }
}

fn rvalue_hits(rv: &IrRvalue, hit: &Hit<'_>) -> bool {
    match rv {
        IrRvalue::Use(op) => operand_hits(op, hit),
        IrRvalue::CopyForDeref(p)
        | IrRvalue::Ref { place: p, .. }
        | IrRvalue::RawPtr { place: p, .. }
        | IrRvalue::Reborrow { place: p } => place_hits(p, hit),
        IrRvalue::Cast { operand, from_ty, to_ty, .. } => {
            operand_hits(operand, hit) || hit.ty(*from_ty) || hit.ty(*to_ty)
        }
        IrRvalue::BinaryOp { lhs, rhs, lhs_ty, rhs_ty, res_ty, .. } => {
            operand_hits(lhs, hit)
                || operand_hits(rhs, hit)
                || hit.ty(*lhs_ty)
                || hit.ty(*rhs_ty)
                || hit.ty(*res_ty)
        }
        IrRvalue::UnaryOp { operand, ty, .. } => operand_hits(operand, hit) || hit.ty(*ty),
        IrRvalue::Discriminant { place, ty } => place_hits(place, hit) || hit.ty(*ty),
        IrRvalue::Aggregate { operands, ty, .. } => {
            operands.iter().any(|o| operand_hits(o, hit)) || hit.ty(*ty)
        }
        IrRvalue::Repeat { operand, elem_ty, .. } => operand_hits(operand, hit) || hit.ty(*elem_ty),
        IrRvalue::Unsupported(_) => false,
    }
}

fn term_hits(term: &IrTerm, hit: &Hit<'_>) -> bool {
    match term {
        IrTerm::Drop { place, ty, .. } => place_hits(place, hit) || hit.ty(*ty),
        IrTerm::SwitchInt { discr, discr_ty, .. } => operand_hits(discr, hit) || hit.ty(*discr_ty),
        IrTerm::Call { callee, args, dest, .. } => {
            let callee_hit = match callee {
                IrCallee::Intrinsic { type_args, .. } | IrCallee::Marker { type_args, .. } => {
                    type_args.iter().copied().any(|ty| hit.ty(ty))
                }
                IrCallee::Indirect(op) => operand_hits(op, hit),
                _ => false,
            };
            callee_hit || args.iter().any(|a| operand_hits(a, hit)) || place_hits(dest, hit)
        }
        _ => false,
    }
}

/// Collects vtable item names referenced by `IrCastKind::Unsize` and drop-glue callees invoked by
/// a hybrid-lowered function. Both may receive a raw linear address (e.g. an unsized `self` or a
/// field offset inside a linear `ArcInner`/`Struct`) even when the concrete pointee stays out of
/// `ByteSet` (such as `Box<dyn Trait>`), so they must be lowered by Pass 2.
pub(crate) fn collect_hybrid_callees(
    ir: &IrItem,
    vtables_out: &mut Vec<crate::item::JsName>,
    forced_out: &mut Vec<crate::item::JsName>,
) {
    let IrItem::Fn(func) = ir else { return };
    for blk in &func.blocks {
        for stmt in &blk.stmts {
            if let IrStmt::Assign {
                rvalue: IrRvalue::Cast { kind: IrCastKind::Unsize { vtable: Some(vt) }, .. },
                ..
            } = stmt
            {
                vtables_out.push(vt.clone());
            }
        }
        match &blk.term {
            IrTerm::Drop { drop_fn: Some(name), .. } => {
                forced_out.push(name.clone());
            }
            IrTerm::Call { callee: IrCallee::Direct(name), .. }
                if name.as_str().contains("drop_glue")
                    || name.as_str().contains("drop_in_place") =>
            {
                forced_out.push(name.clone());
            }
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ir::ByteSeed;
    use crate::ir::testing::{Types, cast, func};

    fn unsize(to: TypeId, from: TypeId) -> IrItem {
        let stmt = cast(IrCastKind::Unsize { vtable: None }, (0, to), (1, from));
        IrItem::Fn(func(to, &[("r", from)], &[], vec![stmt]))
    }

    fn takes(t: &mut Types, pointee: TypeId) -> IrItem {
        let (unit, ptr) = (t.unit(), t.ptr(pointee, false));
        IrItem::Fn(func(unit, &[("p", ptr)], &[], vec![]))
    }

    fn bytes_of(t: &Types, ty: TypeId) -> ByteSet {
        crate::classify::classify_program(&t.table, &[ByteSeed::ByteIntrinsic { ty }])
    }

    #[test]
    fn linear_unsized_targets_marks_rc_inner_dyn_when_unsized_from_byteset() {
        let mut t = Types::default();
        let word = t.int(32, false);
        let object = t.add(0, true, TypeKind::DynTrait);
        let concrete_inner = t.record(12, &[("strong", word, 0)]);
        let dyn_inner = t.record(8, &[("strong", word, 0), ("value", object, 8)]);
        let (concrete, wide) = (t.ptr(concrete_inner, true), t.ptr(dyn_inner, true));
        let rc_concrete = t.record(4, &[("ptr", concrete, 0)]);
        let rc_dyn = t.record(8, &[("ptr", wide, 0)]);

        let bs = bytes_of(&t, concrete_inner);
        let targets = linear_unsized_targets([&unsize(rc_dyn, rc_concrete)].into_iter(), &t.table, &bs);
        assert!(targets.contains(&dyn_inner));
        assert!(!bs.contains(dyn_inner));
        assert!(touches_byte_set(&takes(&mut t, dyn_inner), &t.table, &bs, &targets));
    }

    /// `Rc<Header<RefCell<dyn Trait>>>`: `&inner.value` and `&inner.value.tail` are pointers into the
    /// same bytes, whatever wraps them.
    #[test]
    fn linear_unsized_targets_follows_every_struct_down_the_tail() {
        let mut t = Types::default();
        let word = t.int(32, false);
        let object = t.add(0, true, TypeKind::DynTrait);
        let cell = t.record(4, &[("borrow", word, 0), ("value", object, 4)]);
        let wrapper = TypeId(100);
        t.set(wrapper, 0, true, TypeKind::Struct {
            fields: crate::ir::testing::layouts(&[("_0", cell, 0)]),
            transparent_field: Some(0),
            unsized_tail: Some(0),
            is_rc_inner: false,
        });
        let header = t.record(4, &[("id", word, 0), ("tail", wrapper, 4)]);
        let inner = t.record(8, &[("strong", word, 0), ("value", header, 8)]);
        let other = t.record(4, &[("borrow", word, 0), ("value", object, 4)]);
        let concrete = t.record(24, &[("strong", word, 0), ("value", word, 8)]);
        let (from, to) = (t.ptr(concrete, false), t.ptr(inner, false));

        let bs = bytes_of(&t, concrete);
        let targets = linear_unsized_targets([&unsize(to, from)].into_iter(), &t.table, &bs);
        assert_eq!(targets, HashSet::from([inner, header, wrapper, cell]));
        for ty in [inner, header, wrapper, cell] {
            assert!(touches_byte_set(&takes(&mut t, ty), &t.table, &bs, &targets));
        }
        // A trait object of its own may be linear too, but its methods find out from the vtable.
        for ty in [object, other] {
            assert!(!touches_byte_set(&takes(&mut t, ty), &t.table, &bs, &targets));
        }
    }

    /// `Rc<[u8]>` turns into `Rc<str>` by a cast that says nothing about where it lives.
    #[test]
    fn linear_unsized_targets_includes_other_names_of_the_same_storage() {
        let mut t = Types::default();
        let (byte, word) = (t.int(8, false), t.int(32, false));
        let (bytes, words) = (t.slice(byte), t.slice(word));
        let text = t.add(0, false, TypeKind::Str);
        let mut inner = |tail| t.record(8, &[("strong", word, 0), ("value", tail, 8)]);
        let (of_bytes, of_text, of_words) = (inner(bytes), inner(text), inner(words));
        let array = t.array(byte, 3);
        let concrete = t.record(12, &[("strong", word, 0), ("value", array, 8)]);
        let (from, to) = (t.ptr(concrete, false), t.ptr(of_bytes, false));

        let bs = bytes_of(&t, concrete);
        let targets = linear_unsized_targets([&unsize(to, from)].into_iter(), &t.table, &bs);
        assert_eq!(targets, HashSet::from([of_bytes, of_text]));
        assert!(!targets.contains(&of_words));
    }

    #[test]
    fn a_function_without_a_linear_type_stays_in_the_object_model() {
        let mut t = Types::default();
        let word = t.int(32, false);
        let (pair, other) = (t.record(8, &[("a", word, 0)]), t.record(8, &[("a", word, 0)]));
        let pair_ptr = t.ptr(pair, true);
        let nested = t.array(pair_ptr, 2);
        let bs = bytes_of(&t, pair);
        let none = HashSet::new();
        assert!(touches_byte_set(&takes(&mut t, nested), &t.table, &bs, &none));
        assert!(!touches_byte_set(&takes(&mut t, other), &t.table, &bs, &none));
        assert!(!touches_byte_set(&takes(&mut t, pair), &t.table, &ByteSet::default(), &none));
    }
}
