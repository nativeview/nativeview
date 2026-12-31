//! The pointer ABI: how a Rust pointer is represented in JavaScript, and the one place every
//! pointer producing part of the backend goes through.
//!
//! `CONTRACT.md`, section "Pointers", is the specification this module implements; the doc comment
//! on each function repeats the part of it that function owns.
//!
//! # The model
//!
//! A pointer is a **slot**: a container plus a key, `{ buf, off }`, where `buf` is a JavaScript
//! array or object and `off` is a number index or a string property key. `off` counts *units of
//! the pointee type*, not bytes. Reading through the pointer is `p.buf[p.off]`, which is an
//! assignable JavaScript place, so a write through a pointer is an ordinary assignment and every
//! alias sees it.
//!
//! Every pointer producing operation either names a real slot or degrades to a provenance free
//! number, and nothing in between.
//!
//! # Forms
//!
//! | form | shape | what it is |
//! |---|---|---|
//! | slot | `{ buf, off }` | a pointer to one place; dereferenceable |
//! | byte slot | `ByteSlot` | a pointer to a byte of a wider value, from an `as *const u8` cast; its `buf` is a view that encodes and decodes the values |
//! | window slot | `{ buf, off, w }` | a pointer to `w` consecutive elements, from an `as *const [E; N]` cast |
//! | fat slice | `{ buf, off, len }` | `&[T]`, `*const [T]` |
//! | fat dyn | `{ ptr, meta }` | `&dyn Trait`, where `meta` is the vtable array |
//! | address | a JS number | an aggregate in linear memory; `null()`, `NonNull::dangling()`, `without_provenance`, an integer that
//!   was transmuted to a pointer, none of which is dereferenceable |
//! | object | the pointee's own JS value | a reference to an aggregate, which keeps its identity |
//! | string | a JS string | `&str` |
//!
//! A slot record is **immutable**: [`add`] returns a new record rather than moving `off`. That is
//! what lets a copy (`copy.rs`) keep excluding pointers.
//!
//! # References and raw pointers
//!
//! The two differ for aggregate pointees only:
//!
//! * `&T` and `&mut T` of an aggregate are the pointee's own JS object. Dereferencing is the
//!   identity, and mutation works because JS objects have reference semantics.
//! * `*const T` and `*mut T` of an aggregate are a slot. [`ref_to_raw`] of a bare object goes
//!   through `__rt.box`, a `WeakMap` keyed identity map, so that two raw pointers made from one
//!   object compare equal; [`raw_to_ref`] is `p.buf[p.off]`.
//! * For a pointee that is a JS primitive (a number, a `bool`, a `char`, a function pointer) there
//!   is no object to point at, so *every* pointer to it is a slot and the pointed-at local is
//!   boxed.
//!
//! No function panics: an operation the backend cannot express records a zombie instead.

use rustc_middle::ty::{self, Ty, TyCtxt};

use crate::base::FnCx;
use crate::jsast::{self, BinOp as JsBinOp, Expr, Stmt};
use crate::value::{is_indirect, is_zst, peel_pattern, peel_transparent, typing_env};

mod access;
mod arith;
mod cast;
mod inside;
mod kind;
mod layout;
mod runs;
mod storage;
mod structs;
mod text;

pub(crate) use access::*;
pub(crate) use arith::*;
pub(crate) use cast::*;
pub(crate) use inside::{array_in_static, place_in_static};
pub(crate) use kind::{
    elem_kind, elem_spec, is_indexed, recast, scalar_niche_meta, variant_names,
};
pub(crate) use layout::{DstLayout, vtable_layout};
pub(crate) use runs::*;
pub(crate) use storage::is_mere_address;
pub(crate) use structs::{Reprojected, address_layout, are_named_apart, behind_pointers, reproject};
pub(crate) use text::*;

/// The buffer half of a slot.
pub(crate) const BUF: &str = "buf";
/// The offset half of a slot, counted in units of the pointee type.
pub(crate) const OFF: &str = "off";
/// The byte offset of an interior struct or tuple field within its enclosing aggregate.
pub(crate) const FIELD_OFF: &str = "fo";
/// The enclosing aggregate byte size carried on raw field pointers for `container_of`.
pub(crate) const FIELD_SIZE: &str = "fs";
/// The enclosing aggregate leaf layout carried on raw field pointers for `container_of`.
pub(crate) const FIELD_LEAVES: &str = "fl";
/// The element count a window slot spans.
pub(crate) const WINDOW: &str = "w";
/// The length of a fat slice pointer.
pub(crate) const LEN: &str = "len";
/// The data half of a fat trait object pointer.
pub(crate) const PTR: &str = "ptr";
/// The vtable half of a fat trait object pointer.
pub(crate) const META: &str = "meta";

// ---------------------------------------------------------------------------------------------
// Building and taking apart the records
// ---------------------------------------------------------------------------------------------

/// `{ buf, off }`: a pointer to `buf[off]`.
pub(crate) fn slot(buf: Expr, off: Expr) -> Expr {
    jsast::object_of(vec![(BUF, buf), (OFF, off)])
}

/// `{ buf, off, fo }`: a pointer to the named field `name` at byte `offset` of `buf`.
pub(crate) fn field_slot(buf: Expr, name: String, offset: u64) -> Expr {
    field_slot_key(buf, jsast::string(name), offset, None)
}

/// `{ buf, off, fo, fs?, fl? }`: a pointer to a struct or tuple field at byte `offset` of `buf`.
pub(crate) fn field_slot_key(
    buf: Expr,
    key: Expr,
    offset: u64,
    owner: Option<(u64, Expr)>,
) -> Expr {
    let mut entries = vec![(BUF, buf), (OFF, key), (FIELD_OFF, jsast::num(offset as f64))];
    if let Some((size, leaves)) = owner {
        entries.push((FIELD_SIZE, jsast::num(size as f64)));
        entries.push((FIELD_LEAVES, leaves));
    }
    jsast::object_of(entries)
}

/// The slot that names an assignable place, or `None` for any other value.
///
/// A reborrow, `&*p`: the place is `p.buf[p.off]`, and the slot naming it is `p` itself. Rebuilding
/// `{ buf: p.buf, off: p.off }` would answer the same for a dereference and lose whatever else the record
/// carried -- a scale, a window.
pub(crate) fn to_place(place: &Expr) -> Option<Expr> {
    match place {
        Expr::Index(base, key) => match (&**base, &**key) {
            (Expr::Member(buffer, buf), Expr::Member(offset, off))
                if buf == BUF && off == OFF && buffer == offset =>
            {
                Some((**buffer).clone())
            }
            (base, key) => Some(slot(base.clone(), key.clone())),
        },
        Expr::Member(base, name) => Some(slot((**base).clone(), jsast::string(name.clone()))),
        _ => None,
    }
}

/// The array that a pointer to `[E; width]` names, whichever form it has.
pub(crate) fn array_ref(pointer: Expr, width: u64, elem_size: Option<u64>) -> Expr {
    let mut args = vec![pointer, jsast::num(width as f64)];
    if let Some(es) = elem_size.filter(|&es| es > 0) {
        args.push(jsast::num(es as f64));
    }
    jsast::rt_call("array_ref", args)
}

/// `{ buf, off, w }`: a pointer to the `width` elements starting at `buf[off]`.
///
/// This is what `p as *const [E; N]` produces. The window is how a pointer to an array of
/// elements stays inside the buffer those elements live in, rather than copying them out.
pub(crate) fn window_slot(buf: Expr, off: Expr, width: u64) -> Expr {
    jsast::object_of(vec![(BUF, buf), (OFF, off), (WINDOW, jsast::num(width as f64))])
}

/// `{ buf, off, len }`: a fat pointer to `len` elements starting at `buf[off]`.
pub(crate) fn fat_slice(buf: Expr, off: Expr, len: Expr) -> Expr {
    jsast::object_of(vec![(BUF, buf), (OFF, off), (LEN, len)])
}

/// `{ ptr, meta }`: a fat pointer to a trait object.
pub(crate) fn fat_dyn(data: Expr, meta: Expr) -> Expr {
    jsast::object_of(vec![(PTR, data), (META, meta)])
}

/// `p.buf`.
pub(crate) fn slot_buf(pointer: Expr) -> Expr {
    jsast::member(pointer, BUF)
}

/// `p.off`.
pub(crate) fn slot_off(pointer: Expr) -> Expr {
    jsast::member(pointer, OFF)
}

/// `p.len`, the length of a fat slice pointer.
pub(crate) fn slot_len(pointer: Expr) -> Expr {
    jsast::member(pointer, LEN)
}

/// `p.buf[p.off]`: the place a slot points at, as an assignable JavaScript expression.
///
/// `pointer` is evaluated twice, so a caller holding anything but a local or a field hoists it
/// into a temporary first ([`FnCx::temp`]).
pub(crate) fn slot_element(pointer: Expr) -> Expr {
    jsast::index(slot_buf(pointer.clone()), slot_off(pointer))
}

// ---------------------------------------------------------------------------------------------
// Reading and writing through a pointer
// ---------------------------------------------------------------------------------------------

/// Whether a *raw* pointer to `pointee` is a slot record.
///
/// True for every sized pointee except a zero sized one (a pointer to which is an address) and
/// `str` (which is a JavaScript string); false for an unsized pointee, whose pointer is fat.
///
/// A *reference* is narrower: it is a slot exactly when `!is_indirect(pointee)`, because a
/// reference to an aggregate keeps the aggregate's own identity instead. [`is_slot`] asks the
/// question of a whole pointer type, which is the form the place walk has in hand.
pub(crate) fn is_slot_pointee<'tcx>(tcx: TyCtxt<'tcx>, pointee: Ty<'tcx>) -> bool {
    let pointee = peel_pattern(pointee);
    if matches!(pointee.kind(), ty::Str) {
        return false;
    }
    match tcx.layout_of(typing_env().as_query_input(pointee)) {
        Ok(layout) => layout.is_sized() && !layout.is_zst(),
        Err(_) => false,
    }
}

/// Whether a value of pointer type `pointer_ty` is a slot record, so that `*p` is `p.buf[p.off]`.
///
/// The two halves of the ref/raw split, in one question: a raw pointer is a slot wherever
/// [`is_slot_pointee`] says so, and a reference is a slot only where the pointee has no JS object
/// of its own to be. Anything that is not a pointer is not a slot.
///
/// The type is asked in the shape its JavaScript value has, so a wrapper that *is* the pointer
/// inside it answers the way that pointer does: a `Box<T>` is the raw pointer it owns
/// (`value/`), and `*b` is therefore `b.buf[b.off]` like any other dereference of one.
pub(crate) fn is_slot<'tcx>(tcx: TyCtxt<'tcx>, pointer_ty: Ty<'tcx>) -> bool {
    match peel_pattern(crate::value::peel_transparent(tcx, pointer_ty)).kind() {
        ty::Ref(_, pointee, _) => !is_indirect(tcx, pointee) && is_slot_pointee(tcx, pointee),
        ty::RawPtr(pointee, _) => is_slot_pointee(tcx, pointee),
        _ => false,
    }
}

/// The size of `ty` in bytes, or `None` when it has no layout or no statically known size.
///
/// This is the scale a byte offset is measured in and the multiplier [`addr`] applies, so the
/// operations that need it need it exactly.
pub(crate) fn size_of<'tcx>(tcx: TyCtxt<'tcx>, ty: Ty<'tcx>) -> Option<u64> {
    let layout = tcx.layout_of(typing_env().as_query_input(ty)).ok()?;
    layout.is_sized().then(|| layout.size.bytes())
}

/// The alignment of `ty` in bytes, or 1 when it has no layout.
pub(crate) fn align_of<'tcx>(tcx: TyCtxt<'tcx>, ty: Ty<'tcx>) -> u64 {
    tcx.layout_of(typing_env().as_query_input(ty)).map(|layout| layout.align.bytes()).unwrap_or(1).max(1)
}

/// The dangling pointer a place of a zero sized `ty` is: an alignment, as `__rt._dangling` holds it.
pub(crate) fn dangling<'tcx>(tcx: TyCtxt<'tcx>, ty: Ty<'tcx>) -> Expr {
    jsast::rt_call("_dangling", vec![jsast::num(align_of(tcx, ty) as f64)])
}
