//! Where elements and components were written (`origins` feature, development builds only).
//!
//! The store keeps the place of every node and value (`nativeview_store::origins`). The view layer
//! tells it who writes: each element, and each modifier or named argument on it, knows its caller,
//! and what runs later (effects, hooks, jobs) takes the writer along that was current when it was
//! made. [`WrittenBy`] is that writer. It is nothing at all in builds that do not record.

#[cfg(feature = "origins")]
#[doc(hidden)]
pub mod capture;
#[cfg(feature = "origins")]
pub(crate) mod component_page;
#[cfg(feature = "origins")]
mod edits;
#[cfg(feature = "origins")]
mod recorded;
#[cfg(feature = "origins")]
pub mod template;
#[cfg(feature = "origins")]
mod text;

use nativeview_style::TypedStyle;

#[cfg(feature = "origins")]
pub use component_page::SurroundingsWrapper;

/// Optional dev-only surroundings override passed from the Component Page overlay to framework
/// theme providers (such as `nativeview-ui`'s `ThemeProvider` and `UiProvider`) so polarity and
/// contrast switches update both `ScopedTheme` and `use_theme()` / `RecipeTheme` without remounts.
///
/// Every field is `None` when inheriting the application's active theme and traits.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct SurroundingsOverride {
    /// `None` inherits app polarity; `Some(true)` forces dark, `Some(false)` forces light.
    pub dark: Option<bool>,
    /// `None` inherits app contrast; `Some(true)` forces WCAG high contrast.
    pub high_contrast: Option<bool>,
    /// `None` inherits app Dynamic Type text scale.
    pub text_scale: Option<f32>,
    /// `None` inherits/auto-fits sheet width.
    pub preview_width: Option<f32>,
}

/// Registers a framework theme surroundings wrapper in the current reactive scope (`origins`
/// feature). Compiles to a zero-cost no-op in release builds (`not(feature = "origins")`).
#[inline(always)]
pub fn provide_surroundings_wrapper<F>(f: F)
where
    F: Fn(
            nativeview_reactive::ReadSignal<SurroundingsOverride>,
            crate::view::AnyView,
        ) -> crate::view::AnyView
        + 'static,
{
    #[cfg(feature = "origins")]
    nativeview_reactive::provide_context(SurroundingsWrapper(std::rc::Rc::new(f)));
    #[cfg(not(feature = "origins"))]
    let _ = f;
}
#[cfg(feature = "origins")]
pub(crate) use edits::{
    ShownOps, edited_now, edited_style_now, edits_so_far, follow_edits, follow_later, receive_edits,
};
#[cfg(feature = "origins")]
pub use edits::{template_at, template_revision};
#[cfg(feature = "origins")]
pub use recorded::*;
#[cfg(feature = "origins")]
pub use template::{
    DevComponentBuildFn, DevComponentCheckFn, DevComponentEntry, DevPropSpec, list_dev_components,
    lookup_dev_component, register_dev_component,
};
#[cfg(feature = "origins")]
pub use text::{Interpolated, TextPart, interpolated};

/// Returns the caller's source [`Place`] (`const fn` helper for `quote_spanned!` in `view!`).
#[cfg(feature = "origins")]
#[doc(hidden)]
#[track_caller]
#[inline]
pub const fn place_here() -> Place {
    core::panic::Location::caller()
}

/// `built`, or the value that stands now where the current writer stands.
#[inline(always)]
pub(crate) fn value_now<T: 'static>(built: T) -> T {
    #[cfg(feature = "origins")]
    if let Some(edited) = edits::edited_value() {
        return edited;
    }
    built
}

/// [`value_now`] for a text.
#[inline(always)]
pub(crate) fn with_text_now(built: &str, write: impl FnOnce(&str)) {
    #[cfg(feature = "origins")]
    if let Some(edited) = edits::edited_value::<String>() {
        return write(&edited);
    }
    write(built);
}

/// [`value_now`] for a text that can be left out.
#[inline(always)]
pub(crate) fn with_opt_text_now(built: Option<&str>, write: impl FnOnce(Option<&str>)) {
    #[cfg(feature = "origins")]
    if let Some(edited) = edits::edited_value::<Option<String>>() {
        return write(edited.as_deref());
    }
    write(built);
}

/// Whose writes they are.
#[derive(Clone, Copy)]
pub(crate) struct WrittenBy(#[cfg(feature = "origins")] Option<Writer>);

/// Until this is dropped, writes belong to the [`WrittenBy`] it was made from.
#[must_use = "the writer is only current until this is dropped"]
pub(crate) struct Writing(
    #[cfg(feature = "origins")]
    #[expect(dead_code, reason = "dropped")]
    Option<Entered>,
);

impl WrittenBy {
    /// Whoever calls the store. A surface starts with this one: it may run inside another surface.
    pub(crate) const CALLER: Self = Self(
        #[cfg(feature = "origins")]
        Some(Writer::Caller),
    );
    /// Whoever writes when it is entered: the engine only passes on what somebody else wrote.
    pub(crate) const PASSED_ON: Self = Self(
        #[cfg(feature = "origins")]
        None,
    );

    /// The caller of this function.
    #[inline]
    #[crate::origins(callers)]
    pub(crate) fn here() -> Self {
        Self(
            #[cfg(feature = "origins")]
            Some(Writer::At(core::panic::Location::caller())),
        )
    }

    /// Who writes now.
    #[inline]
    pub(crate) fn now() -> Self {
        Self(
            #[cfg(feature = "origins")]
            Some(writer()),
        )
    }

    /// Makes this the writer until the result is dropped.
    #[inline]
    pub(crate) fn enter(self) -> Writing {
        Writing(
            #[cfg(feature = "origins")]
            self.0.map(enter),
        )
    }

    /// Runs `write` on `style` for an element that the engine adds. What it sets belongs to the
    /// control in the source, and not to the line in the engine.
    pub(crate) fn style(
        self,
        style: TypedStyle,
        write: impl Fn(TypedStyle) -> TypedStyle + Send + Sync + 'static,
    ) -> TypedStyle {
        #[cfg(feature = "origins")]
        if let Some(place) = self.place() {
            return style.record_at(place, write);
        }
        write(style)
    }

    /// The place in the source, when there is one.
    #[cfg(feature = "origins")]
    pub(crate) fn place(self) -> Option<Place> {
        match self.0? {
            Writer::At(place) | Writer::Component(place) | Writer::Edited(place) => Some(place),
            Writer::Caller | Writer::Style | Writer::Tool => None,
        }
    }
}
