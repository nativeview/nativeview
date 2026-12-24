//! Where elements and components were written (`origins` feature, development builds only).
//!
//! The store keeps the place of every node and value (`nativeview_store::origins`). The view layer
//! tells it who writes: each element, and each modifier or named argument on it, knows its caller,
//! and what runs later (effects, hooks, jobs) takes the writer along that was current when it was
//! made. [`WrittenBy`] is that writer. It is nothing at all in builds that do not record.

#[cfg(feature = "origins")]
mod recorded;

use nativeview_style::TypedStyle;

#[cfg(feature = "origins")]
pub use recorded::*;

/// Whose writes they are.
#[derive(Clone, Copy)]
pub(crate) struct WrittenBy(#[cfg(feature = "origins")] Option<Writer>);

/// Until this is dropped, writes belong to the [`WrittenBy`] it was made from.
#[must_use = "the writer is only current until this is dropped"]
pub(crate) struct Writing(#[cfg(feature = "origins")] #[expect(dead_code, reason = "dropped")] Option<Entered>);

impl WrittenBy {
    /// Whoever calls the store. A surface starts with this one: it may run inside another surface.
    pub(crate) const CALLER: Self = Self(#[cfg(feature = "origins")] Some(Writer::Caller));
    /// A developer tool: what is on screen keeps its places in the source.
    #[cfg(feature = "hot-reload")]
    pub(crate) const TOOL: Self = Self(#[cfg(feature = "origins")] Some(Writer::Tool));
    /// Whoever writes when it is entered: the engine only passes on what somebody else wrote.
    pub(crate) const PASSED_ON: Self = Self(#[cfg(feature = "origins")] None);

    /// The caller of this function.
    #[inline]
    #[crate::origins(callers)]
    pub(crate) fn here() -> Self {
        Self(#[cfg(feature = "origins")] Some(Writer::At(core::panic::Location::caller())))
    }

    /// Who writes now.
    #[inline]
    pub(crate) fn now() -> Self {
        Self(#[cfg(feature = "origins")] Some(writer()))
    }

    /// Makes this the writer until the result is dropped.
    #[inline]
    pub(crate) fn enter(self) -> Writing {
        Writing(#[cfg(feature = "origins")] self.0.map(enter))
    }

    /// Runs `write` on `style` for an element that the engine adds. What it sets belongs to the
    /// control in the source, and not to the line in the engine.
    pub(crate) fn style(self, style: TypedStyle, write: impl Fn(TypedStyle) -> TypedStyle) -> TypedStyle {
        #[cfg(feature = "origins")]
        if let Some(place) = self.place() {
            return style.write_at(place, write);
        }
        write(style)
    }

    /// The place in the source, when there is one.
    #[cfg(feature = "origins")]
    pub(crate) fn place(self) -> Option<Place> {
        match self.0? {
            Writer::At(place) | Writer::Component(place) => Some(place),
            Writer::Caller | Writer::Style | Writer::Tool => None,
        }
    }
}
