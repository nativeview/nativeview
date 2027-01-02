//! [`WebTableCaps`]: the hooks a [`WebTableSystem`] implements.

use std::ops::BitOr;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Mutex;

use nativeview_store::{NodeId, NodeStore, TableSlot};
use nativeview_tables::tables::Visual;

#[cfg(doc)]
use super::{WebSystemCommitCtx, WebTableRegistry, WebTableSystem};

pub(crate) type BackdropProbeFn = fn(&NodeStore, NodeId) -> bool;
static BACKDROP_PROBE_LO: AtomicU64 = AtomicU64::new(0);
static BACKDROP_PROBE_HI: AtomicU64 = AtomicU64::new(0);
static BACKDROP_PROBES: Mutex<Vec<(TableSlot, BackdropProbeFn)>> = Mutex::new(Vec::new());

pub(crate) fn register_backdrop_probe(slot: TableSlot, probe: BackdropProbeFn) {
    let mut probes = BACKDROP_PROBES.lock().unwrap_or_else(|e| e.into_inner());
    match probes.iter_mut().find(|(s, _)| *s == slot) {
        Some(entry) => entry.1 = probe,
        None => probes.push((slot, probe)),
    }
    let bit = slot.bit();
    BACKDROP_PROBE_LO.fetch_or(bit as u64, Ordering::Release);
    BACKDROP_PROBE_HI.fetch_or((bit >> 64) as u64, Ordering::Release);
}

/// Returns `true` when any [`WebTableSystem`] has registered a backdrop-filter probe.
#[inline]
pub fn has_registered_backdrop_probes() -> bool {
    (BACKDROP_PROBE_LO.load(Ordering::Acquire) | BACKDROP_PROBE_HI.load(Ordering::Acquire)) != 0
}

/// Returns `true` when `node` paints a CSS `backdrop-filter` via core `Visual::backdrop_filter`
/// or any registered [`WebTableSystem::backdrop_filter_probe`] plugin (zero locks on fast path).
pub fn node_has_backdrop_filter(store: &NodeStore, node: NodeId) -> bool {
    if nativeview_tables::usage::filter_used()
        && store.try_row::<Visual>(node).is_some_and(|v| !v.backdrop_filter().is_none())
    {
        return true;
    }
    let mask = u128::from(BACKDROP_PROBE_LO.load(Ordering::Acquire))
        | (u128::from(BACKDROP_PROBE_HI.load(Ordering::Acquire)) << 64);
    let active = store.node_tables(node).raw() & mask;
    if active == 0 {
        return false;
    }
    let probes = BACKDROP_PROBES.lock().unwrap_or_else(|e| e.into_inner());
    probes.iter().any(|&(slot, probe)| (active & slot.bit()) != 0 && probe(store, node))
}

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
    /// Plugin emits stylesheet rules for compositor properties (`transform` / `opacity`) on
    /// matching nodes ([`WebTableSystem::uses_stylesheet_compositor`]), so base compositor
    /// properties stay in `@layer nv-s` instead of inline `style="..."` and bypass the inline
    /// `COMPOSITE` fast lane.
    pub const STYLESHEET_COMPOSITOR: Self = Self(1 << 18);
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
