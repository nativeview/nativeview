//! The writes a style is made of.

use core::panic::Location;
use std::sync::{Arc, LazyLock};

use nativeview_store::origins::{enter, ApplyAlone, Entered, Place, StyleWrite, Writer};
use nativeview_store::{NodeId, Transaction};

use super::edits::{StyleCode, STYLE_EDITS};
use crate::{ConstPackedStyle, StyleEnv, StyleSpec, ThemeStyleCache, ThemeValues, TypedStyle};

/// The writes a style is made of, oldest first.
#[derive(Clone, Default)]
pub(crate) struct StyleOrigins {
    writes: Vec<StyleWrite>,
    /// The code of each write.
    code: Vec<StyleCode>,
    /// The style is inside a write: what its builders set belongs to that write.
    inside: bool,
}

impl core::fmt::Debug for StyleOrigins {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        self.writes.fmt(f)
    }
}

impl StyleOrigins {
    pub(crate) fn merge(&mut self, other: &Self) {
        if !self.inside {
            self.writes.extend_from_slice(&other.writes);
            self.code.extend_from_slice(&other.code);
        }
    }
}

impl ApplyAlone for TypedStyle {
    fn apply_alone(&self, tx: &mut Transaction<'_>, node: NodeId) {
        self.apply_to_tx(tx, node);
    }
}

/// For code that looks at neither.
static NOWHERE: LazyLock<(ThemeValues, StyleEnv)> = LazyLock::new(Default::default);

impl TypedStyle {
    /// Runs one builder and records its caller and what it sets (`#[origins(writes)]`).
    #[doc(hidden)]
    #[track_caller]
    pub fn record_write<A: Clone + Send + Sync + 'static>(
        self,
        args: A,
        write: impl Fn(Self, A) -> Self + Send + Sync + 'static,
    ) -> Self {
        // Inside a write nobody asks for the code.
        if self.origins.inside {
            return write(self, args);
        }
        self.record_at(Location::caller(), move |style| write(style, args.clone()))
    }

    /// Runs `write` and records that what it sets is written at `place`.
    #[doc(hidden)]
    pub fn record_at(self, place: Place, write: impl Fn(Self) -> Self + Send + Sync + 'static) -> Self {
        self.write_at(place, &NOWHERE.0, &NOWHERE.1, move |style, _, _| write(style))
    }

    /// Runs `write`, which may look at the theme and the environment, and records that what it sets
    /// is written at `place`.
    #[doc(hidden)]
    pub fn write_at(
        self,
        place: Place,
        theme: &ThemeValues,
        env: &StyleEnv,
        write: impl Fn(Self, &ThemeValues, &StyleEnv) -> Self + Send + Sync + 'static,
    ) -> Self {
        if self.origins.inside {
            return write(self, theme, env);
        }
        let code: StyleCode = Arc::new(write);
        self.write_code(place, &code, code.clone(), theme, env)
    }

    /// It runs on the style as it is, so recording cannot change the result: some builders read what
    /// is set already (logical padding, corner shapes, filter lists). It runs again on an empty
    /// style, which shows what it sets.
    ///
    /// `built` is what the app was built with. It is kept, so that an edit can be taken back.
    fn write_code(
        mut self,
        place: Place,
        code: &StyleCode,
        built: StyleCode,
        theme: &ThemeValues,
        env: &StyleEnv,
    ) -> Self {
        let mut alone = Self::new();
        alone.origins.inside = true;
        let alone = Arc::new(code(alone, theme, env));
        self.origins.inside = true;
        let mut style = code(self, theme, env);
        style.origins.inside = false;
        style.origins.writes.push(StyleWrite { place, alone });
        style.origins.code.push(built);
        style
    }

    /// The writes this style is made of, oldest first.
    pub fn writes(&self) -> &[StyleWrite] {
        &self.origins.writes
    }

    /// The style made once more from its writes, with what stands at their places now.
    #[doc(hidden)]
    pub fn again(&self, theme: &ThemeValues, env: &StyleEnv) -> Self {
        let writes = self.origins.writes.iter().zip(&self.origins.code);
        writes.fold(Self::new(), |style, (write, built)| {
            let edited = STYLE_EDITS.at(write.place);
            style.write_code(write.place, edited.as_ref().unwrap_or(built), built.clone(), theme, env)
        })
    }

    /// The style with what stands at its places now. `None`: nothing there was edited.
    pub fn edited(&self, theme: &ThemeValues, env: &StyleEnv) -> Option<Self> {
        let edited = self.writes().iter().any(|w| STYLE_EDITS.is_edited(w.place));
        edited.then(|| self.again(theme, env))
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

impl StyleSpec {
    /// The style with what stands at its places now. `None`: nothing there was edited.
    ///
    /// This runs for every style on the screen after each edit, and few of them are edited: the
    /// others come from `cache`.
    pub fn edited(&self, cache: &ThemeStyleCache, theme: &ThemeValues, env: &StyleEnv) -> Option<TypedStyle> {
        if !STYLE_EDITS.any() {
            return None;
        }
        match self {
            Self::Empty => None,
            Self::Static(style) => style.edited(theme, env),
            Self::Owned(style) => style.edited(theme, env),
            Self::Packed(packed) => packed.style().edited(theme, env),
            Self::ConstPacked(style) => {
                let edited = style.literals().iter().any(|literal| STYLE_EDITS.is_edited(literal.place));
                edited.then(|| style.to_typed_style(Some(&theme.colors)).again(theme, env))
            }
            Self::Themed { .. } | Self::Semantic { .. } | Self::DynamicKeyed(_) => {
                self.resolve_cached(cache, theme, env).style().edited(theme, env)
            }
            Self::Dynamic(resolve) => resolve(theme, env).edited(theme, env),
        }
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
    /// The class literals this is made of.
    fn literals(&self) -> &[Self] {
        if self.layers.is_empty() { core::slice::from_ref(self) } else { self.layers }
    }

    /// The writes this style is made of, oldest first: one for each class literal.
    pub(crate) fn writes(&self) -> Vec<StyleWrite> {
        self.literals().iter().map(|l| StyleWrite { place: l.place, alone: Arc::new(*l) }).collect()
    }

    /// The same writes for `style`, which this was decoded to.
    pub(crate) fn origins_of_decoded(&self, mut style: TypedStyle) -> TypedStyle {
        let code = |&literal: &Self| -> StyleCode {
            Arc::new(move |mut style, theme, _| {
                style.merge(&literal.to_typed_style(Some(&theme.colors)));
                style
            })
        };
        style.origins = StyleOrigins {
            writes: self.writes(),
            code: self.literals().iter().map(code).collect(),
            inside: false,
        };
        style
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
