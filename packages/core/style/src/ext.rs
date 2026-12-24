//! Generic, table-agnostic [`TypedStyle`] extension hook ([`StyleExtension`]).
//!
//! Capability modules (such as `nativeview-adaptive-paint` or custom styling modules) attach
//! sparse table metadata onto [`TypedStyle`] through this trait while keeping `packages/core/style`
//! 100% free of module dependencies and preserving 0 heap allocations on plain fixed-color styles.

use std::any::{Any, TypeId};
use std::sync::Arc;

use nativeview_store::{NodeId, RowPatch, TempResources, Transaction};

use crate::mask::overrides::color_channels_from_style_mask;
use crate::TypedStyle;

/// Core color-channel bitmask: background color (`Visual::background`).
pub const STYLE_COLOR_BG: u8 = 1 << 0;
/// Core color-channel bitmask: foreground text color (`Typography::color`).
pub const STYLE_COLOR_TEXT: u8 = 1 << 1;
/// Core color-channel bitmask: border color (`Visual::border_color`).
pub const STYLE_COLOR_BORDER: u8 = 1 << 2;

/// Sparse, table-agnostic style extension stored on [`TypedStyle`].
///
/// # Multi-extension invariant
///
/// Each [`TypedStyle`] may carry 0, 1, or N distinct concrete [`StyleExtension`] types
/// simultaneously (keyed by concrete `TypeId`):
/// - `Empty`: 0 heap allocations, 1-branch empty check.
/// - `One`: 0 extra container allocations (1 `Arc`, 0-alloc `Arc::clone` on [`TypedStyle::clone`]).
/// - `Many`: copy-on-write `Arc<Vec<...>>` (0-alloc `Arc::clone` on [`TypedStyle::clone`]),
///   automatically collapsing back to `One` / `Empty` when pruned.
/// - [`TypedStyle::extension_mut`] with a new concrete type `ExtB` coexists alongside any
///   previously attached `ExtA` without overwriting it.
/// - [`TypedStyle::clear_diff_from`] invokes [`Self::clear_from`] for each concrete extension
///   present in `self` that is absent from `next`.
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

    /// Merges `other` (of matching concrete type, if present) into `self` for the core color
    /// channels overwritten by `overridden_channels` (`STYLE_COLOR_*`). Returning `false` prunes
    /// this extension from the style.
    fn merge_from(
        &mut self,
        other: Option<&dyn StyleExtension>,
        overridden_channels: u8,
    ) -> bool;

    /// Clears state associated with fixed-color overwrites on `channels` (`STYLE_COLOR_*`).
    /// Returning `false` prunes this extension from the style.
    fn clear_color_channels(&mut self, channels: u8) -> bool;

    /// Writes this extension's non-overridden word table channels into `tx` when changed relative
    /// to `prev` (of matching concrete type, if present). Channels present in
    /// `override_color_channels` (`STYLE_COLOR_*`) must not be overwritten.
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

    /// Lowers this extension into table-generic [`RowPatch`] operations for a conditional
    /// `StyleRules` patch (`base` is the matching concrete extension on the base [`TypedStyle`],
    /// if any). Defaults to a no-op for extensions that only live on base rows.
    fn lower_into_patch(
        &self,
        _base: Option<&dyn StyleExtension>,
        _patch: &mut RowPatch,
        _scope: &mut TempResources<'_>,
    ) {
    }
}

/// Thin cloneable, comparable wrapper around `Arc<dyn StyleExtension>`.
///
/// Cloning increments the `Arc` refcount with **0 heap allocations**; mutating a shared extension
/// clones copy-on-write via [`Self::make_mut`].
#[derive(Debug)]
pub(crate) struct StyleExtensionBox(pub(crate) Arc<dyn StyleExtension>);

impl StyleExtensionBox {
    #[inline]
    pub(crate) fn ext_type_id(&self) -> TypeId {
        self.0.as_any().type_id()
    }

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

/// Inline multi-extension storage (`Empty | One | Many`).
///
/// Keeps the 0- and 1-extension cases completely free of container allocations and clones all
/// variants in O(1) with 0 heap allocations (`Arc::clone`). Invariant: `Many` always holds at
/// least 2 entries sorted strictly ascending by concrete `TypeId` (unique keys, O(N) equality,
/// deterministic order-independent apply/clear).
#[derive(Debug, Default)]
pub(crate) enum StyleExtensions {
    #[default]
    Empty,
    One(StyleExtensionBox),
    Many(Arc<Vec<StyleExtensionBox>>),
}

const _: () = assert!(
    std::mem::size_of::<StyleExtensions>() <= 24,
    "StyleExtensions must stay <= 24 B inline"
);

impl Clone for StyleExtensions {
    #[inline]
    fn clone(&self) -> Self {
        match self {
            Self::Empty => Self::Empty,
            Self::One(b) => Self::One(b.clone()),
            Self::Many(v) => Self::Many(Arc::clone(v)),
        }
    }
}

impl PartialEq for StyleExtensions {
    #[inline]
    fn eq(&self, other: &Self) -> bool {
        match (self, other) {
            (Self::Empty, Self::Empty) => true,
            (Self::One(a), Self::One(b)) => a == b,
            (Self::Many(a), Self::Many(b)) => {
                Arc::ptr_eq(a, b)
                    || (a.len() == b.len()
                        && a.iter()
                            .zip(b.iter())
                            .all(|(x, y)| x.ext_type_id() == y.ext_type_id() && x == y))
            }
            _ => false,
        }
    }
}

impl StyleExtensions {
    #[inline]
    pub(crate) const fn is_empty(&self) -> bool {
        matches!(self, Self::Empty)
    }

    #[inline]
    pub(crate) fn len(&self) -> usize {
        match self {
            Self::Empty => 0,
            Self::One(_) => 1,
            Self::Many(v) => v.len(),
        }
    }

    #[inline]
    pub(crate) fn as_slice(&self) -> &[StyleExtensionBox] {
        match self {
            Self::Empty => &[],
            Self::One(b) => core::slice::from_ref(b),
            Self::Many(v) => v.as_slice(),
        }
    }

    #[inline]
    pub(crate) fn find_by_type_id(&self, tid: TypeId) -> Option<&StyleExtensionBox> {
        match self {
            Self::Empty => None,
            Self::One(b) => (b.ext_type_id() == tid).then_some(b),
            Self::Many(v) => v
                .binary_search_by_key(&tid, StyleExtensionBox::ext_type_id)
                .ok()
                .map(|idx| &v[idx]),
        }
    }

    #[inline]
    pub(crate) fn contains_type_id(&self, tid: TypeId) -> bool {
        self.find_by_type_id(tid).is_some()
    }

    #[inline]
    #[expect(
        clippy::disallowed_methods,
        reason = "generic style extension lookup shared by TypedStyle and PendingStylePatch"
    )]
    pub(crate) fn get<T: StyleExtension>(&self) -> Option<&T> {
        self.find_by_type_id(TypeId::of::<T>())?
            .0
            .as_any()
            .downcast_ref::<T>()
    }

    pub(crate) fn get_or_default<T: StyleExtension + Default>(&mut self) -> &mut T {
        let tid = TypeId::of::<T>();
        match &*self {
            Self::Empty => {
                *self = Self::One(StyleExtensionBox(Arc::new(T::default())));
            }
            Self::One(existing) if existing.ext_type_id() != tid => {
                let prev = match core::mem::take(self) {
                    Self::One(b) => b,
                    _ => unreachable!(),
                };
                let next = StyleExtensionBox(Arc::new(T::default()));
                let pair = if prev.ext_type_id() < tid {
                    vec![prev, next]
                } else {
                    vec![next, prev]
                };
                *self = Self::Many(Arc::new(pair));
            }
            Self::One(_) | Self::Many(_) => {}
        }
        match self {
            Self::One(b) => b
                .make_mut()
                .as_any_mut()
                .downcast_mut::<T>()
                .unwrap_or_else(|| unreachable!()),
            Self::Many(arc_v) => {
                let v = Arc::make_mut(arc_v);
                let pos = match v.binary_search_by_key(&tid, StyleExtensionBox::ext_type_id) {
                    Ok(i) => i,
                    Err(i) => {
                        v.insert(i, StyleExtensionBox(Arc::new(T::default())));
                        i
                    }
                };
                v[pos]
                    .make_mut()
                    .as_any_mut()
                    .downcast_mut::<T>()
                    .unwrap_or_else(|| unreachable!())
            }
            Self::Empty => unreachable!(),
        }
    }

    #[inline]
    fn from_vec(mut v: Vec<StyleExtensionBox>) -> Self {
        match v.len() {
            0 => Self::Empty,
            1 => Self::One(v.pop().unwrap_or_else(|| unreachable!())),
            _ => {
                v.sort_unstable_by_key(StyleExtensionBox::ext_type_id);
                Self::Many(Arc::new(v))
            }
        }
    }

    #[inline]
    fn normalize_many(&mut self) {
        let needs_collapse = matches!(self, Self::Many(arc_v) if arc_v.len() <= 1);
        if !needs_collapse {
            return;
        }
        if let Self::Many(arc_v) = core::mem::take(self)
            && arc_v.len() == 1
        {
            let single = match Arc::try_unwrap(arc_v) {
                Ok(mut v) => v.pop().unwrap_or_else(|| unreachable!()),
                Err(arc) => arc[0].clone(),
            };
            *self = Self::One(single);
        }
    }
}

impl TypedStyle {
    /// Returns `true` when at least one [`StyleExtension`] is currently attached.
    #[inline]
    pub fn has_extension(&self) -> bool {
        !self.extension.is_empty()
    }

    /// Number of distinct [`StyleExtension`] entries currently attached.
    #[inline]
    pub fn extension_count(&self) -> usize {
        self.extension.len()
    }

    /// Borrows the attached [`StyleExtension`] of concrete type `T`, if present.
    #[inline]
    pub fn extension<T: StyleExtension>(&self) -> Option<&T> {
        self.extension.get::<T>()
    }

    /// Mutably borrows (or default-inserts) the attached [`StyleExtension`] of concrete type `T`
    /// without disturbing other attached extension types.
    #[inline]
    pub fn extension_mut<T: StyleExtension + Default>(&mut self) -> &mut T {
        self.extension.get_or_default::<T>()
    }

    /// Removes the attached [`StyleExtension`] of concrete type `T`, returning `true` if present.
    pub fn remove_extension<T: StyleExtension>(&mut self) -> bool {
        let tid = TypeId::of::<T>();
        match &mut self.extension {
            StyleExtensions::Empty => false,
            StyleExtensions::One(b) => {
                if b.ext_type_id() == tid {
                    self.extension = StyleExtensions::Empty;
                    true
                } else {
                    false
                }
            }
            StyleExtensions::Many(arc_v) => {
                let Ok(pos) = arc_v.binary_search_by_key(&tid, StyleExtensionBox::ext_type_id)
                else {
                    return false;
                };
                if arc_v.len() == 2 {
                    // Collapse directly to `One` without cloning the `Vec` only to drop it.
                    let remaining = match core::mem::take(&mut self.extension) {
                        StyleExtensions::Many(arc) => match Arc::try_unwrap(arc) {
                            Ok(mut v) => {
                                v.remove(pos);
                                v.pop().unwrap_or_else(|| unreachable!())
                            }
                            Err(arc) => arc[1 - pos].clone(),
                        },
                        _ => unreachable!(),
                    };
                    self.extension = StyleExtensions::One(remaining);
                    return true;
                }
                Arc::make_mut(arc_v).remove(pos);
                true
            }
        }
    }

    pub(crate) fn clear_extension_color_channels(&mut self, channels: u8) {
        if channels == 0 || self.extension.is_empty() {
            return;
        }
        match &mut self.extension {
            StyleExtensions::Empty => {}
            StyleExtensions::One(ext) => {
                if !ext.make_mut().clear_color_channels(channels) {
                    self.extension = StyleExtensions::Empty;
                }
            }
            StyleExtensions::Many(arc_v) => {
                let v = Arc::make_mut(arc_v);
                v.retain_mut(|ext| ext.make_mut().clear_color_channels(channels));
                self.extension.normalize_many();
            }
        }
    }

    pub(crate) fn merge_extension(&mut self, other: &TypedStyle, other_sm: u32) {
        self.extension
            .merge_from(&other.extension, color_channels_from_style_mask(other_sm));
    }
}

impl StyleExtensions {
    /// Merges `other` onto `self` with `channels` (`STYLE_COLOR_*`) marking core color channels
    /// overwritten by the incoming style/patch.
    pub(crate) fn merge_from(&mut self, other: &Self, channels: u8) {
        let self_empty = self.is_empty();
        let other_empty = other.is_empty();
        if self_empty && other_empty {
            return;
        }
        if self_empty {
            *self = other.clone();
            return;
        }
        if other_empty {
            if channels == 0 {
                return;
            }
            match self {
                Self::Empty => {}
                Self::One(dst) => {
                    if !dst.make_mut().merge_from(None, channels) {
                        *self = Self::Empty;
                    }
                }
                Self::Many(arc_v) => {
                    let v = Arc::make_mut(arc_v);
                    v.retain_mut(|dst| dst.make_mut().merge_from(None, channels));
                    self.normalize_many();
                }
            }
            return;
        }
        // Single-slot same-type fast path: zero Vec allocation.
        if let (Self::One(dst), Self::One(src)) = (&mut *self, other)
            && dst.ext_type_id() == src.ext_type_id()
        {
            if !dst.make_mut().merge_from(Some(src.0.as_ref()), channels) {
                *self = Self::Empty;
            }
            return;
        }
        // Multi-extension merge: preserve distinct extension types and merge matching TypeIds.
        let mut merged = match core::mem::take(self) {
            Self::Empty => Vec::new(),
            Self::One(b) => {
                let mut v = Vec::with_capacity(1 + other.len());
                v.push(b);
                v
            }
            Self::Many(arc_v) => match Arc::try_unwrap(arc_v) {
                Ok(v) => v,
                Err(arc) => (*arc).clone(),
            },
        };
        let mut pruned_inline = [const { None::<TypeId> }; 8];
        let mut pruned_len = 0usize;
        let mut pruned_overflow = Vec::new();
        merged.retain_mut(|dst| {
            let tid = dst.ext_type_id();
            let other_match = other.find_by_type_id(tid).map(|b| b.0.as_ref());
            if other_match.is_none() && channels == 0 {
                return true;
            }
            let keep = dst.make_mut().merge_from(other_match, channels);
            if !keep {
                if pruned_len < pruned_inline.len() {
                    pruned_inline[pruned_len] = Some(tid);
                    pruned_len += 1;
                } else {
                    pruned_overflow.push(tid);
                }
            }
            keep
        });
        for src in other.as_slice() {
            let tid = src.ext_type_id();
            let was_pruned = pruned_inline[..pruned_len].contains(&Some(tid))
                || pruned_overflow.contains(&tid);
            if !was_pruned && !merged.iter().any(|dst| dst.ext_type_id() == tid) {
                merged.push(src.clone());
            }
        }
        *self = Self::from_vec(merged);
    }
}
