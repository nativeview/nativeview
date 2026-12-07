//! Live `wasm32` DOM backdrop management for `nv.text_input` rich spans.
//!
//! Zero DOM read-back (`[INV:web-no-dom-readback]`) and zero core-element style mutations
//! (`[INV:web-plugin-dom-ownership]`): styles the module-owned `inert` backdrop `<div>` directly
//! from `NodeStore` via [`super::write_backdrop_node_css`] and coordinates IME composition
//! visibility via `data-nv-spans-live` / `data-nv-spans-composing` attributes.

use nativeview_abi::hash::HashMap;
use nativeview_abi::NodeId;
use nativeview_store::NodeStore;
use nativeview_text_input::{effective_multiline, TextInputRef};
use wasm_bindgen::JsCast;

use super::{
    active_spans, needs_shared_monospace_metrics, render_spans_backdrop_html,
    write_backdrop_node_css,
};

#[derive(Debug, Default)]
pub(crate) struct SpanBackdropStore {
    entries: HashMap<NodeId, SpanBackdropEntry>,
}

#[derive(Debug)]
struct SpanBackdropEntry {
    target: web_sys::Element,
    backdrop: web_sys::HtmlElement,
    last_spans_hash: u64,
    last_value: String,
    last_multiline: bool,
    last_style_css: String,
    composing: bool,
}

impl SpanBackdropStore {
    pub(crate) fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    pub(crate) fn sync_node(
        &mut self,
        store: &NodeStore,
        node: NodeId,
        el: &web_sys::Element,
        ti: TextInputRef<'_>,
        is_composing: bool,
    ) {
        let Some(spans) = active_spans(store, ti) else {
            self.remove_with_element(node, Some(el));
            return;
        };
        let Some(window) = web_sys::window() else {
            return;
        };
        let Some(document) = window.document() else {
            return;
        };
        let Some(parent) = el.parent_element() else {
            return;
        };
        let multiline = effective_multiline(ti);
        let shared_mono = needs_shared_monospace_metrics(store, node, spans);
        let value =
            crate::sync::read_dom_control_value(el).unwrap_or_else(|| ti.value().to_owned());

        let entry = self.entries.entry(node).or_insert_with(|| {
            let div = document
                .create_element("div")
                .expect("create backdrop div")
                .dyn_into::<web_sys::HtmlElement>()
                .expect("div is HtmlElement");
            let _ = div.set_attribute("inert", "");
            let _ = div.set_attribute("data-nv-spans-backdrop", "1");
            SpanBackdropEntry {
                target: el.clone(),
                backdrop: div,
                last_spans_hash: 0,
                last_value: String::new(),
                last_multiline: !multiline,
                last_style_css: String::new(),
                composing: false,
            }
        });

        // Update tracked target element (handles `<input>` <-> `<textarea>` retag switches).
        if entry.target != *el {
            let _ = entry.target.remove_attribute("data-nv-spans-live");
            let _ = entry.target.remove_attribute("data-nv-spans-mono");
            entry.target = el.clone();
            entry.last_style_css.clear();
        }
        entry.composing = is_composing;

        let backdrop_node: &web_sys::Node = entry.backdrop.as_ref();
        if entry.backdrop.parent_element().as_ref() != Some(&parent) {
            let _ = parent.insert_before(backdrop_node, Some(el.as_ref()));
        }

        if multiline {
            let _ = entry.backdrop.set_attribute("data-nv-spans-multiline", "1");
        } else {
            let _ = entry.backdrop.remove_attribute("data-nv-spans-multiline");
        }
        if shared_mono {
            let _ = entry.backdrop.set_attribute("data-nv-spans-mono", "1");
            let _ = el.set_attribute("data-nv-spans-mono", "1");
        } else {
            let _ = entry.backdrop.remove_attribute("data-nv-spans-mono");
            let _ = el.remove_attribute("data-nv-spans-mono");
        }

        if entry.composing {
            let _ = el.remove_attribute("data-nv-spans-live");
            let _ = entry.backdrop.set_attribute("data-nv-spans-composing", "1");
        } else {
            let _ = el.set_attribute("data-nv-spans-live", "1");
            let _ = entry.backdrop.remove_attribute("data-nv-spans-composing");
        }

        let mut style_css = String::with_capacity(192);
        write_backdrop_node_css(store, node, spans, &mut style_css);
        if entry.last_style_css != style_css {
            let dst = entry.backdrop.style();
            dst.set_css_text(&style_css);
            entry.last_style_css = style_css;
        }

        let hash = spans.content_hash();
        if entry.last_spans_hash != hash
            || entry.last_value != value
            || entry.last_multiline != multiline
        {
            let mut html = String::with_capacity(value.len() + spans.len() * 48);
            render_spans_backdrop_html(&value, spans, multiline, &mut html);
            entry.backdrop.set_inner_html(&html);
            entry.last_spans_hash = hash;
            entry.last_value = value;
            entry.last_multiline = multiline;
        }
        entry.backdrop.set_scroll_top(el.scroll_top());
        entry.backdrop.set_scroll_left(el.scroll_left());
    }

    pub(crate) fn set_composing(
        &mut self,
        node: NodeId,
        el: Option<&web_sys::Element>,
        composing: bool,
    ) {
        let Some(entry) = self.entries.get_mut(&node) else {
            return;
        };
        entry.composing = composing;
        let target = el.unwrap_or(&entry.target);
        if composing {
            let _ = target.remove_attribute("data-nv-spans-live");
            let _ = entry.backdrop.set_attribute("data-nv-spans-composing", "1");
        } else {
            let _ = target.set_attribute("data-nv-spans-live", "1");
            let _ = entry.backdrop.remove_attribute("data-nv-spans-composing");
            entry.backdrop.set_scroll_top(target.scroll_top());
            entry.backdrop.set_scroll_left(target.scroll_left());
        }
    }

    pub(crate) fn sync_scroll(&self, node: NodeId, el: &web_sys::Element) {
        if let Some(entry) = self.entries.get(&node) {
            entry.backdrop.set_scroll_top(el.scroll_top());
            entry.backdrop.set_scroll_left(el.scroll_left());
        }
    }

    pub(crate) fn remove_with_element(&mut self, node: NodeId, el: Option<&web_sys::Element>) {
        if let Some(entry) = self.entries.remove(&node) {
            let _ = entry.target.remove_attribute("data-nv-spans-live");
            let _ = entry.target.remove_attribute("data-nv-spans-mono");
            entry.backdrop.remove();
        }
        if let Some(el) = el {
            let _ = el.remove_attribute("data-nv-spans-live");
            let _ = el.remove_attribute("data-nv-spans-mono");
        }
    }

    pub(crate) fn remove(&mut self, node: NodeId) {
        self.remove_with_element(node, None);
    }

    pub(crate) fn clear(&mut self) {
        for (_, entry) in self.entries.drain() {
            let _ = entry.target.remove_attribute("data-nv-spans-live");
            let _ = entry.target.remove_attribute("data-nv-spans-mono");
            entry.backdrop.remove();
        }
    }
}
