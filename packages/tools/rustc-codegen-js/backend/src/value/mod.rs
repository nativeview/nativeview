//! How Rust values are represented in JavaScript, and the small type queries the MIR walk needs
//! to decide between those representations.
//!
//! The representation follows `CONTRACT.md`:
//!
//! * `i8..=i32`, `u8..=u32`, `isize`/`usize`, `char`, `f32`/`f64` are JS numbers, `bool` is a JS
//!   boolean, `&str` is a JS string.
//! * `i64`/`u64`/`i128`/`u128` are JS **BigInt**s — see `numeric`.
//! * A struct is an object keyed by field name; a field whose name is a number (a tuple struct)
//!   is keyed `_0`, `_1`, ... so the key stays a plain identifier.
//! * Tuples, arrays and closure environments are JS arrays.
//! * An enum is one of three things, and which one follows from its declaration: see [`EnumRepr`].
//! * `()` and zero sized values are `undefined`.
//!
//! # References
//!
//! One rule, chosen so that a `Deref` never has to know where the reference came from:
//!
//! * A reference to a place whose type is *indirect* (anything whose JS value is an object with
//!   identity: structs, tuples, arrays, enums, closures, `str`, and every zero sized type) **is
//!   that same JS value**. `Deref` of it is a no-op, and mutation through it works because JS
//!   objects have reference semantics.
//! * A reference to a place whose type is *direct* (a number, a boolean, a pointer — everything
//!   whose JS value carries no identity) is a `{ buf, off }` **slot** naming the place, and
//!   `Deref` of it is the assignable expression `p.buf[p.off]`. `ptr/` owns that model, and
//!   `CONTRACT.md`'s "Pointers" section is its specification.
//!
//! A local whose address is taken and whose type is direct has no place for a slot to name, so it
//! is **boxed**: declared `let x = []` and used as `x[0]` (`body/uses.rs`, `base/`). That replaces
//! the accessor objects (`{ get, set }`) earlier stages emitted, and with them the last of the
//! contract's cells.

use rustc_abi::{FIRST_VARIANT, FieldIdx, Size, TagEncoding, VariantIdx, Variants};
use rustc_middle::ty::{self, AdtDef, Ty, TyCtxt};

use crate::jsast::{self, Expr};
use crate::naming::Namer;

mod enums;
mod field;
mod int;

pub(crate) use enums::*;
pub(crate) use field::*;
pub(crate) use int::*;

/// The typing environment every query in this backend runs in: everything is monomorphic by the
/// time codegen sees it.
pub(crate) fn typing_env<'tcx>() -> ty::TypingEnv<'tcx> {
    ty::TypingEnv::fully_monomorphized()
}

/// Strips the pattern off a pattern type, which is represented exactly like its base type.
///
/// `NonNull<T>` is a struct over `pattern_type!(*const T is !null)`, so real `core` puts a
/// `ty::Pat` in the path of anything that touches a `NonNull` — the caller `Location`'s file name,
/// `fmt::Arguments`, every `Option<&T>` niche. A pattern only restricts which values inhabit the
/// type; it changes neither the layout nor the JavaScript value, so every representation question
/// is asked of the base type.
pub(crate) fn peel_pattern<'tcx>(mut ty: Ty<'tcx>) -> Ty<'tcx> {
    while let ty::Pat(base, _) = ty.kind() {
        ty = base;
    }
    ty
}

/// Whether `def` is `alloc::rc::RcInner` or `alloc::sync::ArcInner` (checked by crate + item name,
/// never by field names, so user structs with `strong`/`weak` fields are never misclassified).
pub(crate) fn is_rc_inner_adt<'tcx>(tcx: TyCtxt<'tcx>, def: AdtDef<'tcx>) -> bool {
    def.is_struct()
        && tcx.crate_name(def.did().krate).as_str() == "alloc"
        && matches!(tcx.item_name(def.did()).as_str(), "RcInner" | "ArcInner")
}

/// Whether `ty` (after peeling transparent wrappers and patterns) is `RcInner` or `ArcInner`.
pub(crate) fn is_rc_inner_ty<'tcx>(tcx: TyCtxt<'tcx>, ty: Ty<'tcx>) -> bool {
    let ty = peel_pattern(peel_transparent(tcx, ty));
    matches!(ty.kind(), ty::Adt(def, _) if is_rc_inner_adt(tcx, def))
}

/// Whether values of `ty` occupy no space, and so are `undefined` in JavaScript.
pub(crate) fn is_zst<'tcx>(tcx: TyCtxt<'tcx>, ty: Ty<'tcx>) -> bool {
    match tcx.layout_of(typing_env().as_query_input(ty)) {
        Ok(layout) => layout.is_zst(),
        Err(_) => false,
    }
}

/// The field a **transparent** aggregate is represented as, together with its index.
///
/// Two shapes qualify, for the same reason: the aggregate holds exactly its field's bits, so it
/// *is* the field rather than an object wrapping it.
///
/// * A **union** with exactly one non-zero-sized field. `MaybeUninit<T>` is its `ManuallyDrop<T>`
///   rather than an object with a `value` key, and `MaybeUninit::uninit()` — which names the zero
///   sized arm — is `undefined`.
/// * A **`repr(transparent)` struct**, whose one non-1-ZST field the representation is guaranteed
///   to be. `NonNull<T>` is the pointer inside it, `ManuallyDrop<T>` is its `T`, and `NonZero<u32>`
///   is a number.
/// * A **`Box<T, A>`** whose allocator is zero sized, which is every `Box` in a program with one
///   global allocator. A box *is* the pointer it owns: `Box::new` allocates, casts and writes, and
///   a `Box<[T]>` or a `Box<dyn Trait>` is exactly the fat pointer that names the allocation.
///   Rust does not call a box `repr(transparent)`, because a box is a language item rather than a
///   library type, but it holds nothing else.
///
/// The struct half is what makes a buffer of them a buffer of what they wrap: `core::fmt` builds
/// its digit buffer out of `[MaybeUninit<u8>; N]`, which is a union over `ManuallyDrop<u8>` over
/// `MaybeDangling<u8>` — two `repr(transparent)` structs — and hands it to
/// `str::from_utf8_unchecked` as bytes. Wrapper objects where bytes are owed is a silent
/// miscompilation rather than a rejection.
///
/// An ordinary newtype keeps its object form: a struct is transparent when it *says* it is, or when
/// [its layout leaves it no room to differ](layout_identical_newtype). The field count alone is
/// never enough.
pub(crate) fn transparent_field_indexed<'tcx>(
    tcx: TyCtxt<'tcx>,
    ty: Ty<'tcx>,
) -> Option<(FieldIdx, Ty<'tcx>)> {
    let peeled = peel_pattern(ty);
    let ty::Adt(def, args) = peeled.kind() else { return None };
    if !def.is_union() && !def.is_struct() {
        return None;
    }
    let mut live = def.non_enum_variant().fields.iter_enumerated().filter_map(|(index, field)| {
        let field_ty = tcx.normalize_erasing_regions(typing_env(), field.ty(tcx, args));
        (!is_zst(tcx, field_ty)).then_some((index, field_ty))
    });
    let field = live.next()?;
    if live.next().is_some() {
        return None;
    }
    let qualifies = def.is_union()
        || def.repr().transparent()
        || def.is_box()
        || is_atomic_adt(tcx, def)
        || tcx.is_lang_item(def.did(), rustc_attr_ir::lang_items::LangItem::DynMetadata)
        || layout_identical_newtype(tcx, peeled, def, field.0, field.1);
    qualifies.then_some(field)
}

/// Whether `def` is `core::sync::atomic::Atomic<T>` (`#[rustc_diagnostic_item = "Atomic"]`).
///
/// JavaScript is single-threaded per realm, so `Atomic<T>` carries no extra state beyond its
/// single `UnsafeCell<T::Storage>` field. Treating it as transparent lets `Atomic<usize>` stay a
/// plain JS number (just like `Cell<usize>` and `UnsafeCell<usize>`) and prevents `Atomic<usize>`
/// from acting as a cross-`Arc` hub in `ByteSet` classification.
fn is_atomic_adt<'tcx>(tcx: TyCtxt<'tcx>, def: AdtDef<'tcx>) -> bool {
    tcx.get_diagnostic_name(def.did()).is_some_and(|sym| sym.as_str() == "Atomic")
}

/// Whether a **packed newtype** holds exactly its field's bytes, and so is that field here.
///
/// `#[repr(packed)] struct W<T>(T)` differs from a `repr(transparent)` one in a single respect: its
/// alignment is 1 rather than the field's. This model has no alignment at all -- a value is a
/// JavaScript value, not bytes at an address -- so once the size and the field offset match, there
/// is nothing left for the wrapper to be that its field is not.
///
/// `core::ptr::Unaligned<T>` is why this exists. `read_unaligned` casts a `*const T` to a
/// `*const Unaligned<T>`, reads it, and transmutes the wrapper away; `write_unaligned` wraps and
/// writes. Both are the identity here, but only because construction, field reads, cloning and the
/// pointer cast all agree that the wrapper *is* the field. Answering the pointer cast alone would
/// leave `write_unaligned` storing a wrapper object into a place the rest of the program reads as a
/// number, which is a silent wrong answer rather than a rejection.
///
/// The check is deliberately narrow. `pack` is what separates this from every ordinary newtype: a
/// plain `struct Meters(f64)` is layout-identical to its field too, and keeps its object form,
/// because nothing about it says the two are interchangeable.
fn layout_identical_newtype<'tcx>(
    tcx: TyCtxt<'tcx>,
    ty: Ty<'tcx>,
    def: AdtDef<'tcx>,
    index: FieldIdx,
    field_ty: Ty<'tcx>,
) -> bool {
    if def.repr().pack.is_none() {
        return false;
    }
    let (Ok(layout), Ok(field_layout)) = (
        tcx.layout_of(typing_env().as_query_input(ty)),
        tcx.layout_of(typing_env().as_query_input(field_ty)),
    ) else {
        return false;
    };
    layout.is_sized()
        && field_layout.is_sized()
        && layout.size == field_layout.size
        && layout.fields.offset(index.as_usize()) == Size::ZERO
}

/// The field a [transparent aggregate](transparent_field_indexed) is represented as, if it has one.
pub(crate) fn transparent_field<'tcx>(tcx: TyCtxt<'tcx>, ty: Ty<'tcx>) -> Option<Ty<'tcx>> {
    transparent_field_indexed(tcx, ty).map(|(_, field_ty)| field_ty)
}

/// The **unsized tail** of a struct that has one, together with the index of the field holding it.
///
/// A struct whose last field is unsized is unsized itself, and it is neither a slice nor a trait
/// object: it is a record with a run of elements at the end of it. A pointer to one is therefore a
/// fat pointer of its own -- `{ ptr, meta }`, the record and the tail's metadata, the shape
/// `&dyn Trait` already has (CONTRACT.md, "Pointers"). `place.rs` walks through it, `unsize.rs`
/// builds it and `intrinsics/` measures it.
///
/// `core`'s `array::IntoIter` is why this exists: it holds a
/// `PolymorphicIter<[MaybeUninit<T>; N]>` and unsizes a reference to it to
/// `&mut PolymorphicIter<[MaybeUninit<T>]>` for every operation, so `for x in [a, b, c]` reaches
/// this shape.
///
/// `None` for a sized type, for a slice, a `str` or a `dyn` (which are their own fat forms rather
/// than records carrying one) and for an enum (no variant of which may have an unsized field). A
/// transparent wrapper answers the way the type inside it does, so a
/// `ManuallyDrop<PolymorphicIter<[T]>>` is a record with a tail like the type it wraps.
pub(crate) fn unsized_tail_indexed<'tcx>(
    tcx: TyCtxt<'tcx>,
    ty: Ty<'tcx>,
) -> Option<(FieldIdx, Ty<'tcx>)> {
    let ty = peel_pattern(peel_transparent(tcx, ty));
    let ty::Adt(def, args) = ty.kind() else { return None };
    if !def.is_struct() {
        return None;
    }
    let variant = def.non_enum_variant();
    let index = variant.fields.next_index().index().checked_sub(1)?;
    let index = FieldIdx::from_usize(index);
    let tail = tcx.normalize_erasing_regions(typing_env(), variant.fields[index].ty(tcx, args));
    (!tail.is_sized(tcx, typing_env())).then_some((index, tail))
}

/// The [unsized tail](unsized_tail_indexed) of a struct that has one.
pub(crate) fn unsized_tail<'tcx>(tcx: TyCtxt<'tcx>, ty: Ty<'tcx>) -> Option<Ty<'tcx>> {
    unsized_tail_indexed(tcx, ty).map(|(_, tail)| tail)
}

/// Peels transparent wrappers and nested unsized-tail structs down to the leaf unsized tail
/// (e.g. `RefCell<dyn FnMut()>` -> `UnsafeCell<dyn FnMut()>` -> `dyn FnMut()`).
pub(crate) fn leaf_unsized_tail<'tcx>(tcx: TyCtxt<'tcx>, mut ty: Ty<'tcx>) -> Ty<'tcx> {
    for _ in 0..16 {
        ty = peel_pattern(peel_transparent(tcx, ty));
        match unsized_tail(tcx, ty) {
            Some(tail) => ty = tail,
            None => break,
        }
    }
    ty
}

/// Whether a **union** is among the transparent wrappers `ty` peels down through.
///
/// The two halves of [`transparent_field_indexed`] agree on the value and differ on one thing: a
/// union's value may be *nothing at all*. `MaybeUninit::uninit()` is `undefined`, so anything that
/// has to cope with an uninitialized value — the directness rule below, and the clone — asks this
/// rather than whether a wrapper was peeled.
pub(crate) fn crosses_transparent_union<'tcx>(tcx: TyCtxt<'tcx>, mut ty: Ty<'tcx>) -> bool {
    for _ in 0..16 {
        if matches!(peel_pattern(ty).kind(), ty::Adt(def, _) if def.is_union()) {
            return true;
        }
        match transparent_field(tcx, ty) {
            Some(field) => ty = field,
            None => return false,
        }
    }
    false
}

/// `ty` with every [transparent wrapper](transparent_field_indexed) peeled off: the type whose
/// JavaScript representation a value of `ty` actually has.
///
/// The bound is belt and braces — a type cannot contain itself by value — and keeps a malformed
/// type from spinning here.
pub(crate) fn peel_transparent<'tcx>(tcx: TyCtxt<'tcx>, mut ty: Ty<'tcx>) -> Ty<'tcx> {
    for _ in 0..16 {
        match transparent_field(tcx, ty) {
            Some(field) => ty = field,
            None => break,
        }
    }
    ty
}

/// Whether a reference to a place of this type is the place's own JS value (and `Deref` a no-op).
///
/// See the module documentation: everything except the JS primitives is indirect.
///
/// A pointer — a reference or a raw one — is **direct**, and deliberately so. A `{ buf, off }`
/// slot record is an object, but it is an *immutable* one: [`crate::ptr::add`] builds a new record
/// rather than moving `off`, so the record has no identity worth preserving. Treating it as
/// indirect is what used to make `*p = q` on a `&mut &mut T` overwrite the *pointee* of `*p` with
/// the pointee of `q` instead of re-pointing `*p`, which is a silent miscompile; a pointer to a
/// pointer is a slot like any other, and the store through it is an assignment.
///
/// A pattern type is its base type (see [`peel_pattern`]), so `NonNull`'s field answers the same
/// way the `*const T` inside it does.
///
/// A **transparent union is direct**, whatever its field is, and for the same reason a pointer is:
/// its value carries no identity worth preserving. `MaybeUninit::uninit()` is `undefined`, so a
/// value of one may be *nothing at all* — and a reference that is "the object itself" has nowhere
/// to point when there is no object. As a slot it always has somewhere: `mu.write(v)` is
/// `p.buf[p.off] = v`, which works over an uninitialized place and is seen by every alias of it.
///
/// A transparent *struct* is exactly its field here as everywhere else, so it is direct when the
/// field is: `NonNull<T>` is a pointer, `NonZero<u32>` is a number, and `ManuallyDrop<Point>` is
/// the object a `Point` is.
///
/// An enum whose every variant is fieldless is a number or a string ([`EnumRepr`]) and so is
/// **direct** for the same reason a `bool` is. A reference to a local of one therefore needs the
/// local boxed, which `body/uses.rs` arranges. An enum with a payload keeps an object, and with it the
/// identity a write through a reference to it depends on.
pub(crate) fn is_indirect<'tcx>(tcx: TyCtxt<'tcx>, ty: Ty<'tcx>) -> bool {
    if crosses_transparent_union(tcx, ty) {
        return false;
    }
    if is_primitive_enum(tcx, ty) {
        return false;
    }
    !matches!(
        peel_pattern(peel_transparent(tcx, ty)).kind(),
        ty::Int(_)
            | ty::Uint(_)
            | ty::Float(_)
            | ty::Bool
            | ty::Char
            | ty::FnPtr(..)
            | ty::Ref(..)
            | ty::RawPtr(..)
    )
}
