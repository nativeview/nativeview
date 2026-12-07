//! Strictly typed CSS `@container` size queries ([`ContainerQuery`]), live query container
//! dimensions ([`ContainerEnv`]), and the zero-copy [`ContainerRules`] [`FlatResource`].
//!
//! Zero arbitrary strings and 0% CSS injection surface: [`ContainerQuery`] is a compact 12-byte
//! `#[repr(C)]` `Copy` struct supporting `min-width`, `max-width`, `min-height`, and `max-height`
//! with half-open `min <= v < max + 1` evaluation (CSS range syntax `(width < {max + 1}px)`).

use std::sync::Arc;

use nativeview_abi::Key64;
use nativeview_store::{FlatResource, ResourceId, RowPatch, RowPatchView, ValidatedWords};

mod name;
pub use name::{
    ContainerNameBuf, MAX_CONTAINER_NAME_BYTES, container_name_key, is_valid_container_name,
};

use crate::media::px_range_matches;
use crate::tables::resources::MAX_ITEMS;
use crate::tables::{ContainerType, Display, Layout};

/// `@container` patches may not switch a node into `display: contents`: box children are built
/// before the container sizes they depend on are known, so native layout could not honor it
/// (Web strips the same declaration). Rejected at ingress like an invalid query.
#[inline]
fn patch_enters_display_contents(patch: RowPatchView<'_>) -> bool {
    patch.get_prop(Layout::DISPLAY) == Some(Display::Contents)
}

/// Bitflag in [`ContainerQuery::flags`] indicating [`ContainerQuery::min_width_px`] is active.
pub const CONTAINER_FLAG_HAS_MIN_WIDTH: u8 = 1 << 0;
/// Bitflag in [`ContainerQuery::flags`] indicating [`ContainerQuery::max_width_px`] is active.
pub const CONTAINER_FLAG_HAS_MAX_WIDTH: u8 = 1 << 1;
/// Bitflag in [`ContainerQuery::flags`] indicating [`ContainerQuery::min_height_px`] is active.
pub const CONTAINER_FLAG_HAS_MIN_HEIGHT: u8 = 1 << 2;
/// Bitflag in [`ContainerQuery::flags`] indicating [`ContainerQuery::max_height_px`] is active.
pub const CONTAINER_FLAG_HAS_MAX_HEIGHT: u8 = 1 << 3;
/// Bitflag in [`ContainerQuery::flags`] indicating this rule targets a named container
/// (`@container <name> (...)`).
pub const CONTAINER_FLAG_HAS_NAME: u8 = 1 << 4;

const SIZE_CONTAINER_FLAGS: u8 = CONTAINER_FLAG_HAS_MIN_WIDTH
    | CONTAINER_FLAG_HAS_MAX_WIDTH
    | CONTAINER_FLAG_HAS_MIN_HEIGHT
    | CONTAINER_FLAG_HAS_MAX_HEIGHT;

const VALID_CONTAINER_FLAGS: u8 = SIZE_CONTAINER_FLAGS | CONTAINER_FLAG_HAS_NAME;

/// The query containers a node's `@container` rules resolve against (CSS Conditional 5 §5.4:
/// each query uses the nearest ancestor that is a valid container for *all* its features).
///
/// Width-only queries use the nearest container of any type (`inline_pt`); any query touching
/// height uses the nearest `size` container (`size_pt`, its width and height), skipping closer
/// `inline-size` containers. `ContainerEnv::NONE` means no ancestor establishes a container.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct ContainerEnv {
    /// Content-box inline size of the nearest query container.
    pub inline_pt: Option<f32>,
    /// Content-box `(width, height)` of the nearest `container-type: size` container.
    pub size_pt: Option<(f32, f32)>,
}

impl ContainerEnv {
    pub const NONE: Self = Self {
        inline_pt: None,
        size_pt: None,
    };

    /// Only an `inline-size` container encloses the node.
    #[inline(always)]
    pub const fn inline_size(width_pt: f32) -> Self {
        Self {
            inline_pt: Some(width_pt),
            size_pt: None,
        }
    }

    /// The nearest container is a `size` container.
    #[inline(always)]
    pub const fn size(width_pt: f32, height_pt: f32) -> Self {
        Self {
            inline_pt: Some(width_pt),
            size_pt: Some((width_pt, height_pt)),
        }
    }

    /// The env descendants of a `ct` container with content box `(width_pt, height_pt)` see,
    /// when the container itself sits in `self`.
    #[inline]
    pub const fn nested(self, ct: ContainerType, width_pt: f32, height_pt: f32) -> Self {
        match ct {
            ContainerType::Normal => self,
            ContainerType::InlineSize => Self {
                inline_pt: Some(width_pt),
                size_pt: self.size_pt,
            },
            ContainerType::Size => Self::size(width_pt, height_pt),
        }
    }

    #[inline(always)]
    pub const fn is_none(&self) -> bool {
        self.inline_pt.is_none() && self.size_pt.is_none()
    }
}

/// Compact 12-byte `#[repr(C)]` `Copy` CSS `@container` size query predicate.
///
/// Width and height bounds use inclusive integer CSS-pixel endpoints (`min..=max`) mapped to
/// half-open `< (max + 1.0)` native evaluation and CSS range syntax `({feature} < {max + 1}px)`
/// so adjacent breakpoints (`max_width(479)` / `min_width(480)`) never overlap or gap.
#[repr(C)]
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
pub struct ContainerQuery {
    pub min_width_px: u16,
    pub max_width_px: u16,
    pub min_height_px: u16,
    pub max_height_px: u16,
    pub flags: u8,
    pub _pad: [u8; 3],
}

const _: () = {
    assert!(std::mem::size_of::<ContainerQuery>() == 12);
    assert!(std::mem::align_of::<ContainerQuery>() == 2);
};

impl ContainerQuery {
    pub const EMPTY: Self = Self {
        min_width_px: 0,
        max_width_px: 0,
        min_height_px: 0,
        max_height_px: 0,
        flags: 0,
        _pad: [0; 3],
    };

    #[inline]
    pub const fn min_width(px: u16) -> Self {
        Self {
            min_width_px: px,
            flags: CONTAINER_FLAG_HAS_MIN_WIDTH,
            ..Self::EMPTY
        }
    }

    #[inline]
    pub const fn max_width(px: u16) -> Self {
        Self {
            max_width_px: px,
            flags: CONTAINER_FLAG_HAS_MAX_WIDTH,
            ..Self::EMPTY
        }
    }

    #[inline]
    pub const fn width_range(min_px: u16, max_px: u16) -> Self {
        Self {
            min_width_px: min_px,
            max_width_px: max_px,
            flags: CONTAINER_FLAG_HAS_MIN_WIDTH | CONTAINER_FLAG_HAS_MAX_WIDTH,
            ..Self::EMPTY
        }
    }

    #[inline]
    pub const fn min_height(px: u16) -> Self {
        Self {
            min_height_px: px,
            flags: CONTAINER_FLAG_HAS_MIN_HEIGHT,
            ..Self::EMPTY
        }
    }

    #[inline]
    pub const fn max_height(px: u16) -> Self {
        Self {
            max_height_px: px,
            flags: CONTAINER_FLAG_HAS_MAX_HEIGHT,
            ..Self::EMPTY
        }
    }

    #[inline]
    pub const fn height_range(min_px: u16, max_px: u16) -> Self {
        Self {
            min_height_px: min_px,
            max_height_px: max_px,
            flags: CONTAINER_FLAG_HAS_MIN_HEIGHT | CONTAINER_FLAG_HAS_MAX_HEIGHT,
            ..Self::EMPTY
        }
    }

    #[inline]
    pub const fn and_min_width(mut self, px: u16) -> Self {
        self.min_width_px = px;
        self.flags |= CONTAINER_FLAG_HAS_MIN_WIDTH;
        self
    }

    #[inline]
    pub const fn and_max_width(mut self, px: u16) -> Self {
        self.max_width_px = px;
        self.flags |= CONTAINER_FLAG_HAS_MAX_WIDTH;
        self
    }

    #[inline]
    pub const fn and_min_height(mut self, px: u16) -> Self {
        self.min_height_px = px;
        self.flags |= CONTAINER_FLAG_HAS_MIN_HEIGHT;
        self
    }

    #[inline]
    pub const fn and_max_height(mut self, px: u16) -> Self {
        self.max_height_px = px;
        self.flags |= CONTAINER_FLAG_HAS_MAX_HEIGHT;
        self
    }

    #[inline]
    pub const fn min_width_opt(&self) -> Option<u16> {
        if (self.flags & CONTAINER_FLAG_HAS_MIN_WIDTH) != 0 {
            Some(self.min_width_px)
        } else {
            None
        }
    }

    #[inline]
    pub const fn max_width_opt(&self) -> Option<u16> {
        if (self.flags & CONTAINER_FLAG_HAS_MAX_WIDTH) != 0 {
            Some(self.max_width_px)
        } else {
            None
        }
    }

    #[inline]
    pub const fn min_height_opt(&self) -> Option<u16> {
        if (self.flags & CONTAINER_FLAG_HAS_MIN_HEIGHT) != 0 {
            Some(self.min_height_px)
        } else {
            None
        }
    }

    #[inline]
    pub const fn max_height_opt(&self) -> Option<u16> {
        if (self.flags & CONTAINER_FLAG_HAS_MAX_HEIGHT) != 0 {
            Some(self.max_height_px)
        } else {
            None
        }
    }

    #[inline]
    pub const fn queries_height(&self) -> bool {
        (self.flags & (CONTAINER_FLAG_HAS_MIN_HEIGHT | CONTAINER_FLAG_HAS_MAX_HEIGHT)) != 0
    }

    #[inline]
    pub const fn has_name(&self) -> bool {
        (self.flags & CONTAINER_FLAG_HAS_NAME) != 0
    }

    #[inline]
    pub const fn is_empty(&self) -> bool {
        (self.flags & SIZE_CONTAINER_FLAGS) == 0
    }

    /// Returns `false` for empty queries, unknown flag bits, non-zero padding, or impossible
    /// ranges (`min_width_px > max_width_px` or `min_height_px > max_height_px`).
    #[inline]
    pub const fn is_valid(&self) -> bool {
        if self._pad[0] != 0 || self._pad[1] != 0 || self._pad[2] != 0 {
            return false;
        }
        if (self.flags & !VALID_CONTAINER_FLAGS) != 0 || self.is_empty() {
            return false;
        }
        if let (Some(min), Some(max)) = (self.min_width_opt(), self.max_width_opt())
            && min > max
        {
            return false;
        }
        if let (Some(min), Some(max)) = (self.min_height_opt(), self.max_height_opt())
            && min > max
        {
            return false;
        }
        true
    }

    /// Evaluates this size query directly against a container's content-box `(width_pt, height_pt)`
    /// (`height_pt` is `Some` iff the container has `ContainerType::Size`).
    #[inline]
    pub fn matches_container(&self, width_pt: f32, height_pt: Option<f32>) -> bool {
        if !self.is_valid() {
            return false;
        }
        if self.queries_height() {
            let Some(h) = height_pt else {
                return false;
            };
            return px_range_matches(width_pt, self.min_width_opt(), self.max_width_opt())
                && px_range_matches(h, self.min_height_opt(), self.max_height_opt());
        }
        px_range_matches(width_pt, self.min_width_opt(), self.max_width_opt())
    }

    /// Evaluates this size query natively against `env` with the half-open `min <= v < max + 1`
    /// integer-px ranges shared with `@media` ([`px_range_matches`]); queries touching height
    /// resolve against the nearest `size` container.
    #[inline]
    pub fn matches(&self, env: &ContainerEnv) -> bool {
        if !self.is_valid() {
            return false;
        }
        if self.queries_height() {
            let Some((w, h)) = env.size_pt else {
                return false;
            };
            return px_range_matches(w, self.min_width_opt(), self.max_width_opt())
                && px_range_matches(h, self.min_height_opt(), self.max_height_opt());
        }
        env.inline_pt
            .is_some_and(|w| px_range_matches(w, self.min_width_opt(), self.max_width_opt()))
    }
}

/// One conditional `@container` style rule pairing an optional container name, a
/// [`ContainerQuery`], and a table-generic [`RowPatch`].
#[derive(Debug, Clone, PartialEq)]
pub struct ContainerRule {
    pub query: ContainerQuery,
    pub name: Option<Arc<str>>,
    pub patch: RowPatch,
}

impl ContainerRule {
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

// ---------------------------------------------------------------------------------------------
// ContainerRules: [count, (cq_w0, cq_w1, cq_w2, patch_words_len, patch_words...)*]
// ---------------------------------------------------------------------------------------------

/// Flat resource storing ordered `@container` rules (`[count, (w0, w1, w2, plen, patch...)*]`).
#[derive(Debug, Clone, PartialEq)]
pub struct ContainerRules(pub Arc<[ContainerRule]>);

impl ContainerRules {
    pub fn new(rules: impl Into<Arc<[ContainerRule]>>) -> Self {
        Self(rules.into())
    }
}

/// Zero-copy borrowed view over flat [`ContainerRules`] words.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ContainerRulesView<'a>(&'a [u32]);

impl<'a> ContainerRulesView<'a> {
    pub const EMPTY: Self = Self(&[0]);

    #[inline(always)]
    pub const fn len(self) -> usize {
        if self.0.is_empty() { 0 } else { self.0[0] as usize }
    }

    #[inline(always)]
    pub const fn is_empty(self) -> bool {
        self.len() == 0
    }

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
    pub query: ContainerQuery,
    /// `Key64(0)` when unnamed; `Key64::of_bytes(name.as_bytes())` when named.
    pub name_key: Key64,
    pub name: Option<ContainerNameBuf>,
    pub patch: RowPatchView<'a>,
}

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

#[cfg(test)]
mod tests;
