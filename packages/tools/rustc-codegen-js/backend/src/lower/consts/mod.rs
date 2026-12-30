//! The JavaScript values of constants, out of their bytes.
//!
//! An [`IrConst::RawAlloc`](crate::ir::body::IrConst) is the bytes of a value and the allocations that
//! the pointers among them point into. A type that lives in linear memory is the address of those bytes
//! there; any other is built as the object model has it. The two meet at every pointer: what it points
//! at is in linear memory or is not, however deep in a constant the pointer is (`pointer.rs`).

mod pointer;
#[cfg(test)]
mod tests;

use super::lin_static::LinStaticPool;
use super::mem::{is_linear_aggregate, load_linear_pooled};
use crate::classify::{ByteSet, peel_transparent_id};
use crate::constant::bytes::{INLINE_LIMIT, encode};
use crate::ir::body::{IrReloc, IrRelocTarget};
use crate::ir::types::{EnumByteLayout, EnumJsRepr, Int, ScalarKind, Tagged};
use crate::ir::{TypeId, TypeKind, TypeTable};
use crate::item::JsName;
use crate::jsast::{self, Expr};

/// The bytes of an allocation, the runs of them that nothing was written to, and what the pointers
/// among them point into.
#[derive(Clone, Copy)]
pub(super) struct Mem<'a> {
    pub(super) bytes: &'a [u8],
    pub(super) unwritten: &'a [(u32, u32)],
    pub(super) relocs: &'a [IrReloc],
    pub(super) align: u32,
}

impl<'a> Mem<'a> {
    /// What the pointer at byte `at` points into, if there is one.
    fn target(&self, at: usize) -> Option<&'a IrRelocTarget> {
        let found = self.relocs.iter().find(|reloc| reloc.offset as usize == at)?;
        Some(&found.target)
    }

    /// Whether nothing was written to any of the `size` bytes from `at` on.
    fn is_unwritten(&self, at: usize, size: usize) -> bool {
        let covers = |&(from, to): &(u32, u32)| from as usize <= at && at + size <= to as usize;
        size > 0 && self.unwritten.iter().any(covers)
    }

    fn word(&self, at: usize) -> Option<u32> {
        let bytes = self.bytes.get(at..at.checked_add(4)?)?;
        Some(u32::from_le_bytes(bytes.try_into().ok()?))
    }
}

/// A run of elements as an array, and how many there are.
struct Elements {
    buf: Expr,
    len: usize,
}

impl From<Elements> for Expr {
    fn from(Elements { buf, len }: Elements) -> Expr {
        crate::ptr::fat_slice(buf, jsast::num(0), jsast::num(len as f64))
    }
}

/// Builds the values of constants.
pub(super) struct Constants<'a, 'p> {
    types: &'a TypeTable,
    byte_set: &'a ByteSet,
    /// The statics of the ring this is about ([`crate::ring`]).
    ring: &'a [JsName],
    /// Shares allocations and element kinds with the rest of the program, if there is one.
    pool: Option<&'p mut LinStaticPool>,
    refused: Option<String>,
}

impl<'a, 'p> Constants<'a, 'p> {
    pub(super) fn new(
        types: &'a TypeTable,
        byte_set: &'a ByteSet,
        pool: Option<&'p mut LinStaticPool>,
    ) -> Self {
        Constants { types, byte_set, ring: &[], pool, refused: None }
    }

    pub(super) fn in_ring(self, ring: &'a [JsName]) -> Self {
        Constants { ring, ..self }
    }

    /// Why a part of what was built cannot be, if there is one.
    pub(super) fn refused(self) -> Option<String> {
        self.refused
    }

    fn unsupported(&mut self, why: String) -> Expr {
        self.refused = Some(why);
        jsast::undefined()
    }

    /// The constant of type `ty` that `mem` is.
    pub(super) fn build(&mut self, ty: TypeId, mem: Mem<'_>) -> Expr {
        if is_linear_aggregate(self.types, self.byte_set, ty) {
            return self.linear(mem, Some(ty), 0);
        }
        self.value(ty, mem, 0).unwrap_or_else(|| {
            let addr = self.linear(mem, Some(ty), 0);
            load_linear_pooled(self.types, self.byte_set, ty, addr, self.pool.as_deref_mut())
        })
    }

    /// The value of type `ty` at byte `at` in the object model, if it has one there.
    fn value(&mut self, ty: TypeId, mem: Mem<'_>, at: usize) -> Option<Expr> {
        let info = self.types.get(ty)?;
        if !info.is_sized {
            return None;
        }
        if matches!(info.kind, TypeKind::Array { len: 0, .. }) {
            return Some(jsast::array(Vec::new()));
        }
        if info.is_zst || info.size == 0 {
            return Some(jsast::undefined());
        }
        let bytes = mem.bytes.get(at..at.checked_add(info.size as usize)?)?;
        // As the object model has it (`rvalue::uninit`): not a zero, which would be a value.
        if matches!(info.kind, TypeKind::Union { .. }) && mem.is_unwritten(at, bytes.len()) {
            let within = peel_transparent_id(self.types, ty);
            return Some(match self.types.get(within)?.kind {
                TypeKind::Array { len, .. } => holes(len),
                _ => jsast::undefined(),
            });
        }
        match &info.kind {
            TypeKind::Scalar(ScalarKind::FnPtr) => match mem.target(at)? {
                IrRelocTarget::Fn(name) => Some(jsast::id(name.as_str())),
                IrRelocTarget::ClosureOnceFn(name) => {
                    Some(super::operand::closure_once_wrapper(name.as_str()))
                }
                _ => None,
            },
            TypeKind::Scalar(scalar) => scalar.literal(read_le_uint(bytes)?),
            TypeKind::Ptr { .. } => self.pointer(ty, mem, at),
            TypeKind::Struct { fields, transparent_field: Some(index), .. }
            | TypeKind::Union { fields, transparent_field: Some(index) } => {
                let field = fields.get(*index)?;
                self.value(field.ty, mem, at + field.offset as usize)
            }
            TypeKind::Struct { fields, transparent_field: None, .. } => {
                Some(jsast::object(self.fields(fields, mem, at)?))
            }
            TypeKind::Tuple { fields } => {
                let parts = fields.iter().map(|f| self.value(f.ty, mem, at + f.offset as usize));
                Some(jsast::array(parts.collect::<Option<_>>()?))
            }
            TypeKind::Array { elem, len } => Some(self.elements(*elem, mem, at, *len as usize)?.buf),
            TypeKind::Enum { .. } => {
                let of = info.kind.tagged()?;
                let index = active_variant(of, mem, at)?;
                let variant = of.variants.get(index as usize)?;
                let tag = super::operand::variant_tag(of, index);
                match of.js_repr {
                    EnumJsRepr::Number | EnumJsRepr::Tag { fieldless: true } => Some(tag),
                    EnumJsRepr::Tag { fieldless: false } => {
                        let mut entries = vec![(crate::value::tag_key().to_owned(), tag)];
                        entries.extend(self.fields(&variant.fields, mem, at)?);
                        Some(jsast::object(entries))
                    }
                    EnumJsRepr::State => None,
                }
            }
            _ => None,
        }
    }

    /// The fields of a record at byte `at`, without the zero sized ones.
    fn fields(
        &mut self,
        fields: &[crate::ir::types::FieldLayout],
        mem: Mem<'_>,
        at: usize,
    ) -> Option<Vec<(String, Expr)>> {
        let types = self.types;
        let is_there = |ty| types.get(ty).is_none_or(|info| !info.is_zst);
        let live = fields.iter().filter(|field| is_there(field.ty));
        live.map(|field| {
            let value = self.value(field.ty, mem, at + field.offset as usize)?;
            Some((field.name.clone(), value))
        })
        .collect()
    }

    fn is_array(&self, ty: TypeId) -> bool {
        let info = self.types.get(peel_transparent_id(self.types, ty));
        info.is_some_and(|info| matches!(info.kind, TypeKind::Array { .. }))
    }

    /// The `len` values of type `elem` from byte `at` on.
    fn elements(&mut self, elem: TypeId, mem: Mem<'_>, at: usize, len: usize) -> Option<Elements> {
        let info = self.types.get(elem)?;
        let is_byte = matches!(
            info.kind,
            TypeKind::Scalar(ScalarKind::Int(Int { bits: 8, signed: false }))
        );
        let stride = info.size as usize;
        let is_union = matches!(info.kind, TypeKind::Union { .. });
        let buf = if is_union && !self.is_array(elem) && mem.is_unwritten(at, stride * len) {
            holes(len as u64)
        } else if is_byte && len > INLINE_LIMIT {
            encode(mem.bytes.get(at..at.checked_add(len)?)?, jsast::string)
        } else {
            let elements = (0..len).map(|index| self.value(elem, mem, at + index * stride));
            jsast::array(elements.collect::<Option<_>>()?)
        };
        Some(Elements { buf, len })
    }
}

/// An array of the length `len` with nothing in it.
fn holes(len: u64) -> Expr {
    jsast::call(jsast::id("Array"), vec![jsast::num(len as f64)])
}

/// The object model value of a `ty` whose bytes are all zero, if it has one.
fn zero_value(types: &TypeTable, ty: TypeId) -> Option<Expr> {
    let bytes = vec![0; types.get(ty)?.size as usize];
    // No pointer in it points at anything.
    let nowhere = ByteSet::default();
    let mem = Mem { bytes: &bytes, unwritten: &[], relocs: &[], align: 1 };
    Constants::new(types, &nowhere, None).value(ty, mem, 0)
}

/// `() => <zero>`, or `null` for a `ty` that has none (`alloc_support::zero_factory`).
pub(super) fn zero_factory(types: &TypeTable, ty: TypeId) -> Expr {
    zero_value(types, ty).map_or_else(jsast::null, |zero| jsast::arrow(Vec::new(), zero))
}

/// What `vec_alloc_zeroed` fills a vector of `ty`s with: a primitive, or a [`zero_factory`]
/// (`alloc_support::vec_zero_arg`).
pub(super) fn vec_zero_arg(types: &TypeTable, ty: TypeId) -> Expr {
    match zero_value(types, ty) {
        Some(zero) if types.get(ty).is_some_and(|info| info.is_indirect_js) => {
            jsast::arrow(Vec::new(), zero)
        }
        zero => zero.unwrap_or_else(jsast::null),
    }
}

/// The names a value of the struct `ty` has (`alloc_support::shape`).
pub(super) fn shape(types: &TypeTable, ty: TypeId) -> Option<Expr> {
    let ty = super::cast::peel_transparent(types, ty);
    let TypeKind::Struct { fields, .. } = &types.get(ty)?.kind else { return None };
    let is_there = |ty| types.get(ty).is_some_and(|info| !info.is_zst);
    let names = fields.iter().filter(|field| is_there(field.ty));
    Some(jsast::object(names.map(|field| (field.name.clone(), jsast::num(0))).collect()))
}

/// The zeroed fields of the unsized struct `ty` that come before its tail, and the keys that lead
/// to the headers nested in it (`alloc_support::retype_rc`).
pub(super) fn header_value(types: &TypeTable, ty: TypeId, path: &mut Vec<Expr>) -> Option<Expr> {
    let ty = super::cast::peel_transparent(types, ty);
    let TypeKind::Struct { fields, unsized_tail: Some(tail), .. } = &types.get(ty)?.kind else {
        return None;
    };
    let mut entries = Vec::with_capacity(fields.len());
    for (index, field) in fields.iter().enumerate() {
        let info = types.get(field.ty)?;
        if index != *tail {
            if !info.is_zst {
                entries.push((field.name.clone(), zero_value(types, field.ty)?));
            }
        } else if crate::ptr::DstLayout::get(types, field.ty)?.has_header() {
            path.push(jsast::string(field.name.clone()));
            entries.push((field.name.clone(), header_value(types, field.ty, path)?));
        }
    }
    Some(jsast::object(entries))
}

fn read_le_uint(slice: &[u8]) -> Option<u128> {
    if slice.len() > 16 {
        return None;
    }
    let mut val = 0u128;
    for (i, &b) in slice.iter().enumerate() {
        val |= u128::from(b) << (i * 8);
    }
    Some(val)
}

/// The variant that the enum at byte `at` is in.
fn active_variant(of: Tagged<'_>, mem: Mem<'_>, at: usize) -> Option<u32> {
    // The tag, and what the bits of its width are of any other number.
    let read = |offset: u32, size: u8| {
        let start = at + offset as usize;
        let raw = read_le_uint(mem.bytes.get(start..start + usize::from(size))?)?;
        Some((raw, u128::MAX >> (128 - u32::from(size) * 8)))
    };
    match of.byte_layout {
        EnumByteLayout::Empty => None,
        EnumByteLayout::Single { variant } => Some(*variant),
        EnumByteLayout::Direct { tag_offset, tag_size, .. } => {
            let (raw, mask) = read(*tag_offset, *tag_size)?;
            // A tag that is wider than the discriminants has their sign in its upper bits.
            let mask = mask & (u128::MAX >> (128 - of.discr.bits));
            let index = of.variants.iter().position(|variant| (variant.discr ^ raw) & mask == 0)?;
            Some(index as u32)
        }
        EnumByteLayout::Niche {
            tag_offset,
            tag_size,
            untagged_variant,
            niche_start,
            niche_end,
            niche_value_start,
        } => {
            if mem.target(at + *tag_offset as usize).is_some() {
                return Some(*untagged_variant);
            }
            let (raw, mask) = read(*tag_offset, *tag_size)?;
            let distance = raw.wrapping_sub(*niche_value_start) & mask;
            let is_niche = distance <= u128::from(niche_end.saturating_sub(*niche_start));
            Some(if is_niche { *niche_start + distance as u32 } else { *untagged_variant })
        }
    }
}
