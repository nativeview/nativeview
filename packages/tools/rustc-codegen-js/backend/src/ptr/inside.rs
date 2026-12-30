//! Places inside a value of the object model, found by their byte offset.
//!
//! A pointer in a constant is an allocation and an offset. If the allocation is a `static`, the value
//! is a JavaScript one with a name, and the offset has to become the fields and elements on the way.

use crate::classify::peel_transparent_id;
use crate::ir::{TypeId, TypeKind, TypeTable};
use crate::jsast::{self, Expr};

/// The key of a part in the aggregate around it.
enum Step {
    Index(u64),
    Field(String),
}

impl Step {
    fn key(self) -> Expr {
        match self {
            Step::Index(index) => jsast::num(index as f64),
            Step::Field(name) => jsast::string(name),
        }
    }

    fn of(self, value: Expr) -> Expr {
        match self {
            Step::Index(index) => jsast::index(value, jsast::num(index as f64)),
            Step::Field(name) => jsast::member(value, name),
        }
    }
}

/// The way from a value of type `ty` to the `target` that starts at byte `offset` of it. There is
/// none into an enum or a union, whose bytes depend on the value.
fn steps(types: &TypeTable, ty: TypeId, mut offset: u64, target: TypeId) -> Option<Vec<Step>> {
    let target = peel_transparent_id(types, target);
    let mut ty = peel_transparent_id(types, ty);
    let mut out = Vec::new();
    while offset != 0 || ty != target {
        let part = match &types.get(ty)?.kind {
            TypeKind::Array { elem, .. } => {
                let stride = u64::from(types.get(*elem)?.size);
                out.push(Step::Index(offset.checked_div(stride)?));
                offset %= stride;
                *elem
            }
            TypeKind::Struct { fields, .. } | TypeKind::Tuple { fields } => {
                let (index, field) = fields.iter().enumerate().find(|(_, field)| {
                    let start = u64::from(field.offset);
                    let size = types.get(field.ty).map_or(0, |info| u64::from(info.size));
                    (start..start + size).contains(&offset)
                })?;
                out.push(match types.get(ty)?.kind {
                    TypeKind::Tuple { .. } => Step::Index(index as u64),
                    _ => Step::Field(field.name.clone()),
                });
                offset -= u64::from(field.offset);
                field.ty
            }
            _ => return None,
        };
        ty = peel_transparent_id(types, part);
    }
    Some(out)
}

/// The pointer to the `pointee` at byte `offset` of the static `binding`, whose type is `ty`: a
/// reference to an aggregate is the aggregate, anything else a slot.
pub(crate) fn place_in_static(
    types: &TypeTable,
    binding: Expr,
    ty: TypeId,
    offset: u64,
    pointee: TypeId,
    is_raw: bool,
) -> Option<Expr> {
    let mut steps = steps(types, ty, offset, pointee)?;
    let is_object = types.get(peel_transparent_id(types, pointee))?.is_indirect_js;
    let last = steps.pop();
    let around = steps.into_iter().fold(binding, |value, step| step.of(value));
    Some(match last {
        // A static that is no object is boxed, `[value]`.
        None if !is_object => super::slot(around, jsast::num(0)),
        None if is_raw => jsast::rt_call("box", vec![around]),
        None => around,
        Some(step) if is_object && !is_raw => step.of(around),
        Some(step) => super::slot(around, step.key()),
    })
}

/// The array that a slice of `elem`s at byte `offset` of the static `binding` is a part of, and the
/// byte offset in that.
pub(crate) fn array_in_static(
    types: &TypeTable,
    binding: Expr,
    ty: TypeId,
    offset: u64,
    elem: TypeId,
) -> (Expr, u64) {
    let stride = types.get(elem).map_or(0, |info| u64::from(info.size));
    let mut steps = steps(types, ty, offset, elem).unwrap_or_default();
    match steps.pop() {
        Some(Step::Index(index)) => {
            (steps.into_iter().fold(binding, |value, step| step.of(value)), index * stride)
        }
        _ => (binding, offset),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ir::testing::Types;

    #[test]
    fn an_offset_into_a_static_is_the_way_to_a_part() {
        let mut t = Types::default();
        let (byte, word) = (t.int(8, false), t.int(32, false));
        let row = t.array(byte, 4);
        let rows = t.array(row, 3);
        let named = t.record(16, &[("id", word, 0), ("rows", rows, 4)]);
        let pair = t.tuple(20, &[(word, 0), (named, 4)]);
        let at = |ty, offset, pointee, is_raw| {
            let expr = place_in_static(&t.table, jsast::id("S"), ty, offset, pointee, is_raw);
            expr.map(|expr| jsast::expr_to_string(&expr).replace(['\n', ' '], ""))
        };
        let some = |text: &str| Some(text.to_owned());

        assert_eq!(at(word, 0, word, false), some("{buf:S,off:0}"));
        assert_eq!(at(named, 0, named, false), some("S"));
        assert_eq!(at(named, 0, named, true), some("__rt.box(S)"));
        assert_eq!(at(rows, 8, row, false), some("S[2]"));
        assert_eq!(at(rows, 8, row, true), some("{buf:S,off:2}"));
        assert_eq!(at(rows, 6, byte, false), some("{buf:S[1],off:2}"));
        assert_eq!(at(pair, 4, word, false), some("{buf:S[1],off:\"id\"}"));
        assert_eq!(at(pair, 13, byte, true), some("{buf:S[1].rows[1],off:1}"));
        // The middle of a word, a type that does not start there, and past the end.
        assert_eq!(at(named, 2, byte, true), None);
        assert_eq!(at(rows, 1, row, false), None);
        assert_eq!(at(named, 40, byte, true), None);

        let slice = |ty, offset, elem| {
            let (array, offset) = array_in_static(&t.table, jsast::id("S"), ty, offset, elem);
            (jsast::expr_to_string(&array), offset)
        };
        assert_eq!(slice(rows, 4, row), ("S".to_owned(), 4));
        assert_eq!(slice(rows, 5, byte), ("S[1]".to_owned(), 1));
        assert_eq!(slice(pair, 16, byte), ("S[1].rows[2]".to_owned(), 0));
        assert_eq!(slice(row, 1, word), ("S".to_owned(), 1));
    }
}
