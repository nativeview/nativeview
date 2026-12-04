//! Generic, table-agnostic [`TypedStyle`] extension hook (`StyleExtension`).
//!
//! Capability modules (such as `nativeview-adaptive-paint`) attach sparse table metadata onto
//! [`TypedStyle`] through this trait while keeping `packages/core/dioxus` 100% free of module
//! dependencies and preserving 0 heap allocations on plain fixed-color styles.

use std::any::Any;

use nativeview_store::{NodeId, Transaction};

use super::merge::{S_BG, S_BORDER_COLOR, S_TEXT_COLOR};
use super::TypedStyle;

/// Core color-channel bitmask: background color (`Visual::background`).
pub const STYLE_COLOR_BG: u8 = 1 << 0;
/// Core color-channel bitmask: foreground text color (`Typography::color`).
pub const STYLE_COLOR_TEXT: u8 = 1 << 1;
/// Core color-channel bitmask: border color (`Visual::border_color`).
pub const STYLE_COLOR_BORDER: u8 = 1 << 2;

/// Maps `TypedStyle::style_mask` color bits to `STYLE_COLOR_*` bits.
#[inline]
pub(super) const fn style_mask_to_color_channels(sm: u16) -> u8 {
    let mut ch = 0u8;
    if sm & S_BG != 0 {
        ch |= STYLE_COLOR_BG;
    }
    if sm & S_TEXT_COLOR != 0 {
        ch |= STYLE_COLOR_TEXT;
    }
    if sm & S_BORDER_COLOR != 0 {
        ch |= STYLE_COLOR_BORDER;
    }
    ch
}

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
pub trait StyleExtension: Any + core::fmt::Debug {
    /// Clones the concrete extension into a new boxed trait object.
    fn clone_box(&self) -> Box<dyn StyleExtension>;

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

    /// Writes this extension's word table(s) into `tx` when changed relative to `prev`.
    fn apply_to_tx(
        &self,
        prev: Option<&dyn StyleExtension>,
        tx: &mut Transaction<'_>,
        node: NodeId,
    );

    /// Detaches or clears this extension's word table(s) when dropped from [`TypedStyle`].
    fn clear_from(&self, tx: &mut Transaction<'_>, node: NodeId);
}

/// Thin cloneable, comparable wrapper around `Box<dyn StyleExtension>`.
#[derive(Debug)]
pub(crate) struct StyleExtensionBox(pub(crate) Box<dyn StyleExtension>);

impl Clone for StyleExtensionBox {
    #[inline]
    fn clone(&self) -> Self {
        Self(self.0.clone_box())
    }
}

impl PartialEq for StyleExtensionBox {
    #[inline]
    fn eq(&self, other: &Self) -> bool {
        self.0.eq_ext(other.0.as_ref())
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
            self.extension = Some(StyleExtensionBox(Box::new(T::default())));
        }
        self.extension
            .as_mut()
            .and_then(|b| b.0.as_any_mut().downcast_mut::<T>())
            .unwrap_or_else(|| unreachable!())
    }

    #[inline]
    pub(super) fn clear_extension_color_channels(&mut self, channels: u8) {
        if let Some(ref mut ext) = self.extension
            && !ext.0.clear_color_channels(channels)
        {
            self.extension = None;
        }
    }

    #[inline]
    pub(super) fn merge_extension(&mut self, other: &TypedStyle, other_sm: u16) {
        if self.extension.is_none() && other.extension.is_none() {
            return;
        }
        let channels = style_mask_to_color_channels(other_sm);
        match (&mut self.extension, &other.extension) {
            (Some(dst), Some(src)) => {
                if !dst.0.merge_from(Some(src.0.as_ref()), channels) {
                    self.extension = None;
                }
            }
            (Some(dst), None) => {
                if !dst.0.merge_from(None, channels) {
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
