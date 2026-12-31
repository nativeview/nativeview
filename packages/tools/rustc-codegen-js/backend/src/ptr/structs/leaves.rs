//! What an aggregate consists of, down to its scalars.
//!
//! In linear memory a pointer to a struct is one to what it starts with, and what comes next is one step
//! away. In the object model each field has a name, so whoever walks through them is told what they
//! are called: `[start, path, kind, count]` for each scalar, which is the byte it starts at, the keys
//! that lead to it, its kind, and for an array of them, how many there are. `runtime/casts.js` shows
//! them in a row, and as bytes.

use crate::classify::peel_transparent_id;
use crate::ir::{TypeId, TypeKind, TypeTable};
use crate::jsast::{self, Expr};

use super::super::kind::is_pointer_kind;
use super::{Kinds, How, live_fields};

/// More of them than anybody would walk through by a pointer to the first.
const MAX_LEAVES: usize = 64;

/// What a type that has no kind is called in the leaves for a pointer to it.
const WANTED: &str = "#";

/// One of the values that an aggregate consists of, or an array of them.
pub(super) struct Leaf {
    start: u32,
    pub(super) path: Vec<Expr>,
    /// What it is: a kind, or [`WANTED`]. `None` for what has no bytes that could be read.
    pub(super) kind: Option<Expr>,
    pub(super) size: u32,
    /// How many there are, in an array.
    count: Option<u32>,
    /// Exact compiler element stride for a 1-element aggregate array (`[start, path, "", 0, stride]`).
    stride: Option<u32>,
}

impl Leaf {
    fn end(&self) -> u32 {
        self.start + self.size * self.count.unwrap_or(1)
    }

    /// Whether its bytes are those of a number, and not of something that they only stand for.
    fn is_plain(&self) -> bool {
        self.kind.as_ref().is_some_and(|kind| !is_pointer_kind(kind))
    }

    fn is(&self, wanted: &Expr) -> bool {
        self.kind.as_ref() == Some(wanted)
    }

    fn spec(self) -> Expr {
        if let Some(stride) = self.stride {
            return jsast::array(vec![
                jsast::num(self.start),
                jsast::array(self.path),
                jsast::string(""),
                jsast::num(0),
                jsast::num(stride),
            ]);
        }
        let count = if self.kind.is_some() { self.count } else { Some(self.end() - self.start) };
        let kind = self.kind.unwrap_or_else(|| jsast::string(""));
        let mut spec = vec![jsast::num(self.start), jsast::array(self.path), kind];
        spec.extend(count.map(jsast::num));
        jsast::array(spec)
    }
}

fn specs(leaves: Vec<Leaf>) -> Expr {
    jsast::array(leaves.into_iter().map(Leaf::spec).collect())
}

/// Finds the leaves of a type, where a `wanted` one is not looked into.
struct Search<'a, 'k> {
    types: &'a TypeTable,
    wanted: Option<TypeId>,
    kinds: &'a mut Kinds<'k>,
    mark_array1: bool,
    found: Vec<Leaf>,
}

impl Search<'_, '_> {
    /// What a `ty` is, if it is a leaf.
    fn kind(&mut self, ty: TypeId) -> Option<Expr> {
        let kind = (self.kinds)(ty);
        kind.or_else(|| (self.wanted == Some(ty)).then(|| jsast::string(WANTED)))
    }

    /// Adds those of the `ty` that is at the end of `path`, or says `None` if there are too many.
    fn add(&mut self, ty: TypeId, start: u32, path: &[Expr]) -> Option<()> {
        let types = self.types;
        let ty = peel_transparent_id(types, ty);
        let info = types.get(ty)?;
        if info.is_zst {
            return Some(());
        }
        let leaf = |kind, size, count| Leaf { start, path: path.to_vec(), kind, size, count, stride: None };
        let within = |key: Expr| [path, &[key]].concat();
        if let Some(kind) = self.kind(ty) {
            self.found.push(leaf(Some(kind), info.size, None));
        } else if let TypeKind::Array { elem, len } = &info.kind {
            let elem = peel_transparent_id(types, *elem);
            let (size, len) = (types.get(elem)?.size, u32::try_from(*len).ok()?);
            if let Some(kind) = self.kind(elem) {
                self.found.push(leaf(Some(kind), size, Some(len)));
            } else {
                for index in 0..len {
                    self.add(elem, start + index * size, &within(jsast::num(index)))?;
                }
                if self.mark_array1 && len == 1 && size > 0 {
                    self.found.push(Leaf {
                        start,
                        path: within(jsast::num(0)),
                        kind: None,
                        size,
                        count: Some(0),
                        stride: Some(size),
                    });
                }
            }
        } else if let Some(fields) = live_fields(types, ty) {
            for (key, field) in fields {
                self.add(field.ty, start + field.offset, &within(key))?;
            }
        } else {
            self.found.push(leaf(None, info.size, None));
        }
        (self.found.len() <= MAX_LEAVES).then_some(())
    }
}

/// The leaves of a `ty` in the order of their bytes.
fn leaves_of(
    types: &TypeTable,
    ty: TypeId,
    wanted: Option<TypeId>,
    mark_array1: bool,
    kinds: &mut Kinds<'_>,
) -> Option<Vec<Leaf>> {
    let mut search = Search { types, wanted, kinds, mark_array1, found: Vec::new() };
    search.add(ty, 0, &[])?;
    let mut leaves = search.found;
    leaves.sort_by_key(|leaf| (leaf.start, leaf.stride.is_some()));
    Some(leaves)
}

/// A pointer to a `from`, which starts with a `to`, as one to that. `None` if nobody can get anywhere
/// from there: then it is one to that field.
pub(super) fn run(
    types: &TypeTable,
    from: TypeId,
    to: TypeId,
    kinds: &mut Kinds<'_>,
) -> Option<How> {
    let wanted = kinds(to).unwrap_or_else(|| jsast::string(WANTED));
    let (size, step) = (types.get(from)?.size, types.get(to)?.size);
    let leaves = leaves_of(types, from, Some(to), false, kinds)?;
    let mut end = 0;
    for leaf in &leaves {
        if leaf.start != end || !leaf.is(&wanted) {
            break;
        }
        end = leaf.end();
    }
    let is_readable = wanted != jsast::string(WANTED) && leaves.iter().all(Leaf::is_plain);
    if end == 0 || (end <= step && end != size && !is_readable) {
        return None;
    }
    let field = match leaves.as_slice() {
        [Leaf { path, count: None, .. }] => Some(path.clone()),
        _ => None,
    };
    let reach = (end != size && !is_readable).then_some(end / step.max(1));
    Some(How::Run { size, to: wanted, step, leaves: specs(leaves), field, reach })
}

/// A pointer to a `from` as one to its bytes, which are read as a `to` each. `None` if there is nothing to
/// read, like in most of what a box is freed by.
pub(super) fn bytes(
    types: &TypeTable,
    from: TypeId,
    to: Expr,
    kinds: &mut Kinds<'_>,
) -> Option<How> {
    let size = types.get(from)?.size;
    let mut search = Search { types, wanted: None, kinds, mark_array1: false, found: Vec::new() };
    let is_all = search.add(from, 0, &[]).is_some();
    let mut leaves = search.found;
    leaves.sort_by_key(|leaf| leaf.start);
    let first = leaves.first().filter(|leaf| leaf.start == 0 && leaf.is_plain())?;
    if !is_all || !leaves.iter().all(Leaf::is_plain) {
        // It starts with bytes, which may be all that anybody wants to know.
        if first.size != 1 {
            return None;
        }
        let has_plain_after = is_all
            && leaves.iter().skip_while(|leaf| leaf.is_plain()).any(Leaf::is_plain);
        if has_plain_after {
            // Preserve plain leaves behind non-plain fields (e.g. `{ a: u8, mid: &str, x: u32 }`)
            // and mark only each non-plain field opaque so `leavesCompatible` catches mismatched
            // plain tails (`P0-11`).
            for leaf in &mut leaves {
                if !leaf.is_plain() {
                    let span = leaf.end() - leaf.start;
                    leaf.kind = None;
                    leaf.size = span;
                    leaf.count = None;
                    leaf.stride = None;
                }
            }
        } else {
            let keep = if is_all { leaves.iter().take_while(|leaf| leaf.is_plain()).count() } else { 1 };
            leaves.truncate(keep);
            let start = leaves[keep - 1].end();
            let rest = Leaf { start, path: Vec::new(), kind: None, size: size - start, count: None, stride: None };
            leaves.push(rest);
        }
    }
    Some(How::Bytes { size, to, leaves: specs(leaves) })
}

/// The scalar that an aggregate is, if it is nothing else, with the path that leads there.
pub(super) fn sole(types: &TypeTable, ty: TypeId, kinds: &mut Kinds<'_>) -> Option<Leaf> {
    live_fields(types, ty)?;
    let mut leaves = leaves_of(types, ty, None, false, kinds)?;
    let mut leaf = leaves.pop().filter(|_| leaves.is_empty())?;
    match leaf.count.take() {
        None => {}
        Some(1) => leaf.path.push(jsast::num(0)),
        Some(_) => return None,
    }
    (leaf.kind.is_some() && Some(leaf.size) == types.get(ty).map(|info| info.size)).then_some(leaf)
}

/// A pointer to an aggregate that is nothing but `leaf`, as one to that.
pub(super) fn to_sole(leaf: Leaf) -> Option<How> {
    let (size, to, path) = (leaf.size, leaf.kind.clone()?, leaf.path.clone());
    let leaves = specs(vec![leaf]);
    Some(How::Run { size, to, step: size, leaves, field: Some(path), reach: None })
}

/// What an address of a `ty` has to remember to find a byte of it again: its kind, or what it consists of.
pub(super) fn of_type(
    types: &TypeTable,
    ty: TypeId,
    kinds: &mut Kinds<'_>,
) -> (Option<Expr>, Option<Expr>) {
    let ty = peel_transparent_id(types, ty);
    if let Some(kind) = kinds(ty) {
        return (Some(kind), None);
    }
    let Some(leaves) = leaves_of(types, ty, None, true, kinds).filter(|leaves| !leaves.is_empty()) else {
        return (None, None);
    };
    (None, Some(specs(leaves)))
}
