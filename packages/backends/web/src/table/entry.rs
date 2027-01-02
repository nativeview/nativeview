//! Crate-private type-erased dispatch trait ([`WebTableEntry`]) backing [`super::WebTableRegistry`].
//!
//! Public plugins still implement [`super::WebTableSystem`] unconditionally (zero per-module `ssr`
//! Cargo feature plumbing or unification risk). Because [`super::WebTableRegistry`] stores
//! `Arc<dyn WebTableEntry>` instead of `Arc<dyn WebTableSystem>`, SSR-only methods are omitted
//! from every plugin's vtable whenever `feature = "ssr"` is disabled, letting LTO eliminate all
//! plugin SSR code to 0 B in non-SSR `wasm32` bundles.

use nativeview_abi::{EventBatchBuf, SurfaceId, TimestampUs};
use nativeview_store::{NodeId, NodeStore, RowPatchView, TableSlot};

use super::{WebSystemCommitCtx, WebTableSystem};
use crate::stylesheet::ResolvedNodeStyle;

pub(crate) trait WebTableEntry: Send + Sync + 'static {
    fn slot(&self) -> TableSlot;
    fn priority(&self) -> u8;
    fn tag_name<'a>(&self, store: &'a NodeStore, node: NodeId) -> Option<&'a str>;
    fn namespace(&self) -> Option<&'static str>;
    #[cfg(feature = "ssr")]
    fn write_ssr_attrs_for_tag(&self, store: &NodeStore, node: NodeId, tag: &str, id_scope: Option<&str>, out: &mut String);
    #[cfg(any(feature = "ssr", all(feature = "hydrate", target_arch = "wasm32")))]
    fn write_ssr_inner(&self, store: &NodeStore, node: NodeId, id_scope: Option<&str>, out: &mut String) -> bool;
    #[cfg(feature = "ssr")]
    fn write_ssr_text(&self, store: &NodeStore, node: NodeId, out: &mut String) -> bool;
    fn tracked_events_word(&self) -> Option<u8>;
    fn control_value<'a>(&self, store: &'a NodeStore, node: NodeId) -> Option<&'a str>;
    fn on_hydrated_control(&self, node: NodeId, resolved: &str, emit_upstream: bool, surface_id: SurfaceId, events: &mut EventBatchBuf);
    fn matches_submit_replay(&self, store: &NodeStore, state: &crate::events::WebEventState, node: NodeId) -> bool;
    fn push_submit_replay(&self, surface_id: SurfaceId, node: NodeId, timestamp: TimestampUs, value: &str, events: &mut EventBatchBuf) -> bool;
    fn is_composing(&self) -> bool;
    #[cfg(target_arch = "wasm32")]
    fn on_focusout_cancel(&self, node: NodeId, el: &web_sys::Element, surface_id: SurfaceId, ts: TimestampUs, out: &mut EventBatchBuf) -> bool;
    #[cfg(target_arch = "wasm32")]
    fn sync_root_listeners(&self, ctx: &mut crate::events_dom::WebRootEventsCtx<'_>);
    #[cfg(target_arch = "wasm32")]
    fn handle_key_before_app(&self, ctx: &mut crate::events_dom::WebKeyBeforeAppCtx<'_>) -> bool;
    #[cfg(target_arch = "wasm32")]
    fn handle_key_after_app(&self, ctx: &mut crate::events_dom::WebKeyBeforeAppCtx<'_>) -> bool;
    #[cfg(feature = "ssr")]
    fn ssr_stream_slot<'a>(&self, store: &'a NodeStore, node: NodeId) -> Option<&'a str>;
    #[cfg(feature = "ssr")]
    fn is_ssr_stream_wrapper(&self, store: &NodeStore, node: NodeId) -> bool;
    #[cfg(any(target_arch = "wasm32", feature = "ssr"))]
    fn write_inline_css(&self, store: &NodeStore, node: NodeId, out: &mut String);
    fn write_structural_css(&self, store: &NodeStore, node: NodeId, id_scope: Option<&str>, out: &mut String);
    fn write_patch_css(&self, store: &NodeStore, node: Option<NodeId>, naming: crate::css::CssClassNaming, patch: RowPatchView<'_>, out: &mut String);
    fn write_patch_reduced_anim_css(&self, store: &NodeStore, node: Option<NodeId>, naming: crate::css::CssClassNaming, patch: RowPatchView<'_>, out: &mut String);
    fn resolve_patch_resources(&self, store: &NodeStore, node: NodeId, patch: RowPatchView<'_>, out: &mut ResolvedNodeStyle);
    fn class_tokens<'a>(&self, store: &'a NodeStore, node: NodeId) -> &'a str;
    fn resolve_style(&self, store: &NodeStore, node: NodeId, id_scope: Option<&str>, out: &mut ResolvedNodeStyle);
    fn commit_node(&self, ctx: &mut WebSystemCommitCtx<'_>, store: &NodeStore, node: NodeId, dirty_words: u32);
    fn remove_node(&self, ctx: &mut WebSystemCommitCtx<'_>, node: NodeId);
    fn reset(&self);
    fn trim_memory(&self, level: nativeview_abi::MemoryPressureLevel);
    #[cfg(target_arch = "wasm32")]
    fn sync_retagged_element(&self, store: &NodeStore, node: NodeId, tag: &str, el: &web_sys::Element);
    #[cfg(target_arch = "wasm32")]
    fn sync_connected(&self, store: &NodeStore, node: NodeId, el: &web_sys::Element);
    #[cfg(target_arch = "wasm32")]
    fn before_live_commit(&self, store: &NodeStore, changes: &nativeview_store::ChangeSet, live: &nativeview_abi::hash::HashMap<NodeId, web_sys::Element>);
    #[cfg(target_arch = "wasm32")]
    fn after_live_commit(&self, store: &NodeStore, live: &nativeview_abi::hash::HashMap<NodeId, web_sys::Element>);
    fn owns_tabindex(&self, store: &NodeStore, node: NodeId) -> bool;
    fn uses_stylesheet_compositor(&self, store: &NodeStore, node: NodeId) -> bool;
    #[cfg(target_arch = "wasm32")]
    fn native_event_bridges(&self) -> &'static [crate::native_events::NativeEventBridge];
    #[cfg(target_arch = "wasm32")]
    fn native_event_sweep(&self) -> Option<crate::native_events::NativeEventSweep>;
}

impl<S: WebTableSystem> WebTableEntry for S {
    #[inline] fn slot(&self) -> TableSlot { <S as WebTableSystem>::slot(self) }
    #[inline] fn priority(&self) -> u8 { <S as WebTableSystem>::priority(self) }
    #[inline] fn tag_name<'a>(&self, store: &'a NodeStore, node: NodeId) -> Option<&'a str> { <S as WebTableSystem>::tag_name(self, store, node) }
    #[inline] fn namespace(&self) -> Option<&'static str> { <S as WebTableSystem>::namespace(self) }
    #[cfg(feature = "ssr")]
    #[inline] fn write_ssr_attrs_for_tag(&self, store: &NodeStore, node: NodeId, tag: &str, id_scope: Option<&str>, out: &mut String) { <S as WebTableSystem>::write_ssr_attrs_for_tag(self, store, node, tag, id_scope, out) }
    #[cfg(any(feature = "ssr", all(feature = "hydrate", target_arch = "wasm32")))]
    #[inline] fn write_ssr_inner(&self, store: &NodeStore, node: NodeId, id_scope: Option<&str>, out: &mut String) -> bool { <S as WebTableSystem>::write_ssr_inner(self, store, node, id_scope, out) }
    #[cfg(feature = "ssr")]
    #[inline] fn write_ssr_text(&self, store: &NodeStore, node: NodeId, out: &mut String) -> bool { <S as WebTableSystem>::write_ssr_text(self, store, node, out) }
    #[inline] fn tracked_events_word(&self) -> Option<u8> { <S as WebTableSystem>::tracked_events_word(self) }
    #[inline] fn control_value<'a>(&self, store: &'a NodeStore, node: NodeId) -> Option<&'a str> { <S as WebTableSystem>::control_value(self, store, node) }
    #[inline] fn on_hydrated_control(&self, node: NodeId, resolved: &str, emit_upstream: bool, surface_id: SurfaceId, events: &mut EventBatchBuf) { <S as WebTableSystem>::on_hydrated_control(self, node, resolved, emit_upstream, surface_id, events) }
    #[inline] fn matches_submit_replay(&self, store: &NodeStore, state: &crate::events::WebEventState, node: NodeId) -> bool { <S as WebTableSystem>::matches_submit_replay(self, store, state, node) }
    #[inline] fn push_submit_replay(&self, surface_id: SurfaceId, node: NodeId, timestamp: TimestampUs, value: &str, events: &mut EventBatchBuf) -> bool { <S as WebTableSystem>::push_submit_replay(self, surface_id, node, timestamp, value, events) }
    #[inline] fn is_composing(&self) -> bool { <S as WebTableSystem>::is_composing(self) }
    #[cfg(target_arch = "wasm32")]
    #[inline] fn on_focusout_cancel(&self, node: NodeId, el: &web_sys::Element, surface_id: SurfaceId, ts: TimestampUs, out: &mut EventBatchBuf) -> bool { <S as WebTableSystem>::on_focusout_cancel(self, node, el, surface_id, ts, out) }
    #[cfg(target_arch = "wasm32")]
    #[inline] fn sync_root_listeners(&self, ctx: &mut crate::events_dom::WebRootEventsCtx<'_>) { <S as WebTableSystem>::sync_root_listeners(self, ctx) }
    #[cfg(target_arch = "wasm32")]
    #[inline] fn handle_key_before_app(&self, ctx: &mut crate::events_dom::WebKeyBeforeAppCtx<'_>) -> bool { <S as WebTableSystem>::handle_key_before_app(self, ctx) }
    #[cfg(target_arch = "wasm32")]
    #[inline] fn handle_key_after_app(&self, ctx: &mut crate::events_dom::WebKeyBeforeAppCtx<'_>) -> bool { <S as WebTableSystem>::handle_key_after_app(self, ctx) }
    #[cfg(feature = "ssr")]
    #[inline] fn ssr_stream_slot<'a>(&self, store: &'a NodeStore, node: NodeId) -> Option<&'a str> { <S as WebTableSystem>::ssr_stream_slot(self, store, node) }
    #[cfg(feature = "ssr")]
    #[inline] fn is_ssr_stream_wrapper(&self, store: &NodeStore, node: NodeId) -> bool { <S as WebTableSystem>::is_ssr_stream_wrapper(self, store, node) }
    #[cfg(any(target_arch = "wasm32", feature = "ssr"))]
    #[inline] fn write_inline_css(&self, store: &NodeStore, node: NodeId, out: &mut String) { <S as WebTableSystem>::write_inline_css(self, store, node, out) }
    #[inline] fn write_structural_css(&self, store: &NodeStore, node: NodeId, id_scope: Option<&str>, out: &mut String) { <S as WebTableSystem>::write_structural_css(self, store, node, id_scope, out) }
    #[inline] fn write_patch_css(&self, store: &NodeStore, node: Option<NodeId>, naming: crate::css::CssClassNaming, patch: RowPatchView<'_>, out: &mut String) { <S as WebTableSystem>::write_patch_css(self, store, node, naming, patch, out) }
    #[inline] fn write_patch_reduced_anim_css(&self, store: &NodeStore, node: Option<NodeId>, naming: crate::css::CssClassNaming, patch: RowPatchView<'_>, out: &mut String) { <S as WebTableSystem>::write_patch_reduced_anim_css(self, store, node, naming, patch, out) }
    #[inline] fn resolve_patch_resources(&self, store: &NodeStore, node: NodeId, patch: RowPatchView<'_>, out: &mut ResolvedNodeStyle) { <S as WebTableSystem>::resolve_patch_resources(self, store, node, patch, out) }
    #[inline] fn class_tokens<'a>(&self, store: &'a NodeStore, node: NodeId) -> &'a str { <S as WebTableSystem>::class_tokens(self, store, node) }
    #[inline] fn resolve_style(&self, store: &NodeStore, node: NodeId, id_scope: Option<&str>, out: &mut ResolvedNodeStyle) { <S as WebTableSystem>::resolve_style(self, store, node, id_scope, out) }
    #[inline] fn commit_node(&self, ctx: &mut WebSystemCommitCtx<'_>, store: &NodeStore, node: NodeId, dirty_words: u32) { <S as WebTableSystem>::commit_node(self, ctx, store, node, dirty_words) }
    #[inline] fn remove_node(&self, ctx: &mut WebSystemCommitCtx<'_>, node: NodeId) { <S as WebTableSystem>::remove_node(self, ctx, node) }
    #[inline] fn reset(&self) { <S as WebTableSystem>::reset(self) }
    #[inline] fn trim_memory(&self, level: nativeview_abi::MemoryPressureLevel) { <S as WebTableSystem>::trim_memory(self, level) }
    #[cfg(target_arch = "wasm32")]
    #[inline] fn sync_retagged_element(&self, store: &NodeStore, node: NodeId, tag: &str, el: &web_sys::Element) { <S as WebTableSystem>::sync_retagged_element(self, store, node, tag, el) }
    #[cfg(target_arch = "wasm32")]
    #[inline] fn sync_connected(&self, store: &NodeStore, node: NodeId, el: &web_sys::Element) { <S as WebTableSystem>::sync_connected(self, store, node, el) }
    #[cfg(target_arch = "wasm32")]
    #[inline] fn before_live_commit(&self, store: &NodeStore, changes: &nativeview_store::ChangeSet, live: &nativeview_abi::hash::HashMap<NodeId, web_sys::Element>) { <S as WebTableSystem>::before_live_commit(self, store, changes, live) }
    #[cfg(target_arch = "wasm32")]
    #[inline] fn after_live_commit(&self, store: &NodeStore, live: &nativeview_abi::hash::HashMap<NodeId, web_sys::Element>) { <S as WebTableSystem>::after_live_commit(self, store, live) }
    #[inline] fn owns_tabindex(&self, store: &NodeStore, node: NodeId) -> bool { <S as WebTableSystem>::owns_tabindex(self, store, node) }
    #[inline] fn uses_stylesheet_compositor(&self, store: &NodeStore, node: NodeId) -> bool { <S as WebTableSystem>::uses_stylesheet_compositor(self, store, node) }
    #[cfg(target_arch = "wasm32")]
    #[inline] fn native_event_bridges(&self) -> &'static [crate::native_events::NativeEventBridge] { <S as WebTableSystem>::native_event_bridges(self) }
    #[cfg(target_arch = "wasm32")]
    #[inline] fn native_event_sweep(&self) -> Option<crate::native_events::NativeEventSweep> { <S as WebTableSystem>::native_event_sweep(self) }
}
