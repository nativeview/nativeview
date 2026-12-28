//! Deterministic SSR rendering for [`WebStoreRenderer`] and shared core SSR attribute emission.

#[cfg(feature = "ssr")]
use core::fmt::Write as _;

#[cfg(feature = "ssr")]
use nativeview_store::{NodeId, NodeStore};
#[cfg(any(target_arch = "wasm32", feature = "ssr"))]
use nativeview_tables::tables::Direction;
#[cfg(feature = "ssr")]
use nativeview_tables::tables::{
    is_node_display_none, DebugId, DragDrop, Interaction, Layout, Overlay, PointerCaptureMode,
    Scroll, TextContent, Transform, Typography, Visibility, Visual,
};
#[cfg(feature = "ssr")]
use crate::css::ViewTransitionNameScope;

#[cfg(feature = "ssr")]
use super::WebStoreRenderer;
#[cfg(feature = "ssr")]
use crate::html::{close_html_element, is_void_html_tag, push_text_escaped, write_attr};

/// Resolves the HTML `tabindex` emitted for a node with an [`Interaction`] row: explicit
/// `tab_index` always wins; otherwise a non-disabled `focusable(true)` node on a non-natively-
/// focusable HTML tag (such as `<div role="tab">` or an `<a>` without a valid non-empty `href`)
/// gets `tabindex="0"` in both SSR and live DOM.
#[cfg(any(target_arch = "wasm32", feature = "ssr", test))]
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

/// Returns `true` when plugin-emitted SSR attribute markup contains a non-empty `href="..."`.
#[cfg(feature = "ssr")]
#[inline]
pub(crate) fn ssr_attrs_has_non_empty_href(attrs: &str) -> bool {
    let bytes = attrs.as_bytes();
    let needle = " href=\"";
    let mut pos = 0;
    while let Some(rel) = attrs[pos..].find(needle) {
        let val_start = pos + rel + needle.len();
        if bytes.get(val_start).is_some_and(|&b| b != b'"') {
            return true;
        }
        pos = val_start;
    }
    false
}

/// Maps explicit [`Direction`] to the HTML `dir` attribute value (`None` for `Inherit`).
#[cfg(any(target_arch = "wasm32", feature = "ssr"))]
#[inline]
pub(crate) const fn direction_attr(dir: Direction) -> Option<&'static str> {
    match dir {
        Direction::Ltr => Some("ltr"),
        Direction::Rtl => Some("rtl"),
        Direction::Inherit => None,
    }
}

/// Emits plugin SSR attributes in priority order, deduplicating attribute names across multiple
/// active plugins so the highest-priority plugin wins each name.
#[cfg(feature = "ssr")]
pub(crate) fn write_plugin_ssr_attrs(
    registry: &crate::table_system::WebTableRegistry,
    store: &NodeStore,
    id: NodeId,
    tag: &str,
    active: u128,
    id_scope: Option<&str>,
    out: &mut String,
) {
    let attrs_mask = active & registry.ssr_attrs_mask();
    if attrs_mask == 0 {
        return;
    }
    if attrs_mask.is_power_of_two() {
        registry.for_each_in_mask(attrs_mask, |sys| {
            sys.write_ssr_attrs_for_tag(store, id, tag, id_scope, out);
        });
        return;
    }
    let start = out.len();
    let mut buf = String::new();
    let mut filtered = String::new();
    registry.for_each_in_mask(attrs_mask, |sys| {
        buf.clear();
        sys.write_ssr_attrs_for_tag(store, id, tag, id_scope, &mut buf);
        if buf.is_empty() {
            return;
        }
        if out.len() == start {
            out.push_str(&buf);
            return;
        }
        let existing = &out[start..];
        filtered.clear();
        crate::html::push_attrs_where(
            &buf,
            |name| {
                !crate::html::serialized_attrs(existing).any(|(p, _)| p.eq_ignore_ascii_case(name))
            },
            &mut filtered,
        );
        out.push_str(&filtered);
    });
}

/// Emits plugin SSR attributes followed by core table SSR attributes, dropping any core attribute
/// name already owned by a plugin (matching live DOM ownership in [`WebStoreRenderer`]).
#[cfg(feature = "ssr")]
pub(crate) fn write_plugin_and_core_ssr_attrs(
    registry: &crate::table_system::WebTableRegistry,
    store: &NodeStore,
    id: NodeId,
    tag: &str,
    active: u128,
    id_scope: Option<&str>,
    out: &mut String,
) {
    let plugin_attrs_start = out.len();
    write_plugin_ssr_attrs(registry, store, id, tag, active, id_scope, out);
    let has_href =
        tag.eq_ignore_ascii_case("a") && ssr_attrs_has_non_empty_href(&out[plugin_attrs_start..]);
    let skip_tabindex = registry.owns_tabindex(store, id);
    if out.len() == plugin_attrs_start {
        write_core_ssr_attrs(store, id, tag, has_href, skip_tabindex, id_scope, out);
    } else {
        let mut core = String::new();
        write_core_ssr_attrs(store, id, tag, has_href, skip_tabindex, id_scope, &mut core);
        let plugin = out.split_off(plugin_attrs_start);
        let owned = |name: &str| {
            crate::html::serialized_attrs(&plugin).any(|(p, _)| p.eq_ignore_ascii_case(name))
        };
        out.push_str(&plugin);
        crate::html::push_attrs_where(&core, |name| !owned(name), out);
    }
}

/// Emits shared core HTML attributes (`DebugId`, `Interaction`, `Accessibility`) for a
/// single `NodeStore` node, used by both [`crate::WebBackend::render_ssr`] and
/// [`WebStoreRenderer::render_ssr`].
#[cfg(feature = "ssr")]
pub(crate) fn write_core_ssr_attrs(
    store: &NodeStore,
    id: NodeId,
    tag: &str,
    has_href: bool,
    skip_tabindex: bool,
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
            write_attr("data-slot", slot_s, out);
        }
    }
    if let Some(theme_attr) = store.tokens().node_theme_attr(id) {
        write_attr("data-nv-theme", theme_attr, out);
    }
    if let Some(inter) = store.try_row::<Interaction>(id) {
        if inter.disabled() {
            out.push_str(" disabled aria-disabled=\"true\"");
        }
        if inter.inert() {
            out.push_str(" inert");
        }
        if inter.autofocus() && !inter.disabled() {
            out.push_str(" autofocus");
        }
        if !skip_tabindex
            && let Some(ti_idx) = effective_tab_index(
                tag,
                has_href,
                inter.focusable(),
                inter.disabled(),
                inter.tab_index(),
            )
        {
            let _ = write!(out, " tabindex=\"{ti_idx}\"");
        }
        if !inter.disabled() && inter.capture_mode() == PointerCaptureMode::OnPrimaryDown {
            write_attr("data-nv-capture", "primary", out);
        }
        if inter.keep_focus_on_press() {
            write_attr("data-nv-keep-focus", "", out);
        }
    }
    let node_disabled = store
        .try_row::<Interaction>(id)
        .is_some_and(|i| i.disabled());
    if !node_disabled && store.try_row::<DragDrop>(id).is_some_and(|d| d.draggable()) {
        write_attr("draggable", "true", out);
    }
    if let Some(dir) = store
        .try_row::<Layout>(id)
        .and_then(|l| direction_attr(l.direction()))
    {
        write_attr("dir", dir, out);
    }
    if store
        .try_row::<nativeview_tables::tables::Accessibility>(id)
        .is_some_and(|a| a.until_found())
    {
        write_attr("hidden", "until-found", out);
    } else if store
        .try_row::<Layout>(id)
        .is_some_and(|l| l.display() == nativeview_tables::tables::Display::None)
        && !nativeview_tables::interaction::style_rules_of(store, id)
            .is_some_and(|r| r.has_any(nativeview_tables::rules::RuleSummaryMask::AFFECTS_BOX))
    {
        out.push_str(" hidden");
    }
    if let Some(state) =
        crate::overlay_anchor::overlay_state_attr(store.try_row::<Overlay>(id).as_ref())
    {
        write_attr("data-nv-overlay", state, out);
    }
    if let Some(resp) = store.try_row::<nativeview_tables::tables::Responsive>(id) {
        if resp.has_anchor_name() {
            write_attr("data-nv-anchor-name", resp.anchor_name(), out);
        }
        if resp.is_anchor_scope_all() {
            write_attr("data-nv-anchor-scope", "all", out);
        }
        if let Some(sel) = nativeview_tables::interaction::node_selectors_of(store, id) {
            for attr in sel.iter_attrs() {
                let mut name = String::with_capacity(5 + attr.key.len());
                name.push_str("data-");
                name.push_str(attr.key);
                write_attr(&name, attr.value.map_or("", |(_, v)| v), out);
            }
        }
    }
    if id != NodeId::ROOT {
        crate::aria::visit_aria_attrs_scoped(store, id, id_scope, |name, val| {
            write_attr(name, val, out)
        });
    }
}

#[cfg(feature = "ssr")]
impl WebStoreRenderer {
    /// Renders deterministic SSR HTML directly from `store` + installed [`super::WebTableSystem`] plugins.
    pub fn render_ssr(&self, store: &NodeStore, root: NodeId) -> String {
        self.render_ssr_scoped(store, root, None)
    }

    /// Scoped variant of [`Self::render_ssr`] forwarding `id_scope` to core and plugin SSR hooks.
    pub fn render_ssr_scoped(
        &self,
        store: &NodeStore,
        root: NodeId,
        id_scope: Option<&str>,
    ) -> String {
        let mut out = String::with_capacity(1024);
        let mut vt_names = ViewTransitionNameScope::new();
        self.write_ssr_node(store, root, id_scope, &mut vt_names, false, &mut out);
        out
    }

    fn write_ssr_node(
        &self,
        store: &NodeStore,
        node: NodeId,
        id_scope: Option<&str>,
        vt_names: &mut ViewTransitionNameScope,
        ancestor_hidden: bool,
        out: &mut String,
    ) {
        if !store.is_live(node) {
            return;
        }
        let node_hidden = ancestor_hidden || is_node_display_none(store, node);
        let active = self.registry.active_mask(store, node);
        let (tag, _ns) = self.registry.resolve_tag_with_active(store, node, active);
        out.push('<');
        out.push_str(tag);
        let _ = write!(out, " data-nv-id=\"{}\"", node.raw());

        // A fragment has no stylesheet. Only ask for attribute data.
        let mut classes = String::new();
        self.registry.append_class_tokens(store, node, active, &mut classes);
        if !classes.is_empty() {
            write_attr("class", &classes, out);
        }

        // Uniform plugin SSR attributes + deduplicated core attrs (`effective_tab_index` sees
        // plugin-supplied `href="..."` on `<a>` and plugin-owned names supersede core copies).
        write_plugin_and_core_ssr_attrs(&self.registry, store, node, tag, active, id_scope, out);

        // Inline style (core Visual/Transform + plugin inline CSS)
        let mut style = String::new();
        if let Some(vis) = store.try_row::<Visual>(node) {
            if vis.opacity() != 1.0 {
                style.push_str("opacity:");
                nativeview_abi::num::write_f32(&mut style, vis.opacity());
                style.push(';');
            }
            match vis.visibility() {
                Visibility::Inherit => {}
                Visibility::Visible => style.push_str("visibility:visible;"),
                Visibility::Hidden => style.push_str("visibility:hidden;"),
            }
        }
        if let Some(tf) = store.try_row::<Transform>(node) {
            crate::css::write_transform_css(tf, &mut style);
        }
        if let Some(t) = store.try_row::<Typography>(node)
            && t.is_user_select_explicit()
        {
            crate::css::write_user_select_css(t.user_select(), &mut style);
        }
        if let Some(inter) = store.try_row::<Interaction>(node) {
            crate::css::write_interaction_css(inter, &mut style);
        }
        if store.has::<Scroll>(node) {
            style.push_str("overflow:auto;");
        }
        if let Some(l) = store.try_row::<Layout>(node)
            && l.display() == nativeview_tables::tables::Display::None
        {
            style.push_str("display:none;");
        }
        crate::ssr::write_shared_transition_vt_css(store, node, node_hidden, vt_names, &mut style);
        self.registry.write_inline_css(store, node, active, &mut style);
        if !style.is_empty() {
            write_attr("style", &style, out);
        }

        out.push('>');
        if is_void_html_tag(tag) {
            return;
        }

        // Uniform plugin SSR inner HTML (e.g. Svg, WebHtml)
        let owned_inner = {
            let inner_mask = active & self.registry.ssr_inner_mask();
            inner_mask != 0
                && self
                    .registry
                    .find_map_in_mask(inner_mask, |sys| {
                        sys.write_ssr_inner(store, node, id_scope, out).then_some(())
                    })
                    .is_some()
        };

        let owned_text = {
            let text_mask = active & self.registry.ssr_text_mask();
            !owned_inner
                && text_mask != 0
                && self
                    .registry
                    .find_map_in_mask(text_mask, |sys| {
                        sys.write_ssr_text(store, node, out).then_some(())
                    })
                    .is_some()
        };

        if !owned_inner && !owned_text {
            if let Some(tc) = store.try_row::<TextContent>(node) {
                push_text_escaped(tc.text(), out);
            }
            for &child in store.children(node) {
                self.write_ssr_node(store, child, id_scope, vt_names, node_hidden, out);
            }
        }

        close_html_element(tag, out);
    }
}
