//! Copies of values: which are objects that a Rust copy must not share, and what copies them.
//!
//! A type that is an object in JavaScript is copied by value in Rust, down to everything it holds
//! inline. What it only points at stays shared, and so does the pointer, which is a record that is
//! never written to. Both code generators ask here, and the functions they need have the same name
//! in either, so that a program has them once.

use crate::classify::{inline_children, peel_transparent_id};
use crate::ir::types::{EnumJsRepr, FieldLayout, Tagged};
use crate::ir::{TypeId, TypeKind, TypeTable};
use crate::item::JsName;
use crate::jsast::{self, BinOp, Expr, Stmt};
use crate::value::{tag_key, tag_literal};

/// The parameter of a function that copies.
const VALUE: &str = "$v";

/// How a value is copied.
enum How {
    /// By reading it: a primitive, or a pointer.
    Read,
    /// `__rt.shallow_copy`: nothing in it is an object that has to be copied, too.
    Shallow,
    /// `__rt.clone_val`: everything in it is copied, for there is no pointer.
    Deep,
    /// A function of its own that knows which is which.
    Function(TypeId),
}

/// Whether a copy of a `ty` has to be a new object.
fn is_object(types: &TypeTable, ty: TypeId) -> bool {
    let is_there = types.get(ty).is_some_and(|info| !info.is_zst);
    is_there
        && matches!(
            types.get(peel_transparent_id(types, ty)).map(|info| &info.kind),
            Some(
                TypeKind::Struct { .. }
                    | TypeKind::Union { .. }
                    | TypeKind::Tuple { .. }
                    | TypeKind::Array { .. }
                    | TypeKind::Closure { .. }
                    | TypeKind::Enum { js_repr: EnumJsRepr::Tag { fieldless: false }, .. }
            )
        )
}

/// The types of what a `ty` is made of, once it is stripped of its wrappers.
fn parts(types: &TypeTable, ty: TypeId) -> Vec<TypeId> {
    let info = types.get(peel_transparent_id(types, ty));
    let is_there = |ty: &TypeId| types.get(*ty).is_some_and(|info| !info.is_zst);
    info.map_or(Vec::new(), |info| inline_children(info).into_iter().filter(is_there).collect())
}

/// Whether there is no pointer in a `ty`, other than a `&str`, which is a string.
fn is_plain(types: &TypeTable, ty: TypeId) -> bool {
    let Some(info) = types.get(peel_transparent_id(types, ty)) else { return false };
    match &info.kind {
        TypeKind::Scalar(_) | TypeKind::Zst => true,
        TypeKind::Ptr { pointee, is_raw: false, is_mut: false } => {
            types.get(*pointee).is_some_and(|info| matches!(info.kind, TypeKind::Str))
        }
        TypeKind::Enum { js_repr: EnumJsRepr::Number | EnumJsRepr::Tag { fieldless: true }, .. } => {
            true
        }
        _ => is_object(types, ty) && parts(types, ty).into_iter().all(|part| is_plain(types, part)),
    }
}

fn how(types: &TypeTable, ty: TypeId) -> How {
    if !is_object(types, ty) {
        How::Read
    } else if !parts(types, ty).into_iter().any(|part| is_object(types, part)) {
        How::Shallow
    } else if is_plain(types, ty) {
        How::Deep
    } else {
        How::Function(peel_transparent_id(types, ty))
    }
}

/// A copy of `value`, a `ty`. The types whose functions it takes are added to `needed`, for the
/// caller to [`declare`] them.
pub(crate) fn copy(
    types: &TypeTable,
    ty: TypeId,
    value: Expr,
    needed: &mut Vec<TypeId>,
) -> Expr {
    match how(types, ty) {
        How::Read => value,
        How::Shallow => jsast::rt_call("shallow_copy", vec![value]),
        How::Deep => jsast::rt_call("clone_val", vec![value]),
        How::Function(ty) => {
            needed.push(ty);
            jsast::call(jsast::id(name(ty).into_string()), vec![value])
        }
    }
}

/// The function that copies a `ty`, or `None` if reading one is enough.
pub(crate) fn function(
    types: &TypeTable,
    ty: TypeId,
    needed: &mut Vec<TypeId>,
) -> Option<Expr> {
    Some(match how(types, ty) {
        How::Read => return None,
        How::Shallow => jsast::member(jsast::id("__rt"), "shallow_copy"),
        How::Deep => jsast::member(jsast::id("__rt"), "clone_val"),
        How::Function(ty) => {
            needed.push(ty);
            jsast::id(name(ty).into_string())
        }
    })
}

/// What the function that copies a `ty` is called.
pub(crate) fn name(ty: TypeId) -> JsName {
    crate::naming::synthetic_name("copy", &format!("{:016x}", ty.0))
}

/// The function that copies a `ty`, one of those that [`copy`] or [`function`] asked for.
///
/// A `MaybeUninit` may hold nothing, and nothing is what the copy of that is.
pub(crate) fn declare(types: &TypeTable, ty: TypeId, needed: &mut Vec<TypeId>) -> Stmt {
    let value = || jsast::id(VALUE);
    let copied = match types.get(ty).map(|info| &info.kind) {
        Some(TypeKind::Struct { fields, .. } | TypeKind::Union { fields, .. }) => {
            jsast::object(copy_fields(types, fields, needed))
        }
        Some(TypeKind::Tuple { fields } | TypeKind::Closure { upvars: fields }) => {
            let part = |(index, field): (u32, &FieldLayout)| {
                copy(types, field.ty, jsast::index(value(), jsast::num(index)), needed)
            };
            jsast::array((0..).zip(fields).map(part).collect())
        }
        Some(TypeKind::Array { elem, .. }) => {
            let copy = function(types, *elem, needed);
            jsast::method_call(value(), "map", copy.into_iter().collect())
        }
        Some(kind) => match kind.tagged() {
            Some(of) => copy_variants(types, of, needed),
            None => value(),
        },
        None => value(),
    };
    let body = jsast::binary(BinOp::And, value(), copied);
    jsast::function(name(ty).as_str(), vec![VALUE.to_owned()], vec![jsast::ret(body)])
}

/// The copies of the fields of the value, by name.
fn copy_fields(
    types: &TypeTable,
    fields: &[FieldLayout],
    needed: &mut Vec<TypeId>,
) -> Vec<(String, Expr)> {
    let is_there = |ty| types.get(ty).is_some_and(|info| !info.is_zst);
    let live = fields.iter().filter(|field| is_there(field.ty));
    live.map(|field| {
        let read = jsast::member(jsast::id(VALUE), field.name.clone());
        (field.name.clone(), copy(types, field.ty, read, needed))
    })
    .collect()
}

/// A copy of an enum: a variant that holds an object is rebuilt, and any other copied as it is.
fn copy_variants(types: &TypeTable, of: Tagged<'_>, needed: &mut Vec<TypeId>) -> Expr {
    let value = || jsast::id(VALUE);
    let mut copied = jsast::rt_call("shallow_copy", vec![value()]);
    for (index, variant) in of.variants.iter().enumerate().rev() {
        if !variant.fields.iter().any(|field| is_object(types, field.ty)) {
            continue;
        }
        let tag = tag_literal(&variant.name, index as u32);
        let is_active =
            jsast::binary(BinOp::StrictEq, jsast::member(value(), tag_key()), tag.clone());
        let mut entries = vec![(tag_key().to_owned(), tag)];
        entries.extend(copy_fields(types, &variant.fields, needed));
        copied = jsast::cond(is_active, jsast::object(entries), copied);
    }
    copied
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ir::testing::{ISIZE, Types, variants};
    use crate::ir::types::EnumByteLayout;
    use crate::jsast::Style;

    fn js(expr: &Expr) -> String {
        jsast::expr_to_string_styled(expr, Style::Compact)
    }

    /// The copy of a `ty` called `x`, and the functions that takes, by their names.
    fn copied(t: &Types, ty: TypeId) -> (String, Vec<(String, String)>) {
        let mut needed = Vec::new();
        let expr = copy(&t.table, ty, jsast::id("x"), &mut needed);
        let mut functions = Vec::new();
        while let Some(ty) = needed.pop() {
            let decl = declare(&t.table, ty, &mut needed);
            let body = jsast::program_to_string_styled(&[decl], Style::Compact);
            let body = body.trim_end().strip_suffix('}').and_then(|body| body.split_once('{'));
            functions.push((name(ty).into_string(), body.expect("a function").1.to_owned()));
        }
        (js(&expr), functions)
    }

    #[test]
    fn a_value_that_is_no_object_is_read() {
        let mut t = Types::default();
        let word = t.int(32, false);
        let point = t.record(8, &[("x", word, 0), ("y", word, 4)]);
        let (raw, reference) = (t.ptr(point, true), t.ptr(point, false));
        let slice = t.slice(word);
        let slices = t.ptr(slice, false);
        let tags = t.direct(8, false, true, &[0, 1]);
        let numbers = t.number(8, false, &[1, 2]);
        let unit = t.unit();
        for ty in [word, raw, reference, slices, tags, numbers, unit] {
            assert_eq!(copied(&t, ty), ("x".to_owned(), vec![]));
        }
    }

    #[test]
    fn a_copy_goes_as_deep_as_there_are_objects() {
        let mut t = Types::default();
        let word = t.int(32, false);
        let point = t.record(8, &[("x", word, 0), ("y", word, 4)]);
        let points = t.array(point, 2);
        let line = t.record(20, &[("ends", points, 0), ("n", word, 16)]);
        let text = t.add(0, true, TypeKind::Str);
        let text = t.ptr(text, false);
        let label = t.record(16, &[("text", text, 0), ("at", point, 8)]);
        let shallow = "__rt.shallow_copy(x)";
        let deep = "__rt.clone_val(x)";
        for (ty, expected) in [(point, shallow), (points, deep), (line, deep), (label, deep)] {
            assert_eq!(copied(&t, ty), (expected.to_owned(), vec![]));
        }
        let wrapper = TypeId(100);
        t.transparent(wrapper, line);
        assert_eq!(copied(&t, wrapper).0, deep);
    }

    #[test]
    fn a_copy_shares_what_a_pointer_names_and_the_pointer() {
        let mut t = Types::default();
        let word = t.int(32, false);
        let point = t.record(8, &[("x", word, 0), ("y", word, 4)]);
        let reference = t.ptr(point, false);
        let flat = t.record(8, &[("to", reference, 0), ("n", word, 4)]);
        assert_eq!(copied(&t, flat), ("__rt.shallow_copy(x)".to_owned(), vec![]));

        let nested = t.record(16, &[("flat", flat, 0), ("at", point, 8)]);
        let function = name(nested).into_string();
        let body = "return $v&&{flat:__rt.shallow_copy($v.flat),at:__rt.shallow_copy($v.at)}";
        let (call, functions) = copied(&t, nested);
        assert_eq!(call, format!("{function}(x)"));
        assert_eq!(functions, [(function.clone(), body.to_owned())]);

        // An array of them maps the function, and a tuple calls it.
        let both = t.array(nested, 2);
        let pair = t.tuple(36, &[(both, 0), (word, 32)]);
        let (_, functions) = copied(&t, pair);
        let bodies: Vec<_> = functions.iter().map(|(_, body)| body.as_str()).collect();
        let array = name(both).into_string();
        assert_eq!(
            bodies,
            [
                format!("return $v&&[{array}($v[0]),$v[1]]"),
                format!("return $v&&$v.map({function})"),
                body.to_owned(),
            ]
        );
    }

    #[test]
    fn only_the_variants_of_an_enum_that_hold_objects_are_rebuilt() {
        let mut t = Types::default();
        let word = t.int(32, false);
        let point = t.record(8, &[("x", word, 0), ("y", word, 4)]);
        let reference = t.ptr(point, false);
        // More of them than anybody would want to list.
        let mut names = vec![("Empty", &[][..]); 9];
        let at = [("at", point, 4)];
        let to = [("to", reference, 4)];
        names.extend([("At", &at[..]), ("To", &to[..])]);
        let shape = t.add(12, true, TypeKind::Enum {
            js_repr: EnumJsRepr::Tag { fieldless: false },
            discr: ISIZE,
            byte_layout: EnumByteLayout::Direct { tag_offset: 0, tag_size: 4, tag_signed: false },
            variants: variants(&names),
        });
        let (_, functions) = copied(&t, shape);
        let body = "return $v&&($v.TAG===\"At\"?{TAG:\"At\",at:__rt.shallow_copy($v.at)}\
                    :__rt.shallow_copy($v))";
        assert_eq!(functions, [(name(shape).into_string(), body.to_owned())]);
    }
}
