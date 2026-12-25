//! What the user does in a rich field: canceled in the browser, applied to the text of the field.

use std::cell::Cell;
use std::rc::Rc;
use std::sync::{Arc, Mutex, MutexGuard};

use nativeview_abi::NodeId;
use nativeview_backend_web::{WebRootEventSinks, WebRootEventsCtx};
use nativeview_text_input::{TextInputEventBufExt, TextSelection};
use wasm_bindgen::JsCast;
use wasm_bindgen::prelude::Closure;

use super::Rules;
use super::dom::{RichField, RichFields};
use crate::events::{read_dom_control_selection, write_dom_control_selection};
use crate::sync::{ImeCompositionGuard, InputSyncTracker, read_dom_control_value};

/// The text a control shows now, whoever wrote it. Nobody writes into a field that is not editable:
/// no browser lets it cancel a composition, so what one leaves there does not count.
pub(crate) fn live_value(
    fields: &Mutex<RichFields>,
    node: NodeId,
    el: &web_sys::Element,
) -> String {
    match lock(fields).get(node) {
        Some(field) if field.rules.editable => field.text_in_dom(),
        Some(field) => field.shown().to_owned(),
        None => read_dom_control_value(el).unwrap_or_default(),
    }
}

/// The selection of a control showing `value`.
pub(crate) fn live_selection(
    fields: &Mutex<RichFields>,
    node: NodeId,
    el: &web_sys::Element,
    value: &str,
) -> Option<TextSelection> {
    match lock(fields).get(node) {
        Some(field) => field.selection_in(value),
        None => read_dom_control_selection(el, value),
    }
}

/// Selects a range in a control showing `value`.
pub(crate) fn select(
    fields: &Mutex<RichFields>,
    node: NodeId,
    el: &web_sys::Element,
    value: &str,
    selection: TextSelection,
) {
    match lock(fields).get_mut(node) {
        Some(field) => field.select(selection),
        None => write_dom_control_selection(el, value, selection),
    }
}

pub(crate) fn lock(fields: &Mutex<RichFields>) -> MutexGuard<'_, RichFields> {
    fields.lock().unwrap_or_else(|e| e.into_inner())
}

/// Events that come this close together come from one click.
const SAME_CLICK_MS: f64 = 50.0;

/// What the handlers of rich fields share.
#[derive(Clone)]
pub(crate) struct Rich {
    pub(crate) fields: Arc<Mutex<RichFields>>,
    pub(crate) tracker: Arc<Mutex<InputSyncTracker>>,
    pub(crate) ime: Arc<ImeCompositionGuard>,
    pub(crate) sinks: WebRootEventSinks,
    /// When a menu last asked for undo or redo.
    pub(crate) stepped_at: Rc<Cell<f64>>,
}

impl Rich {
    pub(super) fn fields(&self) -> MutexGuard<'_, RichFields> {
        lock(&self.fields)
    }

    fn field_at(&self, ev: &web_sys::Event) -> Option<(NodeId, Rules)> {
        // In a shadow tree, `target` is the host by the time the window hears of it.
        let target = ev.composed_path().get(0).dyn_into::<web_sys::Node>().ok()?;
        let fields = self.fields();
        let node = fields.node_of(&target)?;
        Some((node, fields.get(node)?.rules))
    }

    /// Reports the text of the field as changed by the user.
    pub(crate) fn report(&self, node: NodeId) {
        let Some((text, selection)) = self
            .fields()
            .get(node)
            .map(|f| (f.shown().to_owned(), f.selection().unwrap_or_default()))
        else {
            return;
        };
        let changed = {
            let mut tracker = self.tracker.lock().unwrap_or_else(|e| e.into_inner());
            let changed = tracker.on_input_event(node, text, false);
            if changed.is_some() {
                tracker.record_selection(node, selection);
            }
            changed
        };
        if let Some(text) = changed {
            self.sinks.emit(|q, sid, ts| {
                q.push_text_change_with_selection(sid, node, ts, &text, selection)
            });
        }
    }

    pub(super) fn replace(&self, node: NodeId, range: TextSelection, text: &str, rules: Rules) {
        let (start, end) = range.ordered();
        let text = clean(text, rules.lines);
        {
            let mut fields = self.fields();
            let Some(field) = fields.get_mut(node) else {
                return;
            };
            let kept = units(field.shown()) - units(&field.shown()[start as usize..end as usize]);
            let text = match rules.max_units {
                Some(max) => fit(&text, max.saturating_sub(kept)),
                None => &text,
            };
            if start == end && text.is_empty() {
                return;
            }
            field.edit(start as usize, end as usize, text);
        }
        self.report(node);
    }

    fn undo(&self, node: NodeId, forward: bool) {
        let stepped = self
            .fields()
            .get_mut(node)
            .and_then(|f| f.step_back(forward));
        if stepped.is_some() {
            self.report(node);
        }
    }

    /// Undo from a menu. Safari sends one event for every step it recorded itself, to whatever field
    /// each was made in; the user asked for one step, in the field with the caret.
    pub(super) fn menu_step(&self, at: f64, forward: bool) {
        if at - self.stepped_at.replace(at) < SAME_CLICK_MS {
            return;
        }
        if let Some(region) = self.focused_region() {
            return self.region_undo(region, forward);
        }
        let field = self.fields().focused();
        if let Some((node, _)) = field.filter(|(_, rules)| rules.editable) {
            self.undo(node, forward);
        }
    }

    /// `beforeinput`: everything that can be canceled becomes an edit of the text. What cannot be
    /// (a composition, whatever a browser calls it) is written by the browser and read afterwards.
    fn before_input(&self, ev: &web_sys::Event) {
        self.end_task();
        self.answer(ev);
        if let Ok(host) = ev.composed_path().get(0).dyn_into::<web_sys::Element>()
            && ev.default_prevented()
        {
            let guard = self.fields().guard.clone();
            guard.arm(&host);
        }
    }

    /// An `input` event.
    pub(crate) fn browser_edited(&self) {
        let guard = self.fields().guard.clone();
        guard.browser_edited();
    }

    /// The task of the last canceled event is over.
    fn end_task(&self) {
        let guard = self.fields().guard.clone();
        guard.disarm();
    }

    fn answer(&self, ev: &web_sys::Event) {
        if let Some(region) = self.region_at(ev) {
            return self.region_input(region, ev);
        }
        let Some((node, rules)) = self.field_at(ev) else {
            return;
        };
        if !ev.cancelable() || self.ime.is_composing_node(node) {
            return;
        }
        ev.prevent_default();
        if !rules.editable {
            return;
        }
        let Some(input) = ev.dyn_ref::<web_sys::InputEvent>() else {
            return;
        };
        let kind = input.input_type();
        match kind.as_str() {
            "historyUndo" | "historyRedo" => {
                return self.menu_step(ev.time_stamp(), kind == "historyRedo");
            }
            _ => {}
        }
        let Some(range) = self.target(node, input) else {
            return;
        };
        let text = match kind.as_str() {
            // Enter in a field of one line is the app's: it hears the key.
            "insertParagraph" | "insertLineBreak" if !rules.lines => return,
            "insertParagraph" | "insertLineBreak" => "\n".to_owned(),
            _ if kind.starts_with("delete") => String::new(),
            _ if kind.starts_with("insert") => inserted(input),
            // Formatting is the app's: it hears the keys.
            _ => return,
        };
        self.replace(node, range, &text, rules);
    }

    /// The range an input event is about: what a word deletion or a correction covers, too.
    fn target(&self, node: NodeId, input: &web_sys::InputEvent) -> Option<TextSelection> {
        let fields = self.fields();
        let field = fields.get(node)?;
        let given = input
            .get_target_ranges()
            .get(0)
            .dyn_into::<web_sys::StaticRange>()
            .ok();
        let of_event = given.and_then(|r| {
            let start = field.offset(field.shown(), &r.start_container(), r.start_offset())?;
            let end = field.offset(field.shown(), &r.end_container(), r.end_offset())?;
            Some(TextSelection::new(start, end))
        });
        of_event.or_else(|| field.selection())
    }

    /// After every event that may have let somebody else write: takes over their text, puts back
    /// what else they changed.
    pub(crate) fn settle(&self, node: NodeId) {
        if self.ime.is_composing_node(node) {
            return;
        }
        {
            let mut fields = self.fields();
            fields.guard.take_back();
            let Some(field) = fields.get_mut(node) else {
                return;
            };
            if field.is_intact() {
                return;
            }
            let text = match field.rules.editable {
                true => field.text_in_dom(),
                false => field.shown().to_owned(),
            };
            field.adopt(&text);
        }
        self.report(node);
    }

    /// Copies the text itself; the browser would add the looks of the page around it.
    fn copy(&self, ev: &web_sys::Event, cut: bool) {
        if self.region_copy(ev, cut) {
            return;
        }
        let Some((node, rules)) = self.field_at(ev) else {
            return;
        };
        let Some(range) = self.fields().get(node).and_then(RichField::selection) else {
            return;
        };
        let (start, end) = range.ordered();
        let Some(data) = ev
            .dyn_ref::<web_sys::ClipboardEvent>()
            .and_then(|e| e.clipboard_data())
        else {
            return;
        };
        ev.prevent_default();
        if start == end {
            return;
        }
        let copied = self
            .fields()
            .get(node)
            .map(|f| f.shown()[start as usize..end as usize].to_owned())
            .unwrap_or_default();
        let _ = data.set_data("text/plain", &copied);
        if cut && rules.editable {
            self.replace(node, range, "", rules);
        }
    }

    /// Undo by key. The browser knows no step it could undo, so it sends no `historyUndo` itself.
    fn key(&self, ev: &web_sys::Event) {
        let Some(key) = ev.dyn_ref::<web_sys::KeyboardEvent>() else {
            return;
        };
        if ev.default_prevented() || key.alt_key() || !(key.meta_key() || key.ctrl_key()) {
            return;
        }
        let forward = match key.key().as_str() {
            "z" | "Z" => key.shift_key(),
            "y" if key.ctrl_key() => true,
            _ => return,
        };
        if let Some(region) = self.region_at(ev) {
            ev.prevent_default();
            if !self.ime.is_composing() {
                self.region_undo(region, forward);
            }
            return;
        }
        let Some((node, rules)) = self.field_at(ev) else {
            return;
        };
        ev.prevent_default();
        if rules.editable && !self.ime.is_composing_node(node) {
            self.undo(node, forward);
        }
    }
}

/// The text an input event brings.
pub(super) fn inserted(input: &web_sys::InputEvent) -> String {
    let dropped = || input.data_transfer()?.get_data("text/plain").ok();
    input.data().or_else(dropped).unwrap_or_default()
}

fn units(text: &str) -> usize {
    text.encode_utf16().count()
}

/// The start of `text` that takes at most `max` UTF-16 units, as `maxlength` counts.
fn fit(text: &str, max: usize) -> &str {
    let mut left = max;
    let end = text
        .char_indices()
        .find(|(_, c)| {
            let fits = c.len_utf16() <= left;
            left = left.saturating_sub(c.len_utf16());
            !fits
        })
        .map_or(text.len(), |(at, _)| at);
    &text[..end]
}

/// Line breaks as `\n`, or as spaces in a field of one line; other control characters go.
fn clean(text: &str, lines: bool) -> String {
    text.replace("\r\n", "\n")
        .replace('\r', "\n")
        .chars()
        .filter_map(|c| match c {
            '\n' | '\t' if !lines => Some(' '),
            '\n' | '\t' => Some(c),
            c if c.is_control() => None,
            c => Some(c),
        })
        .collect()
}

pub(crate) fn attach(ctx: &mut WebRootEventsCtx<'_>, rich: &Rich) {
    let on = |f: fn(&Rich, &web_sys::Event)| {
        let rich = rich.clone();
        move |ev: web_sys::Event| f(&rich, &ev)
    };
    ctx.on_root("beforeinput", false, on(Rich::before_input));
    // What the user does next is theirs, even if the browser was too busy for the timer.
    for next in ["compositionstart", "keydown", "pointerdown"] {
        ctx.on_root(next, true, on(|rich, _| rich.end_task()));
    }
    ctx.on_root(
        "focusin",
        false,
        on(|rich, ev| {
            if rich.region_at(ev).is_some() {
                rich.fields().select_wanted(false);
            } else if let Some((node, _)) = rich.field_at(ev)
                && let Some(field) = rich.fields().get_mut(node)
            {
                field.focused();
            }
        }),
    );
    ctx.on_root("mouseup", false, on(Rich::whole_field));
    ctx.on_document(
        "selectionchange",
        false,
        on(|rich, _| {
            rich.end_task();
            rich.report_region();
        }),
    );
    ctx.on_root("copy", false, on(|rich, ev| rich.copy(ev, false)));
    ctx.on_root("cut", false, on(|rich, ev| rich.copy(ev, true)));
    // Behind the app's own key handling, which may prevent the default.
    if let Some(window) = web_sys::window() {
        ctx.on_target(window.clone().into(), "keydown", false, on(Rich::key));
        watch(ctx, rich, &window);
    }
}

/// Watches for changes that no input event announced.
fn watch(ctx: &mut WebRootEventsCtx<'_>, rich: &Rich, keeper: &web_sys::Window) {
    let on_change = {
        let rich = rich.clone();
        Closure::<dyn Fn(js_sys::Array)>::new(move |records: js_sys::Array| {
            let mut seen: Vec<NodeId> = Vec::new();
            for record in records.iter() {
                let record: web_sys::MutationRecord = record.unchecked_into();
                let node = record.target().and_then(|t| rich.fields().node_of(&t));
                if let Some(node) = node.filter(|n| !seen.contains(n)) {
                    seen.push(node);
                }
            }
            for node in seen {
                rich.settle(node);
            }
        })
    };
    let function: &js_sys::Function = on_change.as_ref().unchecked_ref();
    let Ok(observer) = web_sys::MutationObserver::new(function) else {
        return;
    };
    rich.fields().watch(observer.clone());
    let watch = Watch {
        observer,
        _on_change: on_change,
    };
    // It ends together with the listeners.
    ctx.on_target(
        keeper.clone().into(),
        "nv-rich-observer",
        false,
        move |_| {
            let _ = &watch;
        },
    );
}

/// What was changed last is not reported any more: nobody is left to hear it.
struct Watch {
    observer: web_sys::MutationObserver,
    _on_change: Closure<dyn Fn(js_sys::Array)>,
}

impl Drop for Watch {
    fn drop(&mut self) {
        self.observer.disconnect();
    }
}
