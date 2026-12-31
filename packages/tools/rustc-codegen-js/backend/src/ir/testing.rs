//! Builders for unit tests: the types of a program and the function bodies over them.

use super::body::*;
use super::types::{EnumByteLayout, EnumJsRepr, FieldLayout, Int, ScalarKind, VariantLayout};
use super::{TypeId, TypeInfo, TypeKind, TypeTable};

/// A type table under construction. Ids are handed out in order.
#[derive(Default)]
pub(crate) struct Types {
    pub(crate) table: TypeTable,
    next: u64,
}

impl Types {
    pub(crate) fn add(&mut self, size: u32, indirect: bool, kind: TypeKind) -> TypeId {
        self.next += 1;
        let id = TypeId(self.next);
        self.set(id, size, indirect, kind);
        id
    }

    /// Adds a type under an id of its own, for one that has to be named before it exists.
    pub(crate) fn set(&mut self, id: TypeId, size: u32, indirect: bool, kind: TypeKind) {
        let is_sized = match &kind {
            TypeKind::Str | TypeKind::Slice(_) | TypeKind::DynTrait => false,
            TypeKind::Struct { unsized_tail, .. } => unsized_tail.is_none(),
            _ => true,
        };
        let align = self.align_of(&kind, size);
        self.table.insert(id, TypeInfo {
            size,
            align,
            is_sized,
            is_zst: is_sized && size == 0,
            is_indirect_js: indirect,
            kind,
        });
    }

    fn align_of(&self, kind: &TypeKind, size: u32) -> u32 {
        let of = |ty: &TypeId| self.table.get(*ty).map_or(1, |info| info.align);
        match kind {
            TypeKind::Scalar(_) => size.max(1),
            TypeKind::Ptr { .. } => 4,
            TypeKind::Slice(elem) | TypeKind::Array { elem, .. } => of(elem),
            TypeKind::Struct { fields, .. }
            | TypeKind::Union { fields, .. }
            | TypeKind::Tuple { fields }
            | TypeKind::Closure { upvars: fields } => {
                fields.iter().map(|field| of(&field.ty)).max().unwrap_or(1)
            }
            TypeKind::Enum { byte_layout, variants, .. }
            | TypeKind::Coroutine { byte_layout, variants } => {
                let tag = match byte_layout {
                    EnumByteLayout::Direct { tag_size, .. }
                    | EnumByteLayout::Niche { tag_size, .. } => u32::from(*tag_size),
                    EnumByteLayout::Empty | EnumByteLayout::Single { .. } => 1,
                };
                let fields = variants.iter().flat_map(|variant| &variant.fields);
                fields.map(|field| of(&field.ty)).fold(tag, u32::max)
            }
            _ => 1,
        }
    }

    pub(crate) fn unit(&mut self) -> TypeId {
        self.add(0, false, TypeKind::Zst)
    }

    pub(crate) fn scalar(&mut self, size: u32, scalar: ScalarKind) -> TypeId {
        self.add(size, false, TypeKind::Scalar(scalar))
    }

    pub(crate) fn int(&mut self, bits: u16, signed: bool) -> TypeId {
        self.scalar(u32::from(bits / 8), ScalarKind::Int(Int { bits, signed }))
    }

    pub(crate) fn ptr(&mut self, pointee: TypeId, is_raw: bool) -> TypeId {
        let wide = self.table.get(pointee).is_some_and(|info| !info.is_sized);
        let kind = TypeKind::Ptr { pointee, is_raw, is_mut: is_raw };
        self.add(if wide { 8 } else { 4 }, false, kind)
    }

    pub(crate) fn slice(&mut self, elem: TypeId) -> TypeId {
        self.add(0, true, TypeKind::Slice(elem))
    }

    pub(crate) fn array(&mut self, elem: TypeId, len: u32) -> TypeId {
        let size = self.table.get(elem).map_or(0, |info| info.size) * len;
        self.add(size, true, TypeKind::Array { elem, len: u64::from(len) })
    }

    /// A struct of `(name, type, offset)` fields. One whose last field is unsized is so itself.
    pub(crate) fn record(&mut self, size: u32, fields: &[Field<'_>]) -> TypeId {
        let tail = fields.last().and_then(|(_, ty, _)| self.table.get(*ty));
        let unsized_tail = tail.is_some_and(|info| !info.is_sized).then(|| fields.len() - 1);
        self.add(size, true, TypeKind::Struct {
            fields: layouts(fields),
            transparent_field: None,
            unsized_tail,
            is_rc_inner: false,
        })
    }

    pub(crate) fn tuple(&mut self, size: u32, parts: &[(TypeId, u32)]) -> TypeId {
        let fields: Vec<_> = parts.iter().map(|&(ty, offset)| ("", ty, offset)).collect();
        self.add(size, true, TypeKind::Tuple { fields: layouts(&fields) })
    }

    /// `id` as a wrapper around nothing but `inner`.
    pub(crate) fn transparent(&mut self, id: TypeId, inner: TypeId) {
        let size = self.table.get(inner).map_or(4, |info| info.size);
        self.set(id, size, false, TypeKind::Struct {
            fields: layouts(&[("_0", inner, 0)]),
            transparent_field: Some(0),
            unsized_tail: None,
            is_rc_inner: false,
        });
    }

    /// An enum whose variants `V0`, `V1`, … have nothing but the discriminants `discrs`.
    pub(crate) fn direct(
        &mut self,
        bits: u16,
        signed: bool,
        fieldless: bool,
        discrs: &[i128],
    ) -> TypeId {
        let mask = u128::MAX >> (128 - u32::from(bits));
        let variant = |(index, discr): (usize, &i128)| VariantLayout {
            name: format!("V{index}"),
            discr: *discr as u128 & mask,
            fields: Vec::new(),
        };
        let tag_size = (bits / 8) as u8;
        self.add(u32::from(tag_size), !fieldless, TypeKind::Enum {
            js_repr: EnumJsRepr::Tag { fieldless },
            discr: Int { bits, signed },
            byte_layout: EnumByteLayout::Direct { tag_offset: 0, tag_size, tag_signed: signed },
            variants: discrs.iter().enumerate().map(variant).collect(),
        })
    }

    /// An enum with an integer `repr`, which is nothing but its discriminant.
    pub(crate) fn number(&mut self, bits: u16, signed: bool, discrs: &[i128]) -> TypeId {
        let id = self.direct(bits, signed, true, discrs);
        if let Some(TypeInfo { kind: TypeKind::Enum { js_repr, .. }, .. }) = self.table.types.get_mut(&id) {
            *js_repr = EnumJsRepr::Number;
        }
        id
    }

    /// `Option<inner>` with `None` stored as the `niche` value of `inner` itself.
    pub(crate) fn option(&mut self, inner: TypeId, niche: u128) -> TypeId {
        let size = self.table.get(inner).map_or(0, |info| info.size);
        self.add(size, true, TypeKind::Enum {
            js_repr: EnumJsRepr::Tag { fieldless: false },
            discr: ISIZE,
            byte_layout: EnumByteLayout::Niche {
                tag_offset: 0,
                tag_size: size as u8,
                untagged_variant: 1,
                niche_start: 0,
                niche_end: 0,
                niche_value_start: niche,
            },
            variants: variants(&[("None", &[]), ("Some", &[("_0", inner, 0)])]),
        })
    }
}

/// The name, the type and the offset of a field.
type Field<'a> = (&'a str, TypeId, u32);

pub(crate) fn layouts(fields: &[Field<'_>]) -> Vec<FieldLayout> {
    let layout = |&(name, ty, offset): &Field<'_>| FieldLayout {
        name: name.to_owned(),
        ty,
        offset,
    };
    fields.iter().map(layout).collect()
}

/// The type of the discriminants of an enum that does not say.
pub(crate) const ISIZE: Int = Int { bits: 32, signed: true };

/// Variants of these names and fields, whose discriminants are their indices.
pub(crate) fn variants(all: &[(&str, &[Field<'_>])]) -> Vec<VariantLayout> {
    let variant = |(discr, (name, fields)): (u128, &(&str, &[Field<'_>]))| VariantLayout {
        name: (*name).to_owned(),
        discr,
        fields: layouts(fields),
    };
    (0..).zip(all).map(variant).collect()
}

/// A function of one block. Local 0 is what it returns, then come `params` and `locals`.
pub(crate) fn func(
    ret: TypeId,
    params: &[(&str, TypeId)],
    locals: &[(&str, TypeId)],
    stmts: Vec<IrStmt>,
) -> IrFn {
    let all = [("_0", ret)].into_iter().chain(params.iter().chain(locals).copied());
    let local = |(index, (name, ty)): (usize, (&str, TypeId))| IrLocal {
        name: name.to_owned(),
        ty,
        is_param: (1..=params.len()).contains(&index),
        spread_arity: None,
        bare_borrowed: false,
        keeps_object: false,
    };
    IrFn {
        locals: all.enumerate().map(local).collect(),
        arg_count: params.len(),
        tracks_caller: false,
        blocks: vec![IrBlock { stmts, term: IrTerm::Return }],
    }
}

pub(crate) fn at(local: u32, projections: &[IrPlaceElem]) -> IrPlace {
    IrPlace { local, projections: projections.to_vec() }
}

pub(crate) fn copy(local: u32, projections: &[IrPlaceElem]) -> IrOperand {
    IrOperand::Copy(at(local, projections))
}

pub(crate) fn int(bits: u16, value: u128) -> IrOperand {
    IrOperand::Const(IrConst::Int { bits, signed: false, value })
}

pub(crate) fn assign(place: IrPlace, rvalue: IrRvalue) -> IrStmt {
    IrStmt::Assign { place, rvalue }
}

/// `to = from as _`, between two whole locals.
pub(crate) fn cast(kind: IrCastKind, to: (u32, TypeId), from: (u32, TypeId)) -> IrStmt {
    assign(at(to.0, &[]), IrRvalue::Cast {
        kind,
        operand: copy(from.0, &[]),
        from_ty: from.1,
        to_ty: to.1,
    })
}
