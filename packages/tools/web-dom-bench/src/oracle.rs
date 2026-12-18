//! The live DOM must equal what the SSR emitter renders for the same store: `render_ssr` (the
//! single source of every core and plugin attribute, class and own text) is parsed into an inert
//! document and compared element by element with the mounted tree, matched by `data-nv-id`:
//! the attribute set and values (`class` as a token set, `style` by its CSSOM serialization), own
//! text (the element's direct text nodes) and child element order.

use std::collections::HashMap;

use nativeview_backend_web::WebBackend;
use nativeview_store::NodeStore;
use wasm_bindgen::JsCast;

use crate::fixture::{check, Probe};

/// Attributes only one side carries by design.
const SSR_ONLY: &[&str] = &[
    "data-nv-ssr-hash", "data-nv-html-hash", nativeview_backend_web::ssr::CUSTOM_CLASS_HASH_ATTR,
];

/// Live attributes that are mount state, not a projection of the store: the surface's mount-root
/// marker on an adopted container and the server's original structural hash on a hydrated root.
const LIVE_ONLY: &[&str] = &["data-nv-root", "data-nv-ssr-hash"];
const CANVAS_RUNTIME: &[&str] = &["data-nv-root", "data-nv-ssr-hash", "width", "height", "style"];

/// Compares every element of `host`'s mounted tree with `web.render_ssr(store)`.
pub(crate) fn check_against_ssr(host: &web_sys::Element, web: &WebBackend, store: &NodeStore) -> Probe {
    let html = web.render_ssr(store).html;
    let parser = web_sys::DomParser::new().map_err(|_| "DOMParser")?;
    let ssr_doc = parser
        .parse_from_string(&html, web_sys::SupportedType::TextHtml)
        .map_err(|_| "parse SSR html")?;
    let ssr = index(&ssr_doc.query_selector_all("[data-nv-id]").map_err(|_| "ssr query")?);
    let mut live = index(&host.query_selector_all("[data-nv-id]").map_err(|_| "live query")?);
    // A hydrated mount container is the root element itself.
    if let Some(id) = host.get_attribute("data-nv-id") {
        live.insert(id, host.clone());
    }
    let scratch = crate::fixture::document()?
        .create_element("div")
        .map_err(|_| "scratch")?
        .dyn_into::<web_sys::HtmlElement>()
        .map_err(|_| "scratch html")?;
    for (id, live_el) in &live {
        let Some(ssr_el) = ssr.get(id) else {
            return Err(format!("[data-nv-id={id}] is live but not in SSR"));
        };
        let what = |s: &str| format!("[data-nv-id={id}] <{}> {s}", live_el.tag_name());
        check(live_el.namespace_uri() == ssr_el.namespace_uri() && live_el.local_name() == ssr_el.local_name(), || {
            what(&format!("tag != SSR <{}>", ssr_el.tag_name()))
        })?;
        if ssr_el.has_attribute("data-nv-html-hash") {
            let expected = ssr_el.child_nodes();
            let actual = live_el.child_nodes();
            check(actual.length() == expected.length() && (0..actual.length()).all(|i| {
                actual.item(i).is_some_and(|node| node.is_equal_node(expected.item(i).as_ref()))
            }), || what("plugin children differ from SSR"))?;
        }
        // A `<canvas>`'s `width` / `height` are its backing store (layout x devicePixelRatio) and
        // its `style` carries the measured auto-size lock: runtime state on both sides.
        let canvas = live_el.tag_name().eq_ignore_ascii_case("canvas");
        let (la, sa) = if canvas {
            (attrs(live_el, CANVAS_RUNTIME), attrs(ssr_el, CANVAS_RUNTIME))
        } else {
            (attrs(live_el, LIVE_ONLY), attrs(ssr_el, SSR_ONLY))
        };
        for (name, sv) in &sa {
            let lv = la.get(name).map(String::as_str);
            check(lv.is_some_and(|lv| same_value(&scratch, name, lv, sv)), || {
                what(&format!("{name}={lv:?}, SSR {sv:?}"))
            })?;
        }
        for name in la.keys() {
            check(sa.contains_key(name), || what(&format!("has {name}={:?} that SSR lacks", la[name])))?;
        }
        let (lt, st) = (own_text(live_el), own_text(ssr_el));
        check(lt == st, || what(&format!("own text {lt:?}, SSR {st:?}")))?;
        let (lc, sc) = (child_ids(live_el), child_ids(ssr_el));
        check(lc == sc, || what(&format!("children {lc:?}, SSR {sc:?}")))?;
    }
    for id in ssr.keys() {
        check(live.contains_key(id), || format!("[data-nv-id={id}] is in SSR but not live"))?;
    }
    Ok(())
}

fn index(list: &web_sys::NodeList) -> HashMap<String, web_sys::Element> {
    (0..list.length())
        .filter_map(|i| list.item(i)?.dyn_into::<web_sys::Element>().ok())
        .filter_map(|el| Some((el.get_attribute("data-nv-id")?, el)))
        .collect()
}

fn attrs(el: &web_sys::Element, skip: &[&str]) -> HashMap<String, String> {
    let names = el.get_attribute_names();
    (0..names.length())
        .filter_map(|i| names.get(i).as_string())
        .filter(|n| !skip.contains(&n.as_str()))
        .filter_map(|n| Some((n.clone(), el.get_attribute(&n)?)))
        // The compositor fast lane edits `style` through CSSOM, which leaves `style=""` once its
        // last property is removed: equivalent to no attribute.
        .filter(|(n, v)| !(n == "style" && v.trim().is_empty()))
        .collect()
}

fn same_value(scratch: &web_sys::HtmlElement, name: &str, live: &str, ssr: &str) -> bool {
    match name {
        "class" => class_tokens(live) == class_tokens(ssr),
        "style" => normalized_style(scratch, live) == normalized_style(scratch, ssr),
        _ => live == ssr,
    }
}

fn class_tokens(classes: &str) -> Vec<&str> {
    let mut v: Vec<&str> = classes.split_ascii_whitespace().collect();
    v.sort_unstable();
    v
}

fn normalized_style(scratch: &web_sys::HtmlElement, css: &str) -> String {
    let _ = scratch.set_attribute("style", css);
    scratch.style().css_text()
}

fn own_text(el: &web_sys::Element) -> String {
    let nodes = el.child_nodes();
    (0..nodes.length())
        .filter_map(|i| nodes.item(i))
        .filter(|n| n.node_type() == web_sys::Node::TEXT_NODE)
        .filter_map(|n| n.node_value())
        .collect()
}

fn child_ids(el: &web_sys::Element) -> Vec<String> {
    let kids = el.children();
    (0..kids.length())
        .filter_map(|i| kids.item(i)?.get_attribute("data-nv-id"))
        .collect()
}
