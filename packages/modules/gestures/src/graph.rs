//! [`GestureGraphRes`]: one node's compiled recognizers, composition groups and cross-node
//! relations as a flat `&[u32]` resource, read zero-copy through [`GestureGraphView`].
//!
//! ```text
//! [0]  GRAPH_MAGIC
//! [1]  leaf_count | group_count << 8 | relation_count << 16
//! groups     group_count × 1 word:   op | parent << 8 | position << 16 | IMPLICIT << 24
//! leaves     leaf_count × LEAF_WORDS: tag | priority << 8 | parent << 16 | position << 24,
//!                                     handle, pointer filter, PARAM_WORDS params
//! relations  relation_count × 2:      source_leaf | kind << 8, target handle
//! ```
//!
//! Groups are stored parents-first; `parent = NO_PARENT` marks the single root (a group, or the
//! only leaf). Leaf `i` reports its events in slot `i`.

use nativeview_abi::Key64;
use nativeview_store::{FlatResource, ValidatedWords};

use crate::compose::{Composition, RelationKind, TreePriority};
use crate::config::PARAM_WORDS;
use crate::handle::GestureHandle;
use crate::recognizer::Recognizer;

/// First word of every graph (`"NVG"` + version 1).
pub const GRAPH_MAGIC: u32 = 0x4E56_4701;
/// Most recognizer leaves in one node's graph.
pub const MAX_GRAPH_LEAVES: usize = 16;
/// Most composition groups in one node's graph.
pub const MAX_GRAPH_GROUPS: usize = 16;
/// Most cross-node relations in one node's graph.
pub const MAX_GRAPH_RELATIONS: usize = 16;
/// Parent index of the root element.
pub const NO_PARENT: u8 = 0xFF;

/// Typed composition group index inside a [`GestureGraphRes`] (`NO_PARENT` / `0xFF` for the root).
#[repr(transparent)]
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct GestureGroupIndex(pub u8);

impl GestureGroupIndex {
    /// Sentinel value indicating no parent group (the root of the graph).
    pub const NONE: Self = Self(NO_PARENT);

    /// Returns the raw `u8` group index (`NO_PARENT` when none).
    #[inline(always)]
    pub const fn raw(self) -> u8 {
        self.0
    }

    /// Returns the raw `u8` group index (`NO_PARENT` when none).
    #[inline(always)]
    pub const fn get(self) -> u8 {
        self.0
    }

    /// Returns `true` when this index is [`Self::NONE`] (`NO_PARENT`).
    #[inline(always)]
    pub const fn is_none(self) -> bool {
        self.0 == NO_PARENT
    }
}

impl From<u8> for GestureGroupIndex {
    #[inline(always)]
    fn from(v: u8) -> Self {
        Self(v)
    }
}

impl core::fmt::Display for GestureGroupIndex {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        write!(f, "{}", self.0)
    }
}

const HEADER_WORDS: usize = 2;
const LEAF_WORDS: usize = 3 + PARAM_WORDS;
const RELATION_WORDS: usize = 2;
const IMPLICIT: u32 = 1 << 24;

/// A compiled gesture graph (`FlatResource`, kind `nv.res.gesture_graph`). Build one with
/// [`GestureSpec`](crate::GestureSpec) / [`NodeGestures`](crate::NodeGestures).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GestureGraphRes {
    words: Box<[u32]>,
}

impl GestureGraphRes {
    /// Wraps already-encoded words (`None` when they do not validate).
    pub fn from_words(words: impl Into<Box<[u32]>>) -> Option<Self> {
        let words = words.into();
        Self::validate(&words).then_some(Self { words })
    }

    /// The encoded words.
    #[inline]
    pub fn words(&self) -> &[u32] {
        &self.words
    }

    /// A view over the owned words.
    #[inline]
    pub fn view(&self) -> GestureGraphView<'_> {
        GestureGraphView(&self.words)
    }
}

impl FlatResource for GestureGraphRes {
    const KIND: Key64 = Key64::of("nv.res.gesture_graph");
    type View<'a> = GestureGraphView<'a>;

    fn write_words(&self, out: &mut Vec<u32>) -> bool {
        if !Self::validate(&self.words) {
            return false;
        }
        out.extend_from_slice(&self.words);
        true
    }

    fn validate(words: &[u32]) -> bool {
        validate(words)
    }

    #[inline]
    fn view(words: ValidatedWords<'_, Self>) -> GestureGraphView<'_> {
        GestureGraphView(words.as_slice())
    }
}

/// One composition group.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct GroupDesc {
    /// The operator over the group's children.
    pub op: Composition,
    /// Parent group ([`GestureGroupIndex::NONE`] for the root).
    pub parent: GestureGroupIndex,
    /// Position among the parent's children.
    pub position: u8,
    /// The implicit root joining several top-level gestures of one node.
    pub implicit: bool,
}

/// One recognizer leaf.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct LeafDesc {
    /// The recognizer and its configuration.
    pub recognizer: Recognizer,
    /// Tree priority of the top-level gesture the leaf belongs to.
    pub priority: TreePriority,
    /// Parent group ([`GestureGroupIndex::NONE`] when the leaf is the whole graph).
    pub parent: GestureGroupIndex,
    /// Position among the parent's children.
    pub position: u8,
    /// The leaf's handle ([`GestureHandle::NONE`] without one).
    pub handle: GestureHandle,
}

/// One cross-node relation of a leaf.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RelationDesc {
    /// The leaf the relation belongs to.
    pub source: u8,
    /// The relation.
    pub kind: RelationKind,
    /// The gesture it relates to.
    pub target: GestureHandle,
}

/// Zero-copy reader over validated [`GestureGraphRes`] words.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct GestureGraphView<'a>(&'a [u32]);

impl<'a> GestureGraphView<'a> {
    #[inline]
    fn counts(self) -> (usize, usize, usize) {
        let w = self.0[1];
        (
            (w & 0xFF) as usize,
            ((w >> 8) & 0xFF) as usize,
            ((w >> 16) & 0xFF) as usize,
        )
    }

    /// Recognizer leaves.
    #[inline]
    pub fn leaf_count(self) -> usize {
        self.counts().0
    }

    /// Composition groups.
    #[inline]
    pub fn group_count(self) -> usize {
        self.counts().1
    }

    /// Cross-node relations.
    #[inline]
    pub fn relation_count(self) -> usize {
        self.counts().2
    }

    /// Group `i`.
    pub fn group(self, i: usize) -> Option<GroupDesc> {
        (i < self.group_count()).then(|| decode_group(self.0[HEADER_WORDS + i]))?
    }

    /// Leaf `i` (its event slot).
    pub fn leaf(self, i: usize) -> Option<LeafDesc> {
        if i >= self.leaf_count() {
            return None;
        }
        let at = HEADER_WORDS + self.group_count() + i * LEAF_WORDS;
        decode_leaf(&self.0[at..at + LEAF_WORDS])
    }

    /// Relation `i`.
    pub fn relation(self, i: usize) -> Option<RelationDesc> {
        let (l, g, r) = self.counts();
        if i >= r {
            return None;
        }
        let at = HEADER_WORDS + g + l * LEAF_WORDS + i * RELATION_WORDS;
        decode_relation(self.0[at], self.0[at + 1])
    }

    /// Every leaf, in slot order.
    pub fn leaves(self) -> impl Iterator<Item = LeafDesc> + 'a {
        (0..self.leaf_count()).filter_map(move |i| self.leaf(i))
    }

    /// Every relation.
    pub fn relations(self) -> impl Iterator<Item = RelationDesc> + 'a {
        (0..self.relation_count()).filter_map(move |i| self.relation(i))
    }
}

fn decode_group(w: u32) -> Option<GroupDesc> {
    Some(GroupDesc {
        op: Composition::from_u8(w as u8)?,
        parent: GestureGroupIndex((w >> 8) as u8),
        position: (w >> 16) as u8,
        implicit: w & IMPLICIT != 0,
    })
}

fn decode_leaf(w: &[u32]) -> Option<LeafDesc> {
    let params: &[u32; PARAM_WORDS] = w[3..].try_into().ok()?;
    Some(LeafDesc {
        recognizer: Recognizer::decode(w[0] as u8, w[2], params)?,
        priority: TreePriority::from_u8((w[0] >> 8) as u8)?,
        parent: GestureGroupIndex((w[0] >> 16) as u8),
        position: (w[0] >> 24) as u8,
        handle: GestureHandle::from_raw(w[1]),
    })
}

fn decode_relation(w0: u32, w1: u32) -> Option<RelationDesc> {
    Some(RelationDesc {
        source: w0 as u8,
        kind: RelationKind::from_u8((w0 >> 8) as u8)?,
        target: GestureHandle::from_raw(w1),
    })
}

/// Encodes a graph (the compiler's only writer; validation runs on the result).
pub(crate) fn encode(
    groups: &[GroupDesc],
    leaves: &[LeafDesc],
    relations: &[RelationDesc],
) -> Vec<u32> {
    let mut out = Vec::with_capacity(
        HEADER_WORDS + groups.len() + leaves.len() * LEAF_WORDS + relations.len() * RELATION_WORDS,
    );
    out.push(GRAPH_MAGIC);
    out.push(leaves.len() as u32 | (groups.len() as u32) << 8 | (relations.len() as u32) << 16);
    for g in groups {
        out.push(
            g.op as u32
                | (g.parent.raw() as u32) << 8
                | (g.position as u32) << 16
                | if g.implicit { IMPLICIT } else { 0 },
        );
    }
    for l in leaves {
        let (tag, filter, params) = l.recognizer.encode();
        out.push(
            tag as u32
                | (l.priority as u32) << 8
                | (l.parent.raw() as u32) << 16
                | (l.position as u32) << 24,
        );
        out.push(l.handle.raw());
        out.push(filter);
        out.extend_from_slice(&params);
    }
    for r in relations {
        out.push(r.source as u32 | (r.kind as u32) << 8);
        out.push(r.target.raw());
    }
    out
}

fn validate(words: &[u32]) -> bool {
    let &[GRAPH_MAGIC, counts, ..] = words else {
        return false;
    };
    let (l, g, r) = (
        (counts & 0xFF) as usize,
        ((counts >> 8) & 0xFF) as usize,
        ((counts >> 16) & 0xFF) as usize,
    );
    if counts >> 24 != 0
        || l == 0
        || l > MAX_GRAPH_LEAVES
        || g > MAX_GRAPH_GROUPS
        || r > MAX_GRAPH_RELATIONS
    {
        return false;
    }
    if words.len() != HEADER_WORDS + g + l * LEAF_WORDS + r * RELATION_WORDS {
        return false;
    }
    let view = GestureGraphView(words);
    let mut children = Children::default();
    for i in 0..g {
        let w = words[HEADER_WORDS + i];
        let Some(grp) = decode_group(w) else {
            return false;
        };
        // Parents first: a group's parent precedes it, so the tree is acyclic and shallow. Only
        // the root (group 0) may be the implicit `Race` of several top-level gestures.
        let implicit_ok =
            !grp.implicit || (i == 0 && grp.parent.is_none() && grp.op == Composition::Race);
        if w >> 25 != 0
            || !implicit_ok
            || (!grp.parent.is_none() && grp.parent.raw() as usize >= i)
            || !children.add(grp.parent.raw(), grp.position)
        {
            return false;
        }
    }
    for i in 0..l {
        let at = HEADER_WORDS + g + i * LEAF_WORDS;
        let Some(leaf) = decode_leaf(&words[at..at + LEAF_WORDS]) else {
            return false;
        };
        // Exact round-trip rejects stray bits and non-canonical parameters.
        let (tag, filter, params) = leaf.recognizer.encode();
        let canonical = words[at] as u8 == tag
            && words[at + 2] == filter
            && words[at + 3..at + LEAF_WORDS] == params;
        if !canonical
            || !leaf.recognizer.is_valid()
            || (!leaf.parent.is_none() && leaf.parent.raw() as usize >= g)
            || !children.add(leaf.parent.raw(), leaf.position)
        {
            return false;
        }
    }
    let relations_at = HEADER_WORDS + g + l * LEAF_WORDS;
    children.complete(g)
        && (0..r).all(|i| {
            let w0 = words[relations_at + i * RELATION_WORDS];
            w0 >> 16 == 0
                && view
                    .relation(i)
                    .is_some_and(|rel| (rel.source as usize) < l && !rel.target.is_none())
        })
}

/// Child positions seen per group (and for the root), checking that every group's children
/// occupy exactly `0..count` and the root holds exactly one element.
#[derive(Default)]
struct Children {
    root: u16,
    groups: [u16; MAX_GRAPH_GROUPS],
}

impl Children {
    /// Records child `position` of `parent`; `false` on an out-of-range or repeated position.
    fn add(&mut self, parent: u8, position: u8) -> bool {
        let mask = if parent == NO_PARENT {
            &mut self.root
        } else {
            &mut self.groups[parent as usize]
        };
        let Some(bit) = 1u16.checked_shl(u32::from(position)) else {
            return false;
        };
        if position as usize >= MAX_GRAPH_LEAVES || *mask & bit != 0 {
            return false;
        }
        *mask |= bit;
        true
    }

    /// One root at position `0`; each of the `g` groups non-empty with contiguous positions.
    fn complete(&self, g: usize) -> bool {
        let contiguous = |m: u16| m != 0 && m & m.wrapping_add(1) == 0;
        self.root == 1 && self.groups[..g].iter().all(|&m| contiguous(m))
    }
}
