//! Flat `FlatResource` implementations for [`ResponsiveRules`] and [`StateRules`] embedding
//! table-generic [`RowPatch`] payloads and propagating transitive child [`ResourceId`] edges.

use std::sync::Arc;

use nativeview_abi::Key64;
use nativeview_store::{FlatResource, FlatRuleList, ResourceId, RowPatchView, ValidatedWords};

use crate::interaction::{InteractionState, StateStyleRule};
use crate::media::{
    MediaQuery, ResponsiveRule, MEDIA_FLAG_HAS_MAX_WIDTH, MEDIA_FLAG_HAS_MIN_WIDTH,
    MEDIA_FLAG_HAS_REDUCED_MOTION, MEDIA_FLAG_REDUCED_MOTION_VAL,
};

use super::MAX_ITEMS;

const VALID_MEDIA_FLAGS: u8 = MEDIA_FLAG_HAS_MIN_WIDTH
    | MEDIA_FLAG_HAS_MAX_WIDTH
    | MEDIA_FLAG_HAS_REDUCED_MOTION
    | MEDIA_FLAG_REDUCED_MOTION_VAL;

#[inline]
const fn unpack_media_query(w0: u32, w1: u32) -> MediaQuery {
    MediaQuery {
        min_width_px: (w0 & 0xFFFF) as u16,
        max_width_px: (w0 >> 16) as u16,
        flags: (w1 & 0xFF) as u8,
        color_scheme: ((w1 >> 8) & 0xFF) as u8,
        pointer: ((w1 >> 16) & 0xFF) as u8,
        _pad: ((w1 >> 24) & 0xFF) as u8,
    }
}

// ---------------------------------------------------------------------------------------------
// ResponsiveRules: [count, (mq_w0, mq_w1, patch_words_len, patch_words...)*]
// ---------------------------------------------------------------------------------------------

/// Owned ordered list of `@media` [`ResponsiveRule`]s stored as a flat `FlatResource`.
#[derive(Debug, Clone, PartialEq)]
pub struct ResponsiveRules(pub Arc<[ResponsiveRule]>);

impl ResponsiveRules {
    /// Wraps a sequence of [`ResponsiveRule`]s in a [`ResponsiveRules`] resource.
    pub fn new(rules: impl Into<Arc<[ResponsiveRule]>>) -> Self {
        Self(rules.into())
    }
}

/// Zero-copy borrowed view over flat [`ResponsiveRules`] words.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ResponsiveRulesView<'a>(&'a [u32]);

impl<'a> ResponsiveRulesView<'a> {
    /// Empty [`ResponsiveRulesView`] with zero rules.
    pub const EMPTY: Self = Self(&[0]);

    /// Returns the number of responsive rules in this view.
    #[inline(always)]
    pub const fn len(self) -> usize {
        FlatRuleList::len(self.0)
    }

    /// Returns `true` when this view contains no responsive rules.
    #[inline(always)]
    pub const fn is_empty(self) -> bool {
        self.len() == 0
    }

    /// Returns a zero-allocation iterator yielding `(MediaQuery, RowPatchView)` pairs.
    #[inline]
    pub fn iter(self) -> ResponsiveRulesIter<'a> {
        ResponsiveRulesIter {
            words: if self.0.len() > 1 { &self.0[1..] } else { &[] },
            pos: 0,
            remaining: self.len(),
        }
    }
}

/// Zero-allocation iterator over `(MediaQuery, RowPatchView)` entries in a [`ResponsiveRulesView`].
#[derive(Debug, Clone)]
pub struct ResponsiveRulesIter<'a> {
    words: &'a [u32],
    pos: usize,
    remaining: usize,
}

impl<'a> Iterator for ResponsiveRulesIter<'a> {
    type Item = (MediaQuery, RowPatchView<'a>);

    #[inline]
    fn next(&mut self) -> Option<Self::Item> {
        if self.remaining == 0 {
            return None;
        }
        let w0 = *self.words.get(self.pos)?;
        let w1 = *self.words.get(self.pos + 1)?;
        self.pos += 2;
        let patch = FlatRuleList::read_patch(self.words, &mut self.pos)?;
        self.remaining -= 1;
        Some((unpack_media_query(w0, w1), patch))
    }
}

impl FlatResource for ResponsiveRules {
    const KIND: Key64 = Key64::of("nv.res.responsive_rules");
    type View<'a> = ResponsiveRulesView<'a>;

    fn write_words(&self, out: &mut Vec<u32>) -> bool {
        FlatRuleList::write(
            out,
            &self.0,
            MAX_ITEMS,
            |rule| {
                let q = rule.query;
                q._pad == 0
                    && (q.flags & !VALID_MEDIA_FLAGS) == 0
                    && q.color_scheme <= 2
                    && q.pointer <= 2
                    && rule.patch.can_write_words()
            },
            |rule, out| {
                let (w0, w1) = crate::tables::Responsive::pack_media_query(rule.query);
                out.push(w0);
                out.push(w1);
                FlatRuleList::write_patch(out, &rule.patch, |_| true)
            },
        )
    }

    fn validate(words: &[u32]) -> bool {
        FlatRuleList::validate(words, MAX_ITEMS, |words, pos| {
            let Some(&w0) = words.get(*pos) else {
                return false;
            };
            let Some(&w1) = words.get(*pos + 1) else {
                return false;
            };
            let q = unpack_media_query(w0, w1);
            if q._pad != 0
                || (q.flags & !VALID_MEDIA_FLAGS) != 0
                || q.color_scheme > 2
                || q.pointer > 2
            {
                return false;
            }
            *pos += 2;
            FlatRuleList::validate_patch(words, pos).is_some()
        })
    }

    #[inline(always)]
    fn view(words: ValidatedWords<'_, Self>) -> ResponsiveRulesView<'_> {
        ResponsiveRulesView(words.as_slice())
    }

    fn child_resources(words: &[u32], visit: &mut dyn FnMut(ResourceId)) {
        FlatRuleList::visit_child_resources(ResponsiveRulesView(words).iter().map(|(_, p)| p), visit);
    }
}

// ---------------------------------------------------------------------------------------------
// StateRules: [count, (state_bits_u32, patch_words_len, patch_words...)*]
// ---------------------------------------------------------------------------------------------

/// Owned ordered list of pseudo-state [`StateStyleRule`]s stored as a flat `FlatResource`.
#[derive(Debug, Clone, PartialEq)]
pub struct StateRules(pub Arc<[StateStyleRule]>);

impl StateRules {
    /// Wraps a sequence of [`StateStyleRule`]s in a [`StateRules`] resource.
    pub fn new(rules: impl Into<Arc<[StateStyleRule]>>) -> Self {
        Self(rules.into())
    }
}

/// Zero-copy borrowed view over flat [`StateRules`] words.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct StateRulesView<'a>(&'a [u32]);

impl<'a> StateRulesView<'a> {
    /// Empty [`StateRulesView`] with zero rules.
    pub const EMPTY: Self = Self(&[0]);

    /// Returns the number of state style rules in this view.
    #[inline(always)]
    pub const fn len(self) -> usize {
        FlatRuleList::len(self.0)
    }

    /// Returns `true` when this view contains no state style rules.
    #[inline(always)]
    pub const fn is_empty(self) -> bool {
        self.len() == 0
    }

    /// Returns the bitwise union of all [`InteractionState`] flags referenced by rules in this
    /// view (zero-alloc O(len) scan used to skip semantic/group walks when unused).
    #[inline]
    pub fn referenced_states(self) -> InteractionState {
        let mut mask = InteractionState::NONE;
        for (st, _) in self.iter() {
            mask |= st;
        }
        mask
    }

    /// Returns a zero-allocation iterator yielding `(InteractionState, RowPatchView)` pairs.
    #[inline]
    pub fn iter(self) -> StateRulesIter<'a> {
        StateRulesIter {
            words: if self.0.len() > 1 { &self.0[1..] } else { &[] },
            pos: 0,
            remaining: self.len(),
        }
    }
}

/// Zero-allocation iterator over `(InteractionState, RowPatchView)` entries in a [`StateRulesView`].
#[derive(Debug, Clone)]
pub struct StateRulesIter<'a> {
    words: &'a [u32],
    pos: usize,
    remaining: usize,
}

impl<'a> Iterator for StateRulesIter<'a> {
    type Item = (InteractionState, RowPatchView<'a>);

    #[inline]
    fn next(&mut self) -> Option<Self::Item> {
        if self.remaining == 0 {
            return None;
        }
        let state_bits = *self.words.get(self.pos)?;
        self.pos += 1;
        let patch = FlatRuleList::read_patch(self.words, &mut self.pos)?;
        self.remaining -= 1;
        Some((InteractionState::from_bits_truncate(state_bits), patch))
    }
}

impl FlatResource for StateRules {
    const KIND: Key64 = Key64::of("nv.res.state_rules");
    type View<'a> = StateRulesView<'a>;

    fn write_words(&self, out: &mut Vec<u32>) -> bool {
        let max_bits = InteractionState::ALL.bits();
        FlatRuleList::write(
            out,
            &self.0,
            MAX_ITEMS,
            |rule| (rule.state.bits() & !max_bits) == 0 && rule.patch.can_write_words(),
            |rule, out| {
                out.push(rule.state.bits());
                FlatRuleList::write_patch(out, &rule.patch, |_| true)
            },
        )
    }

    fn validate(words: &[u32]) -> bool {
        let max_bits = InteractionState::ALL.bits();
        FlatRuleList::validate(words, MAX_ITEMS, |words, pos| {
            let Some(&state_bits) = words.get(*pos) else {
                return false;
            };
            if (state_bits & !max_bits) != 0 {
                return false;
            }
            *pos += 1;
            FlatRuleList::validate_patch(words, pos).is_some()
        })
    }

    #[inline(always)]
    fn view(words: ValidatedWords<'_, Self>) -> StateRulesView<'_> {
        StateRulesView(words.as_slice())
    }

    fn child_resources(words: &[u32], visit: &mut dyn FnMut(ResourceId)) {
        FlatRuleList::visit_child_resources(StateRulesView(words).iter().map(|(_, p)| p), visit);
    }
}
