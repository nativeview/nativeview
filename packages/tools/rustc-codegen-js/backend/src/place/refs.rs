//! Reference/pointer construction, operand lowering, and fat-pointer metadata extraction.

use rustc_middle::mir::{Operand, Place, PlaceElem};
use rustc_middle::ty::{self, Ty};

use crate::base::FnCx;
use crate::jsast::{self, Expr};
use crate::ptr;
use crate::value::{FieldKey, clone_expr, field_key, is_indirect, needs_clone};

use super::JsPlace;

impl<'tcx> FnCx<'_, 'tcx> {
    /// `&place` / `&mut place`: a reference.
    ///
    /// A reference to an aggregate is the aggregate's own JavaScript object, which is what keeps
    /// the emitted code readable and what makes a `Deref` of it free. A reference to anything
    /// else is a slot naming the place the walk arrived at.
    pub(crate) fn codegen_ref(&self, place: Place<'tcx>, is_mut: bool) -> Expr {
        let walk = self.walk_place(place);
        let expr = if let Some(identity) = walk.identity {
            identity
        } else if let JsPlace::Array(pointer, width) = &walk.place
            && is_indirect(self.tcx, walk.ty)
        {
            jsast::rt_call("array_ref", vec![pointer.clone(), jsast::num(*width as f64)])
        } else if is_indirect(self.tcx, walk.ty) {
            self.read(&walk.place)
        } else {
            self.slot_of(walk.place, walk.ty)
        };
        if !is_mut && matches!(crate::value::peel_pattern(walk.ty).kind(), ty::Str) {
            return jsast::rt_call("as_str", vec![expr]);
        }
        expr
    }

    /// `&raw const place` / `&raw mut place`: a raw pointer.
    ///
    /// The same walk as [`FnCx::codegen_ref`], and the same answer for everything but an
    /// aggregate: a raw pointer to one is a slot too, because a raw pointer is a thing programs
    /// offset and compare and a bare object is neither. A place inside a container decomposes into
    /// a slot naming it; a bare object with no container goes through `__rt.box`.
    pub(crate) fn codegen_raw_ptr(&self, place: Place<'tcx>) -> Expr {
        let walk = self.walk_place(place);
        if let Some(identity) = walk.identity {
            return identity;
        }
        // `&raw const (*p).zst_field` (e.g. `Arc::<Zst>::into_raw`): keep `{ buf: parent, off: name }`
        // so `rc_from_raw` / `Waker::from(Arc<Zst>)` can recover the enclosing allocation.
        if crate::value::is_zst(self.tcx, walk.ty)
            && let Some((PlaceElem::Field(field, _), prefix)) = place.projection.split_last()
        {
            let parent = Place { local: place.local, projection: self.tcx.mk_place_elems(prefix) };
            let parent_walk = self.walk_place(parent);
            if !crate::value::is_zst(self.tcx, parent_walk.ty)
                && let Some(FieldKey::Name(name)) = field_key(self.tcx, parent_walk.ty, None, *field)
            {
                return ptr::slot(self.read(&parent_walk.place), jsast::string(name));
            }
        }
        if !ptr::is_slot_pointee(self.tcx, walk.ty) {
            return self.read(&walk.place);
        }
        self.slot_of(walk.place, walk.ty)
    }

    /// The slot naming a place: the place walk, run backwards.
    ///
    /// `A[B]` is `{ buf: A, off: B }` and `A.k` is `{ buf: A, off: "k" }`, both evaluating the key
    /// once, here, which is what makes a slot capture it by value. A place that is not a
    /// projection out of something is a value with nowhere to point: an aggregate is boxed into a
    /// slot by `__rt.box`, and a primitive local should have been boxed by the pre-pass, so
    /// reaching this with one is a bug rather than a shape to lower.
    fn slot_of(&self, place: JsPlace, ty: Ty<'tcx>) -> Expr {
        match place {
            // A reborrow, `&*p`: the place is `p.buf[p.off]`, and the slot naming it is `p`
            // itself. Rebuilding `{ buf: p.buf, off: p.off }` would answer the same for a
            // dereference and lose whatever else the record carried — a scale, a window.
            JsPlace::Var(Expr::Index(base, key)) if reborrowed(&base, &key).is_some() => {
                reborrowed(&base, &key).cloned().unwrap_or_else(jsast::undefined)
            }
            JsPlace::Var(Expr::Index(base, key)) => ptr::slot(*base, *key),
            JsPlace::Var(Expr::Member(base, name)) => ptr::slot(*base, jsast::string(name)),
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
            Operand::Copy(place) => {
                let (source, ty) = self.codegen_place(*place);
                let value = self.read(&source);
                if needs_clone(self.tcx, ty) { clone_expr(self.cgu, ty, value) } else { value }
            }
            Operand::Move(place) => {
                let (source, _) = self.codegen_place(*place);
                self.read(&source)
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

/// The pointer `p` of a `p.buf[p.off]` place, which is the place a slot already names.
fn reborrowed<'a>(base: &'a Expr, key: &'a Expr) -> Option<&'a Expr> {
    let (Expr::Member(buffer, buf), Expr::Member(offset, off)) = (base, key) else { return None };
    (buf == ptr::BUF && off == ptr::OFF && buffer == offset).then_some(&**buffer)
}
