//! [`WebTableSystem`] plugin trait and the ordered [`WebTableRegistry`] (tag resolution across
//! plugins, then core tables).

use std::ops::BitOr;
use std::sync::Arc;

use nativeview_abi::{EventBatchBuf, SurfaceId, TimestampUs};
use nativeview_engine::ext::slot_registry::{SlotRegistry, SlotRegistryIter};
use nativeview_tables::tables::{Accessibility, AriaRole, TextContent};
use nativeview_store::{IndexVec, NodeId, NodeIndex, NodeStore, TableSet, TableSlot};

use super::WebSystemCommitCtx;
use crate::stylesheet::ResolvedNodeStyle;

/// Capability flags declared by a [`WebTableSystem`] so [`WebTableRegistry`] precomputes `u128`
/// dispatch masks and skips hooks a plugin does not implement.
#[repr(transparent)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct WebTableCaps(u16);

impl WebTableCaps {
    pub const NONE: Self = Self(0);
    pub const TAG: Self = Self(1 << 0);
    pub const INLINE_CSS: Self = Self(1 << 1);
    pub const SSR_ATTRS: Self = Self(1 << 2);
    pub const SSR_INNER: Self = Self(1 << 3);
    pub const STYLE: Self = Self(1 << 4);
    pub const STRUCTURAL_CSS: Self = Self(1 << 5);
    pub const REMOVE_NODE: Self = Self(1 << 6);
    pub const SSR_SLOT: Self = Self(1 << 7);
    pub const SSR_TEXT: Self = Self(1 << 8);
    pub const VALUE_CONTROL: Self = Self(1 << 9);
    pub const SUBMIT_TARGET: Self = Self(1 << 10);
    /// Conservative mask enabling every non-control capability flag (`VALUE_CONTROL` and
    /// `SUBMIT_TARGET` are opt-in).
    pub const ALL: Self = Self(0x01FF);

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

/// Uniform capability plugin trait for Web DOM + SSR (implemented by `nv-*-web` and 3P modules).
pub trait WebTableSystem: Send + Sync + 'static {
    /// Table slot handled by this plugin (e.g. `Svg::slot()`, `WebHtml::slot()`).
    fn slot(&self) -> TableSlot;

    /// Realization priority (higher wins when a node attaches multiple plugin tables).
    fn priority(&self) -> u8 { 100 }

    /// Hooks implemented by this plugin.
    ///
    /// Defaults to `TAG | INLINE_CSS | SSR_ATTRS | SSR_INNER | STYLE`. Plugins MUST opt into
    /// [`WebTableCaps::STRUCTURAL_CSS`] and [`WebTableCaps::REMOVE_NODE`] explicitly and should
    /// declare the exact minimal subset of hooks they implement.
    fn capabilities(&self) -> WebTableCaps {
        WebTableCaps(
            WebTableCaps::TAG.0
                | WebTableCaps::INLINE_CSS.0
                | WebTableCaps::SSR_ATTRS.0
                | WebTableCaps::SSR_INNER.0
                | WebTableCaps::STYLE.0,
        )
    }

    /// HTML/SVG element tag to create for `node` (`None` falls back to core tag derivation).
    fn tag_name<'a>(&self, _store: &'a NodeStore, _node: NodeId) -> Option<&'a str> { None }

    /// Optional XML namespace URI (e.g. `Some("http://www.w3.org/2000/svg")`).
    fn namespace(&self) -> Option<&'static str> { None }

    /// Emits extra SSR opening-tag attributes into `out` (with leading space per attr), receiving
    /// the surface's optional `id_scope`.
    fn write_ssr_attrs(&self, _store: &NodeStore, _node: NodeId, _id_scope: Option<&str>, _out: &mut String) {}

    /// Whether this plugin owns the DOM children of every node carrying its table (e.g. a nested
    /// island's mount root): hydration neither pairs nor removes them, live commits never
    /// reconcile them. Such nodes must have no store children.
    fn owns_children(&self) -> bool { false }

    /// Emits SSR inner HTML into `out`. Returning `true` suppresses normal child traversal.
    fn write_ssr_inner(&self, _store: &NodeStore, _node: NodeId, _out: &mut String) -> bool { false }

    /// Emits escaped SSR inner text into `out` (without `data-nv-html-hash`), e.g. for form
    /// controls like `<textarea>`. Returning `true` suppresses normal child traversal.
    /// Systems overriding this MUST include [`WebTableCaps::SSR_TEXT`] in [`Self::capabilities`].
    fn write_ssr_text(&self, _store: &NodeStore, _node: NodeId, _out: &mut String) -> bool { false }

    /// Optional `events_word` (`0..32`) for `SurfaceEventTracker` when this table emits events.
    fn tracked_events_word(&self) -> Option<u8> { None }

    /// Store value of a form-value control node (used by 3-way SSR hydration reconciliation).
    /// Systems overriding this MUST include [`WebTableCaps::VALUE_CONTROL`] in [`Self::capabilities`].
    fn control_value<'a>(&self, _store: &'a NodeStore, _node: NodeId) -> Option<&'a str> { None }

    /// Notifies a [`WebTableCaps::VALUE_CONTROL`] plugin after 3-way SSR hydration reconciliation
    /// resolves `node`'s value, so it updates its echo-suppression baseline and pushes an upstream
    /// change event when `emit_upstream` is `true`.
    fn on_hydrated_control(
        &self,
        _node: NodeId,
        _resolved: &str,
        _emit_upstream: bool,
        _surface_id: SurfaceId,
        _events: &mut EventBatchBuf,
    ) {
    }

    /// Returns `true` when `node` should receive a replayed pre-hydration `Submit` event.
    /// Systems overriding this MUST include [`WebTableCaps::SUBMIT_TARGET`] in [`Self::capabilities`].
    fn matches_submit_replay(&self, _store: &NodeStore, _state: &crate::events::WebEventState, _node: NodeId) -> bool { false }

    /// Emits a replayed pre-hydration `Submit` event for `node` into `events`, returning `true`
    /// when handled. Systems overriding this MUST include [`WebTableCaps::SUBMIT_TARGET`] in
    /// [`Self::capabilities`].
    fn push_submit_replay(&self, _surface_id: SurfaceId, _node: NodeId, _timestamp: TimestampUs, _value: &str, _events: &mut EventBatchBuf) -> bool { false }

    /// Returns `true` while an active IME composition should suppress routed `keydown` events.
    fn is_composing(&self) -> bool { false }

    /// Cancels any active IME composition on `node` during `focusout`, pushing a cancellation
    /// event into `out`. Returns `true` if a composition was cancelled.
    fn on_focusout_cancel(&self, _node: NodeId, _surface_id: SurfaceId, _ts: TimestampUs, _out: &mut EventBatchBuf) -> bool { false }

    /// Synchronizes lazy root DOM event listeners owned by this plugin on `wasm32`.
    #[cfg(target_arch = "wasm32")]
    fn sync_root_listeners(&self, _ctx: &mut crate::events_dom::WebRootEventsCtx<'_>) {}

    /// Intercepts a live `keydown` before the app's `InteractionEvent::KeyDown` (e.g. single-line
    /// Enter submit). Returning `true` consumes the key.
    #[cfg(target_arch = "wasm32")]
    fn handle_key_before_app(&self, _ctx: &mut crate::events_dom::WebKeyBeforeAppCtx<'_>) -> bool {
        false
    }

    /// Optional Declarative Shadow DOM streaming slot ID if `node` opens a `<slot>` boundary.
    ///
    /// Systems overriding this or [`Self::is_ssr_stream_wrapper`] MUST include
    /// [`WebTableCaps::SSR_SLOT`] in [`Self::capabilities`].
    fn ssr_stream_slot<'a>(&self, _store: &'a NodeStore, _node: NodeId) -> Option<&'a str> { None }

    /// Whether `node` is a transparent streaming boundary wrapper for HTML5 placement hygiene.
    fn is_ssr_stream_wrapper(&self, _store: &NodeStore, _node: NodeId) -> bool { false }

    /// Emits extra inline CSS declarations into `out` (e.g. `backdrop-filter:...;`).
    fn write_inline_css(&self, _store: &NodeStore, _node: NodeId, _out: &mut String) {}

    /// Appends declarations directly into the node's shared structural CSS buffer before hashing.
    fn write_structural_css(&self, _store: &NodeStore, _node: NodeId, _id_scope: Option<&str>, _out: &mut String) {}

    /// Contributes content-addressed class and `@media` rules for `node` to the shared stylesheet
    /// (SSR `<style>` and live constructable sheets), receiving the surface's optional `id_scope`.
    fn resolve_style(&self, _store: &NodeStore, _node: NodeId, _id_scope: Option<&str>, _out: &mut ResolvedNodeStyle) {}

    /// Synchronizes live/mirror DOM state when this table's row changes on `node`.
    fn commit_node(&self, _ctx: &mut WebSystemCommitCtx<'_>, _store: &NodeStore, _node: NodeId, _dirty_words: u32) {}

    /// Cleans up per-node plugin state when `node` detaches this table or is removed.
    ///
    /// Systems overriding this MUST include [`WebTableCaps::REMOVE_NODE`] in [`Self::capabilities`].
    fn remove_node(&self, _ctx: &mut WebSystemCommitCtx<'_>, _node: NodeId) {}

    /// Clears all per-node plugin state when the owning renderer is reset.
    fn reset(&self) {}

    /// Trims plugin-owned CPU/DOM caches in response to OS/browser memory pressure.
    fn trim_memory(&self, _level: nativeview_abi::MemoryPressureLevel) {}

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

    /// Native DOM events bridged into the NV event queue as `Custom` events.
    #[cfg(target_arch = "wasm32")]
    fn native_event_bridges(&self) -> &'static [crate::native_events::NativeEventBridge] { &[] }

    /// Reports native changes whose [`Self::native_event_bridges`] event has not fired yet.
    #[cfg(target_arch = "wasm32")]
    fn native_event_sweep(&self) -> Option<crate::native_events::NativeEventSweep> { None }
}

/// Zero-allocation iterator over registered [`WebTableSystem`]s in descending `priority()` order.
pub type WebTableSystemsIter<'a> = SlotRegistryIter<'a, Arc<dyn WebTableSystem>>;

/// Slot-indexed registry of [`WebTableSystem`] plugins installed on a web renderer
/// (`[INV:zero-overhead-component-dispatch]`).
pub struct WebTableRegistry {
    slots: SlotRegistry<Arc<dyn WebTableSystem>>,
    owns_children: u128,
    tag_providers: u128,
    inline_css: u128,
    ssr_attrs: u128,
    ssr_inner: u128,
    style_providers: u128,
    structural_css: u128,
    remove_node: u128,
    ssr_slot: u128,
    ssr_text: u128,
    value_control: u128,
    tracked_events: u128,
    submit_target: u128,
    /// Bumped on every [`Self::register`] so live mirrors (native event bridges) refresh lazily.
    revision: u32,
}

impl Default for WebTableRegistry {
    fn default() -> Self { Self::new() }
}

impl WebTableRegistry {
    pub fn new() -> Self {
        Self {
            slots: SlotRegistry::new(),
            owns_children: 0,
            tag_providers: 0,
            inline_css: 0,
            ssr_attrs: 0,
            ssr_inner: 0,
            style_providers: 0,
            structural_css: 0,
            remove_node: 0,
            ssr_slot: 0,
            ssr_text: 0,
            value_control: 0,
            tracked_events: 0,
            submit_target: 0,
            revision: 0,
        }
    }

    /// Registers a plugin system (replaces any existing plugin for the same `TableSlot`, sorted by priority descending).
    pub fn register<S: WebTableSystem>(&mut self, system: S) -> &mut Self {
        let slot = system.slot();
        let prio = system.priority();
        let watched = system.watched_slots();
        let caps = system.capabilities();
        let owns_children = system.owns_children();
        let tracked_events = system.tracked_events_word().is_some();
        self.slots
            .register_ordered(slot, Arc::new(system), watched, |existing| existing.priority() < prio);
        let bit = slot.bit();
        self.owns_children = (self.owns_children & !bit) | if owns_children { bit } else { 0 };
        self.tag_providers = (self.tag_providers & !bit) | if caps.contains(WebTableCaps::TAG) { bit } else { 0 };
        self.inline_css = (self.inline_css & !bit) | if caps.contains(WebTableCaps::INLINE_CSS) { bit } else { 0 };
        self.ssr_attrs = (self.ssr_attrs & !bit) | if caps.contains(WebTableCaps::SSR_ATTRS) { bit } else { 0 };
        self.ssr_inner = (self.ssr_inner & !bit) | if caps.contains(WebTableCaps::SSR_INNER) { bit } else { 0 };
        self.style_providers = (self.style_providers & !bit) | if caps.contains(WebTableCaps::STYLE) { bit } else { 0 };
        self.structural_css = (self.structural_css & !bit) | if caps.contains(WebTableCaps::STRUCTURAL_CSS) { bit } else { 0 };
        self.remove_node = (self.remove_node & !bit) | if caps.contains(WebTableCaps::REMOVE_NODE) { bit } else { 0 };
        self.ssr_slot = (self.ssr_slot & !bit) | if caps.contains(WebTableCaps::SSR_SLOT) { bit } else { 0 };
        self.ssr_text = (self.ssr_text & !bit) | if caps.contains(WebTableCaps::SSR_TEXT) { bit } else { 0 };
        self.value_control = (self.value_control & !bit) | if caps.contains(WebTableCaps::VALUE_CONTROL) { bit } else { 0 };
        self.tracked_events = (self.tracked_events & !bit) | if tracked_events { bit } else { 0 };
        self.submit_target = (self.submit_target & !bit) | if caps.contains(WebTableCaps::SUBMIT_TARGET) { bit } else { 0 };
        self.revision = self.revision.wrapping_add(1);
        self
    }

    #[inline] pub fn revision(&self) -> u32 { self.revision }
    #[inline] pub fn is_empty(&self) -> bool { self.slots.is_empty() }
    #[inline] pub fn len(&self) -> usize { self.slots.len() }
    #[inline] pub fn registered_mask(&self) -> u128 { self.slots.registered_mask() }
    #[inline] pub fn tag_providers_mask(&self) -> u128 { self.tag_providers }
    #[inline] pub fn inline_css_mask(&self) -> u128 { self.inline_css }
    #[inline] pub fn ssr_attrs_mask(&self) -> u128 { self.ssr_attrs }
    #[inline] pub fn ssr_inner_mask(&self) -> u128 { self.ssr_inner }
    #[inline] pub fn style_providers_mask(&self) -> u128 { self.style_providers }
    #[inline] pub fn structural_css_mask(&self) -> u128 { self.structural_css }
    #[inline] pub fn remove_node_mask(&self) -> u128 { self.remove_node }
    #[inline] pub fn ssr_text_mask(&self) -> u128 { self.ssr_text }
    #[inline] pub fn value_control_mask(&self) -> u128 { self.value_control }
    #[inline] pub fn tracked_events_mask(&self) -> u128 { self.tracked_events }
    #[inline] pub fn submit_target_mask(&self) -> u128 { self.submit_target }

    #[inline]
    pub fn has_value_control_on(&self, store: &NodeStore, node: NodeId) -> bool {
        self.value_control != 0 && (store.node_tables(node).raw() & self.value_control) != 0
    }

    #[inline]
    pub fn control_value<'a>(&self, store: &'a NodeStore, node: NodeId) -> Option<&'a str> {
        let mask = if self.value_control == 0 { 0 } else { store.node_tables(node).raw() & self.value_control };
        if mask == 0 { return None; }
        self.find_map_in_mask(mask, |sys| sys.control_value(store, node))
    }

    pub fn on_hydrated_control(
        &self,
        store: &NodeStore,
        node: NodeId,
        resolved: &str,
        emit_upstream: bool,
        surface_id: SurfaceId,
        events: &mut EventBatchBuf,
    ) {
        let mask = if self.value_control == 0 { 0 } else { store.node_tables(node).raw() & self.value_control };
        if mask != 0 {
            self.for_each_in_mask(mask, |sys| {
                sys.on_hydrated_control(node, resolved, emit_upstream, surface_id, events);
            });
        }
    }

    #[inline]
    fn any_in_mask(&self, mask: u128, mut f: impl FnMut(&dyn WebTableSystem) -> bool) -> bool {
        mask != 0 && self.find_map_in_mask(mask, |sys| f(sys.as_ref()).then_some(())).is_some()
    }

    #[inline]
    pub fn matches_submit_replay(&self, store: &NodeStore, state: &crate::events::WebEventState, node: NodeId) -> bool {
        self.any_in_mask(self.submit_target, |sys| sys.matches_submit_replay(store, state, node))
    }

    #[inline] #[allow(clippy::too_many_arguments)]
    pub fn push_submit_replay(&self, store: &NodeStore, state: &crate::events::WebEventState, surface_id: SurfaceId, node: NodeId, timestamp: TimestampUs, value: &str, events: &mut EventBatchBuf) -> bool {
        self.any_in_mask(self.submit_target, |sys| sys.matches_submit_replay(store, state, node) && sys.push_submit_replay(surface_id, node, timestamp, value, events))
    }

    #[inline]
    pub fn is_composing(&self) -> bool { self.any_in_mask(self.value_control, |sys| sys.is_composing()) }
    #[inline] pub fn watchers_of(&self, slot: TableSlot) -> u128 { self.slots.watchers_of(slot) }
    #[inline] pub fn order_slots(&self) -> &[TableSlot] { self.slots.order_slots() }
    #[inline] pub fn get(&self, slot: TableSlot) -> Option<&Arc<dyn WebTableSystem>> { self.slots.get(slot) }
    #[inline] pub fn iter(&self) -> WebTableSystemsIter<'_> { self.slots.iter() }

    #[inline]
    pub fn active_mask(&self, store: &NodeStore, node: NodeId) -> u128 {
        self.slots.active_mask(store, node)
    }

    /// Whether a plugin on `node` owns its DOM children ([`WebTableSystem::owns_children`]).
    #[inline]
    pub fn owns_children(&self, store: &NodeStore, node: NodeId) -> bool {
        self.owns_children != 0 && (store.node_tables(node).raw() & self.owns_children) != 0
    }

    /// Resolves `node`'s streaming SSR slot ID across registered [`WebTableCaps::SSR_SLOT`] plugins.
    #[inline]
    pub fn ssr_stream_slot<'a>(&self, store: &'a NodeStore, node: NodeId) -> Option<&'a str> {
        let mask = self.ssr_slot;
        if mask == 0 {
            return None;
        }
        let active = store.node_tables(node).raw() & mask;
        if active == 0 {
            return None;
        }
        self.find_map_in_mask(active, |sys| sys.ssr_stream_slot(store, node))
    }

    /// Whether any registered [`WebTableCaps::SSR_SLOT`] plugin marks `node` as a transparent
    /// streaming boundary wrapper.
    #[inline]
    pub fn is_ssr_stream_wrapper(&self, store: &NodeStore, node: NodeId) -> bool {
        let mask = self.ssr_slot;
        if mask == 0 {
            return false;
        }
        let active = store.node_tables(node).raw() & mask;
        active != 0
            && self
                .find_map_in_mask(active, |sys| sys.is_ssr_stream_wrapper(store, node).then_some(()))
                .is_some()
    }

    /// Invokes `f` for each plugin in `mask` in descending `priority()` order, fast-pathing 0/1-bit masks.
    #[inline]
    pub fn for_each_in_mask(&self, mask: u128, f: impl FnMut(&Arc<dyn WebTableSystem>)) {
        self.slots.for_each_in_mask(mask, f);
    }

    /// First `Some(R)` returned by `f` across `mask` in descending `priority()` order (0/1-bit fast path).
    #[inline]
    pub fn find_map_in_mask<R>(&self, mask: u128, f: impl FnMut(&Arc<dyn WebTableSystem>) -> Option<R>) -> Option<R> {
        self.slots.find_map_in_mask(mask, f)
    }

    /// Notifies every registered plugin that the owning renderer has been reset.
    pub fn reset(&self) {
        for sys in self.slots.iter() { sys.reset(); }
    }

    /// Broadcasts `level` to every registered plugin's [`WebTableSystem::trim_memory`].
    pub fn trim_memory(&self, level: nativeview_abi::MemoryPressureLevel) {
        for sys in self.slots.iter() { sys.trim_memory(level); }
    }

    /// Resolves the element tag & optional namespace for `node` across registered plugins first,
    /// then core tables (`Accessibility(Button/Heading/...) > TextContent > div`).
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

pub(crate) struct OwnedAttr { pub(crate) name: String, pub(crate) value: String, pub(crate) seq: u64 }
pub(crate) struct OwnedInlineCss { pub(crate) css: String, pub(crate) seq: u64 }
pub(crate) struct NodeSlotAttrs { pub(crate) slot: TableSlot, pub(crate) attrs: Vec<OwnedAttr> }
pub(crate) struct NodeSlotInlineCss { pub(crate) slot: TableSlot, pub(crate) css: OwnedInlineCss }

#[derive(Default)]
pub(crate) struct NodeSlotData {
    pub(crate) owner: NodeId,
    pub(crate) effective_attrs: Vec<(String, String)>,
    pub(crate) inner_html: Option<(String, TableSlot, u64)>,
    pub(crate) effective_inline_css: Option<String>,
    pub(crate) attrs: Vec<NodeSlotAttrs>,
    pub(crate) inline_css: Vec<NodeSlotInlineCss>,
}

impl NodeSlotData {
    #[inline]
    fn reset_for(&mut self, owner: NodeId) {
        self.owner = owner;
        self.effective_attrs.clear();
        self.inner_html = None;
        self.effective_inline_css = None;
        self.attrs.clear();
        self.inline_css.clear();
    }

    #[inline]
    pub(crate) fn write_mirror_attr(&mut self, name: &str, value: &str) {
        if let Some((_, v)) = self.effective_attrs.iter_mut().find(|(k, _)| k == name) {
            v.clear();
            v.push_str(value);
        } else {
            self.effective_attrs.push((name.to_owned(), value.to_owned()));
        }
    }

    #[inline] pub(crate) fn remove_mirror_attr(&mut self, name: &str) { self.effective_attrs.retain(|(k, _)| k != name); }
    #[inline] pub(crate) fn attrs_of(&self, slot: TableSlot) -> Option<&[OwnedAttr]> { self.attrs.iter().find(|e| e.slot == slot).map(|e| e.attrs.as_slice()) }
    #[inline]
    pub(crate) fn has_newer_other_attr(&self, cur: TableSlot, name: &str, owned_seq: u64) -> bool {
        self.attrs.iter().filter(|e| e.slot != cur).any(|e| e.attrs.iter().any(|a| a.name == name && a.seq > owned_seq))
    }

    #[cfg(any(target_arch = "wasm32", test))]
    #[inline]
    pub(crate) fn latest_attr_seq(&self, name: &str) -> u64 {
        self.attrs.iter().flat_map(|e| e.attrs.iter().filter(|a| a.name == name)).map(|a| a.seq).max().unwrap_or(0)
    }

    #[cfg(any(target_arch = "wasm32", test))]
    #[inline]
    pub(crate) fn latest_inline_css_seq(&self) -> u64 {
        self.inline_css.iter().map(|e| e.css.seq).max().unwrap_or(0)
    }
}

const ABSENT_ENTRY: u32 = u32::MAX;

/// Compact sparse-indexed `NodeIndex` per-node plugin mirror and slot-ownership storage:
/// 4 B per `NodeIndex` (`u32::MAX` = absent) pointing into a recycled `entries` pool, avoiding
/// both `HashMap<(NodeId, TableSlot), ...>` hashing and dense multi-word rows on plain nodes
/// (`[INV:zero-overhead-component-dispatch]`).
#[derive(Default)]
pub(crate) struct DenseNodeSlotStore {
    index: IndexVec<NodeIndex, u32>,
    entries: Vec<NodeSlotData>,
    free: Vec<u32>,
}

impl DenseNodeSlotStore {
    #[inline]
    pub(crate) fn get(&self, node: NodeId) -> Option<&NodeSlotData> {
        let &slot = self.index.get(node.node_index()).filter(|&&s| s != ABSENT_ENTRY)?;
        self.entries.get(slot as usize).filter(|d| d.owner == node)
    }

    #[inline]
    pub(crate) fn get_mut(&mut self, node: NodeId) -> Option<&mut NodeSlotData> {
        let &slot = self.index.get(node.node_index()).filter(|&&s| s != ABSENT_ENTRY)?;
        self.entries.get_mut(slot as usize).filter(|d| d.owner == node)
    }

    #[inline]
    pub(crate) fn clear(&mut self) { self.index.truncate(0); self.entries.clear(); self.free.clear(); }
    #[inline]
    pub(crate) fn effective_attrs(&self, node: NodeId) -> &[(String, String)] { self.get(node).map_or(&[], |d| d.effective_attrs.as_slice()) }
    #[inline]
    pub(crate) fn inner_html(&self, node: NodeId) -> Option<&str> { self.get(node).and_then(|d| d.inner_html.as_ref().map(|(h, _, _)| h.as_str())) }
    #[cfg(target_arch = "wasm32")]
    #[inline]
    pub(crate) fn has_inner_html_owner(&self, node: NodeId) -> bool { self.get(node).is_some_and(|d| d.inner_html.is_some()) }
    #[inline]
    pub(crate) fn effective_inline_css(&self, node: NodeId) -> Option<&str> { self.get(node).and_then(|d| d.effective_inline_css.as_deref()) }

    #[inline]
    pub(crate) fn entry_mut(&mut self, node: NodeId) -> &mut NodeSlotData {
        debug_assert!(!node.is_null(), "DenseNodeSlotStore::entry_mut called with NodeId::NULL");
        let idx = node.node_index();
        while self.index.len() <= idx.as_usize() { self.index.push(ABSENT_ENTRY); }
        let existing = self.index[idx];
        let entry_idx = if existing != ABSENT_ENTRY {
            existing as usize
        } else if let Some(reused) = self.free.pop() {
            self.index[idx] = reused;
            reused as usize
        } else {
            let new_idx = self.entries.len() as u32;
            self.entries.push(NodeSlotData::default());
            self.index[idx] = new_idx;
            new_idx as usize
        };
        let d = &mut self.entries[entry_idx];
        if d.owner != node { d.reset_for(node); }
        d
    }

    #[inline]
    pub(crate) fn clear_node(&mut self, node: NodeId) {
        let idx = node.node_index();
        let Some(&slot) = self.index.get(idx).filter(|&&s| s != ABSENT_ENTRY) else { return };
        if let Some(d) = self.entries.get_mut(slot as usize) && d.owner == node {
            d.reset_for(NodeId::NULL);
            self.index[idx] = ABSENT_ENTRY;
            self.free.push(slot);
        }
    }

    #[inline]
    pub(crate) fn attrs_mut(&mut self, node: NodeId, slot: TableSlot) -> Option<&mut Vec<OwnedAttr>> {
        self.get_mut(node)?.attrs.iter_mut().find(|e| e.slot == slot).map(|e| &mut e.attrs)
    }

    #[inline]
    pub(crate) fn remove_attrs(&mut self, node: NodeId, slot: TableSlot) -> Option<Vec<OwnedAttr>> {
        let d = self.get_mut(node)?;
        Some(d.attrs.swap_remove(d.attrs.iter().position(|e| e.slot == slot)?).attrs)
    }

    #[inline]
    pub(crate) fn prune_empty_attrs(&mut self, node: NodeId, slot: TableSlot) {
        if let Some(d) = self.get_mut(node) && let Some(pos) = d.attrs.iter().position(|e| e.slot == slot && e.attrs.is_empty()) {
            d.attrs.swap_remove(pos);
        }
    }

    #[inline]
    pub(crate) fn remove_inline_css(&mut self, node: NodeId, slot: TableSlot) -> Option<OwnedInlineCss> {
        let d = self.get_mut(node)?;
        Some(d.inline_css.swap_remove(d.inline_css.iter().position(|e| e.slot == slot)?).css)
    }

    #[inline]
    pub(crate) fn find_latest_other_attr(&self, node: NodeId, cur: TableSlot, name: &str) -> Option<(String, u64)> {
        self.get(node)?.attrs.iter().filter(|e| e.slot != cur)
            .filter_map(|e| e.attrs.iter().find(|a| a.name == name))
            .max_by_key(|a| a.seq).map(|a| (a.value.clone(), a.seq))
    }

    #[inline]
    pub(crate) fn find_latest_other_inline_css(&self, node: NodeId, cur: TableSlot) -> Option<(String, u64)> {
        self.get(node)?.inline_css.iter().filter(|e| e.slot != cur && !e.css.css.is_empty())
            .max_by_key(|e| e.css.seq).map(|e| (e.css.css.clone(), e.css.seq))
    }

    #[cfg(test)]
    #[inline]
    pub(crate) fn latest_attr_seq(&self, node: NodeId, name: &str) -> u64 { self.get(node).map_or(0, |d| d.latest_attr_seq(name)) }
}
