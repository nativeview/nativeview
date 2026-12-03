//! Deterministic SSR rendering for [`WebStoreRenderer`] and shared core SSR attribute emission.

use crate::css::Keyword;
use core::fmt::Write as _;

use nve_tables::tables::{
    DebugId, DragDrop, Image, ImageSrc, Interaction, Layout, Link, LinkRel, LinkTarget, Overlay,
    OverlayFlags, PointerCaptureMode, PointerEvents, Scroll, StreamBoundary, TextContent, TextInput,
    Transform, Typography, Visibility, Visual, NVE_STREAM_SLOT_ATTR, NVE_STREAM_SLOT_ROLE_ATTR,
    NVE_SUSPENSE_ATTR,
};
use nve_store::{NodeId, NodeStore};

use super::{is_safe_web_url, write_transform_css, WebStoreRenderer};
use crate::html::{
    close_html_element, is_void_html_tag, push_text_escaped, write_attr,
};

/// Resolves the HTML `tabindex` emitted for a node with an [`Interaction`] row: explicit
/// `tab_index` always wins; otherwise a non-disabled `focusable(true)` node on a non-natively-
/// focusable HTML tag (such as `<div role="tab">` or an `<a>` without a valid non-empty `href`)
/// gets `tabindex="0"` in both SSR and live DOM.
#[inline]
pub(crate) fn effective_tab_index(
    tag: &str,
    has_href: bool,
    focusable: bool,
    disabled: bool,
    explicit: Option<i16>,
) -> Option<i16> {
    if explicit.is_some() {
        return explicit;
    }
    let native_focusable = tag.eq_ignore_ascii_case("button")
        || (tag.eq_ignore_ascii_case("a") && has_href)
        || tag.eq_ignore_ascii_case("input")
        || tag.eq_ignore_ascii_case("select")
        || tag.eq_ignore_ascii_case("textarea")
        || tag.eq_ignore_ascii_case("summary");
    (focusable && !disabled && !native_focusable).then_some(0)
}

/// Emits shared core HTML attributes (`DebugId`, `StreamBoundary`, `Link`, `Image`, `TextInput`,
/// `Interaction`, `Accessibility`) for a single `NodeStore` node, used by both
/// [`crate::WebBackend::render_ssr`] and [`WebStoreRenderer::render_ssr`].
pub(crate) fn write_core_ssr_attrs(
    store: &NodeStore,
    id: NodeId,
    tag: &str,
    id_scope: Option<&str>,
    out: &mut String,
) {
    if let Some(dbg) = store.try_row::<DebugId>(id) {
        let id_s = dbg.id();
        if !id_s.is_empty() {
            let scoped = crate::document_host::scope::scope_dom_id(id_scope, id_s);
            write_attr("id", &scoped, out);
        }
        let tid = dbg.test_id();
        if !tid.is_empty() {
            write_attr("data-testid", tid, out);
        }
        let slot_s = dbg.slot();
        if !slot_s.is_empty() {
            write_attr("slot", slot_s, out);
        }
    }
    if let Some(boundary) = store.try_row::<StreamBoundary>(id) {
        for (name, val) in [
            (NVE_STREAM_SLOT_ATTR, boundary.stream_slot()),
            (NVE_SUSPENSE_ATTR, boundary.suspense()),
        ] {
            if !val.is_empty() {
                write_attr(name, val, out);
            }
        }
        if let Some(role) = boundary.slot_role() {
            write_attr(NVE_STREAM_SLOT_ROLE_ATTR, role.as_attr(), out);
        }
    }
    let mut has_href = false;
    if let Some(link) = store.try_row::<Link>(id) {
        let href = link.href();
        if is_safe_web_url(href) {
            has_href = !href.is_empty();
            write_attr("href", href, out);
        }
        let is_blank = link.target() == LinkTarget::Blank;
        match link.target() {
            LinkTarget::Default | LinkTarget::Self_ => {}
            LinkTarget::Blank => write_attr("target", "_blank", out),
            LinkTarget::Parent => write_attr("target", "_parent", out),
        }
        let rel_flags = if is_blank {
            link.rel() | LinkRel::NOOPENER | LinkRel::NOREFERRER
        } else {
            link.rel()
        };
        if !rel_flags.is_empty() {
            let mut rel = String::new();
            for (flag, kw) in [
                (LinkRel::NOOPENER, "noopener"),
                (LinkRel::NOREFERRER, "noreferrer"),
                (LinkRel::NOFOLLOW, "nofollow"),
            ] {
                if rel_flags.contains(flag) {
                    if !rel.is_empty() {
                        rel.push(' ');
                    }
                    rel.push_str(kw);
                }
            }
            if !rel.is_empty() {
                write_attr("rel", &rel, out);
            }
        }
    }
    if let Some(img) = store.try_row::<Image>(id) {
        if !img.src().is_none()
            && let Some(nve_tables::tables::ImageSrcView::Url(url)) =
                store.resource::<ImageSrc>(img.src())
            && is_safe_web_url(url)
        {
            write_attr("src", url, out);
        }
        let alt = img.alt();
        if !alt.is_empty() {
            write_attr("alt", alt, out);
        }
    }
    if let Some(ti) = store.try_row::<TextInput>(id) {
        if !ti.multiline() {
            if nve_tables::tables::is_password_input(ti) {
                write_attr("type", "password", out);
            } else {
                let html_type = ti.input_kind().keyword();
                if html_type != "text" {
                    write_attr("type", html_type, out);
                }
            }
            let v = ti.value();
            if !v.is_empty() {
                write_attr("value", v, out);
            }
        }
        let ph = ti.placeholder();
        if !ph.is_empty() {
            write_attr("placeholder", ph, out);
        }
        if let Some(ac) = ti.autofill() {
            write_attr("autocomplete", ac.whatwg_token(), out);
        }
        if ti.input_mode() != nve_tables::InputMode::Text {
            write_attr("inputmode", ti.input_mode().whatwg_token(), out);
        }
        if ti.required() {
            out.push_str(" required");
        }
        if ti.read_only() {
            out.push_str(" readonly");
        }
        if let Some(ml) = ti.max_length() {
            let _ = write!(out, " maxlength=\"{ml}\"");
        }
    }
    if let Some(inter) = store.try_row::<Interaction>(id) {
        if inter.disabled() {
            out.push_str(" disabled aria-disabled=\"true\"");
        }
        if inter.autofocus() && !inter.disabled() {
            out.push_str(" autofocus");
        }
        if let Some(ti_idx) = effective_tab_index(
            tag,
            has_href,
            inter.focusable(),
            inter.disabled(),
            inter.tab_index(),
        ) {
            let _ = write!(out, " tabindex=\"{ti_idx}\"");
        }
        if !inter.disabled() && inter.capture_mode() == PointerCaptureMode::OnPrimaryDown {
            write_attr("data-nve-capture", "primary", out);
        }
        if inter.keep_focus_on_press() {
            write_attr("data-nve-keep-focus", "", out);
        }
    }
    let node_disabled = store.try_row::<Interaction>(id).is_some_and(|i| i.disabled());
    if !node_disabled && store.try_row::<DragDrop>(id).is_some_and(|d| d.draggable()) {
        write_attr("draggable", "true", out);
    }
    if let Some(ov) = store.try_row::<Overlay>(id) {
        let state = if ov.options().contains(OverlayFlags::OPEN) {
            "open"
        } else {
            "closed"
        };
        write_attr("data-nve-overlay", state, out);
    }
    if id != NodeId::ROOT {
        crate::aria::visit_aria_attrs_scoped(store, id, id_scope, |name, val| {
            write_attr(name, val, out)
        });
    }
}

impl WebStoreRenderer {
    /// Renders deterministic SSR HTML directly from `store` + installed [`WebTableSystem`] plugins.
    pub fn render_ssr(&self, store: &NodeStore, root: NodeId) -> String {
        self.render_ssr_scoped(store, root, None)
    }

    /// Scoped variant of [`Self::render_ssr`] forwarding `id_scope` to core and plugin SSR hooks.
    pub fn render_ssr_scoped(&self, store: &NodeStore, root: NodeId, id_scope: Option<&str>) -> String {
        let mut out = String::with_capacity(1024);
        self.write_ssr_node(store, root, id_scope, &mut out);
        out
    }

    fn write_ssr_node(&self, store: &NodeStore, node: NodeId, id_scope: Option<&str>, out: &mut String) {
        if !store.is_live(node) {
            return;
        }
        let active = self.registry.active_mask(store, node);
        let (tag, _ns) = self.registry.resolve_tag_with_active(store, node, active);
        out.push('<');
        out.push_str(tag);
        let _ = write!(out, " data-nve-id=\"{}\"", node.raw());

        write_core_ssr_attrs(store, node, tag, id_scope, out);

        // Inline style (core Visual/Transform + plugin inline CSS)
        let mut style = String::new();
        if let Some(vis) = store.try_row::<Visual>(node) {
            if vis.opacity() != 1.0 {
                let _ = write!(&mut style, "opacity:{};", vis.opacity());
            }
            match vis.visibility() {
                Visibility::Inherit => {}
                Visibility::Visible => style.push_str("visibility:visible;"),
                Visibility::Hidden => style.push_str("visibility:hidden;"),
            }
        }
        if let Some(tf) = store.try_row::<Transform>(node) {
            write_transform_css(tf, &mut style);
        }
        if let Some(t) = store.try_row::<Typography>(node)
            && t.is_user_select_explicit()
        {
            crate::css::write_user_select_css(t.user_select(), &mut style);
        }
        if let Some(inter) = store.try_row::<Interaction>(node) {
            match inter.pointer_events() {
                None => {}
                Some(PointerEvents::Auto) => style.push_str("pointer-events:auto;"),
                Some(PointerEvents::None) => style.push_str("pointer-events:none;"),
            }
        }
        if store.has::<Scroll>(node) {
            style.push_str("overflow:auto;");
        }
        if let Some(l) = store.try_row::<Layout>(node)
            && l.display() == nve_tables::tables::Display::None
        {
            style.push_str("display:none;");
        }
        let inline_mask = active & self.registry.inline_css_mask();
        if inline_mask != 0 {
            self.registry.for_each_in_mask(inline_mask, |sys| {
                sys.write_inline_css(store, node, &mut style);
            });
        }
        if !style.is_empty() {
            write_attr("style", &style, out);
        }

        // Uniform plugin SSR attributes
        let attrs_mask = active & self.registry.ssr_attrs_mask();
        if attrs_mask != 0 {
            self.registry.for_each_in_mask(attrs_mask, |sys| {
                sys.write_ssr_attrs(store, node, id_scope, out);
            });
        }

        out.push('>');
        if is_void_html_tag(tag) {
            return;
        }

        // Uniform plugin SSR inner HTML (e.g. Svg, WebHtml)
        let inner_mask = active & self.registry.ssr_inner_mask();
        let owned_inner = inner_mask != 0
            && self
                .registry
                .find_map_in_mask(inner_mask, |sys| sys.write_ssr_inner(store, node, out).then_some(()))
                .is_some();

        if !owned_inner {
            if let Some(ti) = store.try_row::<TextInput>(node) {
                if ti.multiline() {
                    push_text_escaped(ti.value(), out);
                }
            } else if let Some(tc) = store.try_row::<TextContent>(node) {
                push_text_escaped(tc.text(), out);
            }
            for &child in store.children(node) {
                self.write_ssr_node(store, child, id_scope, out);
            }
        }

        close_html_element(tag, out);
    }
}
