//! Layout and pointer conversions shared by object and hybrid lowering.
//! The metadata measures the leaf. Each enclosing record contributes its own
//! field offset and final padding, even when it contains another unsized record.

use crate::classify::peel_transparent_id;
use crate::ir::{TypeId, TypeKind, TypeTable};
use crate::jsast::{self, BinOp, Expr};

use super::{META, PTR, fat_dyn, slot_len, str_len};

#[derive(PartialEq, Eq)]
struct Layer {
    offset: u32,
    align: u32,
    key: String,
}

enum Leaf {
    Dyn,
    Slice { stride: u32 },
    Str,
}

pub(crate) struct DstLayout {
    layers: Vec<Layer>,
    leaf: Leaf,
    align: u32,
}

impl DstLayout {
    pub(crate) fn get(types: &TypeTable, ty: TypeId) -> Option<Self> {
        let mut current = peel_transparent_id(types, ty);
        let root = types.get(current)?;
        if root.is_sized {
            return None;
        }
        let mut layers = Vec::new();
        let leaf = loop {
            let info = types.get(current)?;
            match &info.kind {
                TypeKind::DynTrait => break Leaf::Dyn,
                TypeKind::Slice(elem) => break Leaf::Slice { stride: types.get(*elem)?.size },
                TypeKind::Str => break Leaf::Str,
                TypeKind::Struct { fields, unsized_tail: Some(index), .. } => {
                    let field = fields.get(*index)?;
                    layers.push(Layer {
                        offset: field.offset,
                        align: info.align,
                        key: field.name.clone(),
                    });
                    current = peel_transparent_id(types, field.ty);
                }
                _ => return None,
            }
        };
        Some(Self { layers, leaf, align: root.align })
    }

    pub(crate) fn is_dyn(&self) -> bool {
        matches!(self.leaf, Leaf::Dyn)
    }

    /// Whether this is a struct around its tail rather than the bare slice, `str` or trait object.
    pub(crate) fn has_header(&self) -> bool {
        !self.layers.is_empty()
    }

    /// Whether the metadata of a pointer to `self` measures the same tail in `other`.
    pub(crate) fn same_elements(&self, other: &Self) -> bool {
        self.stride() == other.stride()
    }

    /// The size of the elements the metadata counts, for a tail that has any.
    pub(crate) fn stride(&self) -> Option<u32> {
        match self.leaf {
            Leaf::Dyn => None,
            Leaf::Slice { stride } => Some(stride),
            Leaf::Str => Some(1),
        }
    }

    /// Whether a pointer to `self` is also one to `other`: the same structs around a tail of the same
    /// elements, like `RcInner<[u8]>` and `RcInner<str>`.
    pub(crate) fn same_storage(&self, other: &Self) -> bool {
        self.layers == other.layers && self.same_elements(other)
    }

    pub(crate) fn measure(&self, value: Expr, size: bool) -> Expr {
        let meta = jsast::member(value.clone(), META);
        if !size {
            let align = jsast::num(self.align);
            if !self.is_dyn() {
                return align;
            }
            let dynamic = vtable_layout(meta, false);
            return if self.align == 1 {
                dynamic
            } else {
                jsast::method_call(jsast::id("Math"), "max", vec![align, dynamic])
            };
        }
        let (len, stride) = match self.leaf {
            Leaf::Dyn => return dyn_size(meta, &self.layers),
            Leaf::Slice { stride } => {
                (if self.layers.is_empty() { slot_len(value) } else { meta }, stride)
            }
            Leaf::Str if self.layers.is_empty() => return str_len(value),
            Leaf::Str => (meta, 1),
        };
        let mut bytes = match stride {
            0 => jsast::num(0),
            1 => len,
            _ => jsast::binary(BinOp::Mul, len, jsast::num(stride)),
        };
        for layer in self.layers.iter().rev() {
            bytes = jsast::binary(BinOp::Add, jsast::num(layer.offset), bytes);
            if layer.align > 1 {
                bytes = jsast::rt_call("align_up", vec![bytes, jsast::num(layer.align)]);
            }
        }
        bytes
    }

    /// Build a wide pointer and, only for a fresh allocation, reserve an
    /// entire immediate tail. Its stride can exceed the concrete vtable size.
    pub(crate) fn build_dyn(&self, data: Expr, meta: Expr) -> Expr {
        let Some((outer, inner)) = self.layers.split_first() else {
            return fat_dyn(data, meta);
        };
        let mut args = vec![data, meta.clone(), jsast::num(outer.offset), jsast::num(outer.align)];
        if !inner.is_empty() {
            args.push(dyn_size(meta, inner));
        }
        jsast::rt_call("dyn_tail", args)
    }

    pub(crate) fn bytes(&self, value: Expr) -> Expr {
        let mut args = vec![value.clone()];
        if !self.layers.is_empty() {
            args.push(self.measure(value, true));
        }
        jsast::rt_call("dyn_bytes", args)
    }

    pub(crate) fn erase(&self, value: Expr) -> Expr {
        let data = jsast::member(value.clone(), PTR);
        jsast::rt_call("erase", vec![data, self.measure(value, true)])
    }

    /// A metadata-only cast preserves the data half. Casting away enclosing
    /// offset-zero records must also project through those records to the target.
    pub(crate) fn wide_cast(&self, value: Expr, target: &Self) -> Expr {
        let Some(strip) = self.layers.len().checked_sub(target.layers.len()) else {
            return value;
        };
        if strip == 0
            || self.layers[..strip].iter().any(|l| l.offset != 0)
            || self.layers[strip..] != target.layers[..]
        {
            return value;
        }
        let meta = jsast::member(value.clone(), META);
        let mut ptr = jsast::member(value, PTR);
        for layer in &self.layers[..strip] {
            ptr = jsast::rt_call(
                "fat_field_ptr",
                vec![ptr, jsast::num(0), jsast::string(&layer.key), meta.clone()],
            );
        }
        fat_dyn(ptr, meta)
    }
}

// rustc's field offsets already include the tail's static minimum alignment.
// Rounding each one to the vtable alignment accounts for the remaining padding.
fn dyn_size(meta: Expr, layers: &[Layer]) -> Expr {
    let mut size = None;
    for layer in layers.iter().rev() {
        let mut args = vec![meta.clone(), jsast::num(layer.offset), jsast::num(layer.align)];
        args.extend(size);
        size = Some(jsast::rt_call("dyn_size", args));
    }
    size.unwrap_or_else(|| vtable_layout(meta, true))
}

/// The size or the alignment of what `vtable`, which is `[drop, size, align, methods...]`, is for.
pub(crate) fn vtable_layout(vtable: Expr, size: bool) -> Expr {
    jsast::index(vtable, jsast::num(if size { 1 } else { 2 }))
}
