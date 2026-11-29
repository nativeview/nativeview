//! Strictly typed CSS `@container` size queries ([`ContainerQuery`]), live query container
//! dimensions ([`ContainerEnv`]), and the zero-copy [`ContainerRules`] [`FlatResource`].
//!
//! Zero arbitrary strings and 0% CSS injection surface: [`ContainerQuery`] is a compact 12-byte
//! `#[repr(C)]` `Copy` struct supporting `min-width`, `max-width`, `min-height`, and `max-height`
//! with half-open `< (max + 1.0)` native evaluation matching CSS `max-{width,height}: {max}.98px`.

use std::sync::Arc;

use nve_abi::Key64;
use nve_store::{FlatResource, ResourceId, RowPatch, RowPatchView, ValidatedWords};

use crate::tables::resources::MAX_ITEMS;

/// Bitflag in [`ContainerQuery::flags`] indicating [`ContainerQuery::min_width_px`] is active.
pub const CONTAINER_FLAG_HAS_MIN_WIDTH: u8 = 1 << 0;
/// Bitflag in [`ContainerQuery::flags`] indicating [`ContainerQuery::max_width_px`] is active.
pub const CONTAINER_FLAG_HAS_MAX_WIDTH: u8 = 1 << 1;
/// Bitflag in [`ContainerQuery::flags`] indicating [`ContainerQuery::min_height_px`] is active.
pub const CONTAINER_FLAG_HAS_MIN_HEIGHT: u8 = 1 << 2;
/// Bitflag in [`ContainerQuery::flags`] indicating [`ContainerQuery::max_height_px`] is active.
pub const CONTAINER_FLAG_HAS_MAX_HEIGHT: u8 = 1 << 3;

const VALID_CONTAINER_FLAGS: u8 = CONTAINER_FLAG_HAS_MIN_WIDTH
    | CONTAINER_FLAG_HAS_MAX_WIDTH
    | CONTAINER_FLAG_HAS_MIN_HEIGHT
    | CONTAINER_FLAG_HAS_MAX_HEIGHT;

/// Content-box dimensions of the active ancestor query container evaluated natively by
/// [`ContainerQuery::matches`].
///
/// An `inline-size` container populates `width_pt: Some(w)` and `height_pt: None` (so height
/// queries evaluate to `false` per CSS Containment Level 3 §4). A `size` container populates both
/// axes. `ContainerEnv::NONE` means no ancestor establishes a query container.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct ContainerEnv {
    pub width_pt: Option<f32>,
    pub height_pt: Option<f32>,
}

impl ContainerEnv {
    pub const NONE: Self = Self {
        width_pt: None,
        height_pt: None,
    };

    #[inline(always)]
    pub const fn inline_size(width_pt: f32) -> Self {
        Self {
            width_pt: Some(width_pt),
            height_pt: None,
        }
    }

    #[inline(always)]
    pub const fn size(width_pt: f32, height_pt: f32) -> Self {
        Self {
            width_pt: Some(width_pt),
            height_pt: Some(height_pt),
        }
    }

    #[inline(always)]
    pub const fn is_none(&self) -> bool {
        self.width_pt.is_none() && self.height_pt.is_none()
    }
}

/// Compact 12-byte `#[repr(C)]` `Copy` CSS `@container` size query predicate.
///
/// Width and height bounds use inclusive integer CSS-pixel endpoints (`min..=max`) mapped to
/// half-open `< (max + 1.0)` native evaluation and `max-{width,height}: {max}.98px` CSS emission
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
    pub const fn is_empty(&self) -> bool {
        (self.flags & VALID_CONTAINER_FLAGS) == 0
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

    /// Evaluates this size query natively against `env` using `< (max as f32 + 1.0)` half-open
    /// semantics matching CSS `max-{width,height}: {max}.98px`.
    #[inline]
    pub fn matches(&self, env: &ContainerEnv) -> bool {
        if !self.is_valid() {
            return false;
        }
        let min_w = self.min_width_opt();
        let max_w = self.max_width_opt();
        if min_w.is_some() || max_w.is_some() {
            let Some(w) = env.width_pt else {
                return false;
            };
            if !w.is_finite() {
                return false;
            }
            if let Some(min) = min_w
                && w < f32::from(min)
            {
                return false;
            }
            if let Some(max) = max_w
                && w >= f32::from(max) + 1.0
            {
                return false;
            }
        }
        let min_h = self.min_height_opt();
        let max_h = self.max_height_opt();
        if min_h.is_some() || max_h.is_some() {
            let Some(h) = env.height_pt else {
                return false;
            };
            if !h.is_finite() {
                return false;
            }
            if let Some(min) = min_h
                && h < f32::from(min)
            {
                return false;
            }
            if let Some(max) = max_h
                && h >= f32::from(max) + 1.0
            {
                return false;
            }
        }
        true
    }
}

/// One conditional `@container` style rule pairing a [`ContainerQuery`] with a table-generic
/// [`RowPatch`].
#[derive(Debug, Clone, PartialEq)]
pub struct ContainerRule {
    pub query: ContainerQuery,
    pub patch: RowPatch,
}

impl ContainerRule {
    #[inline]
    pub const fn new(query: ContainerQuery, patch: RowPatch) -> Self {
        Self { query, patch }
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
            words: if self.0.len() > 1 { &self.0[1..] } else { &[] },
            pos: 0,
            remaining: self.len(),
        }
    }
}

#[derive(Debug, Clone)]
pub struct ContainerRulesIter<'a> {
    words: &'a [u32],
    pos: usize,
    remaining: usize,
}

impl<'a> Iterator for ContainerRulesIter<'a> {
    type Item = (ContainerQuery, RowPatchView<'a>);

    #[inline]
    fn next(&mut self) -> Option<Self::Item> {
        if self.remaining == 0 {
            return None;
        }
        let w0 = *self.words.get(self.pos)?;
        let w1 = *self.words.get(self.pos + 1)?;
        let w2 = *self.words.get(self.pos + 2)?;
        let plen = *self.words.get(self.pos + 3)? as usize;
        let start = self.pos + 4;
        let end = start.checked_add(plen)?;
        let patch_words = self.words.get(start..end)?;
        self.pos = end;
        self.remaining -= 1;
        Some((
            unpack_container_query(w0, w1, w2),
            RowPatchView::from_validated_words(patch_words),
        ))
    }
}

impl FlatResource for ContainerRules {
    const KIND: Key64 = Key64::of("nve.res.container_rules");
    type View<'a> = ContainerRulesView<'a>;

    fn write_words(&self, out: &mut Vec<u32>) -> bool {
        if self.0.len() > MAX_ITEMS {
            return false;
        }
        for rule in self.0.iter() {
            if !rule.query.is_valid() {
                return false;
            }
        }
        let start = out.len();
        out.push(self.0.len() as u32);
        for rule in self.0.iter() {
            let (w0, w1, w2) = pack_container_query(rule.query);
            out.push(w0);
            out.push(w1);
            out.push(w2);
            let len_idx = out.len();
            out.push(0);
            let patch_start = out.len();
            if !rule.patch.write_words(out) {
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
            let Some(&plen_u32) = words.get(pos + 3) else {
                return false;
            };
            let q = unpack_container_query(w0, w1, w2);
            if !q.is_valid() {
                return false;
            }
            pos += 4;
            let Some(end) = pos.checked_add(plen_u32 as usize) else {
                return false;
            };
            let Some(patch_words) = words.get(pos..end) else {
                return false;
            };
            if !RowPatch::validate(patch_words) {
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
mod tests {
    use super::*;
    use crate::style_ext::StylePatchExt;
    use crate::tables::Visual;

    #[test]
    fn container_query_half_open_boundaries_and_axes() {
        let narrow = ContainerQuery::max_width(479);
        let wide = ContainerQuery::min_width(480);

        // No ancestor container never matches.
        assert!(!narrow.matches(&ContainerEnv::NONE));
        assert!(!wide.matches(&ContainerEnv::NONE));

        // Adjacent breakpoints partition the real line cleanly at 480.0.
        assert!(narrow.matches(&ContainerEnv::inline_size(479.0)));
        assert!(narrow.matches(&ContainerEnv::inline_size(479.98)));
        assert!(!narrow.matches(&ContainerEnv::inline_size(480.0)));
        assert!(!wide.matches(&ContainerEnv::inline_size(479.99)));
        assert!(wide.matches(&ContainerEnv::inline_size(480.0)));

        // Non-finite dimensions never match.
        assert!(!wide.matches(&ContainerEnv::inline_size(f32::NAN)));
        assert!(!wide.matches(&ContainerEnv::inline_size(f32::INFINITY)));

        // Height query against inline-size container returns false; against size container works.
        let tall = ContainerQuery::min_height(200).and_max_height(400);
        assert!(!tall.matches(&ContainerEnv::inline_size(600.0)));
        assert!(!tall.matches(&ContainerEnv::size(600.0, 199.9)));
        assert!(tall.matches(&ContainerEnv::size(600.0, 200.0)));
        assert!(tall.matches(&ContainerEnv::size(600.0, 400.9)));
        assert!(!tall.matches(&ContainerEnv::size(600.0, 401.0)));

        // Combined width + height query.
        let combo = ContainerQuery::width_range(300, 600).and_min_height(150);
        assert!(combo.matches(&ContainerEnv::size(450.0, 200.0)));
        assert!(!combo.matches(&ContainerEnv::inline_size(450.0)));
        assert!(!combo.matches(&ContainerEnv::size(299.0, 200.0)));
    }

    #[test]
    fn container_rules_validation_rejects_corrupt_and_empty_queries() {
        assert!(!ContainerQuery::EMPTY.is_valid());
        assert!(!ContainerQuery::EMPTY.matches(&ContainerEnv::size(500.0, 500.0)));
        assert!(!ContainerQuery::width_range(500, 400).is_valid());
        assert!(!ContainerQuery::height_range(300, 200).is_valid());

        // Producer rejects invalid queries without allocating/mutating `out`.
        let mut empty_buf = Vec::new();
        let bad_rules = ContainerRules::new(vec![ContainerRule::new(
            ContainerQuery::EMPTY,
            RowPatch::new().opacity(0.5),
        )]);
        assert!(!bad_rules.write_words(&mut empty_buf));
        assert_eq!(empty_buf.capacity(), 0);

        let inverted = ContainerRules::new(vec![ContainerRule::new(
            ContainerQuery::width_range(600, 300),
            RowPatch::new().opacity(0.5),
        )]);
        assert!(!inverted.write_words(&mut empty_buf));
        assert_eq!(empty_buf.capacity(), 0);

        // Wire validation rejects empty slice, huge count, unknown flags, non-zero pad, empty query, inverted range.
        assert!(!ContainerRules::validate(&[]));
        assert!(!ContainerRules::validate(&[0x7FFF_FFFF]));
        let mut patch_words = Vec::new();
        assert!(RowPatch::new().opacity(0.5).write_words(&mut patch_words));
        let make_raw = |w0: u32, w1: u32, w2: u32| -> Vec<u32> {
            let mut v = vec![1, w0, w1, w2, patch_words.len() as u32];
            v.extend_from_slice(&patch_words);
            v
        };
        assert!(!ContainerRules::validate(&make_raw(0, 0, 0))); // empty query
        assert!(!ContainerRules::validate(&make_raw(0, 0, 1 << 4))); // unknown flag bit
        assert!(!ContainerRules::validate(&make_raw(
            400,
            0,
            u32::from(CONTAINER_FLAG_HAS_MIN_WIDTH) | (1 << 8),
        ))); // non-zero _pad
        assert!(!ContainerRules::validate(&make_raw(
            500 | (400 << 16),
            0,
            u32::from(CONTAINER_FLAG_HAS_MIN_WIDTH | CONTAINER_FLAG_HAS_MAX_WIDTH),
        ))); // min_w > max_w
        assert!(!ContainerRules::validate(&make_raw(
            0,
            500 | (400 << 16),
            u32::from(CONTAINER_FLAG_HAS_MIN_HEIGHT | CONTAINER_FLAG_HAS_MAX_HEIGHT),
        ))); // min_h > max_h

        // Valid roundtrip + child resource visitation.
        let child_id = ResourceId::new(77, 1);
        let valid = ContainerRules::new(vec![ContainerRule::new(
            ContainerQuery::min_width(400).and_max_height(800),
            RowPatch::new().opacity(0.75).grid_cols_id(child_id),
        )]);
        let mut buf = Vec::new();
        assert!(valid.write_words(&mut buf));
        assert!(ContainerRules::validate(&buf));
        let vw = ValidatedWords::<ContainerRules>::try_new(&buf).unwrap();
        let view = ContainerRules::view(vw);
        assert_eq!(view.len(), 1);
        let (q, pv) = view.iter().next().unwrap();
        assert_eq!(q, ContainerQuery::min_width(400).and_max_height(800));
        assert_eq!(pv.get_prop(Visual::OPACITY), Some(0.75));
        let mut visited = Vec::new();
        ContainerRules::child_resources(&buf, &mut |id| visited.push(id));
        assert_eq!(visited, vec![child_id]);
    }
}
