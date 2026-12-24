//! [`WebTableSystem`] plugin trait and the ordered [`WebTableRegistry`] (tag resolution across
//! plugins, then core tables).

use std::ops::BitOr;
use std::sync::Arc;

use nativeview_abi::{EventBatchBuf, SurfaceId, TimestampUs};
#[cfg(target_arch = "wasm32")]
use nativeview_engine::ext::slot_registry::SlotRegistryIter;
use nativeview_engine::ext::slot_registry::SlotRegistry;
use nativeview_tables::tables::TextContent;
use nativeview_store::{NodeId, NodeStore, RowPatchView, TableSet, TableSlot};

use super::{WebSystemCommitCtx, WebTableEntry};
use crate::stylesheet::ResolvedNodeStyle;

/// Marker attribute set on plugin-owned trailing decoration children (`WebTableCaps::DECORATION`).
/// Hydration skips elements carrying this attribute; live child reconciliation skips decorations
/// using Rust-owned element references (`[INV:web-no-dom-readback]`).
pub const DECORATION_ATTR: &str = "data-nv-decoration";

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

/// Uniform capability plugin trait for Web DOM + SSR (implemented by `nv-*-web` and 3P modules).
pub trait WebTableSystem: Send + Sync + 'static {
    /// Table slot handled by this plugin (e.g. `Svg::slot()`, `WebHtml::slot()`).
    fn slot(&self) -> TableSlot;

    /// Registers the systems of tables that only work together with this one.
    fn register_companions(&self, _registry: &mut WebTableRegistry) {}

    /// Realization priority (higher wins when a node attaches multiple plugin tables).
    fn priority(&self) -> u8 { 100 }

    /// Hooks implemented by this plugin.
    ///
    /// Defaults to `TAG | INLINE_CSS | SSR_ATTRS | SSR_INNER | STYLE`. Plugins MUST opt into
    /// additional hooks such as [`WebTableCaps::CLASS_TOKENS`] explicitly and should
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

    /// Same as [`Self::write_ssr_attrs`], also receiving the element's resolved HTML/SVG `tag`
    /// (so plugins like `PressableWebSystem` can gate tag-specific attributes such as `type="..."`
    /// on `tag == "button"`). Defaults to forwarding to [`Self::write_ssr_attrs`].
    fn write_ssr_attrs_for_tag(
        &self,
        store: &NodeStore,
        node: NodeId,
        _tag: &str,
        id_scope: Option<&str>,
        out: &mut String,
    ) {
        self.write_ssr_attrs(store, node, id_scope, out);
    }

    /// Whether this plugin owns the DOM children of every node carrying its table (e.g. a nested
    /// island's mount root): hydration neither pairs nor removes them, live commits never
    /// reconcile them. Such nodes must have no store children.
    fn owns_children(&self) -> bool { false }

    /// Emits SSR inner HTML into `out`. Use the same `id_scope` as the live commit
    /// for generated IDs and local references. Returning `true` suppresses child traversal.
    fn write_ssr_inner(&self, _store: &NodeStore, _node: NodeId, _id_scope: Option<&str>, _out: &mut String) -> bool { false }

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
    /// event into `out`. On `wasm32`, `el` is the blurred live element so plugin-owned DOM state
    /// deferred during the composition (e.g. a controlled selection) can be restored. Returns
    /// `true` if a composition was cancelled.
    fn on_focusout_cancel(
        &self,
        _node: NodeId,
        #[cfg(target_arch = "wasm32")] _el: &web_sys::Element,
        _surface_id: SurfaceId,
        _ts: TimestampUs,
        _out: &mut EventBatchBuf,
    ) -> bool {
        false
    }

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

    /// Emits stylesheet declarations for the system's table in a state, media, or container rule.
    /// This also runs for rules targeting a table the node does not carry in its base style.
    fn write_patch_css(&self, _store: &NodeStore, _node: Option<NodeId>, _naming: crate::css::CssClassNaming, _patch: RowPatchView<'_>, _out: &mut String) {}
    /// Emits `prefers-reduced-motion:reduce` override declarations for conditional motion rules.
    fn write_patch_reduced_anim_css(&self, _store: &NodeStore, _node: Option<NodeId>, _naming: crate::css::CssClassNaming, _patch: RowPatchView<'_>, _out: &mut String) {}
    /// Contributes top-level `@keyframes`/`@property` rules required by a conditional `RowPatchView`.
    fn resolve_patch_resources(&self, _store: &NodeStore, _node: NodeId, _patch: RowPatchView<'_>, _out: &mut ResolvedNodeStyle) {}

    /// Tokens for an existing stylesheet. Opt in with [`WebTableCaps::CLASS_TOKENS`].
    /// The renderer merges these with accepted rule classes and emits them even in
    /// inline-only fragments. Return an empty string to contribute nothing.
    fn class_tokens<'a>(&self, _store: &'a NodeStore, _node: NodeId) -> &'a str { "" }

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
    /// after an element's tag was replaced without changing this table's row. `tag` is the tag the
    /// backend resolved and created `el` with, so no plugin reads it back from the element
    /// ([INV:web-no-dom-readback]).
    #[cfg(target_arch = "wasm32")]
    fn sync_retagged_element(&self, _store: &NodeStore, _node: NodeId, _tag: &str, _el: &web_sys::Element) {}

    /// Synchronizes imperative state that needs a document-connected element (`showModal()`,
    /// `showPopover()`), run after child reconciliation (Step 6).
    #[cfg(target_arch = "wasm32")]
    fn sync_connected(&self, _store: &NodeStore, _node: NodeId, _el: &web_sys::Element) {}

    /// Runs once per live DOM commit before any element is created, removed, or restyled (the
    /// DOM still shows the previous frame), with every live element. Systems overriding this
    /// MUST include [`WebTableCaps::FRAME_HOOKS`] in [`Self::capabilities`].
    #[cfg(target_arch = "wasm32")]
    fn before_live_commit(
        &self,
        _store: &NodeStore,
        _changes: &nativeview_store::ChangeSet,
        _live: &nativeview_abi::hash::HashMap<NodeId, web_sys::Element>,
    ) {
    }

    /// Runs once per live DOM commit after elements are reconciled, styled, and connected
    /// (before the browser paints). Systems overriding this MUST include
    /// [`WebTableCaps::FRAME_HOOKS`] in [`Self::capabilities`].
    #[cfg(target_arch = "wasm32")]
    fn after_live_commit(&self, _store: &NodeStore, _live: &nativeview_abi::hash::HashMap<NodeId, web_sys::Element>) {}

    /// Declarative bitset of other table slots whose changes must re-run [`Self::commit_node`].
    fn watched_slots(&self) -> TableSet { TableSet::EMPTY }

    /// Returns `true` when this plugin propagates `Interaction::focusable()` / `tab_index()` onto
    /// inner descendant elements and core must omit `tabindex` on the outer element.
    /// Systems overriding this MUST include [`WebTableCaps::OWN_TABINDEX`] in [`Self::capabilities`].
    fn owns_tabindex(&self, _store: &NodeStore, _node: NodeId) -> bool { false }

    /// Native DOM events bridged into the NV event queue as `Custom` events.
    #[cfg(target_arch = "wasm32")]
    fn native_event_bridges(&self) -> &'static [crate::native_events::NativeEventBridge] { &[] }

    /// Reports native changes whose [`Self::native_event_bridges`] event has not fired yet.
    #[cfg(target_arch = "wasm32")]
    fn native_event_sweep(&self) -> Option<crate::native_events::NativeEventSweep> { None }
}

/// Zero-allocation iterator over registered [`WebTableEntry`]s in descending `priority()` order.
#[cfg(target_arch = "wasm32")]
pub(crate) type WebTableSystemsIter<'a> = SlotRegistryIter<'a, Arc<dyn WebTableEntry>>;

/// Slot-indexed registry of [`WebTableSystem`] plugins installed on a web renderer
/// (`[INV:zero-overhead-component-dispatch]`).
pub struct WebTableRegistry {
    slots: SlotRegistry<Arc<dyn WebTableEntry>>,
    owns_children: u128,
    tag_providers: u128,
    inline_css: u128,
    ssr_attrs: u128,
    ssr_inner: u128,
    style_providers: u128,
    class_tokens: u128,
    structural_css: u128,
    patch_css: u128,
    style_by_row: u128,
    remove_node: u128,
    ssr_slot: u128,
    ssr_text: u128,
    value_control: u128,
    tracked_events: u128,
    submit_target: u128,
    root_listeners: u128,
    own_tabindex: u128,
    frame_hooks: u128,
    /// Bumped on every [`Self::register`] so live mirrors (native event bridges) refresh lazily.
    revision: u64,
}

impl Default for WebTableRegistry {
    fn default() -> Self { Self::new() }
}

impl WebTableRegistry {
    /// Creates an empty [`WebTableRegistry`] with no registered plugin systems.
    pub fn new() -> Self {
        Self {
            slots: SlotRegistry::new(),
            owns_children: 0,
            tag_providers: 0,
            inline_css: 0,
            ssr_attrs: 0,
            ssr_inner: 0,
            style_providers: 0,
            class_tokens: 0,
            structural_css: 0,
            patch_css: 0,
            style_by_row: 0,
            remove_node: 0,
            ssr_slot: 0,
            ssr_text: 0,
            value_control: 0,
            tracked_events: 0,
            submit_target: 0,
            root_listeners: 0,
            own_tabindex: 0,
            frame_hooks: 0,
            revision: 0,
        }
    }

    /// Registers a plugin system (replaces any existing plugin for the same `TableSlot`, sorted by priority descending).
    pub fn register<S: WebTableSystem>(&mut self, system: S) -> &mut Self {
        system.register_companions(self);
        let slot = system.slot();
        let prio = system.priority();
        let watched = system.watched_slots();
        let caps = system.capabilities();
        if caps.contains(WebTableCaps::VALUE_CONTROL) {
            nativeview_tables::usage::KEY_EVENTS.mark();
        }
        if caps.contains(WebTableCaps::STYLE) || caps.contains(WebTableCaps::STRUCTURAL_CSS) {
            nativeview_tables::usage::STYLE_PROVIDER_SYSTEM.mark();
        }
        let owns_children = system.owns_children();
        let tracked_events = system.tracked_events_word().is_some();
        self.slots
            .register_ordered(slot, Arc::new(system) as Arc<dyn WebTableEntry>, watched, |existing| existing.priority() < prio);
        let bit = slot.bit();
        self.owns_children = (self.owns_children & !bit) | if owns_children { bit } else { 0 };
        self.tag_providers = (self.tag_providers & !bit) | if caps.contains(WebTableCaps::TAG) { bit } else { 0 };
        self.inline_css = (self.inline_css & !bit) | if caps.contains(WebTableCaps::INLINE_CSS) { bit } else { 0 };
        self.ssr_attrs = (self.ssr_attrs & !bit) | if caps.contains(WebTableCaps::SSR_ATTRS) { bit } else { 0 };
        self.ssr_inner = (self.ssr_inner & !bit) | if caps.contains(WebTableCaps::SSR_INNER) { bit } else { 0 };
        self.style_providers = (self.style_providers & !bit) | if caps.contains(WebTableCaps::STYLE) { bit } else { 0 };
        self.class_tokens = (self.class_tokens & !bit) | if caps.contains(WebTableCaps::CLASS_TOKENS) { bit } else { 0 };
        self.structural_css = (self.structural_css & !bit) | if caps.contains(WebTableCaps::STRUCTURAL_CSS) { bit } else { 0 };
        self.patch_css = (self.patch_css & !bit) | if caps.contains(WebTableCaps::PATCH_CSS) { bit } else { 0 };
        self.remove_node = (self.remove_node & !bit) | if caps.contains(WebTableCaps::REMOVE_NODE) { bit } else { 0 };
        self.ssr_slot = (self.ssr_slot & !bit) | if caps.contains(WebTableCaps::SSR_SLOT) { bit } else { 0 };
        self.ssr_text = (self.ssr_text & !bit) | if caps.contains(WebTableCaps::SSR_TEXT) { bit } else { 0 };
        self.value_control = (self.value_control & !bit) | if caps.contains(WebTableCaps::VALUE_CONTROL) { bit } else { 0 };
        self.tracked_events = (self.tracked_events & !bit) | if tracked_events { bit } else { 0 };
        self.submit_target = (self.submit_target & !bit) | if caps.contains(WebTableCaps::SUBMIT_TARGET) { bit } else { 0 };
        self.root_listeners = (self.root_listeners & !bit) | if caps.contains(WebTableCaps::ROOT_LISTENERS) { bit } else { 0 };
        self.own_tabindex = (self.own_tabindex & !bit) | if caps.contains(WebTableCaps::OWN_TABINDEX) { bit } else { 0 };
        self.frame_hooks = (self.frame_hooks & !bit) | if caps.contains(WebTableCaps::FRAME_HOOKS) { bit } else { 0 };
        self.style_by_row = (self.style_by_row & !bit) | if caps.contains(WebTableCaps::STYLE_BY_ROW) { bit } else { 0 };
        // A sheet may be handed two distinct registries at the same local revision.
        use std::sync::atomic::{AtomicU64, Ordering};
        static NEXT: AtomicU64 = AtomicU64::new(1);
        self.revision = NEXT.fetch_add(1, Ordering::Relaxed);
        self
    }

    pub(crate) fn style_rows(&self, active: u128, layered: bool) -> Option<u128> {
        let rows = active & (self.structural_css | self.style_providers);
        let hooks = rows | (active & self.class_tokens) | if layered { self.patch_css } else { 0 };
        (hooks & !self.style_by_row == 0).then_some(rows)
    }

    /// Monotonic revision bumped on every [`Self::register`] call.
    #[inline] pub fn revision(&self) -> u64 { self.revision }
    /// Returns `true` when no plugin systems are registered.
    #[inline] pub fn is_empty(&self) -> bool { self.slots.is_empty() }
    /// Returns the number of registered plugin systems.
    #[inline] pub fn len(&self) -> usize { self.slots.len() }
    /// Bitmask of all registered table slots.
    #[inline] pub fn registered_mask(&self) -> u128 { self.slots.registered_mask() }
    /// Bitmask of registered plugins implementing [`WebTableCaps::TAG`].
    #[inline] pub fn tag_providers_mask(&self) -> u128 { self.tag_providers }
    /// Bitmask of registered plugins implementing [`WebTableCaps::INLINE_CSS`].
    #[inline] pub fn inline_css_mask(&self) -> u128 { self.inline_css }
    /// Writes `node`'s inline declarations that classes cannot carry: the core ones (a list's
    /// counter reset) and every active [`WebTableCaps::INLINE_CSS`] plugin's.
    #[cfg(any(target_arch = "wasm32", feature = "ssr"))]
    pub(crate) fn write_inline_css(&self, store: &NodeStore, node: NodeId, active: u128, out: &mut String) {
        crate::css::list::write_list_inline_css(store, node, out);
        let mask = active & self.inline_css;
        if mask != 0 {
            self.for_each_in_mask(mask, |sys| WebTableEntry::write_inline_css(&**sys, store, node, out));
        }
    }
    /// Bitmask of registered plugins implementing [`WebTableCaps::SSR_ATTRS`].
    #[inline] pub fn ssr_attrs_mask(&self) -> u128 { self.ssr_attrs }
    /// Bitmask of registered plugins implementing [`WebTableCaps::SSR_INNER`].
    #[inline] pub fn ssr_inner_mask(&self) -> u128 { self.ssr_inner }
    /// Bitmask of registered plugins implementing [`WebTableCaps::STYLE`].
    #[inline] pub fn style_providers_mask(&self) -> u128 { self.style_providers }
    /// Bitmask of registered plugins implementing [`WebTableCaps::CLASS_TOKENS`].
    #[inline] pub fn class_tokens_mask(&self) -> u128 { self.class_tokens }
    pub(crate) fn write_patch_css(&self, store: &NodeStore, node: Option<NodeId>, naming: crate::css::CssClassNaming, patch: RowPatchView<'_>, out: &mut String) { if self.patch_css != 0 { self.for_each_in_mask(self.patch_css, |s| s.write_patch_css(store, node, naming, patch, out)); } }
    pub(crate) fn write_patch_reduced_anim_css(&self, store: &NodeStore, node: Option<NodeId>, naming: crate::css::CssClassNaming, patch: RowPatchView<'_>, out: &mut String) { if self.patch_css != 0 { self.for_each_in_mask(self.patch_css, |s| s.write_patch_reduced_anim_css(store, node, naming, patch, out)); } }
    pub(crate) fn resolve_patch_resources(&self, store: &NodeStore, node: NodeId, patch: RowPatchView<'_>, out: &mut ResolvedNodeStyle) { if self.patch_css != 0 { self.for_each_in_mask(self.patch_css, |s| s.resolve_patch_resources(store, node, patch, out)); } }

    /// Bitmask of registered plugins implementing [`WebTableCaps::STRUCTURAL_CSS`].
    #[inline] pub fn structural_css_mask(&self) -> u128 { self.structural_css }
    /// Bitmask of registered plugins implementing [`WebTableCaps::REMOVE_NODE`].
    #[inline] pub fn remove_node_mask(&self) -> u128 { self.remove_node }
    /// Bitmask of registered plugins implementing [`WebTableCaps::SSR_TEXT`].
    #[inline] pub fn ssr_text_mask(&self) -> u128 { self.ssr_text }
    /// Bitmask of registered plugins implementing [`WebTableCaps::VALUE_CONTROL`].
    #[inline] pub fn value_control_mask(&self) -> u128 { self.value_control }
    /// Bitmask of registered plugins declaring a [`WebTableSystem::tracked_events_word`].
    #[inline] pub fn tracked_events_mask(&self) -> u128 { self.tracked_events }
    /// Bitmask of registered plugins implementing [`WebTableCaps::SUBMIT_TARGET`].
    #[inline] pub fn submit_target_mask(&self) -> u128 { self.submit_target }
    /// Bitmask of registered plugins implementing [`WebTableCaps::ROOT_LISTENERS`].
    #[inline] pub fn root_listeners_mask(&self) -> u128 { self.root_listeners }
    /// Returns `true` when any active plugin on `node` owns `tabindex` on inner descendants.
    #[inline]
    pub fn owns_tabindex(&self, store: &NodeStore, node: NodeId) -> bool {
        let mask = if self.own_tabindex == 0 { 0 } else { store.node_tables(node).raw() & self.own_tabindex };
        mask != 0 && self.slots.any_in_mask(mask, |sys| sys.owns_tabindex(store, node))
    }

    /// Returns `true` when `node` carries any registered [`WebTableCaps::VALUE_CONTROL`] table.
    #[inline]
    pub fn has_value_control_on(&self, store: &NodeStore, node: NodeId) -> bool {
        self.value_control != 0 && (store.node_tables(node).raw() & self.value_control) != 0
    }

    /// Reads the store control value for `node` across registered [`WebTableCaps::VALUE_CONTROL`] plugins.
    #[inline]
    pub fn control_value<'a>(&self, store: &'a NodeStore, node: NodeId) -> Option<&'a str> {
        let mask = if self.value_control == 0 { 0 } else { store.node_tables(node).raw() & self.value_control };
        if mask == 0 { return None; }
        self.find_map_in_mask(mask, |sys| sys.control_value(store, node))
    }

    /// Notifies registered [`WebTableCaps::VALUE_CONTROL`] plugins on `node` after 3-way hydration.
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
    fn any_in_mask(&self, mask: u128, mut f: impl FnMut(&dyn WebTableEntry) -> bool) -> bool {
        mask != 0 && self.find_map_in_mask(mask, |sys| f(sys.as_ref()).then_some(())).is_some()
    }

    /// Returns `true` if any [`WebTableCaps::SUBMIT_TARGET`] plugin accepts a replayed `Submit` for `node`.
    #[inline]
    pub fn matches_submit_replay(&self, store: &NodeStore, state: &crate::events::WebEventState, node: NodeId) -> bool {
        self.any_in_mask(self.submit_target, |sys| sys.matches_submit_replay(store, state, node))
    }

    /// Dispatches a replayed pre-hydration `Submit` event to the matching plugin for `node`.
    #[inline] #[allow(clippy::too_many_arguments)]
    pub fn push_submit_replay(&self, store: &NodeStore, state: &crate::events::WebEventState, surface_id: SurfaceId, node: NodeId, timestamp: TimestampUs, value: &str, events: &mut EventBatchBuf) -> bool {
        self.any_in_mask(self.submit_target, |sys| sys.matches_submit_replay(store, state, node) && sys.push_submit_replay(surface_id, node, timestamp, value, events))
    }

    /// Returns `true` when any value-control plugin currently has an active IME composition.
    #[inline]
    pub fn is_composing(&self) -> bool { self.any_in_mask(self.value_control, |sys| sys.is_composing()) }
    /// Returns the bitmask of plugin slots watching changes to `slot`.
    #[inline] pub fn watchers_of(&self, slot: TableSlot) -> u128 { self.slots.watchers_of(slot) }
    /// Returns all registered plugin slots in descending priority order.
    #[inline] pub fn order_slots(&self) -> &[TableSlot] { self.slots.order_slots() }
    /// Returns `true` when a plugin is registered for `slot`.
    #[inline] pub fn contains(&self, slot: TableSlot) -> bool { self.slots.get(slot).is_some() }
    /// Looks up the plugin registered for `slot`, if any.
    #[inline] pub(crate) fn get(&self, slot: TableSlot) -> Option<&Arc<dyn WebTableEntry>> { self.slots.get(slot) }

    /// Calls `f` for every system declaring [`WebTableCaps::FRAME_HOOKS`] (priority order).
    #[cfg(target_arch = "wasm32")]
    pub(crate) fn for_each_frame_hook(&self, mut f: impl FnMut(&dyn WebTableEntry)) {
        if self.frame_hooks == 0 {
            return;
        }
        for &slot in self.order_slots() {
            if self.frame_hooks & slot.bit() != 0
                && let Some(sys) = self.get(slot)
            {
                f(sys.as_ref());
            }
        }
    }
    /// Iterates over registered plugins in descending priority order.
    #[cfg(target_arch = "wasm32")]
    #[inline] pub(crate) fn iter(&self) -> WebTableSystemsIter<'_> { self.slots.iter() }

    /// Returns the bitmask of registered plugin slots currently attached to `node`.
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
    #[cfg(feature = "ssr")]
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
    #[cfg(feature = "ssr")]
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
    pub(crate) fn for_each_in_mask(&self, mask: u128, f: impl FnMut(&Arc<dyn WebTableEntry>)) {
        self.slots.for_each_in_mask(mask, f);
    }

    /// First `Some(R)` returned by `f` across `mask` in descending `priority()` order (0/1-bit fast path).
    #[inline]
    pub(crate) fn find_map_in_mask<R>(&self, mask: u128, f: impl FnMut(&Arc<dyn WebTableEntry>) -> Option<R>) -> Option<R> {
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
        if let Some(tag) = super::role_tag::core_role_tag(store, node) {
            return (tag, None);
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
