//! Generic, table-agnostic [`TypedStyle`] extension hook ([`StyleExtension`]).
//!
//! Capability modules (such as `nativeview-adaptive-paint`) attach sparse table metadata onto
//! [`TypedStyle`] through this trait while keeping `packages/core/style` 100% free of module
//! dependencies and preserving 0 heap allocations on plain fixed-color styles.

use std::any::Any;
use std::sync::Arc;

use nativeview_store::{NodeId, Transaction};

use crate::override_mask::color_channels_from_style_mask;
use crate::TypedStyle;

/// Core color-channel bitmask: background color (`Visual::background`).
pub const STYLE_COLOR_BG: u8 = 1 << 0;
/// Core color-channel bitmask: foreground text color (`Typography::color`).
pub const STYLE_COLOR_TEXT: u8 = 1 << 1;
/// Core color-channel bitmask: border color (`Visual::border_color`).
pub const STYLE_COLOR_BORDER: u8 = 1 << 2;

/// Sparse, table-agnostic style extension stored inside `Option<StyleExtensionBox>` on
/// [`TypedStyle`].
///
/// # Single-extension slot invariant
///
/// Each [`TypedStyle`] holds at most **one** concrete [`StyleExtension`] at a time inside its
/// `Option<StyleExtensionBox>` slot (keeping plain styles at 1 pointer / 0 heap allocations):
/// - Calling [`TypedStyle::extension_mut`] with a different concrete type `ExtB` replaces any
///   previously attached `ExtA`.
/// - [`TypedStyle::clear_diff_from`] invokes [`Self::clear_from`] whenever `next` drops the
///   extension (`None`) **or** switches to a different concrete `TypeId`, so the previous
///   extension's sparse table(s) never leak on the node.
///
/// # Override-channel invariant
///
/// Both [`Self::apply_to_tx`] and [`Self::clear_from`] receive `override_color_channels`
/// (`STYLE_COLOR_*`) from the node's [`crate::StyleOverrideMask`]. Extensions must leave every
/// overridden channel untouched on the node so reactive style updates/clears never clobber
/// standalone fast-lane modifiers (e.g. `.bg(...)` or `.bg_adaptive(...)`).
pub trait StyleExtension: Any + core::fmt::Debug + Send + Sync {
    /// Clones the concrete extension into a freshly allocated `Arc<dyn StyleExtension>`
    /// (invoked only on copy-on-write mutation when shared; [`TypedStyle::clone`] performs
    /// zero heap allocations via `Arc::clone`).
    fn clone_arc(&self) -> Arc<dyn StyleExtension>;

    /// Structural equality against another boxed extension.
    fn eq_ext(&self, other: &dyn StyleExtension) -> bool;

    /// Type-erased read access for concrete extension helpers.
    fn as_any(&self) -> &dyn Any;

    /// Type-erased mutable access for concrete extension helpers.
    fn as_any_mut(&mut self) -> &mut dyn Any;

    /// Merges `other` into `self` for the core color channels overwritten by `overridden_channels`
    /// (`STYLE_COLOR_*`). Returning `false` prunes the extension back to `None`.
    fn merge_from(
        &mut self,
        other: Option<&dyn StyleExtension>,
        overridden_channels: u8,
    ) -> bool;

    /// Clears state associated with fixed-color overwrites on `channels` (`STYLE_COLOR_*`).
    /// Returning `false` prunes the extension back to `None`.
    fn clear_color_channels(&mut self, channels: u8) -> bool;

    /// Writes this extension's non-overridden word table channels into `tx` when changed relative
    /// to `prev`. Channels present in `override_color_channels` (`STYLE_COLOR_*`) must not be
    /// overwritten.
    fn apply_to_tx(
        &self,
        prev: Option<&dyn StyleExtension>,
        tx: &mut Transaction<'_>,
        node: NodeId,
        override_color_channels: u8,
    );

    /// Detaches or clears this extension's non-overridden word table channels when dropped from
    /// [`TypedStyle`]. Channels present in `override_color_channels` (`STYLE_COLOR_*`) must stay
    /// intact on the node.
    fn clear_from(&self, tx: &mut Transaction<'_>, node: NodeId, override_color_channels: u8);
}

/// Thin cloneable, comparable wrapper around `Arc<dyn StyleExtension>`.
///
/// Cloning a [`TypedStyle`] carrying a [`StyleExtension`] increments the `Arc` refcount with
/// **0 heap allocations**; mutating a shared extension clones copy-on-write via [`Self::make_mut`].
#[derive(Debug)]
pub(crate) struct StyleExtensionBox(pub(crate) Arc<dyn StyleExtension>);

impl StyleExtensionBox {
    #[inline]
    pub(crate) fn make_mut(&mut self) -> &mut dyn StyleExtension {
        if Arc::strong_count(&self.0) > 1 || Arc::weak_count(&self.0) > 0 {
            self.0 = self.0.clone_arc();
        }
        Arc::get_mut(&mut self.0).unwrap_or_else(|| unreachable!())
    }
}

impl Clone for StyleExtensionBox {
    #[inline]
    fn clone(&self) -> Self {
        Self(Arc::clone(&self.0))
    }
}

impl PartialEq for StyleExtensionBox {
    #[inline]
    fn eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.0, &other.0) || self.0.eq_ext(other.0.as_ref())
    }
}

impl TypedStyle {
    /// Returns `true` when any [`StyleExtension`] is currently attached.
    #[inline]
    pub fn has_extension(&self) -> bool {
        self.extension.is_some()
    }

    /// Borrows the attached [`StyleExtension`] if it has concrete type `T`.
    #[inline]
    #[expect(
        clippy::disallowed_methods,
        reason = "generic TypedStyle extension accessor: runs only when a style carries an opt-in module extension"
    )]
    pub fn extension<T: StyleExtension>(&self) -> Option<&T> {
        self.extension.as_ref()?.0.as_any().downcast_ref::<T>()
    }

    /// Mutably borrows (or default-inserts) the attached [`StyleExtension`] of concrete type `T`.
    #[inline]
    #[expect(
        clippy::disallowed_methods,
        reason = "generic TypedStyle extension mutator: runs only when a caller opts into a module style extension"
    )]
    pub fn extension_mut<T: StyleExtension + Default>(&mut self) -> &mut T {
        let needs_insert = self
            .extension
            .as_ref()
            .is_none_or(|b| b.0.as_any().downcast_ref::<T>().is_none());
        if needs_insert {
            self.extension = Some(StyleExtensionBox(Arc::new(T::default())));
        }
        self.extension
            .as_mut()
            .and_then(|b| b.make_mut().as_any_mut().downcast_mut::<T>())
            .unwrap_or_else(|| unreachable!())
    }

    #[inline]
    pub(crate) fn clear_extension_color_channels(&mut self, channels: u8) {
        if let Some(ref mut ext) = self.extension
            && !ext.make_mut().clear_color_channels(channels)
        {
            self.extension = None;
        }
    }

    #[inline]
    pub(crate) fn merge_extension(&mut self, other: &TypedStyle, other_sm: u16) {
        if self.extension.is_none() && other.extension.is_none() {
            return;
        }
        let channels = color_channels_from_style_mask(other_sm);
        match (&mut self.extension, &other.extension) {
            (Some(dst), Some(src)) => {
                if !dst.make_mut().merge_from(Some(src.0.as_ref()), channels) {
                    self.extension = None;
                }
            }
            (Some(dst), None) => {
                if !dst.make_mut().merge_from(None, channels) {
                    self.extension = None;
                }
            }
            (None, Some(src)) => {
                self.extension = Some(src.clone());
            }
            (None, None) => {}
        }
    }
}
