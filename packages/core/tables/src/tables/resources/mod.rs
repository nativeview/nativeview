//! Flat-buffer `nativeview_store::FlatResource` blobs referenced by core word tables.
//!
//! Every resource lives directly in `ResourceStore`'s contiguous `SpanPool<u32>` slab with
//! zero-copy `View<'a>` handles, zero `Arc<dyn Any>`, zero `downcast_ref`, and strict adversarial
//! validation at wire ingress.

mod box_borders;
mod calc_table;
mod grid_tracks;
mod mask_image;
mod paint_res;
pub mod rules;
mod text_highlights;

pub use box_borders::{
    BOX_BORDERS_MAX_WORDS, BorderSideMask, BoxBorders, BoxBordersView, DashAlign, DashPattern,
    EdgeStripe, EdgeStripeSide, ResolvedBoxBorders, ResolvedEdgeStripe, ResolvedRing,
    ResolvedSideBorder, RingFlags, SEM_SLOT_BOTTOM, SEM_SLOT_LEFT, SEM_SLOT_RIGHT, SEM_SLOT_RING,
    SEM_SLOT_RING_OFFSET, SEM_SLOT_TOP, StrokeCap, ring_outset_extent,
};
pub use calc_table::{
    calc_field, CalcEvalEnv, CalcExpr, CalcExprView, CalcOp, CalcOpsIter, CalcTable,
    CalcTableIter, CalcTableView, MAX_CALC_ENTRIES, MAX_CALC_PROGRAM_WORDS, MAX_CALC_STACK,
};
pub use grid_tracks::{
    GridRepeatView, GridSingleTracksIter, GridTrackView, GridTracks, GridTracksIter,
    GridTracksView, GRID_TRACKS_FLAG_SUBGRID, MAX_REPEAT_TRACKS,
};
pub use mask_image::{
    CutoutShapesIter, CutoutShapesView, MASK_IMAGE_RECORD, MaskImage, MaskImageKind, MaskImageRes,
    MaskImageView, MaskMode,
};
pub use paint_res::{
    BOX_SHADOWS_RECORD, BackgroundFillRes, BackgroundFillView, BoxShadows, BoxShadowsIter, BoxShadowsView,
    GradientStopsIter, GradientStopsView,
};
pub use rules::{
    AttrMatch, AttrMatchView, ContainerAtom, ContainerAtomView, HasChildPredicate,
    HasChildPredicateView, LAYER_COUNT, LAYER_NAMES, MAX_ATTR_ATOMS, MAX_CONTAINER_ATOMS,
    MAX_NODE_SELECTOR_ATTRS, NodeSelectors, NodeSelectorsAttrIter, NodeSelectorsView,
    RulePredicate, RulePredicateView, RuleSummaryMask, StatePredicate, StructuralFlags,
    StyleRule, StyleRuleView, StyleRules, StyleRulesIter, StyleRulesView, TargetStateMatch,
    TargetStateMatchView, is_valid_data_attr_key, is_valid_data_attr_val, is_valid_selector_ident,
    layer_name,
};
pub use text_highlights::{
    FIND_ACTIVE_FILL_DARK, FIND_ACTIVE_FILL_LIGHT, FIND_PASSIVE_FILL_DARK, FIND_PASSIVE_FILL_LIGHT,
    MAX_TEXT_HIGHLIGHT_SPANS, POLICY_FIND_ACTIVE_FILL_DARK, POLICY_FIND_ACTIVE_FILL_LIGHT,
    POLICY_FIND_PASSIVE_FILL_DARK, POLICY_FIND_PASSIVE_FILL_LIGHT, POLICY_SELECTION_FILL_DARK,
    POLICY_SELECTION_FILL_LIGHT, POLICY_SELECTION_HANDLE_DARK, POLICY_SELECTION_HANDLE_LIGHT,
    SELECTION_FILL_DARK, SELECTION_FILL_LIGHT, SELECTION_HANDLE_DARK, SELECTION_HANDLE_LIGHT,
    TEXT_HIGHLIGHT_FLAG_DARK_SCHEME, TEXT_HIGHLIGHT_FLAG_END_HANDLE,
    TEXT_HIGHLIGHT_FLAG_START_HANDLE, TEXT_HIGHLIGHT_POLICY, TextHighlightKind, TextHighlightSpan,
    TextHighlights, TextHighlightsView, resolve_highlight_color, selection_handle_color,
};

use nativeview_abi::Key64;
use nativeview_store::{
    read_fixed_str_pack_unchecked, validate_fixed_str_pack, write_fixed_str_pack, FlatResource,
    ValidatedWords,
};

pub(crate) const MAX_ITEMS: usize = 4096;
const MAX_STRING_BYTES: usize = 256 * 1024;

/// Zero-cost indexed view protocol shared by flat resource slice iterators.
pub trait IndexedView: Copy {
    /// Element value decoded on each index lookup.
    type Item;
    /// Returns the number of elements in the view.
    fn view_len(self) -> usize;
    /// Decodes the element at `index`, or `None` if out of bounds.
    fn view_get(self, index: usize) -> Option<Self::Item>;
}

/// Zero-alloc `ExactSizeIterator` over any [`IndexedView`] flat resource slice.
#[derive(Debug, Clone)]
pub struct IndexedViewIter<V> {
    view: V,
    idx: usize,
    end: usize,
}

impl<V: IndexedView> IndexedViewIter<V> {
    #[inline]
    pub(crate) fn new(view: V) -> Self {
        Self { view, idx: 0, end: view.view_len() }
    }
}

impl<V: IndexedView> Iterator for IndexedViewIter<V> {
    type Item = V::Item;

    #[inline]
    fn next(&mut self) -> Option<Self::Item> {
        if self.idx >= self.end {
            return None;
        }
        let item = self.view.view_get(self.idx);
        self.idx += 1;
        item
    }

    #[inline]
    fn size_hint(&self) -> (usize, Option<usize>) {
        let rem = self.end - self.idx;
        (rem, Some(rem))
    }
}

impl<V: IndexedView> ExactSizeIterator for IndexedViewIter<V> {}

impl<V: IndexedView> DoubleEndedIterator for IndexedViewIter<V> {
    #[inline]
    fn next_back(&mut self) -> Option<Self::Item> {
        if self.idx >= self.end {
            return None;
        }
        self.end -= 1;
        self.view.view_get(self.end)
    }
}

// ---------------------------------------------------------------------------------------------
// AriaRelations
// ---------------------------------------------------------------------------------------------

/// ARIA ID-reference relations (`aria-controls`, `aria-labelledby`, `aria-describedby`,
/// `aria-activedescendant`, `aria-owns`). Empty strings are omitted on emission.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct AriaRelations {
    /// Space-separated IDs of elements controlled by this node (`aria-controls`).
    pub controls: String,
    /// Space-separated IDs of elements labeling this node (`aria-labelledby`).
    pub labelled_by: String,
    /// Space-separated IDs of elements describing this node (`aria-describedby`).
    pub described_by: String,
    /// ID of the currently active descendant within a composite widget (`aria-activedescendant`).
    pub active_descendant: String,
    /// Space-separated IDs of elements that belong into this node, wherever they are (`aria-owns`).
    pub owns: String,
}

/// Zero-copy borrowed view over flat [`AriaRelations`] words (`[len0..len4, utf8_bytes...]`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AriaRelationsView<'a>(&'a [u32]);

impl<'a> AriaRelationsView<'a> {
    /// Returns the borrowed `aria-controls` ID list string.
    #[inline]
    pub fn controls(self) -> &'a str {
        // SAFETY: `AriaRelationsView` is only constructed from `ValidatedWords<AriaRelations>`,
        // whose `validate` ran `validate_fixed_str_pack::<5>`.
        unsafe { read_fixed_str_pack_unchecked::<5>(self.0, 0) }
    }

    /// Returns the borrowed `aria-labelledby` ID list string.
    #[inline]
    pub fn labelled_by(self) -> &'a str {
        // SAFETY: `AriaRelationsView` is only constructed from `ValidatedWords<AriaRelations>`,
        // whose `validate` ran `validate_fixed_str_pack::<5>`.
        unsafe { read_fixed_str_pack_unchecked::<5>(self.0, 1) }
    }

    /// Returns the borrowed `aria-describedby` ID list string.
    #[inline]
    pub fn described_by(self) -> &'a str {
        // SAFETY: `AriaRelationsView` is only constructed from `ValidatedWords<AriaRelations>`,
        // whose `validate` ran `validate_fixed_str_pack::<5>`.
        unsafe { read_fixed_str_pack_unchecked::<5>(self.0, 2) }
    }

    /// Returns the borrowed `aria-activedescendant` ID string.
    #[inline]
    pub fn active_descendant(self) -> &'a str {
        // SAFETY: `AriaRelationsView` is only constructed from `ValidatedWords<AriaRelations>`,
        // whose `validate` ran `validate_fixed_str_pack::<5>`.
        unsafe { read_fixed_str_pack_unchecked::<5>(self.0, 3) }
    }

    /// Returns the borrowed `aria-owns` ID list string.
    #[inline]
    pub fn owns(self) -> &'a str {
        // SAFETY: `AriaRelationsView` is only constructed from `ValidatedWords<AriaRelations>`,
        // whose `validate` ran `validate_fixed_str_pack::<5>`.
        unsafe { read_fixed_str_pack_unchecked::<5>(self.0, 4) }
    }

    /// Returns `true` when all ARIA relation strings are empty.
    #[inline]
    pub fn is_empty(self) -> bool {
        self.controls().is_empty()
            && self.labelled_by().is_empty()
            && self.described_by().is_empty()
            && self.active_descendant().is_empty()
            && self.owns().is_empty()
    }

    /// Allocates an owned [`AriaRelations`] copy of this borrowed view.
    pub fn to_owned(self) -> AriaRelations {
        AriaRelations {
            controls: self.controls().to_owned(),
            labelled_by: self.labelled_by().to_owned(),
            described_by: self.described_by().to_owned(),
            active_descendant: self.active_descendant().to_owned(),
            owns: self.owns().to_owned(),
        }
    }
}

impl FlatResource for AriaRelations {
    const KIND: Key64 = Key64::of("nv.res.aria_relations");
    type View<'a> = AriaRelationsView<'a>;

    fn write_words(&self, out: &mut Vec<u32>) -> bool {
        write_fixed_str_pack(
            out,
            [
                self.controls.as_str(),
                self.labelled_by.as_str(),
                self.described_by.as_str(),
                self.active_descendant.as_str(),
                self.owns.as_str(),
            ],
            MAX_STRING_BYTES,
        )
    }

    fn validate(words: &[u32]) -> bool {
        validate_fixed_str_pack::<5>(words, MAX_STRING_BYTES)
    }

    #[inline(always)]
    fn view(words: ValidatedWords<'_, Self>) -> AriaRelationsView<'_> {
        AriaRelationsView(words.as_slice())
    }
}
