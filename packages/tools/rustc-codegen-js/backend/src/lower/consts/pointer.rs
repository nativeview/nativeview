//! Pointers in constants, and the allocations in linear memory that they point at.

use super::super::lin_static::build_lin_static_call;
use super::super::mem::{addr_offset, elem_kind_pooled, rt_member};
use super::super::operand::closure_once_wrapper;
use super::{Constants, Elements, Mem};
use crate::classify::peel_transparent_id;
use crate::ir::body::{IrReloc, IrRelocTarget};
use crate::ir::types::ScalarKind;
use crate::ir::{TypeId, TypeKind};
use crate::item::JsName;
use crate::jsast::{self, Expr};
use crate::ptr::{array_in_static, fat_dyn, place_in_static, slot, static_slice};

/// A pointer type taken apart.
#[derive(Clone, Copy)]
struct Pointer {
    pointee: TypeId,
    is_raw: bool,
    /// What the pointer counts in: the elements of a slice, or the pointee.
    unit: TypeId,
}

impl Constants<'_, '_> {
    fn pointer_type(&self, ty: TypeId) -> Option<Pointer> {
        let TypeKind::Ptr { pointee, is_raw, .. } = self.types.get(ty)?.kind else { return None };
        let unit = match self.types.get(pointee)?.kind {
            TypeKind::Slice(elem) => elem,
            _ => pointee,
        };
        Some(Pointer { pointee, is_raw, unit })
    }

    fn is_str(&self, ty: TypeId) -> bool {
        self.types.get(ty).is_some_and(|info| matches!(info.kind, TypeKind::Str))
    }

    fn is_object(&self, ty: TypeId) -> bool {
        self.types.get(ty).is_some_and(|info| info.is_indirect_js)
    }

    fn is_linear(&self, ty: TypeId) -> bool {
        self.byte_set.contains(ty) || self.byte_set.contains(peel_transparent_id(self.types, ty))
    }

    /// The pointer of type `ty` at byte `at`.
    pub(super) fn pointer(&mut self, ty: TypeId, mem: Mem<'_>, at: usize) -> Option<Expr> {
        if let Some((data, vtable)) = self.object_at(ty, mem, at) {
            let data = self.pointer_as(data, None, mem, at)?;
            return Some(fat_dyn(data, jsast::id(vtable.as_str())));
        }
        self.pointer_as(self.pointer_type(ty)?, self.len_at(ty, mem, at), mem, at)
    }

    /// The first half of the trait object of type `ty` at byte `at`, and the vtable that is the other.
    /// Every vtable takes a reference, whatever `ty` is.
    fn object_at<'m>(
        &self,
        ty: TypeId,
        mem: Mem<'m>,
        at: usize,
    ) -> Option<(Pointer, &'m JsName)> {
        let IrRelocTarget::Vtable { name, ty: object } = mem.target(at.checked_add(4)?)? else {
            return None;
        };
        let pointee = self.types.get(self.pointer_type(ty)?.pointee)?;
        let data = Pointer { pointee: *object, unit: *object, is_raw: false };
        matches!(pointee.kind, TypeKind::DynTrait).then_some((data, name))
    }

    /// The length that a wide pointer of type `ty` at byte `at` has.
    fn len_at(&self, ty: TypeId, mem: Mem<'_>, at: usize) -> Option<u32> {
        (self.types.get(ty)?.size >= 8).then(|| mem.word(at + 4)).flatten()
    }

    fn pointer_as(
        &mut self,
        ptr: Pointer,
        len: Option<u32>,
        mem: Mem<'_>,
        at: usize,
    ) -> Option<Expr> {
        let offset = mem.word(at)?;
        let info = self.types.get(ptr.pointee)?;
        let Some(target) = mem.target(at) else {
            return Some(match (len, &info.kind) {
                (Some(0), TypeKind::Str) => jsast::string(""),
                (Some(0), TypeKind::Slice(_)) => {
                    Elements { buf: jsast::array(Vec::new()), len: 0 }.into()
                }
                _ => jsast::num(f64::from(offset)),
            });
        };
        if !info.is_sized && !matches!(info.kind, TypeKind::Str | TypeKind::Slice(_)) {
            let why = "a pointer to a struct that ends in a slice or a trait object is not supported \
                       in a constant by rustc_codegen_js";
            return Some(self.unsupported(why.to_owned()));
        }
        match target {
            IrRelocTarget::Fn(name) | IrRelocTarget::Vtable { name, .. } => {
                Some(jsast::id(name.as_str()))
            }
            IrRelocTarget::ClosureOnceFn(name) => Some(closure_once_wrapper(name.as_str())),
            IrRelocTarget::Unsupported(why) => Some(self.unsupported(why.clone())),
            IrRelocTarget::Static { name, ty: of } => {
                Some(self.static_pointer(name, *of, offset, len, ptr))
            }
            IrRelocTarget::Alloc { bytes, unwritten, relocs, align } => {
                let mem = Mem { bytes, unwritten, relocs, align: *align };
                self.pointer_into(mem, offset, len, ptr)
            }
        }
    }

    /// The pointer to byte `offset` of an allocation without a name.
    fn pointer_into(
        &mut self,
        mem: Mem<'_>,
        offset: u32,
        len: Option<u32>,
        ptr: Pointer,
    ) -> Option<Expr> {
        let start = offset as usize;
        if self.is_linear(ptr.pointee) || self.is_linear(ptr.unit) {
            let base = self.linear(mem, Some(ptr.unit), start);
            return Some(self.linear_pointer(addr_offset(base, offset), len, ptr));
        }
        match (len, &self.types.get(ptr.pointee)?.kind) {
            (Some(len), TypeKind::Str) => {
                let text = mem.bytes.get(start..start.checked_add(len as usize)?)?;
                Some(jsast::string(std::str::from_utf8(text).ok()?))
            }
            (Some(len), TypeKind::Slice(_)) => Some(self.elements(ptr.unit, mem, start, len as usize)?.into()),
            _ => {
                if let Some((elements, index)) = self.run_around(ptr, mem, start) {
                    return Some(slot(elements, jsast::num(index as f64)));
                }
                let value = self.value(ptr.pointee, mem, start)?;
                Some(match self.is_object(ptr.pointee) && !ptr.is_raw {
                    true => value,
                    false => jsast::rt_call("box", vec![value]),
                })
            }
        }
    }

    /// All the numbers of an allocation that a raw pointer, or one to a byte, may go on to from the
    /// one at `start`, and the index of that one.
    fn run_around(&mut self, ptr: Pointer, mem: Mem<'_>, start: usize) -> Option<(Expr, usize)> {
        let unit = peel_transparent_id(self.types, ptr.unit);
        let info = self.types.get(unit)?;
        let size = info.size as usize;
        let is_number =
            matches!(info.kind, TypeKind::Scalar(ScalarKind::Int(_) | ScalarKind::Float { .. }));
        let is_run = mem.relocs.is_empty()
            && mem.bytes.len() > size
            && mem.bytes.len().is_multiple_of(size.max(1))
            && start.is_multiple_of(size.max(1));
        if !is_number || !is_run || !(ptr.is_raw || size == 1) {
            return None;
        }
        let elements = self.elements(unit, mem, 0, mem.bytes.len() / size)?;
        Some((elements.buf, start / size))
    }

    /// What the static `name` is called: its binding, or in a ring that is being built its place.
    fn static_binding(&self, name: &JsName) -> Expr {
        match self.ring.iter().position(|member| member == name) {
            Some(index) => crate::ring::member(index),
            None => jsast::id(name.as_str()),
        }
    }

    /// The pointer of type `ty` to the static `name`, which is an `of`.
    pub(in crate::lower) fn pointer_to_static(
        &mut self,
        name: &JsName,
        of: TypeId,
        ty: TypeId,
    ) -> Expr {
        match self.pointer_type(ty) {
            Some(ptr) => self.static_pointer(name, of, 0, None, ptr),
            None => self.static_binding(name),
        }
    }

    /// The pointer to byte `offset` of the static `name`, which is an `of`.
    fn static_pointer(
        &mut self,
        name: &JsName,
        of: TypeId,
        offset: u32,
        len: Option<u32>,
        ptr: Pointer,
    ) -> Expr {
        let binding = self.static_binding(name);
        if self.is_linear(of) {
            return self.linear_pointer(addr_offset(binding, offset), len, ptr);
        }
        if let Some(len) = len {
            let (buf, start) =
                array_in_static(self.types, binding, of, u64::from(offset), ptr.unit);
            if self.is_str(ptr.pointee) {
                let args = vec![buf, jsast::num(start as f64), jsast::num(f64::from(len))];
                return jsast::rt_call("bytes_str", args);
            }
            let kind = elem_kind_pooled(self.types, self.byte_set, ptr.unit, self.pool.as_deref_mut());
            let stride = self.types.get(ptr.unit).map_or(1, |info| info.size.max(1));
            return static_slice(buf, u64::from(len), kind, start, u64::from(stride));
        }
        let found = place_in_static(
            self.types,
            binding.clone(),
            of,
            u64::from(offset),
            ptr.pointee,
            ptr.is_raw,
        );
        match (found, self.is_object(ptr.pointee)) {
            (Some(place), _) => place,
            (None, _) if offset != 0 => self.unsupported(
                "a pointer into the middle of a `static` is not supported by rustc_codegen_js"
                    .to_owned(),
            ),
            (None, true) if ptr.is_raw => jsast::rt_call("box", vec![binding]),
            (None, true) => binding,
            (None, false) => slot(binding, jsast::num(0)),
        }
    }

    /// What a pointer to `addr` in linear memory is in JavaScript.
    fn linear_pointer(&mut self, addr: Expr, len: Option<u32>, ptr: Pointer) -> Expr {
        if let Some(len) = len {
            let len = jsast::num(f64::from(len));
            if self.is_str(ptr.pointee) {
                return jsast::rt_call("bytes_str", vec![rt_member("U8"), addr, len]);
            }
            if matches!(self.types.get(ptr.pointee).map(|info| &info.kind), Some(TypeKind::Slice(_))) {
                // Aggregates are indexed by address, over plain bytes.
                let kind = self.kind(ptr.unit).unwrap_or_else(|| jsast::string("u8"));
                return jsast::rt_call("lin_slice", vec![addr, len, kind]);
            }
        }
        if self.is_linear(ptr.pointee) {
            return addr;
        }
        match self.kind(ptr.pointee) {
            Some(kind) if self.is_object(ptr.pointee) && !ptr.is_raw => {
                jsast::rt_call("lin_get", vec![addr, kind])
            }
            Some(kind) => jsast::rt_call("lin_slot", vec![addr, kind]),
            None => addr,
        }
    }

    fn kind(&mut self, ty: TypeId) -> Option<Expr> {
        elem_kind_pooled(self.types, self.byte_set, ty, self.pool.as_deref_mut())
    }

    /// The address of `mem` in linear memory. Values of type `ty` start at byte `start` of it, and one
    /// after the other from there.
    pub(in crate::lower) fn linear(
        &mut self,
        mem: Mem<'_>,
        ty: Option<TypeId>,
        start: usize,
    ) -> Expr {
        let mut targets = Vec::with_capacity(mem.relocs.len());
        for reloc in mem.relocs {
            targets.push((reloc.offset, self.linear_target(mem, reloc, ty, start)));
        }
        match self.pool.as_deref_mut() {
            Some(pool) => pool.intern(mem.bytes, mem.align, &targets),
            None => build_lin_static_call(mem.bytes, mem.align, &targets),
        }
    }

    /// What linear memory holds for the pointer `reloc`: an address, which the offset that is there
    /// is added to, or the JavaScript value that points at anything else.
    fn linear_target(
        &mut self,
        mem: Mem<'_>,
        reloc: &IrReloc,
        ty: Option<TypeId>,
        start: usize,
    ) -> Expr {
        let at = reloc.offset as usize;
        let ty = ty.and_then(|ty| {
            let size = self.types.get(ty)?.size.max(1) as usize;
            let into = (at % size + size - start % size) % size;
            self.pointer_at(ty, mem, at.checked_sub(into)?, at)
        });
        let object = ty.and_then(|ty| self.object_at(ty, mem, at)).map(|(data, _)| data);
        let ptr = object.or_else(|| ty.and_then(|ty| self.pointer_type(ty)));
        let len = ty.filter(|_| object.is_none()).and_then(|ty| self.len_at(ty, mem, at));
        match (&reloc.target, ptr) {
            (IrRelocTarget::Static { name, ty: of }, Some(ptr)) if !self.is_linear(*of) => {
                self.pointer_as(ptr, len, mem, at).unwrap_or_else(|| self.static_binding(name))
            }
            (IrRelocTarget::Static { name, .. }, _) => self.static_binding(name),
            (IrRelocTarget::Fn(name) | IrRelocTarget::Vtable { name, .. }, _) => {
                jsast::id(name.as_str())
            }
            (IrRelocTarget::ClosureOnceFn(name), _) => closure_once_wrapper(name.as_str()),
            (IrRelocTarget::Unsupported(why), _) => self.unsupported(why.clone()),
            (IrRelocTarget::Alloc { bytes, unwritten, relocs, align }, ptr) => {
                // Behind a trait object, nobody could tell what is at an address.
                let has_address = ptr.is_none_or(|Pointer { pointee, unit, .. }| {
                    self.is_linear(unit)
                        || object.is_none() && (self.is_str(pointee) || self.kind(unit).is_some())
                });
                if !has_address
                    && let Some(value) = ptr.and_then(|ptr| self.pointer_as(ptr, len, mem, at))
                {
                    return value;
                }
                let first = mem.word(at).unwrap_or(0) as usize;
                let unit = ptr.map(|ptr| ptr.unit);
                self.linear(Mem { bytes, unwritten, relocs, align: *align }, unit, first)
            }
        }
    }

    /// The type of the pointer at byte `at`, inside a value of type `ty` that starts at `start`.
    fn pointer_at(&self, ty: TypeId, mem: Mem<'_>, start: usize, at: usize) -> Option<TypeId> {
        let info = self.types.get(ty)?;
        let fields = match &info.kind {
            TypeKind::Ptr { .. } => return (start == at).then_some(ty),
            TypeKind::Array { elem, .. } => {
                let stride = self.types.get(*elem)?.size as usize;
                let index = (at - start).checked_div(stride)?;
                return self.pointer_at(*elem, mem, start + index * stride, at);
            }
            TypeKind::Struct { fields, .. }
            | TypeKind::Union { fields, .. }
            | TypeKind::Tuple { fields }
            | TypeKind::Closure { upvars: fields } => fields,
            TypeKind::Enum { variants, .. } => {
                let variant = super::active_variant(info.kind.tagged()?, mem, start)?;
                &variants.get(variant as usize)?.fields
            }
            _ => return None,
        };
        fields.iter().find_map(|field| {
            let start = start + field.offset as usize;
            let size = self.types.get(field.ty)?.size as usize;
            (start..start + size).contains(&at).then(|| self.pointer_at(field.ty, mem, start, at))?
        })
    }
}
