//! [`HtmlSemanticsWebSystem`]: semantic element tags, `open` / `closedby` / `popover` attributes,
//! and the native `<dialog>` / `[popover]` top-layer state they drive (see [`crate::overlay`]).

use nativeview_abi::ColorRgba;
use nativeview_backend_web::css::WriteCss;
use nativeview_backend_web::html::write_attr as push_attr;
use nativeview_backend_web::{ResolvedNodeStyle, WebSystemCommitCtx, WebTableCaps, WebTableSystem};
use nativeview_tables::tables::{Accessibility, Overlay, OverlayFlags, OverlayLayer};
use nativeview_store::{NodeId, NodeStore, NvTable, TableSet, TableSlot};
use nativeview_web_html::HtmlSemantics;

#[cfg(target_arch = "wasm32")]
use crate::overlay;

/// `WebTableSystem` plugin for [`HtmlSemantics`] (`nv.html.semantics`).
#[derive(Debug, Default, Clone, Copy)]
pub struct HtmlSemanticsWebSystem;

/// `--nv-backdrop:<color>;` (read by `dialog.nv::backdrop`) for an overlay painting a scrim
/// (`Modal` layer or `BACKDROP_SCRIM`), from its `Overlay::backdrop_color`.
pub(crate) fn write_backdrop_css(store: &NodeStore, node: NodeId, out: &mut String) {
    let Some(ov) = store.try_row::<Overlay>(node) else {
        return;
    };
    if ov.layer() != OverlayLayer::Modal && !ov.options().contains(OverlayFlags::BACKDROP_SCRIM) {
        return;
    }
    let color = ColorRgba::from(ov.backdrop_color());
    out.push_str("--nv-backdrop:");
    color.write_css(out);
    out.push(';');
    if color.a == 0 {
        out.push_str("--nv-backdrop-filter:none;");
    } else if color.a < 140 {
        let blur_px = 2.0 * (f32::from(color.a) / 140.0);
        out.push_str("--nv-backdrop-filter:blur(");
        nativeview_backend_web::css::write_px(blur_px, out);
        out.push_str(");");
    }
}

impl WebTableSystem for HtmlSemanticsWebSystem {
    fn slot(&self) -> TableSlot {
        HtmlSemantics::slot()
    }

    fn priority(&self) -> u8 {
        60
    }

    fn capabilities(&self) -> WebTableCaps {
        WebTableCaps::TAG
            | WebTableCaps::STYLE
            | WebTableCaps::STYLE_BY_ROW
            | WebTableCaps::SSR_ATTRS
            | WebTableCaps::INLINE_CSS
            | WebTableCaps::REMOVE_NODE
    }

    fn tag_name<'a>(&self, store: &'a NodeStore, node: NodeId) -> Option<&'a str> {
        let row = store.try_row::<HtmlSemantics>(node)?;
        if let Some(el) = row.element() {
            return Some(el.as_html_tag());
        }
        row.popover().map(|_| "div")
    }

    fn write_ssr_attrs(&self, store: &NodeStore, node: NodeId, _id_scope: Option<&str>, out: &mut String) {
        let Some(row) = store.try_row::<HtmlSemantics>(node) else {
            return;
        };
        let is_dialog = self.tag_name(store, node) == Some("dialog");
        let overlay_open = store
            .try_row::<Overlay>(node)
            .map(|ov| ov.options().contains(OverlayFlags::OPEN));
        let effective_open = if is_dialog {
            overlay_open.unwrap_or(row.open())
        } else {
            row.open()
        };
        let effective_data_nv_open = if !is_dialog && row.popover().is_some() {
            overlay_open.unwrap_or(row.data_nv_open())
        } else {
            row.data_nv_open()
        };
        if effective_open {
            out.push_str(" open");
        }
        if let Some(cb) = row.closed_by() {
            push_attr("closedby", cb.as_html_attr(), out);
        }
        if let Some(pop) = row.popover() {
            push_attr("popover", pop.as_html_attr(), out);
        }
        if let Some(pa) = row.popover_action() {
            push_attr("popovertargetaction", pa.as_html_attr(), out);
        }
        if effective_data_nv_open {
            push_attr("data-nv-open", "true", out);
        }
    }

    fn resolve_style(&self, store: &NodeStore, node: NodeId, _: Option<&str>, out: &mut ResolvedNodeStyle) {
        if self.tag_name(store, node) == Some("details") {
            // The browser owns the open state, including on script-free pages.
            out.push_at_rule("nv-details-content", concat!(
                "@supports (interpolate-size:allow-keywords) and selector(details::details-content){",
                "@media (prefers-reduced-motion:no-preference){",
                "details.nv::details-content{interpolate-size:allow-keywords;block-size:0;overflow:clip;",
                "transition:block-size .22s ease-out,content-visibility .22s allow-discrete}",
                "details.nv[open]::details-content{block-size:auto}}}",
            ));
        }
    }

    fn write_inline_css(&self, store: &NodeStore, node: NodeId, out: &mut String) {
        write_backdrop_css(store, node, out);
    }

    /// `Accessibility::modal` decides `showModal()` vs `show()`, and `Overlay` drives top-layer
    /// open/modal state: editing or detaching either table re-syncs `HtmlSemantics`.
    fn watched_slots(&self) -> TableSet {
        TableSet(Accessibility::slot().bit() | Overlay::slot().bit())
    }

    fn commit_node(
        &self,
        ctx: &mut WebSystemCommitCtx<'_>,
        store: &NodeStore,
        node: NodeId,
        _dirty_words: u32,
    ) {
        let Some(row) = store.try_row::<HtmlSemantics>(node) else {
            return;
        };
        // A `<dialog>`'s `open` state is owned by `show()` / `showModal()` / `close()`: toggling
        // the attribute would bypass the top layer (no `:modal`, no backdrop, no inert), and a
        // stale mirrored `open` (e.g. from a retagged `<details open>`) must never be replayed.
        let is_dialog = ctx.resolved_tag(store, node) == "dialog";
        let overlay_open = store
            .try_row::<Overlay>(node)
            .map(|ov| ov.options().contains(OverlayFlags::OPEN));
        if is_dialog {
            ctx.forget_attr(node, "open");
        } else if row.open() {
            ctx.set_attr(node, "open", "");
        } else {
            ctx.remove_attr(node, "open");
        }
        if let Some(cb) = row.closed_by() {
            ctx.set_attr(node, "closedby", cb.as_html_attr());
        } else {
            ctx.remove_attr(node, "closedby");
        }
        if let Some(pop) = row.popover() {
            #[cfg(target_arch = "wasm32")]
            let pop = crate::close_watch::live_popover_mode(pop, nativeview_backend_web::web_caps());
            ctx.set_attr(node, "popover", pop.as_html_attr());
        } else {
            ctx.remove_attr(node, "popover");
        }
        if let Some(pa) = row.popover_action() {
            ctx.set_attr(node, "popovertargetaction", pa.as_html_attr());
        } else {
            ctx.remove_attr(node, "popovertargetaction");
        }
        let effective_data_nv_open = if !is_dialog && row.popover().is_some() {
            overlay_open.unwrap_or(row.data_nv_open())
        } else {
            row.data_nv_open()
        };
        if effective_data_nv_open {
            ctx.set_attr(node, "data-nv-open", "true");
        } else {
            ctx.remove_attr(node, "data-nv-open");
        }
        // Top-layer state is applied in Step 6, after child reconciliation placed (and possibly
        // moved) every element: a Step-5 move would evict a `:modal` applied any earlier.
        #[cfg(target_arch = "wasm32")]
        if is_dialog || row.popover().is_some() {
            ctx.request_connected_sync(node);
        }
    }

    #[cfg(target_arch = "wasm32")]
    fn sync_connected(&self, store: &NodeStore, node: NodeId, el: &web_sys::Element) {
        overlay::sync_overlay_state(store, node, el);
    }

    fn remove_node(&self, ctx: &mut WebSystemCommitCtx<'_>, _node: NodeId) {
        #[cfg(target_arch = "wasm32")]
        if let Some(el) = ctx.live_element {
            overlay::cleanup_removed_overlay(el);
        }
        #[cfg(not(target_arch = "wasm32"))]
        let _ = ctx;
    }

    fn reset(&self) {
        #[cfg(target_arch = "wasm32")]
        crate::top_layer::prune_disconnected_overlays();
    }

    #[cfg(target_arch = "wasm32")]
    fn native_event_bridges(&self) -> &'static [nativeview_backend_web::NativeEventBridge] {
        &overlay::CLOSE_BRIDGES
    }

    #[cfg(target_arch = "wasm32")]
    fn native_event_sweep(&self) -> Option<nativeview_backend_web::NativeEventSweep> {
        Some(overlay::sweep_native_closes)
    }
}
