//! [`WebTableSystem`] plugin trait and the ordered [`WebTableRegistry`] (tag resolution across
//! plugins, then core tables).

use std::ops::BitOr;
use std::sync::Arc;

use nve_tables::tables::{Accessibility, AriaRole, Image, Link, TextContent, TextInput};
use nve_store::{NodeId, NodeStore, TableSet, TableSlot};

use super::WebSystemCommitCtx;
use crate::stylesheet::ResolvedNodeStyle;

/// Capability flags declared by a [`WebTableSystem`] so [`WebTableRegistry`] precomputes `u128`
/// dispatch masks and skips hooks a plugin does not implement.
#[repr(transparent)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct WebTableCaps(u8);

impl WebTableCaps {
    pub const NONE: Self = Self(0);
    pub const TAG: Self = Self(1 << 0);
    pub const INLINE_CSS: Self = Self(1 << 1);
    pub const SSR_ATTRS: Self = Self(1 << 2);
    pub const SSR_INNER: Self = Self(1 << 3);
    pub const STYLE: Self = Self(1 << 4);
    pub const STRUCTURAL_CSS: Self = Self(1 << 5);
    /// Conservative default enabling every hook for plugins that do not declare narrower caps.
    pub const ALL: Self = Self(0x3F);

    #[inline(always)]
    pub const fn union(self, other: Self) -> Self { Self(self.0 | other.0) }

    #[inline(always)]
    pub const fn contains(self, other: Self) -> bool { (self.0 & other.0) == other.0 }
}

impl BitOr for WebTableCaps {
    type Output = Self;
    #[inline(always)]
    fn bitor(self, rhs: Self) -> Self { self.union(rhs) }
}

/// Uniform capability plugin trait for Web DOM + SSR (implemented by `nve-*-web` and 3P modules).
pub trait WebTableSystem: Send + Sync + 'static {
    /// Table slot handled by this plugin (e.g. `Svg::slot()`, `WebHtml::slot()`).
    fn slot(&self) -> TableSlot;

    /// Realization priority (higher wins when a node attaches multiple plugin tables).
    fn priority(&self) -> u8 { 100 }

    /// Hooks implemented by this plugin (defaults to all pre-M1 hooks; opt into [`WebTableCaps::STRUCTURAL_CSS`] explicitly).
    fn capabilities(&self) -> WebTableCaps { WebTableCaps(WebTableCaps::ALL.0 & !WebTableCaps::STRUCTURAL_CSS.0) }

    /// HTML/SVG element tag to create for `node` (`None` falls back to core tag derivation).
    fn tag_name<'a>(&self, _store: &'a NodeStore, _node: NodeId) -> Option<&'a str> { None }

    /// Optional XML namespace URI (e.g. `Some("http://www.w3.org/2000/svg")`).
    fn namespace(&self) -> Option<&'static str> { None }

    /// Emits extra SSR opening-tag attributes into `out` (with leading space per attr).
    fn write_ssr_attrs(&self, _store: &NodeStore, _node: NodeId, _out: &mut String) {}

    /// Scoped variant of [`Self::write_ssr_attrs`] receiving the surface's `id_scope`.
    fn write_ssr_attrs_scoped(&self, store: &NodeStore, node: NodeId, _id_scope: Option<&str>, out: &mut String) {
        self.write_ssr_attrs(store, node, out);
    }

    /// Whether this plugin owns the DOM children of every node carrying its table (e.g. a nested
    /// island's mount root): hydration neither pairs nor removes them, live commits never
    /// reconcile them. Such nodes must have no store children.
    fn owns_children(&self) -> bool { false }

    /// Emits SSR inner HTML into `out`. Returning `true` suppresses normal child traversal.
    fn write_ssr_inner(&self, _store: &NodeStore, _node: NodeId, _out: &mut String) -> bool { false }

    /// Emits extra inline CSS declarations into `out` (e.g. `backdrop-filter:...;`).
    fn write_inline_css(&self, _store: &NodeStore, _node: NodeId, _out: &mut String) {}

    /// Appends declarations directly into the node's shared structural CSS buffer before hashing.
    fn write_structural_css(&self, _store: &NodeStore, _node: NodeId, _id_scope: Option<&str>, _out: &mut String) {}

    /// Contributes content-addressed class and `@media` rules for `node` to the shared stylesheet
    /// (SSR `<style>` and live constructable sheets), e.g. compiled `transition` lists.
    fn resolve_style(&self, _store: &NodeStore, _node: NodeId, _out: &mut ResolvedNodeStyle) {}

    /// Scoped variant of [`Self::resolve_style`] receiving the surface's `id_scope`.
    fn resolve_style_scoped(&self, store: &NodeStore, node: NodeId, _id_scope: Option<&str>, out: &mut ResolvedNodeStyle) {
        self.resolve_style(store, node, out);
    }

    /// Synchronizes live/mirror DOM state when this table's row changes on `node`.
    fn commit_node(&self, _ctx: &mut WebSystemCommitCtx<'_>, _store: &NodeStore, _node: NodeId, _dirty_words: u32) {}

    /// Cleans up resources when `node` detaches this table or is removed.
    fn remove_node(&self, _ctx: &mut WebSystemCommitCtx<'_>, _node: NodeId) {}

    /// Clears all per-node plugin state when the owning renderer is reset.
    fn reset(&self) {}

    /// Re-synchronizes imperative live DOM state (e.g. repainting a freshly created `<canvas>`)
    /// after an element's tag was replaced without changing this table's row.
    #[cfg(target_arch = "wasm32")]
    fn sync_retagged_element(&self, _store: &NodeStore, _node: NodeId, _el: &web_sys::Element) {}

    /// Synchronizes imperative state that needs a document-connected element (`showModal()`,
    /// `showPopover()`), run after child reconciliation (Step 6).
    #[cfg(target_arch = "wasm32")]
    fn sync_connected(&self, _store: &NodeStore, _node: NodeId, _el: &web_sys::Element) {}

    /// Declarative bitset of other table slots whose changes must re-run [`Self::commit_node`].
    fn watched_slots(&self) -> TableSet { TableSet::EMPTY }

    /// Returns `true` when changes to another table `slot` must re-run [`Self::commit_node`].
    fn watches_slot(&self, _slot: TableSlot) -> bool { false }

    /// Native DOM events bridged into the NVE event queue as `Custom` events.
    #[cfg(target_arch = "wasm32")]
    fn native_event_bridges(&self) -> &'static [crate::native_events::NativeEventBridge] { &[] }

    /// Reports native changes whose [`Self::native_event_bridges`] event has not fired yet.
    #[cfg(target_arch = "wasm32")]
    fn native_event_sweep(&self) -> Option<crate::native_events::NativeEventSweep> { None }
}

/// Zero-allocation iterator over registered [`WebTableSystem`]s in descending `priority()` order.
pub struct WebTableSystemsIter<'a> {
    slots: &'a [Option<Arc<dyn WebTableSystem>>; 128],
    order: std::slice::Iter<'a, TableSlot>,
}

impl WebTableSystemsIter<'_> {
    #[inline]
    pub fn is_empty(&self) -> bool { self.order.len() == 0 }
}

impl<'a> Iterator for WebTableSystemsIter<'a> {
    type Item = &'a Arc<dyn WebTableSystem>;
    #[inline]
    fn next(&mut self) -> Option<Self::Item> {
        self.order.find_map(|s| self.slots[usize::from(s.0)].as_ref())
    }
    #[inline]
    fn size_hint(&self) -> (usize, Option<usize>) { self.order.size_hint() }
}

impl ExactSizeIterator for WebTableSystemsIter<'_> {}

/// Slot-indexed registry of [`WebTableSystem`] plugins installed on a web renderer.
///
/// Replaces `Vec<Arc<dyn WebTableSystem>>` linear scans with a flat 128-slot array, descending
/// `priority_order`, and precomputed `u128` capability masks (`[INV:zero-overhead-component-dispatch]`).
pub struct WebTableRegistry {
    slots: [Option<Arc<dyn WebTableSystem>>; 128],
    priority_order: [TableSlot; 128],
    order_len: u8,
    registered: u128,
    owns_children: u128,
    tag_providers: u128,
    inline_css: u128,
    ssr_attrs: u128,
    ssr_inner: u128,
    style_providers: u128,
    structural_css: u128,
    watches_slot_masks: [u128; 128],
    /// Bumped on every [`Self::register`] so live mirrors (native event bridges) refresh lazily.
    revision: u32,
}

impl Default for WebTableRegistry {
    fn default() -> Self { Self::new() }
}

impl WebTableRegistry {
    pub fn new() -> Self {
        Self {
            slots: std::array::from_fn(|_| None),
            priority_order: [TableSlot(0); 128],
            order_len: 0,
            registered: 0,
            owns_children: 0,
            tag_providers: 0,
            inline_css: 0,
            ssr_attrs: 0,
            ssr_inner: 0,
            style_providers: 0,
            structural_css: 0,
            watches_slot_masks: [0; 128],
            revision: 0,
        }
    }

    /// Registers a plugin system (replaces any existing plugin for the same `TableSlot`, sorted by priority descending).
    pub fn register<S: WebTableSystem>(&mut self, system: S) -> &mut Self {
        let slot = system.slot();
        let idx = usize::from(slot.0);
        let bit = slot.bit();
        let prio = system.priority();

        if (self.registered & bit) != 0 {
            let len = usize::from(self.order_len);
            if let Some(pos) = self.priority_order[..len].iter().position(|&s| s == slot) {
                self.priority_order.copy_within(pos + 1..len, pos);
                self.order_len -= 1;
            }
            for mask in &mut self.watches_slot_masks {
                *mask &= !bit;
            }
            self.owns_children &= !bit;
            self.tag_providers &= !bit;
            self.inline_css &= !bit;
            self.ssr_attrs &= !bit;
            self.ssr_inner &= !bit;
            self.style_providers &= !bit;
            self.structural_css &= !bit;
        }

        let mut watched = system.watched_slots().raw();
        for s in 0u8..128 {
            if system.watches_slot(TableSlot(s)) {
                watched |= TableSlot(s).bit();
            }
        }
        watched &= !bit;
        for w in TableSet(watched).iter_slots() {
            self.watches_slot_masks[usize::from(w.0)] |= bit;
        }

        let caps = system.capabilities();
        self.registered |= bit;
        if system.owns_children() { self.owns_children |= bit; }
        if caps.contains(WebTableCaps::TAG) { self.tag_providers |= bit; }
        if caps.contains(WebTableCaps::INLINE_CSS) { self.inline_css |= bit; }
        if caps.contains(WebTableCaps::SSR_ATTRS) { self.ssr_attrs |= bit; }
        if caps.contains(WebTableCaps::SSR_INNER) { self.ssr_inner |= bit; }
        if caps.contains(WebTableCaps::STYLE) { self.style_providers |= bit; }
        if caps.contains(WebTableCaps::STRUCTURAL_CSS) { self.structural_css |= bit; }

        self.slots[idx] = Some(Arc::new(system));
        let len = usize::from(self.order_len);
        let insert_at = self.priority_order[..len]
            .iter()
            .position(|&s| self.slots[usize::from(s.0)].as_ref().is_some_and(|e| e.priority() < prio))
            .unwrap_or(len);
        self.priority_order.copy_within(insert_at..len, insert_at + 1);
        self.priority_order[insert_at] = slot;
        self.order_len += 1;
        self.revision = self.revision.wrapping_add(1);
        self
    }

    #[inline] pub fn revision(&self) -> u32 { self.revision }
    #[inline] pub fn is_empty(&self) -> bool { self.registered == 0 }
    #[inline] pub fn len(&self) -> usize { usize::from(self.order_len) }
    #[inline] pub fn registered_mask(&self) -> u128 { self.registered }
    #[inline] pub fn tag_providers_mask(&self) -> u128 { self.tag_providers }
    #[inline] pub fn inline_css_mask(&self) -> u128 { self.inline_css }
    #[inline] pub fn ssr_attrs_mask(&self) -> u128 { self.ssr_attrs }
    #[inline] pub fn ssr_inner_mask(&self) -> u128 { self.ssr_inner }
    #[inline] pub fn style_providers_mask(&self) -> u128 { self.style_providers }
    #[inline] pub fn structural_css_mask(&self) -> u128 { self.structural_css }
    #[inline] pub fn watchers_of(&self, slot: TableSlot) -> u128 { self.watches_slot_masks[usize::from(slot.0)] }
    #[inline] pub fn order_slots(&self) -> &[TableSlot] { &self.priority_order[..usize::from(self.order_len)] }
    #[inline] pub fn get(&self, slot: TableSlot) -> Option<&Arc<dyn WebTableSystem>> { self.slots[usize::from(slot.0)].as_ref() }
    #[inline] pub fn iter(&self) -> WebTableSystemsIter<'_> {
        WebTableSystemsIter { slots: &self.slots, order: self.order_slots().iter() }
    }

    #[inline]
    pub fn active_mask(&self, store: &NodeStore, node: NodeId) -> u128 {
        if self.registered == 0 { 0 } else { store.node_tables(node).raw() & self.registered }
    }

    /// Whether a plugin on `node` owns its DOM children ([`WebTableSystem::owns_children`]).
    #[inline]
    pub fn owns_children(&self, store: &NodeStore, node: NodeId) -> bool {
        self.owns_children != 0 && (store.node_tables(node).raw() & self.owns_children) != 0
    }

    /// Invokes `f` for each plugin in `mask` in descending `priority()` order, fast-pathing 0/1-bit masks.
    #[inline]
    pub fn for_each_in_mask(&self, mask: u128, mut f: impl FnMut(&Arc<dyn WebTableSystem>)) {
        if mask == 0 { return; }
        if mask.is_power_of_two() {
            if let Some(sys) = self.slots[mask.trailing_zeros() as usize].as_ref() { f(sys); }
            return;
        }
        let mut rem = mask;
        for &slot in self.order_slots() {
            let bit = slot.bit();
            if (rem & bit) != 0 {
                if let Some(sys) = self.slots[usize::from(slot.0)].as_ref() { f(sys); }
                rem &= !bit;
                if rem == 0 { break; }
            }
        }
    }

    /// First `Some(R)` returned by `f` across `mask` in descending `priority()` order (0/1-bit fast path).
    #[inline]
    pub fn find_map_in_mask<R>(&self, mask: u128, mut f: impl FnMut(&Arc<dyn WebTableSystem>) -> Option<R>) -> Option<R> {
        if mask == 0 { return None; }
        if mask.is_power_of_two() {
            return self.slots[mask.trailing_zeros() as usize].as_ref().and_then(f);
        }
        let mut rem = mask;
        for &slot in self.order_slots() {
            let bit = slot.bit();
            if (rem & bit) != 0 {
                if let Some(v) = self.slots[usize::from(slot.0)].as_ref().and_then(&mut f) {
                    return Some(v);
                }
                rem &= !bit;
                if rem == 0 { break; }
            }
        }
        None
    }

    /// Notifies every registered plugin that the owning renderer has been reset.
    pub fn reset(&self) {
        for &slot in self.order_slots() {
            if let Some(sys) = self.slots[usize::from(slot.0)].as_ref() { sys.reset(); }
        }
    }

    /// Resolves the element tag & optional namespace for `node` across registered plugins first,
    /// then core tables (`Image > TextInput > Link > Semantics > Accessibility(Button/Heading) > TextContent > div`).
    #[inline]
    pub fn resolve_tag<'a>(&self, store: &'a NodeStore, node: NodeId) -> (&'a str, Option<&'static str>) {
        self.resolve_tag_with_active(store, node, self.active_mask(store, node))
    }

    /// Same as [`Self::resolve_tag`], reusing a precomputed `active = active_mask(store, node)`.
    pub fn resolve_tag_with_active<'a>(
        &self,
        store: &'a NodeStore,
        node: NodeId,
        active: u128,
    ) -> (&'a str, Option<&'static str>) {
        let tag_mask = active & self.tag_providers;
        if let Some(found) = self.find_map_in_mask(tag_mask, |sys| {
            sys.tag_name(store, node).map(|tag| (tag, sys.namespace()))
        }) {
            return found;
        }
        if store.has::<Image>(node) {
            return ("img", None);
        }
        if let Some(ti) = store.try_row::<TextInput>(node) {
            return (if ti.multiline() { "textarea" } else { "input" }, None);
        }
        if store.has::<Link>(node) {
            return ("a", None);
        }
        if let Some(a11y) = store.try_row::<Accessibility>(node)
            && let Some(role) = a11y.role()
        {
            match role {
                AriaRole::Button => return ("button", None),
                AriaRole::Heading => {
                    return (
                        match a11y.level() {
                            Some(1) => "h1",
                            Some(3) => "h3",
                            Some(4) => "h4",
                            Some(5) => "h5",
                            Some(6) => "h6",
                            _ => "h2",
                        },
                        None,
                    );
                }
                AriaRole::Navigation => return ("nav", None),
                AriaRole::Main => return ("main", None),
                AriaRole::Article => return ("article", None),
                AriaRole::Complementary => return ("aside", None),
                AriaRole::Banner => return ("header", None),
                AriaRole::ContentInfo => return ("footer", None),
                AriaRole::Form => return ("form", None),
                AriaRole::Dialog => return ("dialog", None),
                AriaRole::Code => return ("code", None),
                AriaRole::CodeBlock => return ("pre", None),
                _ => {}
            }
        }
        if store.is_inline(node)
            && store.children(node).is_empty()
            && store
                .try_row::<TextContent>(node)
                .is_some_and(|tc| tc.text() == "\n")
        {
            return ("br", None);
        }
        if store.has::<TextContent>(node) || store.is_inline(node) {
            return ("span", None);
        }
        ("div", None)
    }
}
