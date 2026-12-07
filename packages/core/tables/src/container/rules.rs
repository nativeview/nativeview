//! Flat-word [`ContainerRules`] resource, zero-copy [`ContainerRulesView`], and iterators.

use std::sync::Arc;

use nativeview_abi::Key64;
use nativeview_store::{FlatResource, ResourceId, RowPatch, RowPatchView, ValidatedWords};

use super::name::{self, ContainerNameBuf, is_valid_container_name};
use super::{CONTAINER_FLAG_HAS_NAME, ContainerQuery};
use crate::tables::resources::MAX_ITEMS;
use crate::tables::{Display, Layout};

/// `@container` patches may not switch a node into `display: contents`: box children are built
/// before the container sizes they depend on are known, so native layout could not honor it
/// (Web strips the same declaration). Rejected at ingress like an invalid query.
#[inline]
fn patch_enters_display_contents(patch: RowPatchView<'_>) -> bool {
    patch.get_prop(Layout::DISPLAY) == Some(Display::Contents)
}

/// One conditional `@container` style rule pairing an optional container name, a
/// [`ContainerQuery`], and a table-generic [`RowPatch`].
#[derive(Debug, Clone, PartialEq)]
pub struct ContainerRule {
    /// Size predicate evaluated against the matching ancestor container.
    pub query: ContainerQuery,
    /// Optional target container name (`@container <name> (...)`).
    pub name: Option<Arc<str>>,
    /// Table-generic style patch applied when [`Self::query`] matches.
    pub patch: RowPatch,
}

impl ContainerRule {
    /// Creates an unnamed `@container (...)` rule pairing `query` and `patch`.
    #[inline]
    pub const fn new(query: ContainerQuery, patch: RowPatch) -> Self {
        Self {
            query,
            name: None,
            patch,
        }
    }

    /// Creates a named `@container <name> (...)` rule targeting the nearest ancestor container
    /// whose `Responsive::container_name` equals `name`.
    #[inline]
    pub fn named(name: impl Into<Arc<str>>, mut query: ContainerQuery, patch: RowPatch) -> Self {
        query.flags |= CONTAINER_FLAG_HAS_NAME;
        Self {
            query,
            name: Some(name.into()),
            patch,
        }
    }
}

#[inline(always)]
const fn pack_container_query(q: ContainerQuery) -> (u32, u32, u32) {
    let w0 = (q.min_width_px as u32) | ((q.max_width_px as u32) << 16);
    let w1 = (q.min_height_px as u32) | ((q.max_height_px as u32) << 16);
    let w2 = (q.flags as u32)
        | ((q._pad[0] as u32) << 8)
        | ((q._pad[1] as u32) << 16)
        | ((q._pad[2] as u32) << 24);
    (w0, w1, w2)
}

#[inline(always)]
const fn unpack_container_query(w0: u32, w1: u32, w2: u32) -> ContainerQuery {
    ContainerQuery {
        min_width_px: (w0 & 0xFFFF) as u16,
        max_width_px: (w0 >> 16) as u16,
        min_height_px: (w1 & 0xFFFF) as u16,
        max_height_px: (w1 >> 16) as u16,
        flags: (w2 & 0xFF) as u8,
        _pad: [
            ((w2 >> 8) & 0xFF) as u8,
            ((w2 >> 16) & 0xFF) as u8,
            ((w2 >> 24) & 0xFF) as u8,
        ],
    }
}

/// Flat resource storing ordered `@container` rules (`[count, (w0, w1, w2, plen, patch...)*]`).
#[derive(Debug, Clone, PartialEq)]
pub struct ContainerRules(pub Arc<[ContainerRule]>);

impl ContainerRules {
    /// Wraps an ordered list of `@container` rules into a [`ContainerRules`] flat resource.
    pub fn new(rules: impl Into<Arc<[ContainerRule]>>) -> Self {
        Self(rules.into())
    }
}

/// Zero-copy borrowed view over flat [`ContainerRules`] words.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ContainerRulesView<'a>(&'a [u32]);

impl<'a> ContainerRulesView<'a> {
    /// Static empty view containing zero `@container` rules.
    pub const EMPTY: Self = Self(&[0]);

    /// Returns the number of encoded `@container` rules.
    #[inline(always)]
    pub const fn len(self) -> usize {
        if self.0.is_empty() { 0 } else { self.0[0] as usize }
    }

    /// Returns `true` when zero `@container` rules are encoded.
    #[inline(always)]
    pub const fn is_empty(self) -> bool {
        self.len() == 0
    }

    /// Iterates `(ContainerQuery, RowPatchView)` pairs in declaration order.
    #[inline]
    pub fn iter(self) -> ContainerRulesIter<'a> {
        ContainerRulesIter {
            inner: self.iter_named(),
        }
    }

    /// Iterates every rule with its optional decoded container name + `Key64` hash (0 heap allocs).
    #[inline]
    pub fn iter_named(self) -> NamedContainerRulesIter<'a> {
        NamedContainerRulesIter {
            words: if self.0.len() > 1 { &self.0[1..] } else { &[] },
            pos: 0,
            remaining: self.len(),
        }
    }
}

/// One zero-alloc decoded `@container` rule yielded by [`ContainerRulesView::iter_named`].
#[derive(Debug, Clone, Copy)]
pub struct NamedContainerRule<'a> {
    /// Decoded size query predicate.
    pub query: ContainerQuery,
    /// `Key64(0)` when unnamed; `Key64::of_bytes(name.as_bytes())` when named.
    pub name_key: Key64,
    /// Stack-buffered UTF-8 container name, if this rule targets a named container.
    pub name: Option<ContainerNameBuf>,
    /// Zero-copy view of the [`RowPatch`] applied when the rule matches.
    pub patch: RowPatchView<'a>,
}

/// Zero-allocation iterator yielding [`NamedContainerRule`] entries from a [`ContainerRulesView`].
#[derive(Debug, Clone)]
pub struct NamedContainerRulesIter<'a> {
    words: &'a [u32],
    pos: usize,
    remaining: usize,
}

impl<'a> Iterator for NamedContainerRulesIter<'a> {
    type Item = NamedContainerRule<'a>;

    #[inline]
    fn next(&mut self) -> Option<Self::Item> {
        if self.remaining == 0 {
            return None;
        }
        let w0 = *self.words.get(self.pos)?;
        let w1 = *self.words.get(self.pos + 1)?;
        let w2 = *self.words.get(self.pos + 2)?;
        let query = unpack_container_query(w0, w1, w2);
        let mut cursor = self.pos + 3;
        let (name_key, name) = if query.has_name() {
            let (key, buf, used) = name::decode_name_words(self.words, cursor)?;
            cursor += used;
            (key, Some(buf))
        } else {
            (Key64(0), None)
        };
        let plen = *self.words.get(cursor)? as usize;
        let start = cursor + 1;
        let end = start.checked_add(plen)?;
        let patch_words = self.words.get(start..end)?;
        self.pos = end;
        self.remaining -= 1;
        Some(NamedContainerRule {
            query,
            name_key,
            name,
            patch: RowPatchView::from_validated_words(patch_words),
        })
    }
}

/// Zero-allocation iterator yielding `(ContainerQuery, RowPatchView)` pairs from a [`ContainerRulesView`].
#[derive(Debug, Clone)]
pub struct ContainerRulesIter<'a> {
    inner: NamedContainerRulesIter<'a>,
}

impl<'a> Iterator for ContainerRulesIter<'a> {
    type Item = (ContainerQuery, RowPatchView<'a>);

    #[inline]
    fn next(&mut self) -> Option<Self::Item> {
        self.inner.next().map(|r| (r.query, r.patch))
    }
}

impl FlatResource for ContainerRules {
    const KIND: Key64 = Key64::of("nv.res.container_rules");
    type View<'a> = ContainerRulesView<'a>;

    fn write_words(&self, out: &mut Vec<u32>) -> bool {
        if self.0.len() > MAX_ITEMS {
            return false;
        }
        for rule in self.0.iter() {
            let mut q = rule.query;
            if rule.name.is_some() {
                q.flags |= CONTAINER_FLAG_HAS_NAME;
            } else if q.has_name() {
                return false;
            }
            if !q.is_valid() {
                return false;
            }
            if let Some(ref n) = rule.name
                && !is_valid_container_name(n)
            {
                return false;
            }
        }
        let start = out.len();
        out.push(self.0.len() as u32);
        for rule in self.0.iter() {
            let mut q = rule.query;
            if rule.name.is_some() {
                q.flags |= CONTAINER_FLAG_HAS_NAME;
            }
            let (w0, w1, w2) = pack_container_query(q);
            out.push(w0);
            out.push(w1);
            out.push(w2);
            if let Some(ref n) = rule.name
                && !name::write_name_words(n, out)
            {
                out.truncate(start);
                return false;
            }
            let len_idx = out.len();
            out.push(0);
            let patch_start = out.len();
            if !rule.patch.write_words(out)
                || patch_enters_display_contents(RowPatchView::from_validated_words(
                    &out[patch_start..],
                ))
            {
                out.truncate(start);
                return false;
            }
            let plen = out.len() - patch_start;
            let Ok(plen_u32) = u32::try_from(plen) else {
                out.truncate(start);
                return false;
            };
            out[len_idx] = plen_u32;
        }
        true
    }

    fn validate(words: &[u32]) -> bool {
        let Some(&count_u32) = words.first() else {
            return false;
        };
        let count = count_u32 as usize;
        if count > MAX_ITEMS {
            return false;
        }
        let mut pos = 1usize;
        for _ in 0..count {
            let Some(&w0) = words.get(pos) else {
                return false;
            };
            let Some(&w1) = words.get(pos + 1) else {
                return false;
            };
            let Some(&w2) = words.get(pos + 2) else {
                return false;
            };
            let q = unpack_container_query(w0, w1, w2);
            if !q.is_valid() {
                return false;
            }
            pos += 3;
            if q.has_name() {
                let Some((_, _, used)) = name::decode_name_words(words, pos) else {
                    return false;
                };
                pos += used;
            }
            let Some(&plen_u32) = words.get(pos) else {
                return false;
            };
            pos += 1;
            let Some(end) = pos.checked_add(plen_u32 as usize) else {
                return false;
            };
            let Some(patch_words) = words.get(pos..end) else {
                return false;
            };
            if !RowPatch::validate(patch_words)
                || patch_enters_display_contents(RowPatchView::from_validated_words(patch_words))
            {
                return false;
            }
            pos = end;
        }
        pos == words.len()
    }

    #[inline(always)]
    fn view(words: ValidatedWords<'_, Self>) -> ContainerRulesView<'_> {
        ContainerRulesView(words.as_slice())
    }

    fn child_resources(words: &[u32], visit: &mut dyn FnMut(ResourceId)) {
        for (_, patch) in ContainerRulesView(words).iter() {
            patch.visit_resources(visit);
        }
    }
}
