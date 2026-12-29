//! [`StyleRules`] (`nv.res.style_rules`) `FlatResource`, zero-copy [`StyleRulesView`], and
//! zero-allocation [`StyleRulesIter`].

use std::sync::Arc;

use nativeview_abi::Key64;
use nativeview_store::{FlatResource, FlatRuleList, ResourceId, RowPatchView, ValidatedWords};

use crate::container::CONTAINER_FLAG_HAS_NAME;
use crate::interaction::InteractionState;
use crate::tables::Responsive;
use crate::tables::resources::MAX_ITEMS;

use super::wire::{
    HDR_ATTR_MASK, HDR_ATTR_SHIFT, HDR_CONTAINER_MASK, HDR_CONTAINER_SHIFT, HDR_HAS_CHILD_ATTR,
    HDR_HAS_CHILD_DIRECT, HDR_HAS_CHILD_HAS, HDR_HAS_GROUP, HDR_HAS_GROUP_NAME, HDR_HAS_MEDIA,
    HDR_HAS_PEER, HDR_HAS_PEER_NAME, HDR_HAS_SELF_STATE, HDR_STRUCTURAL_MASK, HDR_STRUCTURAL_SHIFT,
    decode_rule_validated, encode_rule_header, pack_cq, patch_enters_display_contents,
    prevalidate_rule, read_attr_match, read_keyed_str, unpack_cq, unpack_mq, write_attr_match,
    write_keyed_str,
};
use super::{
    ContainerAtomView, HasChildPredicateView, RulePredicateView, RuleSummaryMask, StructuralFlags,
    StyleRule, StyleRuleView, TargetStateMatchView, compute_rule_summary,
};

/// Owned ordered list of unified [`StyleRule`]s stored as a single flat `FlatResource`
/// (`nv.res.style_rules`) with an O(1) header `summary_mask`.
#[derive(Debug, Clone, PartialEq)]
pub struct StyleRules(pub Arc<[StyleRule]>);

impl StyleRules {
    /// Wraps a sequence of [`StyleRule`]s in a [`StyleRules`] resource.
    #[inline]
    pub fn new(rules: impl Into<Arc<[StyleRule]>>) -> Self {
        let rules = rules.into();
        if !rules.is_empty() {
            crate::usage::STYLE_RULES.mark();
        }
        Self(rules)
    }
}

/// Zero-copy borrowed view over flat [`StyleRules`] words:
/// `[rule_count: u32, summary_mask: u32, (rule_header, predicate_words..., patch_len, patch_words...)*]`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct StyleRulesView<'a>(&'a [u32]);

impl<'a> StyleRulesView<'a> {
    /// Empty [`StyleRulesView`] with zero rules and empty summary mask.
    pub const EMPTY: Self = Self(&[0, 0]);

    #[cfg(test)]
    #[inline(always)]
    pub(crate) const fn from_slice(words: &'a [u32]) -> Self {
        Self(words)
    }

    /// Returns the number of rules encoded in this view.
    #[inline(always)]
    pub const fn len(self) -> usize {
        if self.0.len() < 2 { 0 } else { self.0[0] as usize }
    }

    /// Returns `true` when zero rules are encoded.
    #[inline(always)]
    pub const fn is_empty(self) -> bool {
        self.len() == 0
    }

    /// Returns the precomputed O(1) [`RuleSummaryMask`] stored in word 1.
    #[inline(always)]
    pub const fn summary_mask(self) -> RuleSummaryMask {
        if self.0.len() < 2 {
            RuleSummaryMask::NONE
        } else {
            RuleSummaryMask::from_bits_truncate(self.0[1])
        }
    }

    /// Returns `true` if `self.summary_mask()` intersects `mask` (O(1) fast path).
    #[inline(always)]
    pub const fn has_any(self, mask: RuleSummaryMask) -> bool {
        self.summary_mask().intersects(mask)
    }

    /// Returns the bitwise union of all self [`InteractionState`] flags referenced by rules in
    /// this view (O(1) when neither `HAS_SELF_STATE` nor `HAS_GROUP` is set).
    #[inline]
    pub fn referenced_self_states(self) -> InteractionState {
        if !self.has_any(RuleSummaryMask::HAS_SELF_STATE | RuleSummaryMask::HAS_GROUP) {
            return InteractionState::NONE;
        }
        let mut mask = InteractionState::NONE;
        for rule in self.iter() {
            mask |= rule.predicate.self_mask;
        }
        mask
    }

    /// Returns a zero-allocation iterator yielding [`StyleRuleView`] entries in declaration order.
    #[inline]
    pub fn iter(self) -> StyleRulesIter<'a> {
        StyleRulesIter {
            words: if self.0.len() > 2 { &self.0[2..] } else { &[] },
            pos: 0,
            remaining: self.len(),
        }
    }

    /// Decodes the [`RowPatchView`] encoded at word offset `pos` (recorded by
    /// [`StyleRulesIter::next_with_patch_pos`]) in O(1) time with zero allocations.
    #[inline]
    pub fn patch_at_word(self, mut pos: usize) -> Option<RowPatchView<'a>> {
        let words = if self.0.len() > 2 { &self.0[2..] } else { return None; };
        FlatRuleList::read_patch(words, &mut pos)
    }
}

/// Zero-allocation iterator over [`StyleRuleView`] entries in a [`StyleRulesView`].
#[derive(Debug, Clone)]
pub struct StyleRulesIter<'a> {
    words: &'a [u32],
    pos: usize,
    remaining: usize,
}

impl<'a> StyleRulesIter<'a> {
    /// Advances to the next rule, returning `(rule, patch_word_pos)` so callers can re-read
    /// `rule.patch` later in O(1) via [`StyleRulesView::patch_at_word`] without heap storage.
    #[inline]
    pub fn next_with_patch_pos(&mut self) -> Option<(StyleRuleView<'a>, usize)> {
        if self.remaining == 0 { return None; }
        let hdr = *self.words.get(self.pos)?;
        self.pos += 1;
        let mut pred = RulePredicateView::EMPTY;
        if (hdr & HDR_HAS_MEDIA) != 0 {
            let w0 = *self.words.get(self.pos)?;
            let w1 = *self.words.get(self.pos + 1)?;
            self.pos += 2;
            pred.media = Some(unpack_mq(w0, w1));
        }
        let ccount = ((hdr & HDR_CONTAINER_MASK) >> HDR_CONTAINER_SHIFT) as usize;
        pred.container_count = ccount as u8;
        for slot in pred.containers.iter_mut().take(ccount) {
            let cq = unpack_cq(*self.words.get(self.pos)?, *self.words.get(self.pos + 1)?, *self.words.get(self.pos + 2)?);
            self.pos += 3;
            let (name_key, name) = if cq.has_name() {
                let (k, s) = read_keyed_str(self.words, &mut self.pos)?;
                (k, Some(s))
            } else { (Key64(0), None) };
            *slot = Some(ContainerAtomView { name_key, name, query: cq });
        }
        if (hdr & HDR_HAS_SELF_STATE) != 0 { pred.self_mask = InteractionState::from_bits_truncate(*self.words.get(self.pos)?); self.pos += 1; }
        if (hdr & HDR_HAS_GROUP) != 0 {
            let bits = *self.words.get(self.pos)?;
            self.pos += 1;
            let (name_key, name) = if (hdr & HDR_HAS_GROUP_NAME) != 0 { let (k, s) = read_keyed_str(self.words, &mut self.pos)?; (k, Some(s)) } else { (Key64(0), None) };
            pred.group = Some(TargetStateMatchView { name_key, name, state: InteractionState::from_bits_truncate(bits) });
        }
        if (hdr & HDR_HAS_PEER) != 0 {
            let bits = *self.words.get(self.pos)?;
            self.pos += 1;
            let (name_key, name) = if (hdr & HDR_HAS_PEER_NAME) != 0 { let (k, s) = read_keyed_str(self.words, &mut self.pos)?; (k, Some(s)) } else { (Key64(0), None) };
            pred.peer = Some(TargetStateMatchView { name_key, name, state: InteractionState::from_bits_truncate(bits) });
        }
        let acount = ((hdr & HDR_ATTR_MASK) >> HDR_ATTR_SHIFT) as usize;
        pred.attr_count = acount as u8;
        for slot in pred.attrs.iter_mut().take(acount) { *slot = Some(read_attr_match(self.words, &mut self.pos)?); }
        if (hdr & HDR_HAS_CHILD_HAS) != 0 {
            let bits = *self.words.get(self.pos)?;
            self.pos += 1;
            let attr = if (hdr & HDR_HAS_CHILD_ATTR) != 0 { Some(read_attr_match(self.words, &mut self.pos)?) } else { None };
            pred.has_child = Some(HasChildPredicateView { state: InteractionState::from_bits_truncate(bits), attr, direct_only: (hdr & HDR_HAS_CHILD_DIRECT) != 0 });
        }
        pred.structural = StructuralFlags::from_bits_truncate(((hdr & HDR_STRUCTURAL_MASK) >> HDR_STRUCTURAL_SHIFT) as u8);
        let patch_pos = self.pos;
        let patch = FlatRuleList::read_patch(self.words, &mut self.pos)?;
        self.remaining -= 1;
        Some((StyleRuleView { predicate: pred, patch }, patch_pos))
    }
}

impl<'a> Iterator for StyleRulesIter<'a> {
    type Item = StyleRuleView<'a>;

    #[inline]
    fn next(&mut self) -> Option<Self::Item> {
        self.next_with_patch_pos().map(|(rv, _)| rv)
    }
}

impl FlatResource for StyleRules {
    const KIND: Key64 = Key64::of("nv.res.style_rules");
    type View<'a> = StyleRulesView<'a>;

    fn write_words(&self, out: &mut Vec<u32>) -> bool {
        // Strict pre-validation BEFORE touching or reserving `out` (zero-reserve-on-invalid).
        if self.0.len() > MAX_ITEMS {
            return false;
        }
        let Ok(count_u32) = u32::try_from(self.0.len()) else {
            return false;
        };
        for rule in self.0.iter() {
            if !prevalidate_rule(rule) {
                return false;
            }
        }

        let start = out.len();
        out.push(count_u32);
        let summary_idx = out.len();
        out.push(0);

        for rule in self.0.iter() {
            let pred = &rule.predicate;
            out.push(encode_rule_header(pred));
            if let Some(mq) = pred.media {
                let (w0, w1) = Responsive::pack_media_query(mq);
                out.push(w0);
                out.push(w1);
            }
            for atom in &pred.containers {
                let mut q = atom.query;
                if atom.name.is_some() {
                    q.flags |= CONTAINER_FLAG_HAS_NAME;
                }
                let (w0, w1, w2) = pack_cq(q);
                out.push(w0);
                out.push(w1);
                out.push(w2);
                if let Some(ref n) = atom.name {
                    write_keyed_str(n, out);
                }
            }
            if !pred.state.self_mask.is_empty() {
                out.push(pred.state.self_mask.bits());
            }
            if let Some(ref g) = pred.state.group {
                out.push(g.state.bits());
                if let Some(ref n) = g.name {
                    write_keyed_str(n, out);
                }
            }
            if let Some(ref p) = pred.state.peer {
                out.push(p.state.bits());
                if let Some(ref n) = p.name {
                    write_keyed_str(n, out);
                }
            }
            for a in &pred.state.attrs {
                write_attr_match(a, out);
            }
            if let Some(ref h) = pred.state.has_child {
                out.push(h.state.bits());
                if let Some(ref a) = h.attr {
                    write_attr_match(a, out);
                }
            }
            let reject_contents = !pred.containers.is_empty();
            if !FlatRuleList::write_patch(out, &rule.patch, |pv| {
                !reject_contents || !patch_enters_display_contents(pv)
            }) {
                out.truncate(start);
                return false;
            }
        }

        let mut summary = RuleSummaryMask::NONE;
        for rv in StyleRulesView(&out[start..]).iter() {
            summary |= compute_rule_summary(&rv.predicate, rv.patch);
        }
        out[summary_idx] = summary.bits();
        true
    }

    fn validate(words: &[u32]) -> bool {
        if words.len() < 2 {
            return false;
        }
        let count = words[0] as usize;
        if count > MAX_ITEMS {
            return false;
        }
        let declared_summary = words[1];
        let mut expected_summary = RuleSummaryMask::NONE;
        let mut pos = 2usize;
        for _ in 0..count {
            let Some(rule) = decode_rule_validated(words, &mut pos) else {
                return false;
            };
            expected_summary |= compute_rule_summary(&rule.predicate, rule.patch);
        }
        pos == words.len() && declared_summary == expected_summary.bits()
    }

    #[inline(always)]
    fn view(words: ValidatedWords<'_, Self>) -> StyleRulesView<'_> {
        StyleRulesView(words.as_slice())
    }

    fn child_resources(words: &[u32], visit: &mut dyn FnMut(ResourceId)) {
        FlatRuleList::visit_child_resources(
            StyleRulesView(words).iter().map(|r| r.patch),
            visit,
        );
    }
}
