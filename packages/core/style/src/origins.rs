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
pub(crate) use recorded::StyleOrigins;

#[cfg(feature = "origins")]
mod recorded {
    use core::panic::Location;
    use std::sync::Arc;

    use nativeview_store::origins::{enter, ApplyAlone, Entered, Place, StyleWrite, Writer};
    use nativeview_store::{NodeId, Transaction};

    use crate::{ConstPackedStyle, TypedStyle};

    /// The writes a style is made of.
    #[derive(Clone, Debug, Default)]
    pub(crate) struct StyleOrigins {
        /// Oldest first.
        writes: Vec<StyleWrite>,
        /// The style is inside a write: what its builders set belongs to that write.
        inside: bool,
    }

    impl StyleOrigins {
        pub(crate) fn merge(&mut self, other: &Self) {
            if !self.inside {
                self.writes.extend_from_slice(&other.writes);
            }
        }
    }

    impl ApplyAlone for TypedStyle {
        fn apply_alone(&self, tx: &mut Transaction<'_>, node: NodeId) {
            self.apply_to_tx(tx, node);
        }
    }

    impl TypedStyle {
        /// Runs one builder and records its caller and what it sets (`#[origins(writes)]`).
        #[doc(hidden)]
        #[track_caller]
        pub fn record_write<A: Clone>(self, args: A, write: impl Fn(Self, A) -> Self) -> Self {
            self.write_at(Location::caller(), |style| write(style, args.clone()))
        }

        /// Runs `write` and records that what it sets is written at `place`.
        ///
        /// It runs on the style as it is, so recording cannot change the result: some builders read
        /// what is set already (logical padding, corner shapes, filter lists). It runs again on an
        /// empty style, which shows what it sets.
        #[doc(hidden)]
        pub fn write_at(mut self, place: Place, write: impl Fn(Self) -> Self) -> Self {
            if self.origins.inside {
                return write(self);
            }
            let mut alone = Self::new();
            alone.origins.inside = true;
            let alone = Arc::new(write(alone));
            self.origins.inside = true;
            let mut style = write(self);
            style.origins.inside = false;
            style.origins.writes.push(StyleWrite { place, alone });
            style
        }

        /// The style with `writes` as what it is made of.
        pub(crate) fn made_of(mut self, writes: Vec<StyleWrite>) -> Self {
            self.origins = StyleOrigins { writes, inside: false };
            self
        }

        /// The writes this style is made of, oldest first.
        pub fn writes(&self) -> &[StyleWrite] {
            &self.origins.writes
        }

        /// `node` shows this style from now on. What runs until the result is dropped is written by
        /// the style.
        pub(crate) fn shown_on(&self, tx: &mut Transaction<'_>, node: NodeId) -> Entered {
            tx.add_style_writes(node, self.writes());
            enter(Writer::Style)
        }

        /// `node` no longer shows this style. What runs until the result is dropped clears it.
        pub(crate) fn gone_from(&self, tx: &mut Transaction<'_>, node: NodeId) -> Entered {
            tx.remove_style_writes(node, self.writes());
            enter(Writer::Style)
        }

        /// `node` shows this style where it showed `old`, which sets the same from other places.
        #[doc(hidden)]
        pub fn takes_over(&self, old: &Self, tx: &mut Transaction<'_>, node: NodeId) {
            tx.remove_style_writes(node, old.writes());
            tx.add_style_writes(node, self.writes());
        }
    }

    impl ApplyAlone for ConstPackedStyle {
        fn apply_alone(&self, tx: &mut Transaction<'_>, node: NodeId) {
            self.apply_to_tx(tx, node);
        }

        fn identity(&self) -> usize {
            self.patch_view().raw_words().as_ptr() as usize
        }
    }

    impl ConstPackedStyle {
        /// The writes this style is made of, oldest first: one for each class literal.
        pub(crate) fn writes(&self) -> Vec<StyleWrite> {
            let layers = if self.layers.is_empty() { core::slice::from_ref(self) } else { self.layers };
            layers.iter().map(|l| StyleWrite { place: l.place, alone: Arc::new(*l) }).collect()
        }

        /// The compiler may give equal class literals in two places the same words.
        pub(crate) fn is_from_the_place_of(&self, other: &Self) -> bool {
            self.place == other.place && core::ptr::eq(self.layers, other.layers)
        }

        /// See [`TypedStyle::shown_on`].
        pub(crate) fn shown_on(&self, tx: &mut Transaction<'_>, node: NodeId) -> Entered {
            tx.add_style_writes(node, &self.writes());
            enter(Writer::Style)
        }

        /// See [`TypedStyle::gone_from`].
        pub(crate) fn gone_from(&self, tx: &mut Transaction<'_>, node: NodeId) -> Entered {
            tx.remove_style_writes(node, &self.writes());
            enter(Writer::Style)
        }
    }
}
