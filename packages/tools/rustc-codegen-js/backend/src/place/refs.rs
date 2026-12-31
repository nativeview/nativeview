//! Reference/pointer construction, operand lowering, and fat-pointer metadata extraction.

use rustc_middle::mir::{Body, CastKind, Operand, Place, PlaceElem, Rvalue, StatementKind};
use rustc_middle::ty::{self, Instance, Ty, TyCtxt};

use crate::base::FnCx;
use crate::jsast::{self, Expr};
use crate::ptr;
use crate::value::{FieldKey, field_key, is_indirect};

use super::JsPlace;

/// `place` as it is borrowed, for the `str` in a `Box`: `*b`, where MIR has `*(copy b.0 as *const str)`.
///
/// A string is a value in JavaScript, so a copy of the pointer to one is a copy of the string, and stays
/// what it was when the `Box` is written to. The optimizer makes one such copy serve several borrows.
pub(crate) fn borrowed_str<'tcx>(
    tcx: TyCtxt<'tcx>,
    instance: Instance<'tcx>,
    mir: &Body<'tcx>,
    place: Place<'tcx>,
) -> Place<'tcx> {
    let Some((PlaceElem::Deref, [])) = place.projection.split_last() else { return place };
    let pointer = Place::from(place.local);
    if !points_to_str(tcx, instance, mir, pointer) {
        return place;
    }
    let Some(Rvalue::Cast(CastKind::BoxDerefTransmute, Operand::Copy(raw) | Operand::Move(raw), _)) =
        sole_value(mir, pointer)
    else {
        return place;
    };
    let mut at = *raw;
    loop {
        let boxed = (0..=at.projection.len()).rev().find_map(|depth| {
            let part = Place { local: at.local, projection: tcx.mk_place_elems(&at.projection[..depth]) };
            let ty = part.ty(&mir.local_decls, tcx).ty;
            crate::base::monomorphize(tcx, instance, ty).is_box().then_some(part)
        });
        match (sole_value(mir, boxed.unwrap_or(at)), boxed) {
            // The box is itself a copy that was made to get at the pointer.
            (Some(Rvalue::Use(Operand::Copy(from), _) | Rvalue::CopyForDeref(from)), _) => at = *from,
            (_, Some(boxed)) => return boxed.project_deeper(&[PlaceElem::Deref], tcx),
            (_, None) => return place,
        }
    }
}

/// Where the `str` that `&mut *p` borrows is kept: `p`, if that is a `Box` or a raw pointer.
///
/// A `&mut str` is bytes that can be written to, so borrowing one makes its owner keep such bytes from
/// then on (`__rt.str_own`). MIR has no such assignment; [`crate::body::uses::Uses`] counts it.
pub(crate) fn str_home<'tcx>(
    tcx: TyCtxt<'tcx>,
    instance: Instance<'tcx>,
    mir: &Body<'tcx>,
    place: Place<'tcx>,
) -> Option<Place<'tcx>> {
    let (PlaceElem::Deref, pointer) = place.projection.split_last()? else { return None };
    let pointer = Place { local: place.local, projection: tcx.mk_place_elems(pointer) };
    let is_ref = pointer.ty(&mir.local_decls, tcx).ty.is_ref();
    (!is_ref && points_to_str(tcx, instance, mir, pointer)).then_some(pointer)
}

fn points_to_str<'tcx>(
    tcx: TyCtxt<'tcx>,
    instance: Instance<'tcx>,
    mir: &Body<'tcx>,
    pointer: Place<'tcx>,
) -> bool {
    let ty = crate::base::monomorphize(tcx, instance, pointer.ty(&mir.local_decls, tcx).ty);
    ty.builtin_deref(true)
        .is_some_and(|pointee| matches!(crate::value::peel_pattern(pointee).kind(), ty::Str))
}

/// Whether `ty` is `alloc::rc::RcInner` or `alloc::sync::ArcInner` (SSOT in `crate::value`).
pub(super) fn is_rc_inner<'tcx>(tcx: TyCtxt<'tcx>, ty: Ty<'tcx>) -> bool {
    crate::value::is_rc_inner_ty(tcx, ty)
}

/// Whether `ty` is an indirect struct/union/payload-enum/tuple/array that can hold interior
/// fields/elements whose raw addresses must share their enclosing allocation (excluding closures).
pub(super) fn is_pinnable_aggregate<'tcx>(tcx: TyCtxt<'tcx>, ty: Ty<'tcx>) -> bool {
    if !is_indirect(tcx, ty) {
        return false;
    }
    let peeled = crate::value::peel_pattern(crate::value::peel_transparent(tcx, ty));
    match peeled.kind() {
        ty::Adt(def, _) => def.is_struct() || def.is_union() || def.is_enum(),
        ty::Tuple(_) | ty::Array(..) => true,
        _ => false,
    }
}

/// The only value ever assigned to `place`, if that is a local.
fn sole_value<'mir, 'tcx>(mir: &'mir Body<'tcx>, place: Place<'tcx>) -> Option<&'mir Rvalue<'tcx>> {
    let local = place.as_local()?;
    let statements = mir.basic_blocks.iter().flat_map(|block| &block.statements);
    let mut values = statements.filter_map(|statement| match &statement.kind {
        StatementKind::Assign(assign) if assign.0.as_local() == Some(local) => Some(&assign.1),
        _ => None,
    });
    let value = values.next()?;
    values.next().is_none().then_some(value)
}

impl<'tcx> FnCx<'_, 'tcx> {
    /// `&place` / `&mut place`: a reference.
    ///
    /// A reference to an aggregate is the aggregate's own JavaScript object, which is what keeps
    /// the emitted code readable and what makes a `Deref` of it free. A reference to anything
    /// else is a slot naming the place the walk arrived at.
    pub(crate) fn codegen_ref(&self, place: Place<'tcx>, is_mut: bool) -> Expr {
        let place = borrowed_str(self.tcx, self.instance, self.mir, place);
        let walk = self.walk_place_pin(place, is_mut, Some(false));
        let expr = if let Some(identity) = walk.identity {
            identity
        } else if let JsPlace::Array(pointer, width) = &walk.place
            && is_indirect(self.tcx, walk.ty)
        {
            let elem_sz = match crate::value::peel_pattern(crate::value::peel_transparent(self.tcx, walk.ty)).kind() {
                ty::Array(elem, _) => ptr::size_of(self.tcx, elem),
                _ => None,
            };
            ptr::array_ref(pointer.clone(), *width, elem_sz)
        } else if is_indirect(self.tcx, walk.ty) {
            self.read(&walk.place)
        } else {
            self.slot_of(walk.place, walk.ty, walk.field_offset, false)
        };
        if !is_mut && matches!(crate::value::peel_pattern(walk.ty).kind(), ty::Str) {
            return jsast::rt_call("as_str", vec![expr]);
        }
        match str_home(self.tcx, self.instance, self.mir, place).filter(|_| is_mut) {
            Some(home) => self.own_str(home),
            None => expr,
        }
    }

    /// The string in `home`, which keeps it as bytes that can be written to from now on.
    fn own_str(&self, home: Place<'tcx>) -> Expr {
        let kept = self.read(&self.codegen_place(home).0);
        jsast::assign(kept.clone(), jsast::rt_call("str_own", vec![kept]))
    }

    /// `&raw const place` / `&raw mut place`: a raw pointer.
    ///
    /// The same walk as [`FnCx::codegen_ref`], and the same answer for everything but an
    /// aggregate: a raw pointer to one is a slot too, because a raw pointer is a thing programs
    /// offset and compare and a bare object is neither. A place inside a container decomposes into
    /// a slot naming it; a bare object with no container goes through `__rt.box`.
    pub(crate) fn codegen_raw_ptr(&self, place: Place<'tcx>) -> Expr {
        let place = borrowed_str(self.tcx, self.instance, self.mir, place);
        let walk = self.walk_place_pin(place, true, Some(true));
        if let Some(identity) = walk.identity {
            return identity;
        }
        // `&raw const (*p).value` / `(*p).data` on `RcInner<Zst>` / `ArcInner<Zst>` (e.g.
        // `Arc::<Zst>::into_raw` / `Waker::from(Arc<Zst>)`): keep `{ buf: parent, off: name, fo }`
        // so `rc_from_raw` can recover the enclosing allocation. Ordinary ZST struct fields
        // (`Holder.z`, `Holder16.a`) yield aligned dangling pointers matching `(&h.z) as *const T`.
        if crate::value::is_zst(self.tcx, walk.ty) {
            if let Some((PlaceElem::Field(field, _), prefix)) = place.projection.split_last() {
                let parent = Place { local: place.local, projection: self.tcx.mk_place_elems(prefix) };
                let parent_walk = self.walk_place(parent, true);
                if is_rc_inner(self.tcx, parent_walk.ty)
                    && let Some(FieldKey::Name(name)) = field_key(self.tcx, parent_walk.ty, None, *field)
                    && matches!(name.as_str(), "value" | "data")
                {
                    let offset = super::field_byte_offset(self.tcx, parent_walk.ty, None, *field);
                    return ptr::field_slot(self.read(&parent_walk.place), name, offset);
                }
            }
            return ptr::dangling(self.tcx, walk.ty);
        }
        if !ptr::is_slot_pointee(self.tcx, walk.ty) {
            return self.read(&walk.place);
        }
        self.slot_of(walk.place, walk.ty, walk.field_offset, true)
    }

    /// Wraps a projected indirect aggregate field (`base.name` / `base[i]`) in `__rt._pin` (or
    /// `__rt._pin_made` behind `*mut T` when further projections follow) with the enclosing
    /// container's size and leaves (`fs`/`fl`) so multi-level `container_of` and ref/raw-derived
    /// interior pointer exposure share the root allocation layout.
    pub(super) fn pin_field_expr(
        &self,
        base: Expr,
        key: FieldKey,
        (parent_ty, field_ty, off, include_fl): (Ty<'tcx>, Ty<'tcx>, Option<u64>, bool),
        pin: Option<bool>,
        has_more: bool,
        may_be_unwritten: bool,
    ) -> Expr {
        let should_pin = pin.is_some_and(|is_raw| has_more || !is_raw)
            && is_pinnable_aggregate(self.tcx, field_ty)
            && field_ty.is_sized(self.tcx, crate::value::typing_env());
        if should_pin
            && let Some(o) = off
            && let Some(parent_sz) = ptr::size_of(self.tcx, parent_ty)
        {
            let key_expr = match key {
                FieldKey::Name(name) => jsast::string(name),
                FieldKey::Index(i) => jsast::num(i as f64),
                FieldKey::Transparent => jsast::undefined(),
            };
            let made = (may_be_unwritten && has_more).then(|| self.made_count(field_ty)).flatten();
            let mut args = vec![base, key_expr];
            if let Some(count) = made {
                args.push(count.map_or_else(jsast::undefined, |c| jsast::num(c as f64)));
            }
            args.push(jsast::num(o as f64));
            args.push(jsast::num(parent_sz as f64));
            if include_fl
                && !is_rc_inner(self.tcx, parent_ty)
                && let (_, Some(fl)) = self.cgu.address_layout(parent_ty)
            {
                args.push(fl);
            }
            let peeled_field = crate::value::peel_pattern(crate::value::peel_transparent(self.tcx, field_ty));
            if let ty::Array(elem, _) = peeled_field.kind()
                && let Some(es) = ptr::size_of(self.tcx, elem)
                && es > 0
            {
                args.push(jsast::num(es as f64));
            }
            return jsast::rt_call(if made.is_some() { "_pin_made" } else { "_pin" }, args);
        }
        crate::value::field_expr(base, key)
    }

    /// Wraps an indexed indirect aggregate element (`buf[key]`) in `__rt._pin` / `__rt._pin_made`.
    pub(super) fn maybe_pin_elem(
        &self,
        indexed: Expr,
        elem: Ty<'tcx>,
        pin: Option<bool>,
        has_more: bool,
        may_be_unwritten: bool,
    ) -> Expr {
        let should_pin = pin.is_some_and(|is_raw| has_more || !is_raw)
            && is_pinnable_aggregate(self.tcx, elem)
            && elem.is_sized(self.tcx, crate::value::typing_env());
        if should_pin
            && let Some(elem_sz) = ptr::size_of(self.tcx, elem)
            && let Expr::Index(buf, key) = indexed
        {
            let made = (may_be_unwritten && has_more).then(|| self.made_count(elem)).flatten();
            let mut args = vec![*buf, *key];
            if let Some(count) = made {
                args.push(count.map_or_else(jsast::undefined, |c| jsast::num(c as f64)));
            }
            args.push(jsast::undefined());
            args.push(jsast::num(elem_sz as f64));
            if !is_rc_inner(self.tcx, elem)
                && let (_, Some(fl)) = self.cgu.address_layout(elem)
            {
                args.push(fl);
            }
            return jsast::rt_call(if made.is_some() { "_pin_made" } else { "_pin" }, args);
        }
        indexed
    }

    /// The slot naming a place: the place walk, run backwards.
    ///
    /// `A[B]` is `{ buf: A, off: B }` and `A.k` is `{ buf: A, off: "k", fo }`, both evaluating the
    /// key once, here, which is what makes a slot capture it by value. Raw field pointers also carry
    /// the enclosing aggregate's size/leaves (`fs`/`fl`) for `container_of` recovery.
    fn slot_of(
        &self,
        place: JsPlace,
        ty: Ty<'tcx>,
        field_offset: Option<(u64, Ty<'tcx>)>,
        is_raw: bool,
    ) -> Expr {
        let owner_layout = |parent_ty: Ty<'tcx>| {
            if !is_raw || is_rc_inner(self.tcx, parent_ty) {
                return None;
            }
            let size = ptr::size_of(self.tcx, parent_ty)?;
            let (_, leaves) = self.cgu.address_layout(parent_ty);
            leaves.map(|fl| (size, fl))
        };
        match place {
            JsPlace::Var(Expr::Member(base, name)) if let Some((off, parent_ty)) = field_offset => {
                ptr::field_slot_key(*base, jsast::string(name), off, owner_layout(parent_ty))
            }
            JsPlace::Var(Expr::Index(base, key)) if let Some((off, parent_ty)) = field_offset => {
                ptr::field_slot_key(*base, *key, off, owner_layout(parent_ty))
            }
            JsPlace::Var(value @ (Expr::Index(..) | Expr::Member(..))) => {
                ptr::to_place(&value).unwrap_or_else(jsast::undefined)
            }
            // The pointer a `__rt.read_array` place came from already names it: `&raw (*p)` is
            // `p`, window and all.
            JsPlace::Array(pointer, _) => pointer,
            JsPlace::Deref(value) | JsPlace::Var(value) => {
                if is_indirect(self.tcx, ty) {
                    ptr::ref_to_raw(self, ty, value)
                } else {
                    self.zombie(format!(
                        "rustc_codegen_js cannot take the address of this `{ty}`: it is a \
                         JavaScript value rather than a place, and the pass that boxes the \
                         locals whose address is taken did not see this one"
                    ))
                }
            }
        }
    }

    /// An operand, cloning aggregates that are copied out of a place.
    pub(crate) fn codegen_operand(&self, operand: &Operand<'tcx>) -> Expr {
        match operand {
            Operand::Copy(place)
                if place.as_local().is_some_and(|local| self.uses.writes_str(local)) =>
            {
                self.own_str(*place)
            }
            Operand::Copy(place) => {
                let (source, ty) = self.codegen_place(*place);
                self.cgu.copy(ty, self.read(&source))
            }
            Operand::Move(place) => {
                let (source, ty) = self.codegen_place(*place);
                let value = self.read(&source);
                let is_indirect_agg = !crate::value::is_zst(self.tcx, ty)
                    && crate::value::is_indirect(self.tcx, ty);
                match place.as_local() {
                    Some(local) if self.keeps_object(local) => jsast::rt_call("shallow_copy", vec![value]),
                    Some(local) if is_indirect_agg && self.uses.borrowed(local) => {
                        jsast::rt_call("_own", vec![value])
                    }
                    None if is_indirect_agg
                        && (place.projection.iter().any(|e| matches!(e, PlaceElem::Deref))
                            || self.uses.borrowed(place.local)
                            || self.uses.has_proj_defs(place.local)
                            || self.uses.is_arg(place.local)) =>
                    {
                        jsast::rt_call("_own", vec![value])
                    }
                    _ => value,
                }
            }
            Operand::Constant(constant) => self.at(constant.span, || {
                crate::constant::codegen_constant(self.cgu, &self.zombies, self.instance, constant)
            }),
            // `-Cdebug-assertions=off -Coverflow-checks=off`: every runtime check is disabled.
            Operand::RuntimeChecks(check) => jsast::boolean(check.value(self.tcx.sess)),
        }
    }

    /// An operand read without cloning, for callers that immediately project out of it.
    pub(crate) fn codegen_operand_aliased(&self, operand: &Operand<'tcx>) -> Expr {
        match operand {
            Operand::Copy(place) | Operand::Move(place) => {
                let (source, _) = self.codegen_place(*place);
                self.read(&source)
            }
            Operand::Constant(_) | Operand::RuntimeChecks(_) => self.codegen_operand(operand),
        }
    }

    /// The type of an operand, monomorphized.
    pub(crate) fn operand_ty(&self, operand: &Operand<'tcx>) -> Ty<'tcx> {
        self.monomorphize(operand.ty(&self.mir.local_decls, self.tcx))
    }

    /// The metadata half of a fat pointer: a slice's length, a trait object's vtable.
    ///
    /// `MIR`'s `PtrMetadata` unary operator and the `ptr_metadata` intrinsic (which the
    /// `LowerIntrinsics` pass rewrites into that operator) both land here.
    pub(crate) fn ptr_metadata(&self, pointer_ty: Ty<'tcx>, value: Expr) -> Expr {
        let Some(pointee) = pointer_ty.builtin_deref(true) else {
            return self.zombie(format!("`{pointer_ty}` has no pointer metadata"));
        };
        let pointee = crate::value::peel_transparent(self.tcx, pointee);
        match pointee.kind() {
            ty::Slice(_) => ptr::slot_len(value),
            ty::Dynamic(..) => jsast::member(value, ptr::META),
            // A `&str` is a JavaScript string, whose metadata is the length of the bytes it would
            // encode to rather than a field of a record.
            ty::Str => ptr::str_len(value),
            // A thin pointer's metadata is `()`.
            _ if pointee.is_sized(self.tcx, crate::value::typing_env()) => jsast::undefined(),
            // A struct with an unsized tail carries the tail's metadata beside the record, the
            // same way a trait object carries its vtable (`value/`).
            _ if crate::value::unsized_tail(self.tcx, pointee).is_some() => {
                jsast::member(value, ptr::META)
            }
            _ => self.zombie(format!(
                "the pointer metadata of `{pointee}` is not supported by rustc_codegen_js"
            )),
        }
    }
}
