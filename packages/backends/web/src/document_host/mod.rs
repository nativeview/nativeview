//! Per-document coordination of every NV surface mounted into one browser document, whichever
//! wasm module (docs host, lazily loaded island bundle) owns it ([INV:web-document-host]).
//!
//! The only shared state is a tiny versioned rendezvous record stored on the `Document` itself
//! (`document.__nvHost`, protocol [`DOCUMENT_HOST_PROTOCOL`]): plain JS values and functions, no
//! JSON. All behavior lives in this crate, compiled into every module, so it is single-sourced:
//!
//! - **Stylesheets** (`cascade`): one cascade (`base -> structural -> media -> state tiers`) per
//!   document; rules are content-addressed by their 16-hex `xxh64` and inserted once whichever
//!   surface compiled them. The shared cascade is append-only (never shrinks on island unmount) and
//!   bounded by distinct compiled style hashes. Per-surface sheet sets would let a later surface's
//!   duplicate structural rule override an earlier surface's `@media` or state rule of equal
//!   specificity.
//! - **Keys** (`keys`): one `window` `keydown` listener dispatches child-first through the surface
//!   tree ([`plan_key_route`] over DOM containment of the registered mount roots): the innermost
//!   registered surface containing the target, else the surface focus last entered, else the
//!   outermost surface, then each enclosing surface until one consumes the key: an interceptor,
//!   Enter-submit, declarative shortcut or widget key handled it, it called `preventDefault()`, or
//!   it raised a close request for one of the surface's overlays
//!   ([INV:web-key-arbitration-child-first]). Mount roots of islands still loading never register,
//!   so they never swallow keys their host would handle.
//! - **Ownership**: each mount root carries [`MOUNT_ROOT_ATTR`]; a surface ignores pointer, input,
//!   focus, drag and scroll events whose target lies inside a nested surface, and resolves DOM ids
//!   only inside its own tree ([INV:web-surface-event-ownership]).
//! - **Isolation**: a scoped mount root carries [`MOUNT_ROOT_SCOPE_ATTR`]; its DOM ids, IDREFs and
//!   anchor names are prefixed with it ([`crate::id_scope`], [INV:web-multi-surface-isolation]).
//! - **Pre-hydration replay**: `<script data-nv-replay>` registers one drain per mount id
//!   (`__nvHost.replay[mountId]`).
//! - **Channels**: retained typed byte channels (`__nvHost.channels`, ids of
//!   `nativeview_interop::channel`, e.g. `CHANNEL_ID_THEME` carrying a 12-byte `RawThemeSnapshot`): the
//!   host page publishes, islands subscribe; payloads are copied across modules, never JSON.
//! - **Capabilities**: `__nvHost.caps`, the names of the [`crate::caps::WebCaps`] the first module
//!   probed; later modules adopt them instead of probing again, and devtools can read them.

/// Version of the `document.__nvHost` rendezvous record. Bump on any field or signature change.
pub const DOCUMENT_HOST_PROTOCOL: u32 = 3;

/// Attribute stamped (empty value) on every NV mount root. Event walks from a target stop at the
/// first one they meet, so a parent never sees a nested surface's nodes.
pub const MOUNT_ROOT_ATTR: &str = "data-nv-root";

/// Sentinel attribute stamped on an `OverlayLayer::Toast` element while portaled inside a live
/// `:modal` `<dialog>` so DOM reconciliation neither detaches it from the modal nor yanks it back
/// into the inert background tree.
pub const PORTALED_TOAST_ATTR: &str = "data-nv-portaled-toast";
/// CSS selector matching any mount root ([`MOUNT_ROOT_ATTR`]).
pub const MOUNT_ROOT_SELECTOR: &str = "[data-nv-root]";
/// Mount-root attribute naming the surface's DOM id prefix ([`crate::id_scope`]); absent on the
/// page surface, whose ids stay document-global.
pub const MOUNT_ROOT_SCOPE_ATTR: &str = "data-nv-scope";

/// Key handler disposition returned to the document key dispatcher: bubble to the parent surface.
pub const KEY_UNCONSUMED: u8 = 0;
/// Key was consumed (interceptor, Enter-submit, shortcut, widget key, `preventDefault()`, or
/// overlay close request): the route stops.
pub const KEY_CONSUMED: u8 = 1;

/// Child-first key route over `n` registered surfaces, written into `out` (cleared first): the
/// innermost surface whose root contains the key target (`target_in(i)`), else `fallback` (the
/// surface focus last entered), else the first outermost surface; then each enclosing surface.
/// `contains(a, b)`: root `a` strictly contains root `b`. Containment of distinct DOM roots is a
/// strict partial order, so the walk always terminates and visits each surface at most once.
pub fn plan_key_route(
    n: usize,
    target_in: impl Fn(usize) -> bool,
    fallback: Option<usize>,
    contains: impl Fn(usize, usize) -> bool,
    out: &mut Vec<usize>,
) {
    out.clear();
    let innermost = (0..n)
        .filter(|&i| target_in(i))
        .find(|&i| !(0..n).any(|j| j != i && target_in(j) && contains(i, j)));
    let outermost = || (0..n).find(|&i| !(0..n).any(|j| j != i && contains(j, i)));
    let Some(mut cur) = innermost.or(fallback.filter(|&f| f < n)).or_else(outermost) else {
        return;
    };
    loop {
        out.push(cur);
        let parent = (0..n)
            .filter(|&j| j != cur && contains(j, cur))
            .find(|&j| !(0..n).any(|k| k != j && k != cur && contains(j, k) && contains(k, cur)));
        match parent {
            Some(p) if !out.contains(&p) => cur = p,
            _ => return,
        }
    }
}

pub mod scope;

#[cfg(target_arch = "wasm32")]
mod portaled_toasts {
    use std::cell::RefCell;

    /// Thread-local set of live, connected DOM elements tracked entirely in Rust state
    /// (`[INV:web-no-dom-readback]`), pruning disconnected entries on mutation.
    #[derive(Default)]
    pub struct ConnectedElementSet(RefCell<Vec<web_sys::Element>>);

    impl ConnectedElementSet {
        /// Creates an empty element set usable inside `thread_local!`.
        pub const fn new() -> Self {
            Self(RefCell::new(Vec::new()))
        }

        /// Inserts `el` if not already tracked and prunes disconnected elements.
        pub fn insert(&self, el: &web_sys::Element) {
            let mut list = self.0.borrow_mut();
            list.retain(|e| e.is_connected());
            if !list.iter().any(|e| e == el) {
                list.push(el.clone());
            }
        }

        /// Removes `el` and prunes disconnected elements.
        pub fn remove(&self, el: &web_sys::Element) {
            self.0.borrow_mut().retain(|e| e != el && e.is_connected());
        }

        /// Returns `true` when `el` is currently tracked.
        pub fn contains(&self, el: &web_sys::Element) -> bool {
            self.0.borrow().iter().any(|e| e == el)
        }
    }

    thread_local! {
        static PORTALED_TOASTS: ConnectedElementSet = const { ConnectedElementSet::new() };
    }

    /// Records `el` as an actively portaled modal toast element in Rust state (`[INV:web-no-dom-readback]`).
    pub fn mark_portaled_toast(el: &web_sys::Element) {
        PORTALED_TOASTS.with(|set| set.insert(el));
    }

    /// Clears `el` from the Rust-tracked portaled modal toast set.
    pub fn unmark_portaled_toast(el: &web_sys::Element) {
        PORTALED_TOASTS.with(|set| set.remove(el));
    }

    /// Returns `true` when `el` is currently tracked as a portaled modal toast (zero DOM attribute readback).
    pub fn is_portaled_toast(el: &web_sys::Element) -> bool {
        PORTALED_TOASTS.with(|set| set.contains(el))
    }
}

#[cfg(target_arch = "wasm32")]
pub use portaled_toasts::{
    ConnectedElementSet, is_portaled_toast, mark_portaled_toast, unmark_portaled_toast,
};

#[cfg(target_arch = "wasm32")]
mod cascade;
#[cfg(target_arch = "wasm32")]
mod keys;
#[cfg(target_arch = "wasm32")]
mod palette;
#[cfg(target_arch = "wasm32")]
mod wasm;
#[cfg(target_arch = "wasm32")]
pub(crate) use cascade::flush_document_styles;
#[cfg(target_arch = "wasm32")]
pub use cascade::create_style_element;
#[cfg(target_arch = "wasm32")]
pub(crate) use keys::{is_surface_key_recipient, register_key_surface, KeySurfaceRegistration};
#[cfg(target_arch = "wasm32")]
pub(crate) use wasm::{clear_shared_caps, publish_caps, shared_caps};
#[cfg(target_arch = "wasm32")]
pub(crate) use palette::PaletteSheet;
#[cfg(target_arch = "wasm32")]
pub use wasm::{
    discard_replay, find_owned_by_id, owned_target, publish_channel, subscribe_channel,
    subscribe_channel_bytes, ChannelHandler, ChannelSubscription,
};

#[cfg(test)]
mod tests {
    use super::*;

    /// Surfaces as `(parent, contains_target)`; `contains(a, b)` walks `b`'s parents.
    fn route(tree: &[(Option<usize>, bool)], fallback: Option<usize>) -> Vec<usize> {
        let contains = |a: usize, b: usize| {
            let mut cur = tree[b].0;
            while let Some(p) = cur {
                if p == a {
                    return true;
                }
                cur = tree[p].0;
            }
            false
        };
        let mut out = Vec::new();
        plan_key_route(tree.len(), |i| tree[i].1, fallback, contains, &mut out);
        out
    }

    #[test]
    fn target_inside_nested_island_routes_child_then_parent() {
        // 0 = docs page, 1 = island inside docs, 2 = sibling island.
        let tree = [(None, true), (Some(0), true), (Some(0), false)];
        assert_eq!(route(&tree, Some(0)), [1, 0]);
    }

    #[test]
    fn deep_nesting_bubbles_through_every_ancestor_in_order() {
        let tree = [(None, true), (Some(0), true), (Some(1), true), (Some(2), true)];
        assert_eq!(route(&tree, None), [3, 2, 1, 0]);
    }

    #[test]
    fn body_target_uses_focus_owner_then_its_ancestors() {
        let tree = [(None, false), (Some(0), false), (Some(0), false)];
        assert_eq!(route(&tree, Some(2)), [2, 0]);
        assert_eq!(route(&tree, Some(0)), [0]);
    }

    #[test]
    fn no_target_and_no_owner_falls_back_to_the_outermost_surface() {
        // Registration order puts the island first; the page (outermost) still gets the key.
        let tree = [(Some(1), false), (None, false)];
        assert_eq!(route(&tree, None), [1]);
        assert_eq!(route(&tree, Some(9)), [1], "stale owner index past the registry");
        assert!(route(&[], Some(0)).is_empty());
    }

    #[test]
    fn target_in_an_unregistered_loading_island_routes_to_its_registered_host() {
        // The pending island's root is not registered: only the page contains the target.
        let tree = [(None, true)];
        assert_eq!(route(&tree, None), [0]);
    }

    #[test]
    fn sibling_roots_never_receive_each_others_keys() {
        // Two top-level apps side by side (no common NV ancestor).
        let tree = [(None, false), (None, true)];
        assert_eq!(route(&tree, Some(0)), [1]);
    }

    #[test]
    fn deep_routes_are_never_truncated() {
        let tree: Vec<_> = (0..40usize).map(|i| (i.checked_sub(1), true)).collect();
        let r = route(&tree, None);
        assert_eq!(r, (0..40).rev().collect::<Vec<_>>());
    }
}
