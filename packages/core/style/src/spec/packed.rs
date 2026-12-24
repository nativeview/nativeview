//! Pre-baked [`PackedStyle`] pairing a resolved [`TypedStyle`] with flat [`RowPatch`] words
//! lowered through the single shared [`StylePayload`] pipeline for O(1) static application and
//! `Arc::ptr_eq` diff skipping.

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;

use nativeview_store::{FlatResource, NodeId, RowPatch, RowPatchView, Transaction};

use crate::payload::StylePayload;
use crate::{StyleOverrideMask, TypedStyle};

static NEXT_PACKED_STYLE_ID: AtomicU64 = AtomicU64::new(1);

#[inline]
fn next_packed_style_id() -> u64 {
    NEXT_PACKED_STYLE_ID.fetch_add(1, Ordering::Relaxed)
}

/// Resolved [`TypedStyle`] paired with a pre-baked flat [`RowPatch`] for O(1) static application
/// and `Arc::ptr_eq` diff skipping.
#[derive(Debug, Clone)]
pub struct PackedStyle {
    id: u64,
    style: TypedStyle,
    patch: RowPatch,
    patch_words: Box<[u32]>,
    is_pure_patch: bool,
    has_semantic_colors: bool,
}

impl PartialEq for PackedStyle {
    #[inline]
    fn eq(&self, other: &Self) -> bool {
        self.style == other.style
            && self.patch == other.patch
            && self.patch_words == other.patch_words
            && self.is_pure_patch == other.is_pure_patch
            && self.has_semantic_colors == other.has_semantic_colors
    }
}

impl PackedStyle {
    /// Bakes `style` into a [`PackedStyle`] via the unified [`StylePayload`] lowering pipeline.
    pub fn from_style(style: TypedStyle) -> Self {
        let payload = StylePayload::from_typed_style(&style);
        let mut words = Vec::new();
        let encoded = payload.patch.write_words(&mut words);
        let is_pure = payload.is_pure_patch && encoded;
        let patch_words = if encoded {
            words.into_boxed_slice()
        } else {
            Box::new([0])
        };
        Self {
            id: next_packed_style_id(),
            style,
            patch: payload.patch,
            patch_words,
            is_pure_patch: is_pure,
            has_semantic_colors: payload.has_semantic_colors,
        }
    }

    /// Process-unique monotonic identifier for ABA-safe [`crate::ThemeStyleCache`] keying.
    #[inline(always)]
    pub const fn cache_id(&self) -> u64 {
        self.id
    }

    /// Convenience constructor wrapping [`Self::from_style`] in an [`Arc`].
    #[inline]
    pub fn new_arc(style: TypedStyle) -> Arc<Self> {
        Arc::new(Self::from_style(style))
    }

    /// Borrows the underlying resolved [`TypedStyle`].
    #[inline]
    pub fn style(&self) -> &TypedStyle {
        &self.style
    }

    /// Borrows the pre-baked scalar/semantic [`RowPatch`].
    #[inline]
    pub fn row_patch(&self) -> &RowPatch {
        &self.patch
    }

    /// Borrows a zero-copy [`RowPatchView`] over the pre-encoded flat `u32` words.
    #[inline]
    pub fn patch_view(&self) -> RowPatchView<'_> {
        RowPatchView::from_validated_words(&self.patch_words)
    }

    /// Returns `true` when every property in this style is captured by [`Self::patch_view`]
    /// (allowing single-call `tx.apply_row_patch` with zero resource/string/rule passes).
    #[inline]
    pub const fn is_pure_patch(&self) -> bool {
        self.is_pure_patch
    }

    /// Returns `true` when this style's pre-baked patch encodes live semantic color ops.
    #[inline]
    pub const fn has_semantic_colors(&self) -> bool {
        self.has_semantic_colors
    }

    #[inline]
    fn can_use_fast_patch(&self, tx: &Transaction<'_>, node: NodeId) -> bool {
        self.is_pure_patch
            && (!self.has_semantic_colors || tx.store().resolve_node_palette(node).is_some())
    }

    /// Applies this packed style to `node` using the fast pre-baked [`RowPatchView`] path when
    /// possible, or full [`TypedStyle::apply_to_tx`] when resources/rules/extensions are present
    /// or no store palette is registered yet for fallback semantic colors.
    #[inline]
    pub fn apply_to_tx(&self, tx: &mut Transaction<'_>, node: NodeId) {
        if self.can_use_fast_patch(tx, node) {
            if !self.patch_view().is_empty() {
                #[cfg(feature = "origins")]
                let _style = self.style.shown_on(tx, node);
                tx.apply_row_patch(node, self.patch_view());
            }
        } else {
            self.style.apply_to_tx(tx, node);
        }
    }

    /// Applies `self` with diff-clearing against `prev` and `StyleOverrideMask` masking, using the
    /// pre-baked [`RowPatchView`] fast path when `prev` and `overrides` are absent and
    /// `self.is_pure_patch()`.
    #[inline]
    pub fn apply_to_tx_with_prev(
        &self,
        prev: Option<&Self>,
        tx: &mut Transaction<'_>,
        node: NodeId,
        overrides: Option<&StyleOverrideMask>,
    ) {
        self.apply_to_tx_with_prev_and_overrides(prev, None, tx, node, overrides);
    }

    /// Full diff-apply contract honoring both `prev` and `prev_overrides` so newly unmasked
    /// scalar/resource/extension fields are rewritten cleanly.
    #[inline]
    pub fn apply_to_tx_with_prev_and_overrides(
        &self,
        prev: Option<&Self>,
        prev_overrides: Option<&StyleOverrideMask>,
        tx: &mut Transaction<'_>,
        node: NodeId,
        overrides: Option<&StyleOverrideMask>,
    ) {
        if prev.is_none()
            && prev_overrides.is_none()
            && overrides.is_none()
            && self.can_use_fast_patch(tx, node)
        {
            if !self.patch_view().is_empty() {
                #[cfg(feature = "origins")]
                let _style = self.style.shown_on(tx, node);
                tx.apply_row_patch(node, self.patch_view());
            }
            return;
        }
        if let Some(p) = prev {
            p.style
                .clear_diff_from(Some(&self.style), tx, node, overrides);
        }
        self.style.apply_to_tx_with_prev_and_overrides(
            prev.map(|p| &p.style),
            prev_overrides,
            tx,
            node,
            overrides,
        );
    }

    /// Applies `next` with O(1) [`Arc::ptr_eq`] no-op skip when `prev` points to the exact same
    /// [`PackedStyle`] (zero diff work, zero allocations).
    ///
    /// Returns `true` if the style was applied, or `false` if skipped via `Arc::ptr_eq`.
    #[inline]
    pub fn apply_arc_with_prev(
        next: &Arc<Self>,
        prev: Option<&Arc<Self>>,
        tx: &mut Transaction<'_>,
        node: NodeId,
        overrides: Option<&StyleOverrideMask>,
    ) -> bool {
        Self::apply_arc_with_prev_and_overrides(next, prev, overrides, tx, node, overrides)
    }

    /// Full `Arc`-backed diff-apply honoring both `prev_overrides` and `overrides`: skips in O(1)
    /// via `Arc::ptr_eq` only when `prev_overrides == overrides`.
    #[inline]
    pub fn apply_arc_with_prev_and_overrides(
        next: &Arc<Self>,
        prev: Option<&Arc<Self>>,
        prev_overrides: Option<&StyleOverrideMask>,
        tx: &mut Transaction<'_>,
        node: NodeId,
        overrides: Option<&StyleOverrideMask>,
    ) -> bool {
        let same_overrides = match (prev_overrides, overrides) {
            (None, None) => true,
            (Some(a), Some(b)) => a == b,
            _ => false,
        };
        if same_overrides
            && let Some(p) = prev
            && Arc::ptr_eq(p, next)
        {
            return false;
        }
        next.apply_to_tx_with_prev_and_overrides(
            prev.map(|p| p.as_ref()),
            prev_overrides,
            tx,
            node,
            overrides,
        );
        true
    }
}

impl From<TypedStyle> for PackedStyle {
    #[inline]
    fn from(style: TypedStyle) -> Self {
        Self::from_style(style)
    }
}

pub(super) fn empty_packed_arc() -> Arc<PackedStyle> {
    static EMPTY: std::sync::LazyLock<Arc<PackedStyle>> =
        std::sync::LazyLock::new(|| PackedStyle::new_arc(TypedStyle::new()));
    Arc::clone(&EMPTY)
}
