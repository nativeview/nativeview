//! Synchronized rich-span visual backdrop highlighting for `nv.text_input` on Web DOM & SSR.
//!
//! - Zero overhead when `TextInput::spans` is absent (`ResourceId::NONE`) or on password inputs
//!   (`is_password_input`), which always suppress spans and emit plain `<input>`/`<textarea>`.
//! - When spans are active on a non-password input:
//!   - Emits transparent-text inline CSS with an explicit visible `caret-color` so the native
//!     `<input>` / `<textarea>` retains 100% native selection, IME, clipboard, and caret behavior.
//!   - Escapes every text fragment through `push_text_escaped` (zero XSS on `<script>`, `&`, `"`).
//!   - On `wasm32`, mounts and synchronizes an `aria-hidden="true"` backdrop `<div>` directly behind
//!     the control, mirroring typography, padding, border, box size, and scroll offsets.

use core::fmt::Write as _;

use nativeview_abi::{ColorRgba, NodeId};
use nativeview_backend_web::html::push_text_escaped;
use nativeview_store::{NodeStore, ResourceId, Rgba};
use nativeview_tables::tables::Typography;
use nativeview_text_input::{
    clamp_span_to_text, is_password_input, TextInputRef, TextInputSpan, TextInputSpans,
    TextInputSpansView,
};

#[cfg(target_arch = "wasm32")]
use nativeview_abi::hash::HashMap;
#[cfg(target_arch = "wasm32")]
use nativeview_text_input::effective_multiline;

/// Returns the active non-empty [`TextInputSpansView`] for `ti`, or `None` when absent, empty,
/// or suppressed because `ti` is a password input.
#[inline]
pub fn active_spans<'a>(
    store: &'a NodeStore,
    ti: TextInputRef<'a>,
) -> Option<TextInputSpansView<'a>> {
    if is_password_input(ti) || ti.value().is_empty() {
        return None;
    }
    let handle = ti.spans();
    if handle == ResourceId::NONE {
        return None;
    }
    store
        .resource::<TextInputSpans>(handle)
        .filter(|v| !v.is_empty())
}

/// Resolves the inherited explicit foreground `Typography::color` for `node` (used to keep
/// `caret-color` and backdrop default text ink visible when the foreground control text is
/// transparent).
pub fn resolve_inherited_text_color(store: &NodeStore, node: NodeId) -> Option<Rgba> {
    let mut cur = Some(node);
    for _ in 0..128 {
        let nid = cur?;
        if let Some(typo) = store.try_row::<Typography>(nid)
            && typo.is_color_explicit()
        {
            return Some(typo.color());
        }
        cur = store.parent(nid);
    }
    None
}

#[inline]
fn write_css_rgba(c: ColorRgba, out: &mut String) {
    if c.a == 255 {
        let _ = write!(out, "rgb({},{},{})", c.r, c.g, c.b);
    } else {
        let a = f32::from(c.a) / 255.0;
        let _ = write!(out, "rgba({},{},{},{a:.3})", c.r, c.g, c.b);
    }
}

/// Emits inline CSS on the `<input>`/`<textarea>` only when rich spans are active on a
/// non-password field. Leaves plain and password inputs completely untouched.
pub fn write_spans_inline_css(
    store: &NodeStore,
    node: NodeId,
    ti: TextInputRef<'_>,
    out: &mut String,
) {
    if active_spans(store, ti).is_none() {
        return;
    }
    out.push_str(
        "color:transparent;-webkit-text-fill-color:transparent;background-color:transparent;position:relative;z-index:1;",
    );
    if let Some(ink) = resolve_inherited_text_color(store, node) {
        out.push_str("caret-color:");
        write_css_rgba(ColorRgba::from(ink), out);
        out.push(';');
    } else {
        out.push_str("caret-color:auto;");
    }
}

fn write_span_css(span: TextInputSpan, out: &mut String) {
    if let Some(fg) = span.color() {
        out.push_str("color:");
        write_css_rgba(fg, out);
        out.push(';');
    }
    if let Some(bg) = span.background() {
        out.push_str("background-color:");
        write_css_rgba(bg, out);
        out.push_str(";border-radius:3px;");
    }
    if span.font_weight > 0 {
        let _ = write!(out, "font-weight:{};", span.font_weight);
    }
    if span.flags.italic() {
        out.push_str("font-style:italic;");
    }
    if span.flags.monospace() {
        out.push_str("font-family:ui-monospace,SFMono-Regular,Menlo,Monaco,Consolas,monospace;");
    }
    match (span.flags.underline(), span.flags.strikethrough()) {
        (true, true) => out.push_str("text-decoration:underline line-through;"),
        (true, false) => out.push_str("text-decoration:underline;"),
        (false, true) => out.push_str("text-decoration:line-through;"),
        (false, false) => {}
    }
}

/// Renders HTML-escaped rich-span markup for the synchronized `aria-hidden="true"` backdrop `<div>`.
///
/// Every text slice passes through [`push_text_escaped`], guaranteeing zero HTML/XSS injection
/// for `<script>`, `&`, `"`, and malformed UTF-8 offsets (clamped via [`clamp_span_to_text`]).
pub fn render_spans_backdrop_html(
    text: &str,
    spans: TextInputSpansView<'_>,
    multiline: bool,
    out: &mut String,
) {
    let mut cursor = 0usize;
    for span in spans.iter() {
        let Some((s, e)) = clamp_span_to_text(span, text) else {
            continue;
        };
        if s < cursor {
            continue;
        }
        if s > cursor {
            push_text_escaped(&text[cursor..s], out);
        }
        if span.has_style() {
            out.push_str("<span style=\"");
            write_span_css(span, out);
            out.push_str("\">");
            push_text_escaped(&text[s..e], out);
            out.push_str("</span>");
        } else {
            push_text_escaped(&text[s..e], out);
        }
        cursor = e;
    }
    if cursor < text.len() {
        push_text_escaped(&text[cursor..], out);
    }
    if multiline && text.ends_with('\n') {
        out.push_str("&#8203;");
    }
}

#[cfg(target_arch = "wasm32")]
#[derive(Debug, Default)]
pub(crate) struct SpanBackdropStore {
    entries: HashMap<NodeId, SpanBackdropEntry>,
}

#[cfg(target_arch = "wasm32")]
#[derive(Debug)]
struct SpanBackdropEntry {
    backdrop: web_sys::HtmlElement,
    last_spans_hash: u64,
    last_value: String,
    last_multiline: bool,
}

#[cfg(target_arch = "wasm32")]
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
    ) {
        use wasm_bindgen::JsCast;

        let Some(spans) = active_spans(store, ti) else {
            self.remove(node);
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
        let value = crate::sync::read_dom_control_value(el).unwrap_or_else(|| ti.value().to_owned());

        // Ensure parent establishes a positioning context for the absolute backdrop sibling.
        if let Ok(Some(parent_cs)) = window.get_computed_style(&parent)
            && parent_cs.get_property_value("position").ok().as_deref() == Some("static")
            && let Some(parent_html) = parent.dyn_ref::<web_sys::HtmlElement>()
        {
            let _ = parent_html.style().set_property("position", "relative");
        }

        let entry = self.entries.entry(node).or_insert_with(|| {
            let div = document
                .create_element("div")
                .expect("create backdrop div")
                .dyn_into::<web_sys::HtmlElement>()
                .expect("div is HtmlElement");
            let _ = div.set_attribute("aria-hidden", "true");
            let _ = div.set_attribute("data-nv-spans-backdrop", "1");
            SpanBackdropEntry {
                backdrop: div,
                last_spans_hash: 0,
                last_value: String::new(),
                last_multiline: !multiline,
            }
        });

        let backdrop_node: &web_sys::Node = entry.backdrop.as_ref();
        if entry.backdrop.parent_element().as_ref() != Some(&parent) {
            let _ = parent.insert_before(backdrop_node, Some(el.as_ref()));
        }

        mirror_backdrop_style(&window, store, node, el, &entry.backdrop, multiline);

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

    pub(crate) fn sync_scroll(&self, node: NodeId, el: &web_sys::Element) {
        if let Some(entry) = self.entries.get(&node) {
            entry.backdrop.set_scroll_top(el.scroll_top());
            entry.backdrop.set_scroll_left(el.scroll_left());
        }
    }

    pub(crate) fn remove(&mut self, node: NodeId) {
        if let Some(entry) = self.entries.remove(&node) {
            entry.backdrop.remove();
        }
    }

    pub(crate) fn clear(&mut self) {
        for (_, entry) in self.entries.drain() {
            entry.backdrop.remove();
        }
    }
}

#[cfg(target_arch = "wasm32")]
fn mirror_backdrop_style(
    window: &web_sys::Window,
    store: &NodeStore,
    node: NodeId,
    el: &web_sys::Element,
    backdrop: &web_sys::HtmlElement,
    multiline: bool,
) {
    use wasm_bindgen::JsCast;

    let dst = backdrop.style();
    let _ = dst.set_property("position", "absolute");
    let _ = dst.set_property("pointer-events", "none");
    let _ = dst.set_property("overflow", "hidden");
    let _ = dst.set_property("z-index", "0");
    let _ = dst.set_property("border-style", "solid");
    let _ = dst.set_property("border-color", "transparent");
    let _ = dst.set_property("white-space", if multiline { "pre-wrap" } else { "pre" });
    let _ = dst.set_property("overflow-wrap", if multiline { "break-word" } else { "normal" });

    if let Some(el_html) = el.dyn_ref::<web_sys::HtmlElement>() {
        let _ = dst.set_property("left", &format!("{}px", el_html.offset_left()));
        let _ = dst.set_property("top", &format!("{}px", el_html.offset_top()));
        let _ = dst.set_property("width", &format!("{}px", el_html.offset_width()));
        let _ = dst.set_property("height", &format!("{}px", el_html.offset_height()));
    }

    if let Ok(Some(cs)) = window.get_computed_style(el) {
        const PROPS: &[&str] = &[
            "font-family",
            "font-size",
            "font-weight",
            "font-style",
            "line-height",
            "letter-spacing",
            "word-spacing",
            "tab-size",
            "text-align",
            "direction",
            "padding-top",
            "padding-right",
            "padding-bottom",
            "padding-left",
            "border-top-width",
            "border-right-width",
            "border-bottom-width",
            "border-left-width",
            "border-radius",
            "box-sizing",
        ];
        for &prop in PROPS {
            if let Ok(v) = cs.get_property_value(prop)
                && !v.is_empty()
            {
                let _ = dst.set_property(prop, &v);
            }
        }
    }

    if let Some(ink) = resolve_inherited_text_color(store, node) {
        let mut color = String::with_capacity(24);
        write_css_rgba(ColorRgba::from(ink), &mut color);
        let _ = dst.set_property("color", &color);
    }
}
