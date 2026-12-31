//! A pointer to a struct as a pointer to another one, or to something in it.
//!
//! In linear memory that is the same address. In the object model a struct is an object that has its
//! fields by name, and what a pointer to another type finds there depends on how the two lie on top
//! of each other:
//!
//! * the other type is the first thing in the struct, which has a place of its own. What comes after it is
//!   in reach from there, so if that is of the same type, or a scalar as well, the pointer is one to a view
//!   that has it all in a row (`leaves.rs`);
//! * it is a byte, which is one of all that the struct has;
//! * one of the two is nothing but one scalar, and the other is one of the same size;
//! * its fields are the first ones of the struct, so the object will do as it is;
//! * each of its fields is where the struct has one, too, with another name, in another struct or of
//!   a type that is read in another way: `__rt.restruct` shows the object under those names.
//!
//! Everything else asks for bytes. Both lowerers ask here.

mod leaves;
#[cfg(test)]
mod tests;

use crate::classify::peel_transparent_id;
use crate::ir::types::{EnumByteLayout, EnumJsRepr, FieldLayout, ScalarKind};
use crate::ir::{ByteSeed, TypeId, TypeKind, TypeTable};
use crate::jsast::{self, Expr};

use super::kind::{is_pointer_kind, recast};

/// Longer than any chain of structs whose first field is a struct.
const MAX_DEPTH: usize = 16;

/// Where a pointer to another type leads.
enum How {
    /// To the field at the end of this path, or to the object that is there if there is none.
    Field(Vec<Expr>),
    /// To the first of the values of the kind `to` and `step` bytes in a struct of `size`, from which the
    /// others are in reach: `reach` of them, or as far as anybody goes. If there is only one, it is the
    /// `field` at the end of this path.
    Run { size: u32, to: Expr, step: u32, leaves: Expr, field: Option<Vec<Expr>>, reach: Option<u32> },
    /// To the bytes of a struct of `size`, each of which is read as a `to`. This is also how one is freed.
    Bytes { size: u32, to: Expr, leaves: Expr },
    /// To a struct made up around the scalar that it consists of, which is at the end of this path.
    Around { path: Vec<Expr>, size: u32, kind: Expr },
    /// To the object that `__rt.restruct` shows by this.
    View(Expr),
}

/// What an address of a `ty` has to remember to find a byte of it again.
pub(crate) fn address_layout(
    types: &TypeTable,
    ty: TypeId,
    kinds: &mut Kinds<'_>,
) -> (Option<Expr>, Option<Expr>) {
    leaves::of_type(types, ty, kinds)
}

/// How a pointer to one type becomes one to another.
pub(crate) struct Reprojected {
    how: How,
    /// The kinds of two scalars of the same place, if the one that is there is not the one asked for.
    recast: Option<[(Expr, u32); 2]>,
    /// Two types that one object is now a value of. If one of them is in linear memory, so is the
    /// other.
    pub(crate) alias: Option<(TypeId, TypeId)>,
}

impl From<How> for Reprojected {
    fn from(how: How) -> Self {
        Reprojected { how, recast: None, alias: None }
    }
}

impl Reprojected {
    /// The pointer that `value` becomes. `zero` makes a zero of what it is to.
    pub(crate) fn apply(self, value: Expr, zero: impl FnOnce() -> Expr) -> Expr {
        let rt = jsast::rt_call;
        let read_as = |value, recasted: Option<[(Expr, u32); 2]>| match recasted {
            Some([from, to]) => {
                let zero = zero_of(&to.0);
                recast(value, (from.0, from.1.into()), (to.0, to.1.into()), || zero)
            }
            None => value,
        };
        match self.how {
            How::Field(path) if path.is_empty() => value,
            How::Field(path) => match field_in_sight(&value) {
                Some(object) => within(object, path),
                None => rt("field", vec![value, jsast::array(path)]),
            },
            How::Run { size, to, step, leaves, field, .. } => {
                let pointer = match field.and_then(|path| Some((field_in_sight(&value)?, path))) {
                    Some((object, path)) => within(object, path),
                    None => rt("run", vec![value, jsast::num(size), to, jsast::num(step), leaves]),
                };
                read_as(pointer, self.recast)
            }
            How::Bytes { size, to, leaves } => {
                let to = if to == jsast::string("u8") { jsast::undefined() } else { to };
                rt("scale", vec![value, jsast::num(size), jsast::undefined(), to, leaves])
            }
            How::Around { path, size, kind } => {
                let mut args = vec![read_as(value, self.recast), jsast::array(path)];
                if size == 1 {
                    args.push(zero());
                    if kind != jsast::string("u8") {
                        args.push(kind);
                    }
                } else {
                    args.push(jsast::undefined());
                    args.push(kind);
                }
                rt("wrap", args)
            }
            How::View(view) => rt("restruct", vec![value, view]),
        }
    }

    /// The same with its constants shared by `share`, which is told what to call them.
    pub(crate) fn shared(mut self, share: impl FnOnce(&str, Expr) -> Expr) -> Self {
        let (stem, constant) = match &mut self.how {
            How::View(view) => ("struct_view", view),
            How::Run { leaves, .. } | How::Bytes { leaves, .. } => ("leaves", leaves),
            How::Field(_) | How::Around { .. } => return self,
        };
        *constant = share(stem, std::mem::replace(constant, Expr::Undefined));
        self
    }

    /// Whether each element of a slice becomes one of another, so that the pointer to it keeps its length.
    pub(crate) fn is_each(&self) -> bool {
        matches!(&self.how, How::View(_)) || matches!(&self.how, How::Field(path) if path.is_empty())
    }

    /// Whether there are `count` values in a row from there on.
    pub(crate) fn reaches(&self, count: u64) -> bool {
        match &self.how {
            How::Run { reach, .. } => reach.is_none_or(|reach| count <= reach.into()),
            How::Field(path) => count == 1 && !path.is_empty(),
            How::Bytes { .. } => true,
            How::Around { .. } | How::View(_) => false,
        }
    }
}

/// The object that `pointer` names a field of, if it says so itself: `a.b` for `{ buf: a, off: "b" }`.
/// One that `__rt.made` has a hand in may not be there yet.
fn field_in_sight(pointer: &Expr) -> Option<Expr> {
    let Expr::Object(entries) = pointer else { return None };
    match entries.as_slice() {
        [(buf, object), (off, Expr::Str(name)), ..]
            if buf == super::BUF && off == super::OFF && !matches!(object, Expr::Call(..)) =>
        {
            Some(jsast::member(object.clone(), name.clone()))
        }
        _ => None,
    }
}

/// The pointer to what `path` leads to in `object`.
fn within(object: Expr, mut path: Vec<Expr>) -> Expr {
    let last = path.pop().unwrap_or_else(jsast::undefined);
    let into = |object, key| match key {
        Expr::Str(name) => jsast::member(object, name),
        key => jsast::index(object, key),
    };
    super::slot(path.into_iter().fold(object, into), last)
}

/// What makes a zero of this kind, for a zeroed block of memory. That only matters for the ones that
/// are as small as a byte.
fn zero_of(kind: &Expr) -> Expr {
    match kind {
        Expr::Str(kind) if kind == "bool" => jsast::arrow(Vec::new(), jsast::boolean(false)),
        Expr::Str(_) => jsast::arrow(Vec::new(), jsast::num(0)),
        _ => jsast::null(),
    }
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
    let (from_size, to_size) = (size(from)?, size(to)?);
    let kind = kinds(to);
    if live_fields(types, from).is_none() {
        // A scalar is all that there is of a struct around it.
        let there = kinds(from)?;
        let sole = leaves::sole(types, to, kinds).filter(|leaf| leaf.size == from_size)?;
        let target_kind = sole.kind.clone().unwrap_or_else(|| there.clone());
        let recast = sole.kind.filter(|kind| *kind != there);
        let recast = recast.map(|kind| [(there, from_size), (kind, sole.size)]);
        let how = How::Around { path: sole.path, size: from_size, kind: target_kind };
        return Some(Reprojected { recast, ..how.into() });
    }
    if let Some(kind) = kind.clone().filter(|_| to_size == 1) {
        return leaves::bytes(types, from, kind, kinds).map(Into::into);
    }
    let (mut at, mut path) = (from, Vec::new());
    for _ in 0..MAX_DEPTH {
        if let Some(None) = fields_of(types, at, to, kinds, false) {
            return Some(Reprojected { alias: Some((at, to)), ..How::Field(path).into() });
        }
        let Some((key, first)) = live_fields(types, at).and_then(|fields| field_at(types, fields, 0))
        else {
            break;
        };
        path.push(key);
        at = peel_transparent_id(types, first.ty);
        if at == to {
            let run = leaves::run(types, from, to, kinds);
            return Some(run.unwrap_or(How::Field(path)).into());
        }
    }
    if let Some(kind) = kind {
        let sole = leaves::sole(types, from, kinds)?;
        let there = (sole.kind.clone()?, sole.size);
        let recast = (there.0 != kind).then_some([there, (kind, to_size)]);
        return Some(Reprojected { recast, ..leaves::to_sole(sole)?.into() });
    }
    let (_, from_leaves) = leaves::of_type(types, from, kinds);
    let fields = fields_of(types, from, to, kinds, from_leaves.is_none())??;
    let id = |ty: TypeId| jsast::string(format!("{:x}", ty.0));
    let mut entries = vec![
        ("from", id(from)),
        ("to", id(to)),
        ("size", jsast::num(from_size)),
        ("step", jsast::num(to_size)),
    ];
    if let Some(from_leaves) = from_leaves {
        entries.push(("leaves", from_leaves));
    }
    entries.push(("fields", fields));
    let view = jsast::object_of(entries);
    Some(Reprojected { alias: Some((from, to)), ..How::View(view).into() })
}

/// Whether both are structs, tuples or arrays, and what they consist of has different names.
pub(crate) fn are_named_apart(types: &TypeTable, a: TypeId, b: TypeId) -> bool {
    let names = |ty| {
        let ty = peel_transparent_id(types, ty);
        if let TypeKind::Array { len, .. } = types.get(ty)?.kind {
            return Some((0..len).map(|index| jsast::num(index as f64)).collect::<Vec<_>>());
        }
        Some(live_fields(types, ty)?.into_iter().map(|(key, _)| key).collect())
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
                let is_same = matches!(fields_of(types, from, to, kinds, false), Some(None));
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
    emit_off: bool,
) -> Option<Option<Expr>> {
    let size = |ty| types.get(ty).map(|info| info.size);
    if size(from)? < size(to)? {
        return None;
    }
    let mut is_same = true;
    let mut entries = Vec::new();
    for (key, field) in live_fields(types, to)? {
        let (path, seg_offs, shown) = find(types, from, field, kinds, emit_off)?;
        is_same &= matches!(shown, Shown::AsItIs) && path == [key];
        let mut entry = vec![jsast::array(path)];
        match shown {
            Shown::By(how) => {
                let is_sub_map = how.len() == 1;
                entry.extend(how);
                if emit_off && (is_sub_map || seg_offs.len() > 1) {
                    let meta = if seg_offs.len() > 1 {
                        jsast::array(seg_offs.into_iter().map(jsast::num).collect())
                    } else {
                        jsast::num(field.offset)
                    };
                    entry.push(meta);
                }
            }
            Shown::AsItIs => {
                if emit_off && seg_offs.len() > 1 {
                    entry.push(jsast::undefined());
                    entry.push(jsast::array(seg_offs.into_iter().map(jsast::num).collect()));
                }
            }
        }
        entries.push((field.name.clone(), jsast::array(entry)));
    }
    if is_same {
        return Some(None);
    }
    // A tuple is an array, which has no names to show things under.
    matches!(types.get(to)?.kind, TypeKind::Struct { .. }).then(|| Some(jsast::object(entries)))
}

/// The place in a `from` where the field `wanted` of another type is, its per-segment offsets,
/// and how it is shown as one.
fn find(
    types: &TypeTable,
    from: TypeId,
    wanted: &FieldLayout,
    kinds: &mut Kinds<'_>,
    emit_off: bool,
) -> Option<(Vec<Expr>, Vec<u32>, Shown)> {
    let (mut at, mut offset, mut path, mut seg_offs) = (from, wanted.offset, Vec::new(), Vec::new());
    for _ in 0..MAX_DEPTH {
        let (key, field) = field_at(types, live_fields(types, at)?, offset)?;
        path.push(key);
        seg_offs.push(field.offset);
        offset -= field.offset;
        at = peel_transparent_id(types, field.ty);
        if offset == 0
            && let Some(shown) = show(types, at, peel_transparent_id(types, wanted.ty), kinds, emit_off)
        {
            return Some((path, seg_offs, shown));
        }
    }
    None
}

/// How a `from` is shown as a `to`, if that takes no bytes.
fn show(
    types: &TypeTable,
    from: TypeId,
    to: TypeId,
    kinds: &mut Kinds<'_>,
    emit_off: bool,
) -> Option<Shown> {
    if from == to {
        return Some(Shown::AsItIs);
    }
    let maybe = (maybe_pointer(types, from), maybe_pointer(types, to));
    if maybe.0.is_some() || maybe.1.is_some() {
        let pointer = |maybe: &Option<(TypeId, Expr)>, ty| maybe.as_ref().map_or(ty, |(ty, _)| *ty);
        let (a, b) = (pointer(&maybe.0, from), pointer(&maybe.1, to));
        let Shown::AsItIs = show(types, a, b, kinds, emit_off)? else { return None };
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
        (None, None) => Some(match fields_of(types, from, to, kinds, emit_off)? {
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
