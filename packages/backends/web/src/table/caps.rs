//! [`WebTableCaps`]: the hooks a [`WebTableSystem`] implements.

use std::ops::BitOr;

#[cfg(doc)]
use super::{WebSystemCommitCtx, WebTableRegistry, WebTableSystem};

/// Capability flags declared by a [`WebTableSystem`] so [`WebTableRegistry`] precomputes `u128`
/// dispatch masks and skips hooks a plugin does not implement.
#[repr(transparent)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct WebTableCaps(u32);

impl WebTableCaps {
    /// No capability hooks enabled.
    pub const NONE: Self = Self(0);
    /// Plugin implements [`WebTableSystem::tag_name`].
    pub const TAG: Self = Self(1 << 0);
    /// Plugin implements [`WebTableSystem::write_inline_css`].
    pub const INLINE_CSS: Self = Self(1 << 1);
    /// Plugin implements [`WebTableSystem::write_ssr_attrs`].
    pub const SSR_ATTRS: Self = Self(1 << 2);
    /// Plugin implements [`WebTableSystem::write_ssr_inner`].
    pub const SSR_INNER: Self = Self(1 << 3);
    /// Plugin implements [`WebTableSystem::resolve_style`].
    pub const STYLE: Self = Self(1 << 4);
    /// Plugin implements [`WebTableSystem::write_structural_css`].
    pub const STRUCTURAL_CSS: Self = Self(1 << 5);
    /// Plugin implements [`WebTableSystem::remove_node`].
    pub const REMOVE_NODE: Self = Self(1 << 6);
    /// Plugin implements [`WebTableSystem::ssr_stream_slot`] / [`WebTableSystem::is_ssr_stream_wrapper`].
    pub const SSR_SLOT: Self = Self(1 << 7);
    /// Plugin implements [`WebTableSystem::write_ssr_text`].
    pub const SSR_TEXT: Self = Self(1 << 8);
    /// Plugin manages a form-value control (`control_value` / `on_hydrated_control`).
    pub const VALUE_CONTROL: Self = Self(1 << 9);
    /// Plugin handles replayed pre-hydration `Submit` events.
    pub const SUBMIT_TARGET: Self = Self(1 << 10);
    /// Plugin attaches a trailing DOM decoration child via [`WebSystemCommitCtx`] (skipped by
    /// child reconciliation and hydration; never emitted in SSR).
    pub const DECORATION: Self = Self(1 << 11);
    /// Plugin manages lazy root DOM listeners via [`WebTableSystem::sync_root_listeners`].
    pub const ROOT_LISTENERS: Self = Self(1 << 12);
    /// Plugin owns focusability / `tabindex` on inner descendants via [`WebTableSystem::owns_tabindex`],
    /// suppressing the core `tabindex` attribute on the outer wrapper element.
    pub const OWN_TABINDEX: Self = Self(1 << 13);
    /// Plugin observes whole live DOM commits through [`WebTableSystem::before_live_commit`]
    /// (DOM still shows the previous frame) and [`WebTableSystem::after_live_commit`] (DOM
    /// reconciled and styled, before the browser paints), e.g. to measure FLIP boxes.
    pub const FRAME_HOOKS: Self = Self(1 << 14);
    /// Plugin supplies class tokens without generating CSS rules.
    pub const CLASS_TOKENS: Self = Self(1 << 15);
    /// Plugin implements [`WebTableSystem::write_patch_css`].
    pub const PATCH_CSS: Self = Self(1 << 16);
    /// The stylesheet hooks depend only on this plugin's own row, core style rows, their
    /// resources, scope and naming. Patch hooks must depend only on the supplied patch and
    /// resources. Class tokens are keyed by their actual text. All hooks must be pure.
    /// Leave unset for node IDs, mutable plugin state or other dependencies.
    pub const STYLE_BY_ROW: Self = Self(1 << 17);
    /// General rendering hooks. Controls, listeners, decorations and frame hooks are opt-in.
    pub const ALL: Self = Self(0x01FF).union(Self::CLASS_TOKENS);

    /// Returns the bitwise union of `self` and `other`.
    #[inline(always)]
    pub const fn union(self, other: Self) -> Self { Self(self.0 | other.0) }

    /// Returns `true` when all capability flags in `other` are set on `self`.
    #[inline(always)]
    pub const fn contains(self, other: Self) -> bool { (self.0 & other.0) == other.0 }
}

impl BitOr for WebTableCaps {
    type Output = Self;
    #[inline(always)]
    fn bitor(self, rhs: Self) -> Self { self.union(rhs) }
}
