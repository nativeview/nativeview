//! A pointer to a struct as a pointer to another one, or to something in it.
//!
//! In linear memory that is the same address. In the object model a struct is an object that has its
//! fields by name, and what a pointer to another type finds there depends on how the two lie on top
//! of each other:
//!
//! * the other type is the first thing in the struct, which has a place of its own, or it is a byte,
//!   which is one of all that the struct has;
//! * its fields are the first ones of the struct, so the object will do as it is;
//! * each of its fields is where the struct has one, too, with another name, in another struct or of
//!   a type that is read in another way: `__rt.restruct` shows the object under those names.
//!
//! Everything else asks for bytes. Both lowerers ask here.

use crate::classify::peel_transparent_id;
use crate::ir::types::{EnumByteLayout, EnumJsRepr, FieldLayout, ScalarKind};
use crate::ir::{ByteSeed, TypeId, TypeKind, TypeTable};
use crate::jsast::{self, Expr};

use super::kind::is_pointer_kind;

/// Longer than any chain of structs whose first field is a struct.
const MAX_DEPTH: usize = 16;

/// Where a pointer to another type leads.
pub(crate) struct Reprojected {
    /// The keys of the fields to go through.
    pub(crate) path: Vec<Expr>,
    /// The size of the struct, if what is at the end of the path is a byte or an array of them. A
    /// pointer to that is one to all of the bytes of the struct, which is how one is freed, and
    /// `__rt.scale` is told by the path where the first of them is.
    pub(crate) bytes: Option<u32>,
    /// What `__rt.restruct` is told about the struct that is there, if it is not the one asked for.
    pub(crate) view: Option<Expr>,
    /// Two types that one object is now a value of. If one of them is in linear memory, so is the
    /// other.
    pub(crate) alias: Option<(TypeId, TypeId)>,
}

/// How a value of one type is shown as one of another.
enum Shown {
    AsItIs,
    /// By way of what follows the path in a spec.
    By(Vec<Expr>),
}

/// The kind of a type that has one, as [`super::elem_kind`] says it.
type Kinds<'a> = dyn FnMut(TypeId) -> Option<Expr> + 'a;

/// A pointer to a `from` as one to a `to`, for two different types.
pub(crate) fn reproject(
    types: &TypeTable,
    from: TypeId,
    to: TypeId,
    kinds: &mut Kinds<'_>,
) -> Option<Reprojected> {
    let (from, to) = (peel_transparent_id(types, from), peel_transparent_id(types, to));
    let size = |ty| types.get(ty).map(|info| info.size);
    let bytes = size(from).filter(|_| size(to) == Some(1));
    let (mut at, mut path) = (from, Vec::new());
    for _ in 0..MAX_DEPTH {
        if let Some(None) = fields_of(types, at, to, kinds) {
            return Some(Reprojected { path, bytes: None, view: None, alias: Some((at, to)) });
        }
        let Some((key, first)) = live_fields(types, at).and_then(|fields| field_at(types, fields, 0))
        else {
            break;
        };
        path.push(key);
        at = peel_transparent_id(types, first.ty);
        let is_run = bytes.is_some()
            && matches!(types.get(at)?.kind, TypeKind::Array { elem, .. } if peel_transparent_id(types, elem) == to);
        if at == to || is_run {
            return Some(Reprojected { path, bytes, view: None, alias: None });
        }
    }
    let fields = fields_of(types, from, to, kinds)??;
    let size = |ty| jsast::num(size(ty).map_or(0.0, f64::from));
    let id = |ty: TypeId| jsast::string(format!("{:x}", ty.0));
    let view = jsast::object_of(vec![
        ("from", id(from)),
        ("to", id(to)),
        ("size", size(from)),
        ("step", size(to)),
        ("fields", fields),
    ]);
    Some(Reprojected { path: Vec::new(), bytes: None, view: Some(view), alias: Some((from, to)) })
}

/// The pointer to the bytes of the struct of `size` that `value` points to, the first of which are
/// at the end of `path`.
pub(crate) fn first_bytes(value: Expr, size: u32, path: Vec<Expr>) -> Expr {
    let (kind, to) = (jsast::undefined(), jsast::undefined());
    jsast::rt_call("scale", vec![value, jsast::num(size), kind, to, jsast::array(path)])
}

/// Whether both are structs, and their fields have different names.
pub(crate) fn are_named_apart(types: &TypeTable, a: TypeId, b: TypeId) -> bool {
    let names = |ty| {
        let fields = live_fields(types, peel_transparent_id(types, ty))?;
        Some(fields.into_iter().map(|(key, _)| key).collect::<Vec<_>>())
    };
    names(a).zip(names(b)).is_some_and(|(a, b)| a != b)
}

/// What it asks for that a value of one type, or what a pointer to it leads to, is taken for one of
/// another type. A view shows the first struct under other names, but not the ones that pointers in
/// it lead to, which are read by somebody who has no view of them. So two of those have to be the
/// same object, or else both of them bytes.
pub(crate) fn behind_pointers(
    types: &TypeTable,
    from: TypeId,
    to: TypeId,
    kinds: &mut Kinds<'_>,
) -> Vec<ByteSeed> {
    let is_struct = |ty| live_fields(types, ty).is_some_and(|fields| !fields.is_empty());
    let mut seeds = Vec::new();
    let mut pairs = vec![(from, to)];
    let mut done = 0;
    while let Some(&(from, to)) = pairs.get(done) {
        done += 1;
        let there = pointers_in(types, from);
        if there.is_empty() {
            continue;
        }
        for (offset, to) in pointers_in(types, to) {
            let Some(&(_, from)) = there.iter().find(|(at, _)| *at == offset) else { continue };
            if from == to {
                continue;
            }
            if !pairs.contains(&(from, to)) {
                pairs.push((from, to));
            }
            if is_struct(from) && is_struct(to) {
                let is_same = matches!(fields_of(types, from, to, kinds), Some(None));
                let seed = match is_same {
                    true => ByteSeed::Alias { from, to },
                    false => ByteSeed::PtrCast { from, to },
                };
                if !seeds.contains(&seed) {
                    seeds.push(seed);
                }
            }
        }
    }
    seeds
}

/// Where a `ty` has pointers, and what they point to, or to a run of what. Of an array that is what
/// the first element has.
fn pointers_in(types: &TypeTable, ty: TypeId) -> Vec<(u32, TypeId)> {
    let mut found = Vec::new();
    let mut inside = vec![(0, ty)];
    while let Some((offset, ty)) = inside.pop() {
        let ty = peel_transparent_id(types, ty);
        match types.get(ty).map(|info| &info.kind) {
            Some(TypeKind::Ptr { pointee, .. }) => {
                let pointee = peel_transparent_id(types, *pointee);
                found.push((offset, match types.get(pointee).map(|info| &info.kind) {
                    Some(TypeKind::Slice(elem)) => peel_transparent_id(types, *elem),
                    _ => pointee,
                }));
            }
            Some(TypeKind::Array { elem, .. } | TypeKind::Slice(elem)) => inside.push((offset, *elem)),
            Some(TypeKind::Enum { .. }) => {
                inside.extend(maybe_pointer(types, ty).map(|(pointer, _)| (offset, pointer)));
            }
            _ => {
                let fields = live_fields(types, ty).unwrap_or_default();
                inside.extend(fields.into_iter().map(|(_, field)| (offset + field.offset, field.ty)));
            }
        }
    }
    found
}

/// The fields of a `ty` that are not zero sized, by their keys, if it is a struct or a tuple.
fn live_fields(types: &TypeTable, ty: TypeId) -> Option<Vec<(Expr, &FieldLayout)>> {
    let info = types.get(ty).filter(|info| info.is_sized)?;
    let (fields, is_tuple) = match &info.kind {
        TypeKind::Struct { fields, transparent_field: None, .. } => (fields, false),
        TypeKind::Tuple { fields } => (fields, true),
        _ => return None,
    };
    let is_live = |field: &FieldLayout| types.get(field.ty).is_some_and(|info| !info.is_zst);
    let key = |index: u32, field: &FieldLayout| {
        if is_tuple { jsast::num(index) } else { jsast::string(field.name.clone()) }
    };
    let live = (0..).zip(fields).filter(|(_, field)| is_live(field));
    Some(live.map(|(index, field)| (key(index, field), field)).collect())
}

/// The one of `fields` that has the byte at `offset`.
fn field_at<'t>(
    types: &TypeTable,
    fields: Vec<(Expr, &'t FieldLayout)>,
    offset: u32,
) -> Option<(Expr, &'t FieldLayout)> {
    fields.into_iter().find(|(_, field)| {
        let size = types.get(field.ty).map_or(0, |info| info.size);
        field.offset <= offset && offset - field.offset < size
    })
}

/// The `fields` of a spec that shows a `from` as a `to`: for the name of each field the path to
/// where it is in a `from`, followed by what says how it is shown, if it is not as it is. Inside,
/// `None` if the object will do.
#[allow(clippy::option_option)]
fn fields_of(
    types: &TypeTable,
    from: TypeId,
    to: TypeId,
    kinds: &mut Kinds<'_>,
) -> Option<Option<Expr>> {
    let size = |ty| types.get(ty).map(|info| info.size);
    if size(from)? < size(to)? {
        return None;
    }
    let mut is_same = true;
    let mut entries = Vec::new();
    for (key, field) in live_fields(types, to)? {
        let (path, shown) = find(types, from, field, kinds)?;
        is_same &= matches!(shown, Shown::AsItIs) && path == [key];
        let mut entry = vec![jsast::array(path)];
        if let Shown::By(how) = shown {
            entry.extend(how);
        }
        entries.push((field.name.clone(), jsast::array(entry)));
    }
    if is_same {
        return Some(None);
    }
    // A tuple is an array, which has no names to show things under.
    matches!(types.get(to)?.kind, TypeKind::Struct { .. }).then(|| Some(jsast::object(entries)))
}

/// The place in a `from` where the field `wanted` of another type is, and how it is shown as one.
fn find(
    types: &TypeTable,
    from: TypeId,
    wanted: &FieldLayout,
    kinds: &mut Kinds<'_>,
) -> Option<(Vec<Expr>, Shown)> {
    let (mut at, mut offset, mut path) = (from, wanted.offset, Vec::new());
    for _ in 0..MAX_DEPTH {
        let (key, field) = field_at(types, live_fields(types, at)?, offset)?;
        path.push(key);
        offset -= field.offset;
        at = peel_transparent_id(types, field.ty);
        if offset == 0
            && let Some(shown) = show(types, at, peel_transparent_id(types, wanted.ty), kinds)
        {
            return Some((path, shown));
        }
    }
    None
}

/// How a `from` is shown as a `to`, if that takes no bytes.
fn show(types: &TypeTable, from: TypeId, to: TypeId, kinds: &mut Kinds<'_>) -> Option<Shown> {
    if from == to {
        return Some(Shown::AsItIs);
    }
    let maybe = (maybe_pointer(types, from), maybe_pointer(types, to));
    if maybe.0.is_some() || maybe.1.is_some() {
        let pointer = |maybe: &Option<(TypeId, Expr)>, ty| maybe.as_ref().map_or(ty, |(ty, _)| *ty);
        let (a, b) = (pointer(&maybe.0, from), pointer(&maybe.1, to));
        let Shown::AsItIs = show(types, a, b, kinds)? else { return None };
        let a = maybe.0.map(|(_, kind)| kind).or_else(|| kinds(a))?;
        let b = maybe.1.map(|(_, kind)| kind).or_else(|| kinds(b))?;
        return Some(if a == b { Shown::AsItIs } else { Shown::By(vec![a, b]) });
    }
    match (kinds(from), kinds(to)) {
        (Some(a), Some(b)) => {
            let size = |ty| types.get(ty).map(|info| info.size);
            if size(from) != size(to) || !are_held_alike(types, from, to) {
                None
            } else if a == b || (is_pointer_kind(&a) && is_pointer_kind(&b)) {
                Some(Shown::AsItIs)
            } else {
                Some(Shown::By(vec![a, b]))
            }
        }
        (None, None) => Some(match fields_of(types, from, to, kinds)? {
            None => Shown::AsItIs,
            Some(fields) => Shown::By(vec![fields]),
        }),
        _ => None,
    }
}

/// For an enum that is a pointer or else nothing, which are the bytes of the null pointer
/// (`Option<&T>`, `Option<fn()>`): the type of the pointer, and `["?", tag, some, none, key]`, which
/// stands for its kind in a spec. The first is what the object has its variant under, the next two
/// are the variants, and the last is what it has the pointer under.
fn maybe_pointer(types: &TypeTable, ty: TypeId) -> Option<(TypeId, Expr)> {
    let info = types.get(ty).filter(|info| info.size == 4)?;
    let TypeKind::Enum {
        js_repr: EnumJsRepr::Tag { fieldless: false },
        byte_layout:
            EnumByteLayout::Niche { tag_offset: 0, tag_size: 4, untagged_variant, niche_value_start: 0, .. },
        variants,
        ..
    } = &info.kind
    else {
        return None;
    };
    let ([_, _], some @ (0 | 1)) = (variants.as_slice(), *untagged_variant) else { return None };
    let none = 1 - some;
    let live = |index: u32| {
        let is_live = |field: &&FieldLayout| types.get(field.ty).is_none_or(|info| !info.is_zst);
        variants[index as usize].fields.iter().filter(is_live)
    };
    let mut payload = live(some);
    let (Some(field), None, None) = (payload.next(), payload.next(), live(none).next()) else {
        return None;
    };
    let pointer = peel_transparent_id(types, field.ty);
    let is_pointer = matches!(
        types.get(pointer)?.kind,
        TypeKind::Ptr { .. } | TypeKind::Scalar(ScalarKind::FnPtr)
    );
    let tag = |index: u32| crate::value::tag_literal(&variants[index as usize].name, index);
    is_pointer.then(|| {
        let key = |name: &str| jsast::string(name);
        let kind = [key("?"), key(crate::value::tag_key()), tag(some), tag(none), key(&field.name)];
        (pointer, jsast::array(kind.into()))
    })
}

/// Whether two pointers have the same form. A reference to an object is the object, and a raw
/// pointer to it is a place.
fn are_held_alike(types: &TypeTable, a: TypeId, b: TypeId) -> bool {
    let kind = |ty| types.get(ty).map(|info| &info.kind);
    let (Some(TypeKind::Ptr { pointee: x, is_raw: x_raw, .. }), Some(TypeKind::Ptr { pointee: y, is_raw: y_raw, .. })) =
        (kind(a), kind(b))
    else {
        return true;
    };
    let is_object = |ty: &TypeId| types.get(*ty).is_some_and(|info| info.is_indirect_js);
    x_raw == y_raw || !(is_object(x) || is_object(y))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ir::testing::Types;
    use crate::ir::types::ScalarKind;
    use crate::jsast::Style;

    /// The path and the fields of the view, or `None` if it takes bytes.
    fn shown(t: &Types, from: TypeId, to: TypeId) -> Option<(String, String)> {
        let js = |expr: &Expr| jsast::expr_to_string_styled(expr, Style::Compact);
        let mut kinds =
            |ty| crate::ptr::elem_kind(&t.table, None, ty, &mut |_, value| value);
        let found = reproject(&t.table, from, to, &mut kinds)?;
        let path = found.path.iter().map(js).chain(found.bytes.map(|size| format!("of {size}")));
        let path = path.collect::<Vec<_>>().join(".");
        let view = found.view.map_or(String::new(), |view| {
            let js = js(&view);
            js.split_once("fields:").expect("fields").1.trim_end_matches('}').to_owned() + "}"
        });
        Some((path, view))
    }

    fn is(path: &str, view: &str) -> Option<(String, String)> {
        Some((path.to_owned(), view.to_owned()))
    }

    #[test]
    fn a_struct_starts_with_what_is_in_it() {
        let mut t = Types::default();
        let (word, long) = (t.int(32, false), t.int(64, false));
        let header = t.record(8, &[("version", word, 0), ("size", word, 4)]);
        let table = t.record(16, &[("header", header, 0), ("n", long, 8)]);
        let kept = t.record(24, &[("ops", table, 0), ("drop", long, 16)]);
        assert_eq!(shown(&t, kept, table), is("\"ops\"", ""));
        assert_eq!(shown(&t, kept, header), is("\"ops\".\"header\"", ""));
        assert_eq!(shown(&t, kept, word), is("\"ops\".\"header\".\"version\"", ""));
        assert_eq!(shown(&t, table, long), None);
        let pair = t.tuple(16, &[(header, 0), (long, 8)]);
        assert_eq!(shown(&t, pair, header), is("0", ""));
    }

    #[test]
    fn a_byte_is_one_of_all_the_bytes() {
        let mut t = Types::default();
        let (byte, word) = (t.int(8, false), t.int(32, false));
        let flags = t.record(8, &[("n", word, 4), ("kind", byte, 0), ("more", byte, 1)]);
        let kept = t.record(12, &[("flags", flags, 0), ("n", word, 8)]);
        assert_eq!(shown(&t, flags, byte), is("\"kind\".of 8", ""));
        assert_eq!(shown(&t, kept, byte), is("\"flags\".\"kind\".of 12", ""));
        assert_eq!(shown(&t, kept, flags), is("\"flags\"", ""));
        let sole = t.record(1, &[("value", byte, 0)]);
        assert_eq!(shown(&t, sole, byte), is("\"value\".of 1", ""));
        // The first of a run, but not of one of something else.
        let (run, words) = (t.array(byte, 6), t.array(word, 2));
        let (text, numbers) = (t.record(8, &[("text", run, 0)]), t.record(8, &[("all", words, 0)]));
        assert_eq!(shown(&t, text, byte), is("\"text\".of 8", ""));
        assert_eq!(shown(&t, numbers, byte), None);
        assert_eq!(shown(&t, numbers, word), None);
    }

    #[test]
    fn a_prefix_with_the_same_names_is_the_object() {
        let mut t = Types::default();
        let (word, long) = (t.int(32, false), t.int(64, false));
        let table = t.record(24, &[("version", word, 0), ("size", word, 4), ("hash", long, 8), ("more", word, 16)]);
        let header = t.record(16, &[("version", word, 0), ("size", word, 4), ("hash", long, 8)]);
        let kept = t.record(32, &[("ops", table, 0), ("drop", word, 24)]);
        assert_eq!(shown(&t, table, header), is("", ""));
        assert_eq!(shown(&t, kept, header), is("\"ops\"", ""));
        // The other way there are bytes that nobody has.
        assert_eq!(shown(&t, header, table), None);
        let mut kinds = |_| None;
        let found = reproject(&t.table, kept, header, &mut kinds).expect("a prefix");
        assert_eq!(found.alias, Some((table, header)));
    }

    #[test]
    fn a_field_is_found_by_its_offset() {
        let mut t = Types::default();
        let (word, float) = (t.int(32, false), t.scalar(4, ScalarKind::Float { bits: 32 }));
        let vector = t.record(8, &[("x", float, 0), ("y", float, 4)]);
        let size = t.record(8, &[("w", float, 0), ("h", float, 4)]);
        assert_eq!(shown(&t, size, vector), is("", r#"{x:[["w"]],y:[["h"]]}"#));
        let rect = t.record(20, &[("at", vector, 0), ("size", size, 8), ("tag", word, 16)]);
        let frame = t.record(16, &[("origin", vector, 0), ("extent", vector, 8)]);
        let nested = r#"{origin:[["at"]],extent:[["size"],{x:[["w"]],y:[["h"]]}]}"#;
        assert_eq!(shown(&t, rect, frame), is("", nested));
        let flat = t.record(12, &[("x", float, 0), ("y", float, 4), ("w", float, 8)]);
        assert_eq!(shown(&t, rect, flat), is("", r#"{x:[["at","x"]],y:[["at","y"]],w:[["size","w"]]}"#));
        // Half of a field is not a field, and neither is what lies between two.
        let long = t.int(64, false);
        let halves = t.record(8, &[("low", word, 0), ("high", word, 4)]);
        let whole = t.record(8, &[("all", long, 0)]);
        assert_eq!(shown(&t, whole, halves), None);
        assert_eq!(shown(&t, halves, whole), None);
    }

    #[test]
    fn a_field_of_another_type_is_read_by_its_kinds() {
        let mut t = Types::default();
        let (word, signed) = (t.int(32, false), t.int(32, true));
        let function = t.scalar(4, ScalarKind::FnPtr);
        let maybe = t.option(function, 0);
        let (raw, shared) = (t.ptr(word, true), t.ptr(word, false));
        let table = t.record(12, &[("n", word, 0), ("get", function, 4), ("at", raw, 8)]);
        let view = t.record(12, &[("m", signed, 0), ("tear", maybe, 4), ("to", shared, 8)]);
        let (_, fields) = shown(&t, table, view).expect("no bytes");
        let maybe_kind = r#"["?","TAG","Some","None","_0"]"#;
        let expected =
            format!(r#"{{m:[["n"],"u32","i32"],tear:[["get"],"ptr",{maybe_kind}],to:[["at"]]}}"#);
        assert_eq!(fields, expected);
        let back = format!(r#"{{n:[["m"],"i32","u32"],get:[["tear"],{maybe_kind},"ptr"],at:[["to"]]}}"#);
        assert_eq!(shown(&t, view, table), is("", &back));
        // An object by reference is not what a raw pointer to it is.
        let (raw, shared) = (t.ptr(table, true), t.ptr(table, false));
        let (a, b) = (t.record(4, &[("p", raw, 0)]), t.record(4, &[("q", shared, 0)]));
        assert_eq!(shown(&t, a, b), None);
    }

    #[test]
    fn a_pointer_or_nothing_is_a_pointer() {
        let mut t = Types::default();
        let (word, float) = (t.int(32, false), t.scalar(4, ScalarKind::Float { bits: 32 }));
        let object = t.record(4, &[("x", float, 0)]);
        let held = |t: &mut Types, name: &str, ty: TypeId, niche: Option<u128>| {
            let ty = niche.map_or(ty, |niche| t.option(ty, niche));
            t.record(4, &[(name, ty, 0)])
        };
        let (a, b) = (t.scalar(4, ScalarKind::FnPtr), t.scalar(4, ScalarKind::FnPtr));
        let (a, b) = (held(&mut t, "f", a, Some(0)), held(&mut t, "f", b, Some(0)));
        // Two functions of different types, and nothing else.
        assert_eq!(shown(&t, a, b), is("", ""));
        let (shared, raw) = (t.ptr(word, false), t.ptr(word, true));
        let next = held(&mut t, "next", shared, Some(0));
        let link = held(&mut t, "link", raw, None);
        let kind = r#"["?","TAG","Some","None","_0"]"#;
        assert_eq!(shown(&t, next, link), is("", &format!(r#"{{link:[["next"],{kind},"*u32"]}}"#)));
        assert_eq!(shown(&t, link, next), is("", &format!(r#"{{next:[["link"],"*u32",{kind}]}}"#)));
        // A number is no pointer, and neither is an object: those take bytes.
        let number = held(&mut t, "n", word, None);
        assert_eq!(shown(&t, next, number), None);
        assert_eq!(shown(&t, number, next), None);
        let (shared, raw) = (t.ptr(object, false), t.ptr(object, true));
        let (shared, raw) = (held(&mut t, "o", shared, Some(0)), held(&mut t, "o", raw, None));
        assert_eq!(shown(&t, shared, raw), None);
        // Nothing is the null pointer, or it is not one.
        let odd = t.int(32, false);
        let (odd, function) = (held(&mut t, "f", odd, Some(5)), a);
        assert_eq!(shown(&t, odd, function), None);
    }

    #[test]
    fn what_pointers_lead_to_is_one_object_or_bytes() {
        let mut t = Types::default();
        let (word, float) = (t.int(32, false), t.scalar(4, ScalarKind::Float { bits: 32 }));
        let [vector, size, same] =
            [["x", "y"], ["w", "h"], ["x", "y"]].map(|[a, b]| t.record(8, &[(a, float, 0), (b, float, 4)]));
        let behind = |t: &Types, from, to| {
            let mut kinds = |ty| crate::ptr::elem_kind(&t.table, None, ty, &mut |_, value| value);
            behind_pointers(&t.table, from, to, &mut kinds)
        };
        let bytes = vec![ByteSeed::PtrCast { from: size, to: vector }];
        // The two themselves are what the cast is about.
        assert_eq!(behind(&t, size, vector), []);
        let [to_vector, to_size, to_same, to_word] = [vector, size, same, word].map(|ty| t.ptr(ty, true));
        assert_eq!(behind(&t, to_size, to_vector), bytes);
        assert_eq!(behind(&t, to_same, to_vector), [ByteSeed::Alias { from: same, to: vector }]);
        // Nothing is known of what is behind an erased pointer, and a number is no struct.
        let unit = t.unit();
        let erased = t.ptr(unit, true);
        for other in [erased, to_word, word] {
            assert_eq!(behind(&t, to_size, other), []);
            assert_eq!(behind(&t, other, to_vector), []);
        }
        // In a field at the same place, in an array or a slice, or where there may be none.
        let (some_size, some_vector) = (t.option(to_size, 0), t.option(to_vector, 0));
        let a = t.record(12, &[("n", word, 0), ("a", some_size, 4), ("b", to_word, 8)]);
        let b = t.record(12, &[("n", word, 0), ("c", to_vector, 4), ("d", to_vector, 8)]);
        assert_eq!(behind(&t, a, b), bytes);
        let c = t.record(12, &[("e", to_vector, 0), ("n", word, 4), ("f", some_vector, 8)]);
        assert_eq!(behind(&t, a, c), []);
        let (sizes, vectors) = (t.slice(to_size), t.array(to_vector, 3));
        assert_eq!(behind(&t, sizes, vectors), bytes);
        let (run_of_sizes, run_of_vectors) = (t.slice(size), t.slice(vector));
        let (run_of_sizes, run_of_vectors) = (t.ptr(run_of_sizes, false), t.ptr(run_of_vectors, false));
        assert_eq!(behind(&t, run_of_sizes, run_of_vectors), bytes);
        // However far away it is, and in a list that leads back to itself.
        let (first, second) = (TypeId(901), TypeId(902));
        let (to_first, to_second) = (t.ptr(first, true), t.ptr(second, true));
        for (ty, fields) in [
            (first, [("size", to_size, 0), ("next", to_first, 4)]),
            (second, [("at", to_vector, 0), ("link", to_second, 4)]),
        ] {
            t.set(ty, 8, true, TypeKind::Struct {
                fields: crate::ir::testing::layouts(&fields),
                transparent_field: None,
                unsized_tail: None,
            });
        }
        let mut found = behind(&t, first, second);
        found.sort();
        let mut expected = vec![bytes[0], ByteSeed::PtrCast { from: first, to: second }];
        expected.sort();
        assert_eq!(found, expected);
        let (far, away) = (t.ptr(to_size, true), t.ptr(to_vector, true));
        assert_eq!(behind(&t, far, away), bytes);
    }

    #[test]
    fn structs_with_other_names_are_told_apart() {
        let mut t = Types::default();
        let word = t.int(32, false);
        let [a, b, c] = ["x", "x", "y"].map(|name| t.record(4, &[(name, word, 0)]));
        assert!(!are_named_apart(&t.table, a, b));
        assert!(are_named_apart(&t.table, a, c));
        assert!(!are_named_apart(&t.table, a, word));
    }
}
