//! [`PlainOverlayWebSystem`]: an `Overlay` row on an element that is neither a `<dialog>` nor a
//! `[popover]` (a headless `nativeview-primitives` overlay) joins the top-layer runtime's show
//! order, promotes into the browser top layer (`popover="manual"` + `showPopover()`), participates
//! in emulated outside-press light dismiss (`OverlayFlags::LIGHT_DISMISS` / `Popover` / `Menu`),
//! and receives close requests (`Escape`, Android back, TV Back) via [`crate::close_watch`].

use nativeview_backend_web::html::write_attr as push_attr;
use nativeview_backend_web::{WebSystemCommitCtx, WebTableCaps, WebTableSystem};
use nativeview_store::{NodeId, NodeStore, NvTable, TableSet, TableSlot};
use nativeview_tables::tables::{Accessibility, Overlay, OverlayFlags, OverlayLayer};
use nativeview_web_html::{HtmlSemantics, SemanticElement};

/// DOM attribute written on plain `Overlay` nodes describing their close-request policy for
/// `nativeview-tv-web` and external inspectors (`"closerequest"` or `"none"`).
pub(crate) const OVERLAY_CLOSE_ATTR: &str = "data-nv-overlay-close";
/// Marks a plain `Overlay` element promoted into the top layer via `popover="manual"`.
#[cfg_attr(not(target_arch = "wasm32"), allow(dead_code))]
pub(crate) const PLAIN_POPOVER_ATTR: &str = "data-nv-plain-popover";

/// `WebTableSystem` plugin for [`Overlay`] rows on plain elements (no `<dialog>` / `[popover]`
/// `HtmlSemantics`, which [`crate::HtmlSemanticsWebSystem`] drives).
#[derive(Debug, Default, Clone, Copy)]
pub struct PlainOverlayWebSystem;

/// Extracted live state of a plain [`Overlay`] row.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct PlainOverlayState<'a> {
    pub(crate) open: bool,
    pub(crate) escapable: bool,
    pub(crate) light_dismiss: bool,
    pub(crate) modal: bool,
    pub(crate) toast: bool,
    pub(crate) anchor_id: &'a str,
}

impl PlainOverlayState<'_> {
    /// Canonical `data-nv-overlay-close` value while open (`None` when closed or passive).
    #[inline]
    pub(crate) const fn close_policy_attr(self) -> Option<&'static str> {
        if !self.open {
            None
        } else if self.escapable {
            Some("closerequest")
        } else if self.modal {
            Some("none")
        } else {
            None
        }
    }
}

/// Whether `node`'s `HtmlSemantics` renders a native top-layer element (it owns the overlay).
fn is_native_overlay(store: &NodeStore, node: NodeId) -> bool {
    store
        .try_row::<HtmlSemantics>(node)
        .is_some_and(|r| r.popover().is_some() || r.element() == Some(SemanticElement::Dialog))
}

/// Extracts [`PlainOverlayState`] for a plain `Overlay` row.
pub(crate) fn plain_overlay_state(store: &NodeStore, node: NodeId) -> Option<PlainOverlayState<'_>> {
    let ov = store.try_row::<Overlay>(node)?;
    let options = ov.options();
    let layer = ov.layer();
    let modal = layer == OverlayLayer::Modal
        || store
            .try_row::<Accessibility>(node)
            .is_some_and(|a| a.modal());
    Some(PlainOverlayState {
        open: options.contains(OverlayFlags::OPEN),
        escapable: options.closes_on_escape(),
        light_dismiss: options.light_dismiss_on(layer),
        modal,
        toast: layer == OverlayLayer::Toast,
        anchor_id: ov.anchor_id(),
    })
}

impl WebTableSystem for PlainOverlayWebSystem {
    fn slot(&self) -> TableSlot {
        Overlay::slot()
    }

    fn capabilities(&self) -> WebTableCaps {
        WebTableCaps::SSR_ATTRS | WebTableCaps::INLINE_CSS | WebTableCaps::REMOVE_NODE
    }

    fn watched_slots(&self) -> TableSet {
        TableSet(Accessibility::slot().bit())
    }

    fn write_ssr_attrs(&self, store: &NodeStore, node: NodeId, _id_scope: Option<&str>, out: &mut String) {
        if is_native_overlay(store, node) {
            return;
        }
        if let Some(policy) = plain_overlay_state(store, node).and_then(PlainOverlayState::close_policy_attr) {
            push_attr(OVERLAY_CLOSE_ATTR, policy, out);
        }
    }

    fn write_inline_css(&self, store: &NodeStore, node: NodeId, out: &mut String) {
        if !is_native_overlay(store, node) {
            crate::semantics::write_backdrop_css(store, node, out);
        }
    }

    fn commit_node(&self, ctx: &mut WebSystemCommitCtx<'_>, store: &NodeStore, node: NodeId, _dirty_words: u32) {
        if is_native_overlay(store, node) {
            return;
        }
        match plain_overlay_state(store, node).and_then(PlainOverlayState::close_policy_attr) {
            Some(policy) => ctx.set_attr(node, OVERLAY_CLOSE_ATTR, policy),
            None => ctx.remove_attr(node, OVERLAY_CLOSE_ATTR),
        }
        ctx.request_connected_sync(node);
    }

    #[cfg(target_arch = "wasm32")]
    fn sync_connected(&self, store: &NodeStore, node: NodeId, el: &web_sys::Element) {
        if is_native_overlay(store, node) {
            return;
        }
        match plain_overlay_state(store, node) {
            Some(state) => live::sync_plain_overlay(state, el),
            None => live::untrack_plain_overlay(el),
        }
    }

    fn remove_node(&self, ctx: &mut WebSystemCommitCtx<'_>, _node: NodeId) {
        #[cfg(target_arch = "wasm32")]
        if let Some(el) = ctx.live_element {
            live::untrack_plain_overlay(el);
        }
        #[cfg(not(target_arch = "wasm32"))]
        let _ = ctx;
    }

    fn reset(&self) {
        #[cfg(target_arch = "wasm32")]
        crate::top_layer::prune_disconnected_overlays();
    }
}

#[cfg(target_arch = "wasm32")]
pub(crate) use live::{demote_plain_popover, is_plain_popover};

#[cfg(target_arch = "wasm32")]
mod live {
    use super::{PLAIN_POPOVER_ATTR, PlainOverlayState};
    use crate::close_watch::{TopLayerKind, close_owner};
    use crate::overlay::{app_sync, find_scoped_in_surface, nv_sync_popover_state};
    use crate::top_layer::{OpenMode, TOP_LAYER, track};

    thread_local! {
        static PLAIN_POPOVERS: nativeview_backend_web::document_host::ConnectedElementSet =
            const { nativeview_backend_web::document_host::ConnectedElementSet::new() };
    }

    pub(crate) fn is_plain_popover(el: &web_sys::Element) -> bool {
        PLAIN_POPOVERS.with(|set| set.contains(el))
    }

    fn mark_plain_popover(el: &web_sys::Element) {
        PLAIN_POPOVERS.with(|set| set.insert(el));
    }

    fn unmark_plain_popover(el: &web_sys::Element) {
        PLAIN_POPOVERS.with(|set| set.remove(el));
    }

    /// Promotes a plain `Overlay` element into the browser top layer via `popover="manual"`.
    /// Removes `popover` if `showPopover()` fails or is cancelled so `.nv[popover]:not(:popover-open)`
    /// never hides the element.
    fn promote_plain_popover(el: &web_sys::Element, anchor_el: Option<&web_sys::Element>, modal: bool) {
        let caps = nativeview_backend_web::web_caps();
        if !caps.has(nativeview_backend_web::WebCap::Popover) || !el.is_connected() {
            return;
        }
        let tracked_native = TOP_LAYER.with(|c| c.borrow().open.iter().any(|o| &o.el == el && !o.mode.plain));
        if tracked_native && !is_plain_popover(el) {
            return;
        }
        if el.set_attribute("popover", "manual").is_ok() {
            nv_sync_popover_state(el, true, anchor_el);
            if el.matches(":popover-open").unwrap_or(false) {
                let _ = el.set_attribute(PLAIN_POPOVER_ATTR, if modal { "modal" } else { "true" });
                mark_plain_popover(el);
            } else {
                unmark_plain_popover(el);
                let _ = el.remove_attribute("popover");
                let _ = el.remove_attribute(PLAIN_POPOVER_ATTR);
            }
        }
    }

    /// Reverts a plain `Overlay` element's top-layer promotion (`hidePopover()` + remove attrs).
    pub(crate) fn demote_plain_popover(el: &web_sys::Element) {
        if is_plain_popover(el) {
            unmark_plain_popover(el);
            nv_sync_popover_state(el, false, None);
            let _ = el.remove_attribute("popover");
            let _ = el.remove_attribute(PLAIN_POPOVER_ATTR);
        }
    }

    /// Tracks an `Overlay` row rendered on a plain element (no `HtmlSemantics`): promotes it into
    /// the top layer (`popover="manual"`), runs emulated light dismiss when configured, and joins
    /// close-request routing ([`crate::close_watch`]).
    pub(super) fn sync_plain_overlay(state: PlainOverlayState<'_>, el: &web_sys::Element) {
        app_sync(|| {
            if state.open {
                let anchor_el = find_scoped_in_surface(el, state.anchor_id);
                promote_plain_popover(el, anchor_el.as_ref(), state.modal);
                let caps = nativeview_backend_web::web_caps();
                let close = close_owner(TopLayerKind::Plain, state.escapable, state.modal, caps);
                let mode = OpenMode {
                    light_dismiss: state.light_dismiss,
                    modal: state.modal,
                    toast: state.toast,
                    emulated: state.light_dismiss,
                    close,
                    plain: true,
                };
                track(el, Some(mode), state.anchor_id);
            } else {
                demote_plain_popover(el);
                track(el, None, "");
            }
        });
    }

    /// Forgets a plain overlay element that unmounts or stops being an overlay; a `<dialog>` /
    /// `[popover]` the semantics system tracks is left to it.
    pub(super) fn untrack_plain_overlay(el: &web_sys::Element) {
        let plain = is_plain_popover(el)
            || TOP_LAYER.with(|cell| cell.borrow().open.iter().any(|o| &o.el == el && o.mode.plain));
        if plain {
            app_sync(|| {
                demote_plain_popover(el);
                track(el, None, "");
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use nativeview_store::{ChangeSet, NodeStore};
    use nativeview_tables::tables::{Accessibility, Overlay, OverlayFlags, OverlayLayer};
    use nativeview_web_html::{HtmlSemantics, PopoverMode, SemanticElement};

    use super::{PlainOverlayState, is_native_overlay, plain_overlay_state};

    #[test]
    fn plain_rows_report_full_overlay_state_and_native_rows_are_skipped() {
        let mut store = NodeStore::new();
        let mut changes = ChangeSet::default();
        let mut tx = store.tx();
        let [plain, modal, a11y_modal, manual, toast, dialog, popover, bare] =
            std::array::from_fn(|_| tx.create());
        tx.edit::<Overlay>(plain)
            .layer(OverlayLayer::Popover)
            .anchor_id("trigger-1")
            .options(OverlayFlags::OPEN | OverlayFlags::CLOSE_ON_ESCAPE);
        tx.edit::<Overlay>(modal)
            .layer(OverlayLayer::Modal)
            .options(OverlayFlags::OPEN | OverlayFlags::LIGHT_DISMISS);
        tx.edit::<Overlay>(a11y_modal)
            .layer(OverlayLayer::Popover)
            .options(OverlayFlags::OPEN | OverlayFlags::CLOSE_ON_ESCAPE);
        tx.edit::<Accessibility>(a11y_modal).modal(true);
        tx.edit::<Overlay>(manual)
            .layer(OverlayLayer::Popover)
            .options(OverlayFlags::OPEN | OverlayFlags::CLOSE_ON_ESCAPE | OverlayFlags::MANUAL);
        tx.edit::<Overlay>(toast)
            .layer(OverlayLayer::Toast)
            .options(OverlayFlags::OPEN | OverlayFlags::MANUAL);
        tx.edit::<Overlay>(dialog).layer(OverlayLayer::Modal).options(OverlayFlags::OPEN);
        tx.edit::<HtmlSemantics>(dialog).element(Some(SemanticElement::Dialog));
        tx.edit::<Overlay>(popover).options(OverlayFlags::OPEN);
        tx.edit::<HtmlSemantics>(popover).popover(Some(PopoverMode::Auto));
        tx.edit::<HtmlSemantics>(bare).element(Some(SemanticElement::Nav));
        tx.commit_into(&mut changes);

        let st_plain = plain_overlay_state(&store, plain).expect("plain");
        assert_eq!(
            st_plain,
            PlainOverlayState {
                open: true,
                escapable: true,
                light_dismiss: true,
                modal: false,
                toast: false,
                anchor_id: "trigger-1",
            }
        );
        assert_eq!(st_plain.close_policy_attr(), Some("closerequest"));

        let st_modal = plain_overlay_state(&store, modal).expect("modal");
        assert_eq!(
            st_modal,
            PlainOverlayState {
                open: true,
                escapable: false,
                light_dismiss: true,
                modal: true,
                toast: false,
                anchor_id: "",
            }
        );
        assert_eq!(st_modal.close_policy_attr(), Some("none"));

        let st_a11y = plain_overlay_state(&store, a11y_modal).expect("a11y_modal");
        assert!(st_a11y.modal && st_a11y.escapable && st_a11y.light_dismiss);
        assert_eq!(st_a11y.close_policy_attr(), Some("closerequest"));

        let st_manual = plain_overlay_state(&store, manual).expect("manual");
        assert!(!st_manual.escapable && !st_manual.light_dismiss, "MANUAL never closes or light-dismisses");
        assert_eq!(st_manual.close_policy_attr(), None);

        let st_toast = plain_overlay_state(&store, toast).expect("toast");
        assert!(st_toast.toast && !st_toast.light_dismiss && !st_toast.escapable);
        assert_eq!(st_toast.close_policy_attr(), None);

        assert_eq!(plain_overlay_state(&store, bare), None);
        assert!(!is_native_overlay(&store, plain));
        assert!(!is_native_overlay(&store, bare), "a <nav> is no top-layer element");
        assert!(is_native_overlay(&store, dialog));
        assert!(is_native_overlay(&store, popover));
    }
}
