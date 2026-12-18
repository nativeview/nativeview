//! Edge cases of the live DOM sync contract: the backend owns the elements it mounts and writes
//! only what changed since its own last write, so every transition below must converge without
//! the backend reading DOM state back.

use nativeview_backend_web::{WebBackend, WebTableCaps, WebTableSystem};
use nativeview_store::{NodeId, NodeStore, NvTable, Rgba, TableSlot, Transaction};
use nativeview_tables::tables::{Accessibility, DebugId, Overlay, OverlayFlags, TextContent, Visual};
use nativeview_web_html::{HtmlDataAttrs, HtmlSemantics, SemanticElement, WebHtml};
use wasm_bindgen::prelude::*;

use crate::fixture::{append_host, check, check_own_text, commit, new_store, Probe};

mod ownership;
mod state;

const SVG_NS: &str = "http://www.w3.org/2000/svg";

/// Realizes `HtmlDataAttrs` rows as SVG-namespace `<svg>` elements (whose `className` is a
/// read-only `SVGAnimatedString`).
struct SvgTagProbe;

impl WebTableSystem for SvgTagProbe {
    fn slot(&self) -> TableSlot {
        HtmlDataAttrs::slot()
    }
    fn capabilities(&self) -> WebTableCaps {
        WebTableCaps::TAG
    }
    fn tag_name<'a>(&self, _store: &'a NodeStore, _node: NodeId) -> Option<&'a str> {
        Some("svg")
    }
    fn namespace(&self) -> Option<&'static str> {
        Some(SVG_NS)
    }
}

/// Runs every edge case against real Chrome DOM: `"OK: <n> cases"` or `"FAIL: <case>: <why>"`.
#[wasm_bindgen]
pub fn nv_dom_sync_edge_cases() -> String {
    type Case = (&'static str, fn() -> Probe);
    let cases: &[Case] = &[
        ("text transitions", text_transitions),
        ("inline reparenting", inline_reparenting),
        ("void tag", void_tag),
        ("plugin inner html", plugin_inner_html),
        ("scoped SVG definitions", state::scoped_defs),
        ("svg class", svg_class),
        ("retag", retag),
        ("node index reuse", node_index_reuse),
        ("attribute removal", attribute_removal),
        ("external mutation", external_mutation),
        ("overlay fallback exit", overlay_fallback_exit),
        ("hydration", hydration),
        ("server-only plugin markup", released_ssr_markup),
        ("hydration namespace mismatch", hydration_namespace),
        ("interaction attributes", state::interaction_attributes),
        ("composite then full sync", state::composite_then_full_sync),
        ("plugin tag retag", state::plugin_tag_retag),
        ("plugin attribute ownership", ownership::plugin_attribute_ownership),
        ("custom element class tokens", ownership::custom_element_class_tokens),
        ("custom element class hydration", ownership::custom_element_class_hydration),
        ("shared class name", ownership::shared_class_name),
        ("long custom element class list", ownership::long_class_list),
        ("custom element root", ownership::custom_root),
        ("demoted root", ownership::demoted_root),
        ("custom element observed attributes", ownership::observed_attributes),
        ("canvas CSS lock", state::canvas_css_lock_survives_style_writes),
    ];
    let mut errors = Vec::new();
    for (name, case) in cases {
        if let Err(e) = case() {
            errors.push(format!("FAIL: {name}: {e}"));
        }
    }
    if errors.is_empty() { format!("OK: {} cases", cases.len()) } else { errors.join("\n") }
}

struct Live {
    host: web_sys::Element,
    web: WebBackend,
    store: NodeStore,
}

impl Live {
    fn mount() -> Probe<Self> {
        let host = append_host()?;
        let mut web = WebBackend::mount_into(host.clone());
        nativeview_web_html_web::register_web_html_systems(web.table_registry_mut());
        web.register_table_system(SvgTagProbe);
        web.register_table_system(nativeview_web_element_web::WebElementWebSystem);
        web.register_table_system(nativeview_canvas_web::CanvasWebSystem::new());
        Ok(Self { host, web, store: new_store() })
    }

    /// Commits `build` and checks the whole mounted tree against the SSR rendering.
    fn commit<R>(&mut self, build: impl FnOnce(&mut Transaction<'_>) -> R) -> Probe {
        self.commit_unchecked(build)?;
        crate::oracle::check_against_ssr(&self.host, &self.web, &self.store)
    }

    /// Commits without the SSR comparison (runtime-only DOM state such as anchor fallback geometry).
    fn commit_unchecked<R>(&mut self, build: impl FnOnce(&mut Transaction<'_>) -> R) -> Probe {
        commit(&mut self.web, &mut self.store, build)
    }

    fn el(&self, id: NodeId) -> Probe<web_sys::Element> {
        let sel = format!("[data-nv-id=\"{}\"]", id.raw());
        self.host.query_selector(&sel).ok().flatten().ok_or_else(|| format!("missing {sel}"))
    }

    fn attr(&self, id: NodeId, name: &str) -> Probe<Option<String>> {
        Ok(self.el(id)?.get_attribute(name))
    }

    fn check_text(&self, id: NodeId) -> Probe {
        check_own_text(&self.store, id, &self.el(id)?)
    }
}

impl Drop for Live {
    fn drop(&mut self) {
        self.host.remove();
    }
}

/// Nodes under `ROOT`, each created by `build(tx, id)`.
fn mount_nodes(live: &mut Live, n: usize, build: impl Fn(&mut Transaction<'_>, NodeId, usize)) -> Probe<Vec<NodeId>> {
    let mut ids = Vec::new();
    live.commit(|tx| {
        let _ = tx.create_at(NodeId::ROOT);
        for i in 0..n {
            let id = tx.create();
            build(tx, id, i);
            ids.push(id);
        }
        tx.set_children(NodeId::ROOT, &ids);
    })?;
    Ok(ids)
}

/// Own text through empty <-> non-empty on a leaf and on a container (leading text node before an
/// element child), plus leaf <-> container transitions.
fn text_transitions() -> Probe {
    let mut live = Live::mount()?;
    let ids = mount_nodes(&mut live, 2, |_, _, _| {})?;
    let (leaf, container) = (ids[0], ids[1]);
    let mut child = NodeId::NULL;
    live.commit(|tx| {
        child = tx.create();
        tx.edit::<TextContent>(child).text("child");
        tx.set_children(container, &[child]);
    })?;
    for text in ["", "a", "", "b", "b", "longer text", ""] {
        live.commit(|tx| {
            tx.edit::<TextContent>(leaf).text(text);
            tx.edit::<TextContent>(container).text(text);
        })?;
        live.check_text(leaf)?;
        live.check_text(container)?;
        live.check_text(child)?;
    }
    live.commit(|tx| { tx.edit::<TextContent>(container).text("lead"); })?;
    live.commit(|tx| tx.set_children(container, &[]))?;
    live.check_text(container)?;
    live.commit(|tx| tx.set_children(container, &[child]))?;
    live.check_text(container)?;
    live.commit(|tx| { tx.edit::<TextContent>(container).text("lead 2"); })?;
    live.check_text(container)
}

fn inline_reparenting() -> Probe {
    let mut live = Live::mount()?;
    let ids = mount_nodes(&mut live, 2, |tx, id, _| {
        tx.edit::<TextContent>(id).text("leaf");
    })?;
    let (parent, child) = (ids[0], ids[1]);
    let rebuilds = live.web.full_style_rebuilds();
    live.commit(|tx| { tx.edit::<TextContent>(child).text("updated"); })?;
    check(live.web.full_style_rebuilds() == rebuilds, || "plain text leaf rebuilt its style".into())?;
    live.commit(|tx| {
        tx.set_children(NodeId::ROOT, &[parent]);
        tx.set_children(parent, &[child]);
    })?;
    check(live.el(parent)?.class_list().contains("nv-p"), || "missing paragraph class".into())?;
    check(live.el(child)?.class_list().contains("nv-i"), || "missing inline class".into())?;
    live.commit(|tx| { tx.edit::<TextContent>(child).text("\n"); })?;
    check(live.el(child)?.tag_name() == "BR", || "newline did not retag".into())?;
    live.commit(|tx| {
        tx.set_children(parent, &[]);
        tx.set_children(NodeId::ROOT, &[parent, child]);
    })?;
    live.check_text(child)
}

fn void_tag() -> Probe {
    let mut live = Live::mount()?;
    let ids = mount_nodes(&mut live, 1, |tx, id, _| {
        tx.edit::<HtmlSemantics>(id).element(Some(SemanticElement::Br));
        tx.edit::<TextContent>(id).text("never rendered");
    })?;
    for text in ["changed", ""] {
        let el = live.el(ids[0])?;
        check(el.tag_name().eq_ignore_ascii_case("br"), || "not a <br>".to_owned())?;
        check(el.first_child().is_none(), || "<br> got a child node".to_owned())?;
        live.commit(|tx| { tx.edit::<TextContent>(ids[0]).text(text); })?;
    }
    Ok(())
}

fn plugin_inner_html() -> Probe {
    let mut live = Live::mount()?;
    let ids = mount_nodes(&mut live, 1, |tx, id, _| {
        tx.edit::<WebHtml>(id).html("<b>hi</b>");
        tx.edit::<TextContent>(id).text("own text");
    })?;
    let html = |live: &Live| live.el(ids[0]).map(|e| e.inner_html());
    check(html(&live)? == "<b>hi</b>", || format!("inner html {:?}", html(&live)))?;
    live.commit(|tx| { tx.edit::<TextContent>(ids[0]).text("other own text"); })?;
    check(html(&live)? == "<b>hi</b>", || format!("own text clobbered inner html: {:?}", html(&live)))?;
    live.commit(|tx| { tx.edit::<WebHtml>(ids[0]).html("<i>yo</i>"); })?;
    check(html(&live)? == "<i>yo</i>", || format!("inner html update {:?}", html(&live)))?;
    live.commit(|tx| { tx.detach::<WebHtml>(ids[0]); })?;
    check(live.web.renderer().plugin_inner_html(ids[0]).is_none(), || "stale plugin owner".into())?;
    live.check_text(ids[0])?;
    let mut child = NodeId::NULL;
    live.commit(|tx| {
        child = tx.create();
        tx.edit::<TextContent>(child).text("retained");
        tx.set_children(ids[0], &[child]);
    })?;
    let original = live.el(child)?;
    live.commit(|tx| { tx.edit::<WebHtml>(ids[0]).html("<b>hi</b>"); })?;
    check(!original.is_connected(), || "plugin did not replace children".into())?;
    live.commit(|tx| { tx.detach::<WebHtml>(ids[0]); })?;
    check(live.el(child)? == original, || "lost retained child".into())?;
    live.check_text(ids[0])
}

fn svg_class() -> Probe {
    let mut live = Live::mount()?;
    let ids = mount_nodes(&mut live, 1, |tx, id, _| {
        tx.edit::<HtmlDataAttrs>(id);
        tx.edit::<Visual>(id).background(Rgba::rgb(1, 2, 3));
    })?;
    let el = live.el(ids[0])?;
    check(el.namespace_uri().as_deref() == Some(SVG_NS), || "not an SVG-namespace element".to_owned())?;
    let before = el.get_attribute("class").unwrap_or_default();
    live.commit(|tx| { tx.edit::<Visual>(ids[0]).background(Rgba::rgb(4, 5, 6)); })?;
    let after = el.get_attribute("class").unwrap_or_default();
    check(!after.is_empty() && after != before, || format!("svg class {before:?} -> {after:?}"))?;
    live.commit(|tx| { tx.edit::<Accessibility>(ids[0]).label("svg label"); })?;
    check(el.get_attribute("aria-label").as_deref() == Some("svg label"), || "svg aria-label".to_owned())
}

/// A tag change swaps in a fresh element: every attribute and the text must be on it.
fn retag() -> Probe {
    let mut live = Live::mount()?;
    let ids = mount_nodes(&mut live, 1, |tx, id, _| {
        tx.edit::<HtmlSemantics>(id).element(Some(SemanticElement::Span));
        tx.edit::<TextContent>(id).text("retag me");
        tx.edit::<Accessibility>(id).label("kept label");
        tx.edit::<DebugId>(id).test_id("kept-id");
        tx.edit::<Visual>(id).background(Rgba::rgb(7, 8, 9));
    })?;
    let class = live.attr(ids[0], "class")?;
    live.commit(|tx| {
        tx.edit::<HtmlSemantics>(ids[0]).element(Some(SemanticElement::Strong));
    })?;
    let el = live.el(ids[0])?;
    check(el.tag_name().eq_ignore_ascii_case("strong"), || format!("tag {}", el.tag_name()))?;
    live.check_text(ids[0])?;
    check(el.get_attribute("aria-label").as_deref() == Some("kept label"), || "retag lost aria-label".to_owned())?;
    check(el.get_attribute("data-testid").as_deref() == Some("kept-id"), || "retag lost data-testid".to_owned())?;
    check(el.get_attribute("class") == class, || format!("retag class {:?} != {class:?}", el.get_attribute("class")))
}

/// A removed node's slot reused by a new node (next generation) with identical values must still
/// get them written onto its fresh element.
fn node_index_reuse() -> Probe {
    let mut live = Live::mount()?;
    let build = |tx: &mut Transaction<'_>, id: NodeId, _| {
        tx.edit::<TextContent>(id).text("same");
        tx.edit::<Accessibility>(id).label("same label");
        tx.edit::<DebugId>(id).test_id("same-id");
    };
    let old = mount_nodes(&mut live, 1, build)?[0];
    live.commit(|tx| tx.remove(old))?;
    let mut fresh = NodeId::NULL;
    live.commit(|tx| {
        fresh = tx.create();
        build(tx, fresh, 0);
        tx.set_children(NodeId::ROOT, &[fresh]);
    })?;
    check(fresh.index() == old.index(), || "slot not reused; case does not exercise reuse".to_owned())?;
    live.check_text(fresh)?;
    check(live.attr(fresh, "aria-label")?.as_deref() == Some("same label"), || "reused slot lost aria-label".to_owned())?;
    check(live.attr(fresh, "data-testid")?.as_deref() == Some("same-id"), || "reused slot lost data-testid".to_owned())
}

fn attribute_removal() -> Probe {
    let mut live = Live::mount()?;
    let ids = mount_nodes(&mut live, 1, |tx, id, _| {
        tx.edit::<Accessibility>(id).label("label");
        tx.edit::<DebugId>(id).test_id("tid");
    })?;
    live.commit(|tx| {
        tx.edit::<Accessibility>(ids[0]).label("");
        tx.edit::<DebugId>(ids[0]).test_id("");
    })?;
    check(live.attr(ids[0], "aria-label")?.is_none(), || "aria-label not removed".to_owned())?;
    check(live.attr(ids[0], "data-testid")?.is_none(), || "data-testid not removed".to_owned())?;
    live.commit(|tx| { tx.edit::<Accessibility>(ids[0]).label("back"); })?;
    check(live.attr(ids[0], "aria-label")?.as_deref() == Some("back"), || "aria-label not restored".to_owned())
}

/// The backend owns its elements: an external write survives until the store changes that value,
/// and the next store change of it converges the DOM again.
fn external_mutation() -> Probe {
    let mut live = Live::mount()?;
    let ids = mount_nodes(&mut live, 1, |tx, id, _| {
        tx.edit::<TextContent>(id).text("mine");
        tx.edit::<Accessibility>(id).label("mine");
    })?;
    let el = live.el(ids[0])?;
    el.set_text_content(Some("external"));
    let _ = el.set_attribute("aria-label", "external");
    live.commit(|tx| {
        tx.edit::<TextContent>(ids[0]).text("mine again");
        tx.edit::<Accessibility>(ids[0]).label("mine again");
    })?;
    live.check_text(ids[0])?;
    check(el.get_attribute("aria-label").as_deref() == Some("mine again"), || "aria-label did not converge".to_owned())
}

/// Leaving the JS anchor fallback strips its positioning properties from the inline style, so the
/// style must be rewritten even though the computed value did not change.
fn overlay_fallback_exit() -> Probe {
    let build = |flags: OverlayFlags| {
        move |tx: &mut Transaction<'_>| {
            let (anchor, overlay) = (NodeId::new(2, 0), NodeId::new(3, 0));
            let _ = tx.create_at(NodeId::ROOT);
            let _ = tx.create_at(anchor);
            let _ = tx.create_at(overlay);
            tx.edit::<DebugId>(anchor).id("nv-probe-anchor");
            tx.edit::<TextContent>(anchor).text("anchor");
            tx.edit::<Overlay>(overlay).anchor_id("nv-probe-anchor").options(flags);
            tx.edit::<Visual>(overlay).opacity(0.5);
            tx.edit::<TextContent>(overlay).text("overlay");
            tx.set_children(NodeId::ROOT, &[anchor, overlay]);
        }
    };
    let overlay = NodeId::new(3, 0);
    let expected = {
        let mut fresh = Live::mount()?;
        fresh.commit(build(OverlayFlags::OPEN))?;
        fresh.attr(overlay, "style")?
    };
    let mut live = Live::mount()?;
    live.commit_unchecked(build(OverlayFlags::OPEN | OverlayFlags::AUTO_SIZE))?;
    let positioned = live.attr(overlay, "style")?.unwrap_or_default();
    check(positioned.contains("position"), || format!("fallback did not position the overlay: {positioned:?}"))?;
    live.commit(|tx| {
        tx.edit::<Overlay>(overlay).options(OverlayFlags::OPEN);
    })?;
    let style = live.attr(overlay, "style")?;
    check(style == expected, || format!("style after fallback exit {style:?} != fresh mount {expected:?}"))
}

/// SSR adoption compares once: values that match the server markup keep their DOM nodes, values
/// that differ are written.
fn hydration() -> Probe {
    let markup = NodeId::new(4, 0);
    let changed = NodeId::new(5, 0);
    let inner = "<b>preserve me</b>";
    let build = |text: &'static str, label: &'static str, bg: Rgba| {
        move |tx: &mut Transaction<'_>| {
            let (same, differs) = (NodeId::new(2, 0), NodeId::new(3, 0));
            let _ = tx.create_at(NodeId::ROOT);
            let _ = tx.create_at(same);
            let _ = tx.create_at(differs);
            let _ = tx.create_at(markup);
            let _ = tx.create_at(changed);
            tx.edit::<TextContent>(same).text("same text");
            tx.edit::<Accessibility>(same).label("same label");
            tx.edit::<TextContent>(differs).text(text);
            tx.edit::<Accessibility>(differs).label(label);
            tx.edit::<Visual>(differs).background(bg);
            tx.edit::<WebHtml>(markup).html(inner);
            tx.edit::<WebHtml>(changed).html(&format!("<i>{text}</i>"));
            tx.set_children(NodeId::ROOT, &[same, differs, markup, changed]);
        }
    };
    let (same, differs) = (NodeId::new(2, 0), NodeId::new(3, 0));
    let mut server_store = new_store();
    let mut server = WebBackend::new();
    nativeview_web_html_web::register_web_html_systems(server.table_registry_mut());
    commit(&mut server, &mut server_store, build("server", "server label", Rgba::rgb(200, 0, 0)))?;
    let ssr = server.render_ssr(&server_store);

    let expected = {
        let mut fresh = Live::mount()?;
        fresh.commit(build("client", "client label", Rgba::rgb(0, 0, 200)))?;
        fresh.attr(differs, "class")?
    };

    let host = append_host()?;
    let staging = crate::fixture::document()?.create_element("div").map_err(|_| "staging")?;
    staging.set_inner_html(&ssr.html);
    let ssr_root = staging.query_selector("[data-nv-id=\"1\"]").ok().flatten().ok_or("missing SSR root")?;
    let _ = host.set_attribute("data-nv-id", "1");
    host.set_inner_html(&ssr_root.inner_html());
    let original = host.query_selector("b").ok().flatten().ok_or("missing SSR plugin child")?;
    let same_text_node = host
        .query_selector(&format!("[data-nv-id=\"{}\"]", same.raw()))
        .ok()
        .flatten()
        .and_then(|e| e.first_child())
        .ok_or("missing SSR text node")?;
    let mut live = Live { web: WebBackend::hydrate_into(host.clone()), host, store: new_store() };
    nativeview_web_html_web::register_web_html_systems(live.web.table_registry_mut());
    live.commit(build("client", "client label", Rgba::rgb(0, 0, 200)))?;

    check(live.web.hydration_report().mismatches.is_empty(), || "SSR elements were not adopted".to_owned())?;
    check(live.el(markup)?.first_element_child() == Some(original), || "matching plugin child replaced".into())?;
    check(live.web.renderer().plugin_inner_html(markup) == Some(inner), || "SSR mirror not claimed".into())?;
    check(live.attr(markup, "data-nv-html-hash")?.is_none(), || "SSR hash not consumed".into())?;
    check(live.el(changed)?.inner_html() == "<i>client</i>", || "stale server fragment".into())?;
    live.check_text(same)?;
    live.check_text(differs)?;
    let kept = live.el(same)?.first_child();
    check(kept.as_ref() == Some(&same_text_node), || "matching SSR text node was replaced".to_owned())?;
    check(live.attr(differs, "aria-label")?.as_deref() == Some("client label"), || "hydrated aria-label".to_owned())?;
    let class = live.attr(differs, "class")?;
    check(class == expected, || format!("hydrated class {class:?} != fresh mount {expected:?}"))
}

/// A server plugin may be absent from the client's initial store. Its children
/// have no retained identity, even when their tags match client store children.
fn released_ssr_markup() -> Probe {
    let (leaf, parent, child) = (NodeId::new(2, 0), NodeId::new(3, 0), NodeId::new(4, 0));
    let mut server = Live::mount()?;
    server.commit(|tx| {
        for id in [NodeId::ROOT, leaf, parent] { let _ = tx.create_at(id); }
        tx.set_children(NodeId::ROOT, &[leaf, parent]);
        tx.edit::<WebHtml>(leaf).html("<b>stale</b>");
        tx.edit::<WebHtml>(parent).html("<div data-old>unmanaged</div>");
    })?;
    let host = append_host()?;
    host.set_inner_html(&server.web.render_ssr(&server.store).html);
    let stale = host.query_selector("[data-old]").ok().flatten().ok_or("missing raw child")?;
    let mut live = Live { web: WebBackend::hydrate_into(host.clone()), host, store: new_store() };
    live.commit(|tx| {
        for id in [NodeId::ROOT, leaf, parent, child] { let _ = tx.create_at(id); }
        tx.set_children(NodeId::ROOT, &[leaf, parent]);
        tx.edit::<TextContent>(leaf).text("client");
        tx.set_children(parent, &[child]);
        tx.edit::<TextContent>(child).text("retained");
    })?;
    check(!stale.is_connected() && live.el(child)? != stale, || "adopted raw plugin child".into())?;
    for id in [leaf, parent] {
        check(live.attr(id, "data-nv-html-hash")?.is_none(), || "stale hash".into())?;
    }
    live.check_text(leaf)?;
    live.check_text(child)
}

/// A mount container may have the right spelling in the wrong namespace.
/// It must survive as the container while the client creates an actual SVG root.
fn hydration_namespace() -> Probe {
    let host = append_host()?;
    let mount = crate::fixture::document()?.create_element("svg").map_err(|_| "HTML svg")?;
    mount.set_attribute("data-nv-id", "1").map_err(|_| "root id")?;
    host.append_child(&mount).map_err(|_| "mount")?;
    let mut live = Live { web: WebBackend::hydrate_into(mount.clone()), host, store: new_store() };
    live.web.register_table_system(SvgTagProbe);
    live.commit(|tx| {
        let _ = tx.create_at(NodeId::ROOT);
        tx.edit::<HtmlDataAttrs>(NodeId::ROOT);
    })?;
    let root = live.el(NodeId::ROOT)?;
    check(root.namespace_uri().as_deref() == Some(SVG_NS) && root.parent_element() == Some(mount),
          || format!("adopted HTML element as SVG: {}", root.outer_html()))
}
