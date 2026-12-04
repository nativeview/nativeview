//! Flat-buffer `nativeview_store::FlatResource` blobs referenced by core word tables.
//!
//! Every resource lives directly in `ResourceStore`'s contiguous `SpanPool<u32>` slab with
//! zero-copy `View<'a>` handles, zero `Arc<dyn Any>`, zero `downcast_ref`, and strict adversarial
//! validation at wire ingress.

mod grid_tracks;
mod paint_res;
mod rules_res;

pub use grid_tracks::{GridTracks, GridTracksIter, GridTracksView};
pub use paint_res::{
    BackgroundFillRes, BackgroundFillView, BoxShadows, BoxShadowsIter, BoxShadowsView,
    GradientStopsIter, GradientStopsView,
};
pub use crate::container::{ContainerRules, ContainerRulesIter, ContainerRulesView};
pub use rules_res::{
    ResponsiveRules, ResponsiveRulesIter, ResponsiveRulesView, StateRules, StateRulesIter,
    StateRulesView,
};

use nativeview_abi::Key64;
use nativeview_store::{
    read_fixed_str_pack_unchecked, validate_fixed_str_pack, write_fixed_str_pack, FlatResource,
    ValidatedWords,
};

pub(crate) const MAX_ITEMS: usize = 4096;
const MAX_STRING_BYTES: usize = 256 * 1024;

// ---------------------------------------------------------------------------------------------
// AriaRelations
// ---------------------------------------------------------------------------------------------

/// ARIA ID-reference relations (`aria-controls`, `aria-labelledby`, `aria-describedby`,
/// `aria-activedescendant`). Empty strings are omitted on emission.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct AriaRelations {
    pub controls: String,
    pub labelled_by: String,
    pub described_by: String,
    pub active_descendant: String,
}

/// Zero-copy borrowed view over flat [`AriaRelations`] words (`[len0..len3, utf8_bytes...]`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AriaRelationsView<'a>(&'a [u32]);

impl<'a> AriaRelationsView<'a> {
    #[inline]
    pub fn controls(self) -> &'a str {
        // SAFETY: `AriaRelationsView` is only constructed from `ValidatedWords<AriaRelations>`,
        // whose `validate` ran `validate_fixed_str_pack::<4>`.
        unsafe { read_fixed_str_pack_unchecked::<4>(self.0, 0) }
    }

    #[inline]
    pub fn labelled_by(self) -> &'a str {
        // SAFETY: `AriaRelationsView` is only constructed from `ValidatedWords<AriaRelations>`,
        // whose `validate` ran `validate_fixed_str_pack::<4>`.
        unsafe { read_fixed_str_pack_unchecked::<4>(self.0, 1) }
    }

    #[inline]
    pub fn described_by(self) -> &'a str {
        // SAFETY: `AriaRelationsView` is only constructed from `ValidatedWords<AriaRelations>`,
        // whose `validate` ran `validate_fixed_str_pack::<4>`.
        unsafe { read_fixed_str_pack_unchecked::<4>(self.0, 2) }
    }

    #[inline]
    pub fn active_descendant(self) -> &'a str {
        // SAFETY: `AriaRelationsView` is only constructed from `ValidatedWords<AriaRelations>`,
        // whose `validate` ran `validate_fixed_str_pack::<4>`.
        unsafe { read_fixed_str_pack_unchecked::<4>(self.0, 3) }
    }

    #[inline]
    pub fn is_empty(self) -> bool {
        self.controls().is_empty()
            && self.labelled_by().is_empty()
            && self.described_by().is_empty()
            && self.active_descendant().is_empty()
    }

    pub fn to_owned(self) -> AriaRelations {
        AriaRelations {
            controls: self.controls().to_owned(),
            labelled_by: self.labelled_by().to_owned(),
            described_by: self.described_by().to_owned(),
            active_descendant: self.active_descendant().to_owned(),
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
            ],
            MAX_STRING_BYTES,
        )
    }

    fn validate(words: &[u32]) -> bool {
        validate_fixed_str_pack::<4>(words, MAX_STRING_BYTES)
    }

    #[inline(always)]
    fn view(words: ValidatedWords<'_, Self>) -> AriaRelationsView<'_> {
        AriaRelationsView(words.as_slice())
    }
}
