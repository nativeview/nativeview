//! The page surface's colour scheme on the document chrome the browser owns: the root element's
//! `color-scheme` (canvas, scrollbars, overscroll) and the `theme-color` the browser paints its
//! toolbar / status bar with, following the app's outermost `color-scheme` declaration
//! ([`nativeview_layout::outermost_color_scheme`], the `color_scheme` scene fact of native hosts)
//! rather than the OS when the app picks its own appearance.
//!
//! The colour comes from the page's own `<meta name="theme-color" media="(prefers-color-scheme:
//! …)">` for the app's scheme, else the computed background of `<body>` (then `<html>`). It is
//! written to one runtime-owned `<meta name="theme-color">` without `media`, placed before every
//! other one (browsers use the first that matches). With no declared scheme both are removed and
//! the page's metas apply as authored. Only the unscoped page surface owns the document chrome;
//! islands never touch it.

use nativeview_abi::ColorScheme;
use nativeview_layout::{NoResponsivePatches, StyleCascade, color_scheme_inputs_touched, outermost_color_scheme};
use nativeview_store::{ChangeSet, NodeId, NodeStore};
use nativeview_tables::tables::{Display, Visual};

/// Marks the runtime-owned `theme-color` meta.
const OWNED_META_ATTR: &str = "data-nv-theme-color";

/// The document chrome state of one page surface.
#[derive(Default)]
pub(crate) struct DocumentColorScheme {
    /// The scheme applied to the document (`None` before the first sync).
    applied: Option<Option<ColorScheme>>,
    doc: Option<web_sys::Document>,
    queue: Vec<NodeId>,
}

impl DocumentColorScheme {
    /// Re-derives the app's scheme when `changes` can move it and applies a new one to `doc`.
    pub(crate) fn sync(&mut self, doc: &web_sys::Document, store: &NodeStore, changes: &ChangeSet) {
        if self.applied.is_some() && !color_scheme_inputs_touched(changes) {
            return;
        }
        let cascade = StyleCascade {
            responsive: &NoResponsivePatches,
            interaction: None,
            inert: None,
        };
        let scheme = outermost_color_scheme(store, &mut self.queue, |id| {
            (cascade.display(store, id) != Display::None).then(|| cascade.scalar(store, id, Visual::COLOR_SCHEME))
        });
        if self.applied != Some(scheme) {
            self.applied = Some(scheme);
            self.doc = scheme.map(|_| doc.clone());
            apply(doc, scheme);
        }
    }

    /// Hands the document chrome back to the page (surface unmount or drop).
    pub(crate) fn release(&mut self, doc: &web_sys::Document) {
        self.doc = None;
        if self.applied.take().is_some_and(|s| s.is_some()) {
            apply(doc, None);
        }
    }
}

impl Drop for DocumentColorScheme {
    fn drop(&mut self) {
        if let Some(doc) = self.doc.take() {
            if self.applied.take().is_some_and(|s| s.is_some()) {
                apply(&doc, None);
            }
        }
    }
}

fn apply(doc: &web_sys::Document, scheme: Option<ColorScheme>) {
    use wasm_bindgen::JsCast;
    let name = scheme.map(|s| if s.is_dark() { "dark" } else { "light" });
    if let Some(root) = doc.document_element().and_then(|e| e.dyn_into::<web_sys::HtmlElement>().ok()) {
        let style = root.style();
        let _ = match name {
            Some(name) => style.set_property("color-scheme", name),
            None => style.remove_property("color-scheme").map(drop),
        };
    }
    let owned = doc.query_selector(&format!("meta[{OWNED_META_ATTR}]")).ok().flatten();
    let color = name.and_then(|name| authored_theme_color(doc, name).or_else(|| body_background_color(doc)));
    match (color, owned) {
        (Some(color), Some(meta)) => {
            let _ = meta.set_attribute("content", &color);
        }
        (Some(color), None) => insert_owned_meta(doc, &color),
        (None, Some(meta)) => meta.remove(),
        (None, None) => {}
    }
}

/// The page's own `theme-color` for `scheme` (`media` naming `prefers-color-scheme: <scheme>`).
fn authored_theme_color(doc: &web_sys::Document, scheme: &str) -> Option<String> {
    let metas = doc.query_selector_all(&format!("meta[name=\"theme-color\"]:not([{OWNED_META_ATTR}])")).ok()?;
    let want = format!("prefers-color-scheme:{scheme}");
    (0..metas.length())
        .filter_map(|i| metas.item(i))
        .filter_map(|node| wasm_bindgen::JsCast::dyn_into::<web_sys::Element>(node).ok())
        .find(|meta| {
            meta.get_attribute("media")
                .is_some_and(|m| m.chars().filter(|c| !c.is_whitespace()).collect::<String>().contains(&want))
        })
        .and_then(|meta| meta.get_attribute("content"))
        .filter(|c| !c.trim().is_empty())
}

/// The computed background of `<body>`, else `<html>`, when opaque enough to colour the chrome.
fn body_background_color(doc: &web_sys::Document) -> Option<String> {
    let window = doc.default_view()?;
    [doc.body().map(Into::into), doc.document_element()].into_iter().flatten().find_map(|el: web_sys::Element| {
        let bg = window.get_computed_style(&el).ok()??.get_property_value("background-color").ok()?;
        let transparent = bg.is_empty() || bg == "transparent" || bg.replace(' ', "").ends_with(",0)");
        (!transparent).then_some(bg)
    })
}

fn insert_owned_meta(doc: &web_sys::Document, color: &str) {
    let Ok(meta) = doc.create_element("meta") else { return };
    let _ = meta.set_attribute("name", "theme-color");
    let _ = meta.set_attribute(OWNED_META_ATTR, "");
    let _ = meta.set_attribute("content", color);
    let first = doc.query_selector("meta[name=\"theme-color\"]").ok().flatten();
    let head = doc.head().map(web_sys::Element::from).or_else(|| doc.document_element());
    match (first, head) {
        (Some(first), _) => {
            let _ = first.before_with_node_1(&meta);
        }
        (None, Some(head)) => {
            let _ = head.append_child(&meta);
        }
        (None, None) => {}
    }
}
