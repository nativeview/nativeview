//! Per-document coordination of every NVE surface mounted into one browser document, whichever
//! wasm module (docs host, lazily loaded island bundle) owns it ([INV:web-document-host]).
//!
//! The only shared state is a tiny versioned rendezvous record stored on the `Document` itself
//! (`document.__nveHost`, protocol [`DOCUMENT_HOST_PROTOCOL`]): plain JS values and functions, no
//! JSON. All behavior lives in this crate, compiled into every module, so it is single-sourced:
//!
//! - **Stylesheets**: one cascade (`base -> structural -> media -> state tiers`) per document; rules
//!   are content-addressed and inserted once whichever surface compiled them. The shared cascade is
//!   append-only (never shrinks on island unmount) and bounded by distinct compiled style hashes.
//!   Per-surface sheet sets would let a later surface's duplicate structural rule override an
//!   earlier surface's `@media` or state rule of equal specificity.
//! - **Keys**: one `window` `keydown` listener dispatches child-first through the surface tree
//!   (derived from DOM containment of the mount roots): the innermost surface containing the
//!   target, else the surface focus last entered, then each enclosing surface until one consumes
//!   the key: an interceptor, Enter-submit, declarative shortcut or widget key handled it, or it
//!   raised a close request for one of the surface's overlays
//!   ([INV:web-key-arbitration-child-first]).
//! - **Ownership**: each mount root carries [`MOUNT_ROOT_ATTR`]; a surface ignores pointer, input,
//!   focus, drag and scroll events whose target lies inside a nested surface
//!   ([INV:web-surface-event-ownership]).
//! - **Pre-hydration replay**: `<script data-nve-replay>` registers one drain per mount id
//!   (`__nveHost.replay[mountId]`).
//! - **Channels**: retained typed byte channels (`__nveHost.channels`, ids of
//!   `nve_interop::channel`, e.g. theme = 1 carrying a 12-byte `RawThemeSnapshot`): the host page
//!   publishes, islands subscribe; payloads are copied across modules, never JSON.

/// Version of the `document.__nveHost` rendezvous record. Bump on any field or signature change.
pub const DOCUMENT_HOST_PROTOCOL: u32 = 1;

/// Attribute stamped on every NVE mount root (value: the mount generation). Event walks from a
/// target stop at the first one they meet, so a parent never sees a nested surface's nodes.
pub const MOUNT_ROOT_ATTR: &str = "data-nve-root";
/// CSS selector matching any mount root ([`MOUNT_ROOT_ATTR`]).
pub const MOUNT_ROOT_SELECTOR: &str = "[data-nve-root]";

/// Upper bound of NVE surfaces mounted into one document that key routing walks (docs page +
/// islands + popups); a deeper nesting is a programming error, routing stops there.
pub const MAX_ROUTED_SURFACES: usize = 16;

/// Key handler disposition returned to the document key dispatcher.
pub const KEY_UNCONSUMED: u8 = 0;
/// Key was consumed (interceptor, Enter-submit, shortcut, widget key, or overlay close request).
pub const KEY_CONSUMED: u8 = 1;
/// Key was not consumed, but if no enclosing surface consumes it, the dispatcher should call
/// `preventDefault()` once at route end (e.g. `Escape` with no overlay to close).
pub const KEY_UNCONSUMED_PREVENT_ESCAPE: u8 = 2;

/// Child-first key route over `n` registered surfaces: the innermost surface whose root contains
/// the key target (`target_in(i)`), else `fallback` (the surface focus last entered, else the first
/// registered), followed by each enclosing surface. `contains(a, b)`: root `a` strictly contains
/// root `b`. Writes indices into `out` and returns the route length.
pub fn plan_key_route(
    n: usize,
    target_in: impl Fn(usize) -> bool,
    fallback: Option<usize>,
    contains: impl Fn(usize, usize) -> bool,
    out: &mut [usize; MAX_ROUTED_SURFACES],
) -> usize {
    let n = n.min(MAX_ROUTED_SURFACES);
    let innermost = (0..n)
        .filter(|&i| target_in(i))
        .find(|&i| !(0..n).any(|j| j != i && target_in(j) && contains(i, j)));
    let Some(mut cur) = innermost.or(fallback.filter(|&f| f < n)) else {
        return 0;
    };
    let mut len = 0;
    loop {
        out[len] = cur;
        len += 1;
        let parent = (0..n)
            .filter(|&j| j != cur && contains(j, cur))
            .find(|&j| !(0..n).any(|k| k != j && k != cur && contains(j, k) && contains(k, cur)));
        match parent {
            Some(p) if len < MAX_ROUTED_SURFACES => cur = p,
            _ => return len,
        }
    }
}

#[cfg(target_arch = "wasm32")]
#[path = "document_host_wasm.rs"]
mod wasm;
#[cfg(target_arch = "wasm32")]
pub(crate) use wasm::{
    flush_document_styles, register_key_surface, KeyHandler, KeySurfaceRegistration,
};
#[cfg(target_arch = "wasm32")]
pub use wasm::{publish_channel, subscribe_channel, ChannelHandler, ChannelSubscription};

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
        let mut out = [0; MAX_ROUTED_SURFACES];
        let len = plan_key_route(tree.len(), |i| tree[i].1, fallback, contains, &mut out);
        out[..len].to_vec()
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
    fn no_target_and_no_owner_routes_nowhere() {
        let tree = [(None, false)];
        assert!(route(&tree, None).is_empty());
        assert!(route(&[], Some(0)).is_empty(), "stale owner index past the registry");
    }

    #[test]
    fn sibling_roots_never_receive_each_others_keys() {
        // Two top-level apps side by side (no common NVE ancestor).
        let tree = [(None, false), (None, true)];
        assert_eq!(route(&tree, Some(0)), [1]);
    }

    #[test]
    fn route_length_is_bounded() {
        let tree: Vec<_> = (0..40usize).map(|i| (i.checked_sub(1), true)).collect();
        assert_eq!(route(&tree, None).len(), MAX_ROUTED_SURFACES);
    }
}
