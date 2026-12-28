//! `Responsive` sparse table (`nv.responsive`): `@media` visibility gate, responsive `@media` /
//! `@container` rule patches, `container-name`, and general in-tree element anchoring
//! (`anchor_name`, `anchor_target`, `anchor_scope`, `anchor-fill`).

use nativeview_store::{NvTable, Res, Str};

use super::overlay::{AnchorFlags, AnchorPlacement, AnchorSizeMatch};
use super::resources::{NodeSelectors, StyleRules};

/// `@media` visibility gate, unified [`StyleRules`] (`@media`, `@container`, pseudo-state, group,
/// peer, `data-*`, `:has()`, structural), sparse [`NodeSelectors`], `container-name`, and general
/// in-tree element anchoring (`anchor_name`, `anchor_target`, `anchor_scope`, `anchor-fill`).
#[derive(NvTable)]
#[nv_table(name = "nv.responsive", storage = "sparse", flags = "publish")]
pub struct Responsive {
    /// `MediaQuery` bytes 0..4 (`min_width_px | max_width_px << 16`); `0` = unconstrained.
    #[effect(layout, paint)]
    #[witness(crate::usage::SHOW_ON)]
    pub show_on_widths: u32,
    /// `MediaQuery` bytes 4..8 (`flags | color_scheme << 8 | pointer << 16 | extra_flags << 24`).
    #[effect(layout, paint)]
    #[witness(crate::usage::SHOW_ON)]
    pub show_on_env: u32,
    /// Unified conditional style rules (`@media`, `@container`, pseudo-states, `group`, `peer`,
    /// `data-*`, `:has()`, and structural predicates).
    #[effect(layout, paint, composite)]
    #[witness(crate::usage::STYLE_RULES)]
    pub style_rules: Res<StyleRules>,
    /// Sparse per-node selector metadata (`group/<name>`, `peer/<name>`, custom `data-*` attrs).
    #[effect(layout, paint)]
    #[witness(crate::usage::SELECTOR_META)]
    pub selector_meta: Res<NodeSelectors>,
    /// CSS `container-name` (`<custom-ident>` validated by `is_valid_container_name`; empty = unnamed).
    #[effect(layout, paint)]
    pub container_name: Str,
    /// Local or global anchor name declared by this element (`anchor-name`; empty = not an anchor).
    #[effect(layout, paint)]
    #[witness(crate::usage::ANCHOR)]
    pub anchor_name: Str,
    /// Target anchor name for an in-tree positioned element (`position-anchor`; empty = unanchored).
    #[effect(layout, paint)]
    #[witness(crate::usage::ANCHOR)]
    pub anchor_target: Str,
    /// Main-axis gap in logical pixels for adjacent in-tree anchor placements (default `0.0`).
    #[effect(layout, paint)]
    #[witness(crate::usage::ANCHOR)]
    pub anchor_offset_px: f32,
    /// Placement area relative to the target anchor (`Inset` = align directly over anchor box).
    #[effect(layout, paint)]
    #[witness(crate::usage::ANCHOR)]
    pub anchor_placement: AnchorPlacement,
    /// Anchor dimension matching mode (`None`, `Width`, `Height`, or `Both` for `anchor-fill`).
    #[effect(layout, paint)]
    #[witness(crate::usage::ANCHOR)]
    pub anchor_size_match: AnchorSizeMatch,
    /// Subtree anchor scoping (`SCOPE_ALL`) and collision flags (`FLIP`, `SHIFT`).
    #[effect(layout, paint)]
    #[witness(crate::usage::ANCHOR)]
    pub anchor_flags: AnchorFlags,
}

const _: () = {
    assert!(Responsive::DESC.defaults.len() == 12);
};

impl Responsive {
    /// Packs a [`crate::media::MediaQuery`] into `(show_on_widths, show_on_env)` words.
    #[inline]
    pub const fn pack_media_query(q: crate::media::MediaQuery) -> (u32, u32) {
        let widths = (q.min_width_px as u32) | ((q.max_width_px as u32) << 16);
        let env = (q.flags as u32)
            | ((q.color_scheme as u32) << 8)
            | ((q.pointer as u32) << 16)
            | ((q.extra_flags.raw() as u32) << 24);
        (widths, env)
    }

    /// Unpacks `(show_on_widths, show_on_env)` back into a [`crate::media::MediaQuery`], returning
    /// `None` when no constraints are active.
    #[inline]
    pub const fn unpack_media_query(widths: u32, env: u32) -> Option<crate::media::MediaQuery> {
        let q = crate::media::MediaQuery {
            min_width_px: (widths & 0xFFFF) as u16,
            max_width_px: ((widths >> 16) & 0xFFFF) as u16,
            flags: (env & 0xFF) as u8,
            color_scheme: ((env >> 8) & 0xFF) as u8,
            pointer: ((env >> 16) & 0xFF) as u8,
            extra_flags: crate::media::MediaExtraFlags(((env >> 24) & 0xFF) as u8),
        };
        if q.flags == 0 && q.color_scheme == 0 && q.pointer == 0 && q.extra_flags.raw() == 0 {
            None
        } else {
            Some(q)
        }
    }
}

impl ResponsiveRef<'_> {
    /// Decodes the packed `show_on` visibility [`crate::media::MediaQuery`], if any.
    #[inline]
    pub fn show_on(&self) -> Option<crate::media::MediaQuery> {
        Responsive::unpack_media_query(self.show_on_widths(), self.show_on_env())
    }

    /// Returns `true` when this row carries `show_on` or any [`StyleRules`].
    #[inline]
    pub fn has_responsive_rules(&self) -> bool {
        self.show_on_widths() != 0
            || self.show_on_env() != 0
            || !self.style_rules().is_none()
    }

    /// Returns `true` when this row attaches a non-empty [`StyleRules`] resource.
    #[inline]
    pub fn has_style_rules(&self) -> bool {
        !self.style_rules().is_none()
    }

    /// Returns `true` when this row attaches a non-empty [`NodeSelectors`] resource.
    #[inline]
    pub fn has_selector_meta(&self) -> bool {
        !self.selector_meta().is_none()
    }

    /// Returns `true` when this row declares a non-empty `anchor_name`.
    #[inline]
    pub fn has_anchor_name(&self) -> bool {
        !self.anchor_name().is_empty()
    }

    /// Returns `true` when this row targets a non-empty `anchor_target`.
    #[inline]
    pub fn has_anchor_target(&self) -> bool {
        !self.anchor_target().is_empty()
    }

    /// Returns `true` when this node establishes an `anchor-scope: all` subtree boundary.
    #[inline]
    pub fn is_anchor_scope_all(&self) -> bool {
        self.anchor_flags().contains(AnchorFlags::SCOPE_ALL)
    }
}
