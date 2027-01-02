//! The live element of a rich field: painting its text, and reading places in it.

use nativeview_abi::NodeId;
use nativeview_abi::hash::HashMap;
use nativeview_text_input::{
    TextInputSpan, TextSelection, utf8_byte_to_utf16_offset, utf16_offset_to_utf8_byte,
};
use wasm_bindgen::{JsCast, JsValue};
use web_sys::{Element, HtmlElement, Node, Text};

use super::Rules;
use super::guard::Guard;
use super::live::{WebDomTree, is_filler, push_text};
use super::region::RichRegion;
use super::runs::{
    Change, FILLER, MONOSPACE, RunStyle, change, needs_filler, runs, shift, write_color,
};

/// Steps a field remembers for undo.
const MAX_STEPS: usize = 200;
/// Typing goes on in one step until the user pauses this long.
const PAUSE_MS: f64 = 1_000.0;

/// All live rich fields of a surface.
#[derive(Debug, Default)]
pub(crate) struct RichFields {
    fields: HashMap<NodeId, RichField>,
    /// The field of every element, to find the one an event is in without asking them all.
    nodes: Elements,
    pub(super) regions: HashMap<NodeId, RichRegion>,
    /// Takes back what a browser does after an event was canceled.
    pub(super) guard: Guard,
    /// Whether the nodes in the regions have changed.
    pub(super) unsealed: bool,
    observer: Option<web_sys::MutationObserver>,
}

/// Elements with the raw id of their node.
#[derive(Debug)]
struct Elements(js_sys::WeakMap);

impl Default for Elements {
    fn default() -> Self {
        Self(js_sys::WeakMap::new())
    }
}

#[derive(Debug)]
struct Step {
    text: String,
    spans: Vec<TextInputSpan>,
    selection: TextSelection,
}

#[derive(Debug, Clone)]
struct PaintedRun {
    el: Element,
    style: RunStyle,
    /// `(style attribute, CSSOM cssText)` observed right after applying `style` via single
    /// CSSOM property calls.
    snapshot: (Option<String>, String),
}

/// One live rich field.
#[derive(Debug)]
pub(crate) struct RichField {
    el: Element,
    shown: String,
    spans: Vec<TextInputSpan>,
    /// Last painted run elements with their styles and observed `style` attribute text.
    painted: Vec<PaintedRun>,
    /// Spans the app sent while the browser owned the text.
    late_spans: Option<Vec<TextInputSpan>>,
    pub(crate) rules: Rules,
    /// A region reads the field together with others: it has the focus and takes the input, and the
    /// app keeps the history.
    pub(crate) in_region: bool,
    /// Selection to make once the field has the focus: the browser would give it the focus.
    wanted: Option<TextSelection>,
    /// Undo steps of the user, for apps that keep none themselves.
    past: Vec<Step>,
    future: Vec<Step>,
    /// When and where typing left off, to continue its undo step.
    typing: Option<(f64, usize)>,
}

impl RichFields {
    pub(crate) fn get(&self, node: NodeId) -> Option<&RichField> {
        self.fields.get(&node)
    }

    pub(crate) fn get_mut(&mut self, node: NodeId) -> Option<&mut RichField> {
        self.fields.get_mut(&node)
    }

    /// The field whose element is `el`.
    pub(crate) fn node_of(&self, el: &Node) -> Option<NodeId> {
        let mut at = Some(el.clone());
        while let Some(el) = at {
            if let Some(raw) = self.nodes.0.get(&el).as_f64() {
                let node = NodeId::from_raw(raw as u32)?;
                return self.get(node).filter(|f| *f.el == el).map(|_| node);
            }
            at = el.parent_node();
        }
        None
    }

    pub(super) fn for_each(&mut self, mut change: impl FnMut(NodeId, &mut RichField)) {
        for (&node, field) in &mut self.fields {
            change(node, field);
        }
    }

    /// The field with the focus, and what the user may do in it.
    pub(crate) fn focused(&self) -> Option<(NodeId, Rules)> {
        let (&node, field) = self.fields.iter().find(|(_, f)| !f.in_region && f.has_focus())?;
        Some((node, field.rules))
    }

    /// The text of the field of one line that `el` is in.
    pub(crate) fn line_of(&self, el: &Node) -> Option<String> {
        let field = self.get(self.node_of(el)?)?;
        (!field.rules.lines).then(|| field.shown.clone())
    }

    /// The field on `el`, new when the node has none or another element.
    pub(crate) fn mount(&mut self, node: NodeId, el: &Element) -> &mut RichField {
        use std::collections::hash_map::Entry;
        let observe_el = |observer: &Option<web_sys::MutationObserver>, nodes: &Elements| {
            if let Some(observer) = observer {
                observe(observer, el);
            }
            nodes.0.set(el, &JsValue::from(node.raw()));
        };
        match self.fields.entry(node) {
            Entry::Occupied(mut occ) => {
                if occ.get().el != *el {
                    observe_el(&self.observer, &self.nodes);
                    occ.insert(RichField::new(el.clone()));
                }
                occ.into_mut()
            }
            Entry::Vacant(vac) => {
                observe_el(&self.observer, &self.nodes);
                vac.insert(RichField::new(el.clone()))
            }
        }
    }

    pub(crate) fn remove(&mut self, node: NodeId) {
        self.fields.remove(&node);
    }

    pub(crate) fn clear(&mut self) {
        self.fields.clear();
        self.regions.clear();
    }

    /// Reports changes others make to the fields to `observer`.
    pub(crate) fn watch(&mut self, observer: web_sys::MutationObserver) {
        for field in self.fields.values() {
            observe(&observer, &field.el);
        }
        if let Some(old) = self.observer.replace(observer) {
            old.disconnect();
        }
    }
}

fn observe(observer: &web_sys::MutationObserver, el: &Element) {
    let init = web_sys::MutationObserverInit::new();
    init.set_child_list(true);
    init.set_character_data(true);
    init.set_subtree(true);
    let _ = observer.observe_with_options(el, &init);
}

fn now() -> f64 {
    js_sys::Date::now()
}

impl RichField {
    fn new(el: Element) -> Self {
        Self {
            el,
            shown: String::new(),
            spans: Vec::new(),
            painted: Vec::new(),
            late_spans: None,
            rules: Rules::default(),
            in_region: false,
            wanted: None,
            past: Vec::new(),
            future: Vec::new(),
            typing: None,
        }
    }

    pub(crate) fn element(&self) -> &Element {
        &self.el
    }

    /// The text the field shows, as the model has it.
    pub(crate) fn shown(&self) -> &str {
        &self.shown
    }

    /// Shows what the app sent. The user's undo steps end where somebody else changed the text.
    pub(crate) fn show(&mut self, text: &str, spans: Vec<TextInputSpan>) {
        let selection = self.selection();
        let moved = change(&self.shown, text, None);
        if moved.is_some() {
            self.past.clear();
            self.future.clear();
            self.typing = None;
            text.clone_into(&mut self.shown);
        }
        self.spans = spans;
        self.late_spans = None;
        self.paint();
        if let Some(selection) = selection {
            let moved = |offset: u32| moved.map_or(offset, |change| change.follow(offset));
            self.select(TextSelection::new(
                moved(selection.anchor),
                moved(selection.focus),
            ));
        }
    }

    /// Shows a text that arrived while the browser owned the field, with the spans that came along.
    pub(crate) fn show_late(&mut self, text: &str) -> bool {
        let differs = self.shown != text;
        let spans = self.late_spans.take().unwrap_or_else(|| self.spans.clone());
        self.show(text, spans);
        differs
    }

    /// Keeps spans that arrive while the browser owns the text.
    pub(crate) fn show_later(&mut self, spans: Vec<TextInputSpan>) {
        self.late_spans = Some(spans);
    }

    /// Replaces a range of the text, as the user asked, and puts the caret behind it.
    pub(crate) fn edit(&mut self, start: usize, end: usize, text: &str) -> TextSelection {
        let typed =
            start == end && text.chars().count() == 1 && !text.contains(char::is_whitespace);
        self.remember(typed.then_some(start));
        let caret = start + text.len();
        self.shown.replace_range(start..end, text);
        shift(
            &mut self.spans,
            Change {
                at: start,
                old_end: end,
                new_end: caret,
            },
        );
        self.paint();
        self.typing = typed.then(|| (now(), caret));
        let selection = TextSelection::collapsed(caret as u32);
        self.select(selection);
        selection
    }

    /// Takes over a text that the browser or somebody else wrote into the element.
    pub(crate) fn adopt(&mut self, text: &str) {
        let selection = self.selection_in(text);
        let caret = selection.map(|s| s.focus as usize);
        if let Some(change) = change(&self.shown, text, caret) {
            self.remember(None);
            text.clone_into(&mut self.shown);
            shift(&mut self.spans, change);
        } else if let Some(late) = self.late_spans.take() {
            self.spans = late;
        }
        self.late_spans = None;
        self.paint();
        if let Some(selection) = selection {
            self.select(selection);
        }
    }

    fn remember(&mut self, typed_at: Option<usize>) {
        if self.in_region {
            return;
        }
        self.future.clear();
        let goes_on = self
            .typing
            .take()
            .is_some_and(|(at, caret)| typed_at == Some(caret) && now() - at < PAUSE_MS);
        if goes_on {
            return;
        }
        if self.past.len() == MAX_STEPS {
            self.past.remove(0);
        }
        let step = self.step();
        self.past.push(step);
    }

    fn step(&self) -> Step {
        Step {
            text: self.shown.clone(),
            spans: self.spans.clone(),
            selection: self.selection().unwrap_or_default(),
        }
    }

    /// Goes back (or forward again) one step of the user. `None` when there is none.
    pub(crate) fn step_back(&mut self, forward: bool) -> Option<TextSelection> {
        let next = if forward {
            self.future.pop()
        } else {
            self.past.pop()
        }?;
        let now = self.step();
        if forward {
            &mut self.past
        } else {
            &mut self.future
        }
        .push(now);
        self.typing = None;
        self.shown = next.text;
        self.spans = next.spans;
        self.paint();
        self.select(next.selection);
        Some(next.selection)
    }

    /// Whether the element shows exactly the text and the runs painted into it.
    pub(crate) fn is_intact(&self) -> bool {
        let runs = runs(&self.shown, &self.spans);
        if self.painted.len() != runs.len() {
            return false;
        }
        let mut child = self.el.first_child();
        for (run, known) in runs.iter().zip(&self.painted) {
            let Some(node) = child else { return false };
            let painted = run_text(&node).is_some_and(|t| t.data() == self.shown[run.text.clone()]);
            let same_style = *known.el == node
                && known.style == run.style
                && style_of(&node) == known.snapshot;
            if !painted || !same_style {
                return false;
            }
            child = node.next_sibling();
        }
        match (needs_filler(&self.shown), child) {
            (true, Some(node)) => is_clean_filler(&node) && node.next_sibling().is_none(),
            (false, None) => true,
            _ => false,
        }
    }

    /// Writes the runs of the text into the element, touching only what differs: a text node that
    /// stays keeps its spelling marks, and the browser keeps places in it.
    pub(crate) fn paint(&mut self) {
        let Some(document) = self.el.owner_document() else {
            return;
        };
        let runs = runs(&self.shown, &self.spans);
        let mut next_painted = Vec::with_capacity(runs.len());
        let mut child = self.el.first_child();
        for run in runs {
            let want = &self.shown[run.text];
            // Whatever is no run of ours was put here by somebody else.
            while let Some(node) = child.take_if(|node| run_text(node).is_none()) {
                child = node.next_sibling();
                let _ = self.el.remove_child(&node);
            }
            if let Some((node, text)) = child.clone().and_then(|n| run_text(&n).map(|t| (n, t))) {
                patch(&text, want);
                let el: &Element = node.unchecked_ref();
                let have = style_of(&node);
                let prev = self.painted.iter().find(|p| p.el == *el);
                let snapshot = match prev {
                    Some(p) if p.style == run.style && p.snapshot == have => have,
                    Some(p) if p.snapshot == have => {
                        apply_run_style(el, Some(p.style), run.style);
                        style_of(&node)
                    }
                    _ => {
                        apply_run_style(el, None, run.style);
                        style_of(&node)
                    }
                };
                next_painted.push(PaintedRun { el: el.clone(), style: run.style, snapshot });
                child = node.next_sibling();
            } else if let Ok(span) = document.create_element("span") {
                if !run.style.is_empty() {
                    apply_run_style(&span, None, run.style);
                }
                let _ = span.append_child(&document.create_text_node(want));
                let _ = self.el.insert_before(&span, child.as_ref());
                let snapshot = style_of(span.unchecked_ref());
                next_painted.push(PaintedRun { el: span, style: run.style, snapshot });
            }
        }
        self.painted = next_painted;
        let filler = needs_filler(&self.shown);
        while let Some(node) = child {
            child = node.next_sibling();
            if !(filler && child.is_none() && is_clean_filler(&node)) {
                let _ = self.el.remove_child(&node);
            }
        }
        if filler
            && !self.el.last_child().is_some_and(|n| is_filler(&n))
            && let Ok(br) = document.create_element("br")
        {
            let _ = br.set_attribute(FILLER, "1");
            let _ = self.el.append_child(&br);
        }
        let _ = if self.shown.is_empty() {
            self.el.set_attribute("data-nv-empty", "1")
        } else {
            self.el.remove_attribute("data-nv-empty")
        };
    }

    /// Whether the user has composed something that the model does not know yet. Keyboards on
    /// Android start a composition as soon as the caret stands in a word; until something is
    /// typed, nothing is at stake and changes by others need not wait.
    pub(crate) fn is_ahead(&self) -> bool {
        self.text_in_dom() != self.shown
    }

    /// The text in the element, whoever wrote it.
    pub(crate) fn text_in_dom(&self) -> String {
        let mut out = String::new();
        push_text(&self.el, true, &mut out);
        // The browser writes a no-break space where a plain one would not show; ours always show.
        if self.shown.contains('\u{a0}') {
            out
        } else {
            out.replace('\u{a0}', " ")
        }
    }

    /// The browser's selection, when both its ends are in the field.
    pub(crate) fn selection(&self) -> Option<TextSelection> {
        self.selection_in(&self.shown)
    }

    /// The browser's selection while the element shows `text`.
    pub(crate) fn selection_in(&self, text: &str) -> Option<TextSelection> {
        let s = selection_of(&self.el)?;
        let anchor = self.offset(text, &s.anchor_node()?, s.anchor_offset())?;
        let focus = self.offset(text, &s.focus_node()?, s.focus_offset())?;
        Some(TextSelection::new(anchor, focus))
    }

    fn has_focus(&self) -> bool {
        let tree = self.el.get_root_node();
        let active = match tree.dyn_ref::<web_sys::ShadowRoot>() {
            Some(shadow) => shadow.active_element(),
            None => self.el.owner_document().and_then(|d| d.active_element()),
        };
        match active {
            Some(active) if self.in_region => {
                let takes_input = active.dyn_ref().is_some_and(HtmlElement::is_content_editable);
                takes_input && active.contains(Some(&self.el))
            }
            active => active.as_ref() == Some(&self.el),
        }
    }

    /// Makes the selection that was asked for before the field had the focus.
    pub(crate) fn focused(&mut self) {
        if let Some(selection) = self.wanted.take() {
            self.select(selection);
        }
    }

    /// Selects a range of the text, now or once the field has the focus.
    pub(crate) fn select(&mut self, selection: TextSelection) {
        let selection = selection.clamp(&self.shown);
        if !self.has_focus() {
            // A region is asked for its own selection.
            self.wanted = (!self.in_region).then_some(selection);
            return;
        }
        if self.selection() == Some(selection) {
            return;
        }
        let Some(s) = selection_of(&self.el) else {
            return;
        };
        let (anchor, at) = self.place(selection.anchor as usize);
        let (focus, to) = self.place(selection.focus as usize);
        let _ = s.set_base_and_extent(&anchor, at, &focus, to);
    }

    /// The byte of the text that a place in the element stands before.
    pub(crate) fn offset(&self, text: &str, node: &Node, offset: u32) -> Option<u32> {
        if !self.el.contains(Some(node)) {
            return None;
        }
        let root_node: Node = self.el.clone().into();
        let units = crate::rect::utf16_before_in_dom::<WebDomTree>(&root_node, node, offset);
        Some(utf16_offset_to_utf8_byte(text, units as usize) as u32)
    }

    /// Measures client-space bounds of `[lo, hi]` in this rich `<div contenteditable>` field.
    /// Measures live DOM `Selection` directly during IME composition (`composing && live_query`),
    /// else converts explicit offsets against `live_text` across live DOM text nodes.
    pub(crate) fn selection_client_rect(
        &self, live_text: &str, range: (usize, usize), composing: bool, live_query: bool,
        line_metrics: (f32, f32),
    ) -> Option<crate::rect::BoxRect> {
        super::live::measure_rich_client_rect(&self.el, live_text, range, composing, live_query, line_metrics)
    }

    /// The place in the element before a byte of the text.
    pub(super) fn place(&self, offset: usize) -> (Node, u32) {
        let mut left = utf8_byte_to_utf16_offset(&self.shown, offset) as u32;
        let mut child = self.el.first_child();
        while let Some(node) = child {
            if let Some(text) = run_text(&node) {
                if left <= text.length() {
                    return (text.into(), left);
                }
                left -= text.length();
            }
            child = node.next_sibling();
        }
        (self.el.clone().into(), 0)
    }
}

/// The selection of the tree `el` is in. In a shadow tree the document only knows its host.
pub(super) fn selection_of(el: &Element) -> Option<web_sys::Selection> {
    let tree = el.get_root_node();
    let own = js_sys::Reflect::get(&tree, &JsValue::from_str("getSelection"))
        .ok()
        .and_then(|f| f.dyn_into::<js_sys::Function>().ok());
    match own {
        Some(get) => get.call0(&tree).ok()?.dyn_into().ok(),
        None => web_sys::window()?.get_selection().ok().flatten(),
    }
}

/// The text node of a run painted by us.
fn run_text(node: &Node) -> Option<Text> {
    let child = node.first_child()?;
    let ours = node.node_name() == "SPAN"
        && child.node_type() == Node::TEXT_NODE
        && child.next_sibling().is_none();
    ours.then(|| child.unchecked_into::<Text>())
}

/// Whether nobody else has touched the filler.
fn is_clean_filler(node: &Node) -> bool {
    is_filler(node)
        && node.first_child().is_none()
        && node.unchecked_ref::<Element>().get_attribute_names().length() == 1
}

fn style_of(node: &Node) -> (Option<String>, String) {
    let el: &HtmlElement = node.unchecked_ref();
    (el.get_attribute("style"), el.style().css_text())
}

/// Applies `next` onto a run `<span>` via single CSSOM property calls so a strict `style-src` CSP
/// without `'unsafe-inline'` never blocks rich-text styling. When `prev` is `Some`, only
/// properties that differ from `prev` are touched; when `prev` is `None`, any pre-existing `style`
/// attribute is first removed to drop foreign or SSR inline declarations.
fn apply_run_style(el: &Element, prev: Option<RunStyle>, next: RunStyle) {
    if next.is_empty() {
        if el.has_attribute("style") {
            let _ = el.remove_attribute("style");
        }
        return;
    }
    if prev.is_none() && el.has_attribute("style") {
        let _ = el.remove_attribute("style");
    }
    let css = el.unchecked_ref::<HtmlElement>().style();
    let set_opt = |name: &str, val: Option<&str>| match val {
        Some(v) => {
            let _ = css.set_property(name, v);
        }
        None => {
            let _ = css.remove_property(name);
        }
    };
    let old = prev.unwrap_or(RunStyle::EMPTY);
    let mut color_buf = String::new();
    if old.color != next.color {
        let val = next.color.map(|c| {
            color_buf.clear();
            write_color(c, &mut color_buf);
            color_buf.as_str()
        });
        set_opt("color", val);
    }
    if old.background != next.background {
        let val = next.background.map(|c| {
            color_buf.clear();
            write_color(c, &mut color_buf);
            color_buf.as_str()
        });
        set_opt("background-color", val);
        set_opt("border-radius", next.background.map(|_| "3px"));
    }
    if old.font_weight != next.font_weight {
        let mut num_buf = [0u8; 10];
        let val = (next.font_weight > 0)
            .then(|| nativeview_abi::num::format_u32_ascii(u32::from(next.font_weight), &mut num_buf));
        set_opt("font-weight", val);
    }
    if old.italic != next.italic {
        set_opt("font-style", next.italic.then_some("italic"));
    }
    if old.monospace != next.monospace {
        set_opt("font-family", next.monospace.then_some(MONOSPACE));
    }
    if old.text_decoration() != next.text_decoration() {
        set_opt("text-decoration-line", next.text_decoration());
    }
}

fn patch(text: &Text, want: &str) {
    let have = text.data();
    if let Some(c) = change(&have, want, None) {
        let at = utf8_byte_to_utf16_offset(&have, c.at) as u32;
        let end = utf8_byte_to_utf16_offset(&have, c.old_end) as u32;
        let _ = text.replace_data(at, end - at, &want[c.at..c.new_end]);
    }
}
