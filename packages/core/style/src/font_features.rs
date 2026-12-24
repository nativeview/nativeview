//! OpenType feature builders (`font-feature-settings`, `font-variant-numeric`, small caps,
//! stylistic sets) shared by [`TypedStyle`] and [`PendingStylePatch`]: one edit vocabulary over an
//! `Option<FontFeatures>` slot, so base styles and state / responsive patches spell features the
//! same way.

use crate::origins;
use nativeview_tables::font_settings::{FontFeature, FontFeatures, FontNumeric, FontTag};

use crate::{PendingStylePatch, TypedStyle};

#[inline]
fn edit(slot: &mut Option<FontFeatures>, f: impl FnOnce(&FontFeatures) -> FontFeatures) {
    let next = f(slot.as_ref().unwrap_or(&FontFeatures::default()));
    *slot = Some(next);
}

macro_rules! font_feature_builders {
    ($ty:ty) => {
        #[origins(writes)]
        impl $ty {
            /// Replaces the OpenType feature list (`font-feature-settings`). The list is
            /// inherited as a whole: a descendant that sets features replaces it, so an empty
            /// list resets descendants to `normal`.
            pub fn font_features(mut self, features: FontFeatures) -> Self {
                nativeview_tables::usage::FONT_SETTINGS.mark();
                *self.font_features_mut() = Some(features);
                self
            }

            /// Sets one OpenType feature (`0` = off, `1` = on, `n` = alternate `n`); values above
            /// `u16::MAX` are ignored.
            pub fn font_feature(mut self, tag: FontTag, value: u32) -> Self {
                if let Some(feature) = FontFeature::new(tag, value) {
                    nativeview_tables::usage::FONT_SETTINGS.mark();
                    edit(self.font_features_mut(), |f| f.with(feature));
                }
                self
            }

            /// Applies one `font-variant-numeric` keyword.
            pub fn numeric(mut self, keyword: FontNumeric) -> Self {
                nativeview_tables::usage::FONT_SETTINGS.mark();
                edit(self.font_features_mut(), |f| keyword.apply(f));
                self
            }

            /// Fixed-width digits (`tabular-nums`): a changing number keeps its width.
            pub fn tabular_nums(self) -> Self {
                self.numeric(FontNumeric::Tabular)
            }

            /// Proportional digits (`proportional-nums`).
            pub fn proportional_nums(self) -> Self {
                self.numeric(FontNumeric::Proportional)
            }

            /// Digits at cap height (`lining-nums`).
            pub fn lining_nums(self) -> Self {
                self.numeric(FontNumeric::Lining)
            }

            /// Digits with ascenders and descenders (`oldstyle-nums`).
            pub fn oldstyle_nums(self) -> Self {
                self.numeric(FontNumeric::Oldstyle)
            }

            /// A zero with a slash (`slashed-zero`).
            pub fn slashed_zero(self) -> Self {
                self.numeric(FontNumeric::SlashedZero)
            }

            /// `1/2` drawn as a diagonal fraction (`diagonal-fractions`).
            pub fn diagonal_fractions(self) -> Self {
                self.numeric(FontNumeric::DiagonalFractions)
            }

            /// `1/2` drawn as a stacked fraction (`stacked-fractions`).
            pub fn stacked_fractions(self) -> Self {
                self.numeric(FontNumeric::StackedFractions)
            }

            /// Ordinal markers such as `1st` (`ordinal`).
            pub fn ordinal(self) -> Self {
                self.numeric(FontNumeric::Ordinal)
            }

            /// Removes every numeric feature (`normal-nums`).
            pub fn normal_nums(self) -> Self {
                self.numeric(FontNumeric::Normal)
            }

            /// Lowercase letters as small capitals (`'smcp'`).
            pub fn small_caps(self) -> Self {
                self.font_feature(FontTag::SMCP, 1)
            }

            /// Every letter as a small capital (`'smcp'` + `'c2sc'`).
            pub fn all_small_caps(self) -> Self {
                self.font_feature(FontTag::SMCP, 1).font_feature(FontTag::C2SC, 1)
            }

            /// Turns on stylistic set `n` (`'ss01'..='ss20'`; other `n` are ignored).
            pub fn stylistic_set(self, n: u8) -> Self {
                match FontTag::stylistic_set(n) {
                    Some(tag) => self.font_feature(tag, 1),
                    None => self,
                }
            }

            /// Selects alternate `value` of character variant `n` (`'cv01'..='cv99'`; other `n`
            /// are ignored).
            pub fn character_variant(self, n: u8, value: u32) -> Self {
                match FontTag::character_variant(n) {
                    Some(tag) => self.font_feature(tag, value),
                    None => self,
                }
            }
        }
    };
}

font_feature_builders!(TypedStyle);
font_feature_builders!(PendingStylePatch);
