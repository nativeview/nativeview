//! Where every style value was written (`origins` feature, development builds only).
//!
//! Each builder call on [`TypedStyle`], each `tw!` / `class:` literal, and each layer of a
//! `recipe!` is one write: a place in the source, and what it sets. A style keeps its writes in the
//! order they ran. A branch that did not run left none.
//!
//! The place belongs to the code that wrote the value, not to a cached result: two literals with
//! the same text would share one entry in `ThemeStyleCache`, so a literal that records its place has
//! a cache key of its own.
//!
//! A write can run again. That is how an edit shows without a build: `STYLE_EDITS` says what
//! stands at a place now, and [`TypedStyle::edited`](crate::TypedStyle::edited) makes the style once more
//! with it.
//!
//! The macros exist twice, with and without places, and this crate exports the pair that fits its
//! own feature: Cargo builds a proc macro once for the whole build, so a feature of the macro crate
//! could be on for a style crate that has it off.

impl crate::PendingStylePatch {
    /// Runs one builder. What a rule sets belongs to the write that holds the rule.
    #[doc(hidden)]
    #[inline(always)]
    pub fn record_write<A>(self, args: A, write: impl Fn(Self, A) -> Self) -> Self {
        write(self, args)
    }
}

#[cfg(not(feature = "origins"))]
impl crate::TypedStyle {
    /// Runs one builder (`#[origins(writes)]`).
    #[doc(hidden)]
    #[inline(always)]
    pub fn record_write<A>(self, args: A, write: impl Fn(Self, A) -> Self) -> Self {
        write(self, args)
    }
}

#[cfg(not(feature = "origins"))]
impl crate::ConstPackedStyle {
    /// Whether two styles with the same words are the same, which they always are without places.
    #[inline(always)]
    pub(crate) const fn is_from_the_place_of(&self, _: &Self) -> bool {
        true
    }
}

#[cfg(feature = "origins")]
mod edits;
#[cfg(feature = "origins")]
mod recorded;
#[cfg(all(test, feature = "origins"))]
mod tests;

#[cfg(feature = "origins")]
pub use edits::{StyleCode, STYLE_EDITS};
#[cfg(feature = "origins")]
pub(crate) use recorded::StyleOrigins;
