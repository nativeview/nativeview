//! Fast-lane reactive & static element-anchoring builders (`anchor_name`, `anchor_scope_all`,
//! `anchor_target`, `anchor_fill`, `anchor_placement`, `anchor_offset`, `anchor_flip`,
//! `anchor_shift`) shared across [`Node`], [`LeafNode`], and [`TextView`].

use nativeview_style::{OVERRIDE_ANCHOR_DECL, OVERRIDE_ANCHOR_POS};
use nativeview_tables::tables::{AnchorFlags, AnchorPlacement, AnchorSizeMatch, Responsive};

use crate::prop::{IntoOptTextProp, IntoProp};

use super::fast_lanes::{FastOptTextMod, FastScalarMod};
use super::{LeafNode, Node, TextView};

macro_rules! impl_anchor_builders {
    ($ty:ident) => {
        impl $ty {
            /// Declares a reactive or static CSS `anchor-name` (`None` / `""` clears it).
            #[inline]
            pub fn anchor_name<M>(mut self, name: impl IntoOptTextProp<M>) -> Self {
                self.core.override_mask.extra |= OVERRIDE_ANCHOR_DECL;
                self.core
                    .modifiers
                    .push(FastOptTextMod(name.into_opt_text_prop(), |tx, n, v| {
                        if v.is_some() || tx.store().has::<Responsive>(n) {
                            tx.edit::<Responsive>(n).anchor_name(v.unwrap_or(""));
                        }
                    }));
                self
            }

            /// Targets a reactive or static named anchor (`position-anchor`; `None` / `""` clears it).
            #[inline]
            pub fn anchor_target<M>(mut self, name: impl IntoOptTextProp<M>) -> Self {
                self.core.override_mask.extra |= OVERRIDE_ANCHOR_POS;
                self.core
                    .modifiers
                    .push(FastOptTextMod(name.into_opt_text_prop(), |tx, n, v| {
                        if v.is_some() || tx.store().has::<Responsive>(n) {
                            tx.edit::<Responsive>(n).anchor_target(v.unwrap_or(""));
                        }
                    }));
                self
            }

            /// Establishes a subtree `anchor-scope: all` boundary so descendants resolve local
            /// anchor names without colliding across repeated rows/cards.
            #[inline]
            pub fn anchor_scope_all(self) -> Self {
                self.anchor_scope(true)
            }

            /// Controls reactive or static `anchor-scope: all` on this node.
            #[inline]
            pub fn anchor_scope<M>(mut self, all: impl IntoProp<bool, M>) -> Self {
                self.core.override_mask.extra |= OVERRIDE_ANCHOR_DECL;
                self.core
                    .modifiers
                    .push(FastScalarMod(all.into_prop(), |tx, n, enabled| {
                        let mut flags = tx
                            .store()
                            .try_row::<Responsive>(n)
                            .map_or(AnchorFlags::EMPTY, |r| r.anchor_flags());
                        flags.set(AnchorFlags::SCOPE_ALL, enabled);
                        tx.edit::<Responsive>(n).anchor_flags(flags);
                    }));
                self
            }

            /// Sets how this anchored node matches its target anchor's dimensions (`anchor-size()` / `anchor-fill`).
            #[inline]
            pub fn anchor_fill<M>(mut self, mode: impl IntoProp<AnchorSizeMatch, M>) -> Self {
                self.core.override_mask.extra |= OVERRIDE_ANCHOR_POS;
                self.core
                    .modifiers
                    .push(FastScalarMod(mode.into_prop(), |tx, n, m| {
                        tx.edit::<Responsive>(n).anchor_size_match(m);
                    }));
                self
            }

            /// Sets the placement area relative to the target anchor (`Inset` or adjacent side/alignment).
            #[inline]
            pub fn anchor_placement<M>(
                mut self,
                placement: impl IntoProp<AnchorPlacement, M>,
            ) -> Self {
                self.core.override_mask.extra |= OVERRIDE_ANCHOR_POS;
                self.core
                    .modifiers
                    .push(FastScalarMod(placement.into_prop(), |tx, n, p| {
                        tx.edit::<Responsive>(n).anchor_placement(p);
                    }));
                self
            }

            /// Sets the main-axis gap in logical points for adjacent in-tree anchor placements.
            #[inline]
            pub fn anchor_offset<M>(mut self, offset_px: impl IntoProp<f32, M>) -> Self {
                self.core.override_mask.extra |= OVERRIDE_ANCHOR_POS;
                self.core
                    .modifiers
                    .push(FastScalarMod(offset_px.into_prop(), |tx, n, px| {
                        let clean = if px.is_finite() { px } else { 0.0 };
                        tx.edit::<Responsive>(n).anchor_offset_px(clean);
                    }));
                self
            }

            /// Enables or disables reactive collision flipping (`position-try-fallbacks`) on an
            /// adjacent in-tree anchored node.
            #[inline]
            pub fn anchor_flip<M>(mut self, flip: impl IntoProp<bool, M>) -> Self {
                self.core.override_mask.extra |= OVERRIDE_ANCHOR_POS;
                self.core
                    .modifiers
                    .push(FastScalarMod(flip.into_prop(), |tx, n, enabled| {
                        let mut flags = tx
                            .store()
                            .try_row::<Responsive>(n)
                            .map_or(AnchorFlags::EMPTY, |r| r.anchor_flags());
                        flags.set(AnchorFlags::FLIP, enabled);
                        tx.edit::<Responsive>(n).anchor_flags(flags);
                    }));
                self
            }

            /// Enables or disables reactive viewport-clamping shift on an adjacent in-tree anchored node.
            #[inline]
            pub fn anchor_shift<M>(mut self, shift: impl IntoProp<bool, M>) -> Self {
                self.core.override_mask.extra |= OVERRIDE_ANCHOR_POS;
                self.core
                    .modifiers
                    .push(FastScalarMod(shift.into_prop(), |tx, n, enabled| {
                        let mut flags = tx
                            .store()
                            .try_row::<Responsive>(n)
                            .map_or(AnchorFlags::EMPTY, |r| r.anchor_flags());
                        flags.set(AnchorFlags::SHIFT, enabled);
                        tx.edit::<Responsive>(n).anchor_flags(flags);
                    }));
                self
            }
        }
    };
}

impl_anchor_builders!(Node);
impl_anchor_builders!(LeafNode);
impl_anchor_builders!(TextView);
