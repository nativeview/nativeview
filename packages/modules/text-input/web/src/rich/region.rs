//! A region: the live element that takes the input for the fields in it.
//!
//! One `contenteditable` element holds all fields, because a browser selects across elements only
//! inside of one. What stays in one field is an edit of that field; everything else is a
//! [`TextCommand`] for the app.

use nativeview_abi::NodeId;
use nativeview_abi::hash::{HashMap, HashSet};
use nativeview_store::{NodeStore, NvTable};
use nativeview_text_input::{
    RegionCommand, RegionSelection, TextCommand, TextInput, TextPlace, TextRegion, TextRegionEvent,
    TextRegionEventBufExt, TextRegionRef, TextSelection, is_rich,
};
use wasm_bindgen::JsCast;
use web_sys::{Element, Node};

use super::dom::{RichFields, selection_of};
use super::events::{Rich, inserted};
use crate::sync::ImeCompositionGuard;

/// Marks what is no text. Its rule keeps it out of a selection: where a region begins or ends with
/// something that is not editable, Chrome and Safari would answer "select all" with a mere caret.
const NO_TEXT: &str = "data-nv-no-text";

/// One live region.
#[derive(Debug)]
pub(crate) struct RichRegion {
    el: Element,
    pub(crate) read_only: bool,
    /// The last request of the app for a selection.
    asked: u32,
    /// Selection the app asked for, until the fields are there and the region has the focus.
    wanted: Option<RegionSelection>,
    /// Selection the app knows.
    reported: Option<RegionSelection>,
    /// What is no text: the caret passes over it.
    sealed: HashSet<NodeId>,
}

impl RichRegion {
    fn new(el: Element) -> Self {
        Self {
            el,
            read_only: false,
            asked: 0,
            wanted: None,
            reported: None,
            sealed: HashSet::default(),
        }
    }

    fn has_focus(&self) -> bool {
        nativeview_backend_web::root_active_element(&self.el).as_ref() == Some(&self.el)
    }

    /// The fields in it, in the order of the text.
    fn fields(&self, all: &RichFields) -> Vec<NodeId> {
        let Ok(list) = self.el.query_selector_all("[data-nv-rich]") else {
            return Vec::new();
        };
        (0..list.length())
            .filter_map(|ix| all.node_of(&list.get(ix)?))
            .collect()
    }

    /// The place in a field that a place in the element stands for. Outside of every field it is the
    /// nearest one: for the end of a range the one before it, otherwise the one behind it.
    fn place(&self, all: &RichFields, node: &Node, offset: u32, end: bool) -> Option<TextPlace> {
        if !self.el.contains(Some(node)) {
            return None;
        }
        if let Some(id) = all.node_of(node) {
            let field = all.get(id)?;
            return Some(TextPlace::new(
                id,
                field.offset(field.shown(), node, offset)?,
            ));
        }
        // The first field behind the place: it follows the child the place stands before.
        let next = node.child_nodes().get(offset);
        let is_behind = |id: &NodeId| {
            let Some(field) = all.get(*id) else {
                return false;
            };
            let el: &Node = field.element();
            match &next {
                Some(child) => child.contains(Some(el)) || follows(child, el),
                None => !node.contains(Some(el)) && follows(node, el),
            }
        };
        let fields = self.fields(all);
        let behind = fields.partition_point(|id| !is_behind(id));
        let start_of = |ix: usize| Some(TextPlace::new(*fields.get(ix)?, 0));
        let end_of = |ix: usize| {
            let id = *fields.get(ix)?;
            Some(TextPlace::new(id, all.get(id)?.shown().len() as u32))
        };
        let before = behind.checked_sub(1).and_then(end_of);
        if end {
            before.or_else(|| start_of(behind))
        } else {
            start_of(behind).or(before)
        }
    }
}

/// Whether `b` comes after `a` in the document.
fn follows(a: &Node, b: &Node) -> bool {
    a.compare_document_position(b) & Node::DOCUMENT_POSITION_FOLLOWING != 0
}

impl RichFields {
    fn region(&self, region: NodeId) -> Option<&RichRegion> {
        self.regions.get(&region)
    }

    /// The region whose element is `el`.
    pub(crate) fn region_on(&self, el: &Node) -> Option<NodeId> {
        self.regions
            .iter()
            .find(|(_, r)| *r.el == *el)
            .map(|(&id, _)| id)
    }

    /// The region `el` is in.
    fn region_around(&self, el: &Node) -> Option<NodeId> {
        self.regions
            .iter()
            .find(|(_, r)| r.el.contains(Some(el)))
            .map(|(&id, _)| id)
    }

    /// Takes `el` as the element of a region. A selection that is asked for is made once the fields
    /// of this commit are there. `true` when the user may now write where they could not, or the other
    /// way round.
    pub(crate) fn mount_region(
        &mut self,
        region: NodeId,
        el: &Element,
        row: TextRegionRef<'_>,
    ) -> bool {
        let live = self
            .regions
            .entry(region)
            .or_insert_with(|| RichRegion::new(el.clone()));
        if live.el != *el {
            *live = RichRegion::new(el.clone());
        }
        let locks = live.read_only != row.read_only();
        live.read_only = row.read_only();
        if live.asked != row.selection_gen() {
            live.asked = row.selection_gen();
            live.wanted = row.wanted_selection();
        }
        locks
    }

    /// The field of `region` that the user composes in.
    pub(crate) fn composing_in(
        &self,
        region: NodeId,
        ime: &ImeCompositionGuard,
    ) -> Option<(NodeId, Element)> {
        let node = self.region(region).and(ime.composing_node())?;
        Some((node, self.get(node)?.element().clone()))
    }

    /// Makes the selections that were asked for, in regions that have the focus. While the user
    /// composes, the caret is theirs, and moving it would end the composition.
    pub(crate) fn select_wanted(&mut self, composing: bool) {
        if composing {
            self.regions.values_mut().for_each(|r| r.wanted = None);
            return;
        }
        let ready = |(&id, r): (&NodeId, &RichRegion)| Some((id, r.wanted.filter(|_| r.has_focus())?));
        let wanted: HashMap<NodeId, RegionSelection> = self.regions.iter().filter_map(ready).collect();
        for (id, selection) in wanted {
            self.select_region(id, selection);
        }
    }

    /// Selects now. The app knows of it, so it is not told.
    fn select_region(&mut self, region: NodeId, selection: RegionSelection) {
        let place = |place: TextPlace| {
            let field = self.get(place.field)?;
            let at = TextSelection::collapsed(place.offset).clamp(field.shown());
            Some(field.place(at.caret() as usize))
        };
        let made = place(selection.anchor)
            .zip(place(selection.focus))
            .zip(self.region(region).and_then(|r| selection_of(&r.el)))
            .is_some_and(|(((a, at), (f, to)), s)| s.set_base_and_extent(&a, at, &f, to).is_ok());
        let now = made.then(|| self.region_selection(region)).flatten();
        if let Some(region) = self.regions.get_mut(&region) {
            region.wanted = None;
            region.reported = now.or(region.reported);
        }
    }

    /// The browser's selection in a region.
    pub(crate) fn region_selection(&self, region: NodeId) -> Option<RegionSelection> {
        let region = self.region(region)?;
        let s = selection_of(&region.el)?;
        let (anchor, focus) = (s.anchor_node()?, s.focus_node()?);
        let (at, to) = (s.anchor_offset(), s.focus_offset());
        let back = match anchor == focus {
            true => to < at,
            false if anchor.contains(Some(&focus)) => is_before(&focus, &anchor, at),
            false if focus.contains(Some(&anchor)) => !is_before(&anchor, &focus, to),
            false => follows(&focus, &anchor),
        };
        let caret = anchor == focus && at == to;
        Some(RegionSelection {
            anchor: region.place(self, &anchor, at, back && !caret)?,
            focus: region.place(self, &focus, to, !back && !caret)?,
        })
    }

    /// The same range from its start to its end.
    fn in_order(&self, range: RegionSelection) -> RegionSelection {
        let RegionSelection { anchor, focus } = range;
        let turned = if anchor.field == focus.field {
            focus.offset < anchor.offset
        } else {
            let el = |place: TextPlace| Some(self.get(place.field)?.element());
            el(focus).zip(el(anchor)).is_some_and(|(f, a)| follows(f, a))
        };
        match turned {
            true => RegionSelection {
                anchor: focus,
                focus: anchor,
            },
            false => range,
        }
    }

    /// The range from `caret` to the next field, or back to the one before.
    fn to_neighbor(&self, region: NodeId, caret: TextPlace, back: bool) -> RegionSelection {
        let nothing = RegionSelection::caret(caret);
        let len = |id: NodeId| self.get(id).map_or(0, |f| f.shown().len() as u32);
        let at_edge = caret.offset == if back { 0 } else { len(caret.field) };
        let Some(region) = self.region(region).filter(|_| at_edge) else {
            return nothing;
        };
        let fields = region.fields(self);
        let Some(ix) = fields.iter().position(|&id| id == caret.field) else {
            return nothing;
        };
        if back {
            let before = ix.checked_sub(1).map(|ix| fields[ix]);
            before.map_or(nothing, |id| RegionSelection {
                anchor: TextPlace::new(id, len(id)),
                focus: caret,
            })
        } else {
            fields.get(ix + 1).map_or(nothing, |&id| RegionSelection {
                anchor: caret,
                focus: TextPlace::new(id, 0),
            })
        }
    }

    /// The text of a range in order, a line for every field.
    fn text_in(&self, region: NodeId, range: RegionSelection) -> String {
        let Some(region) = self.region(region) else {
            return String::new();
        };
        let RegionSelection { anchor, focus } = range;
        let mut out = String::new();
        let fields = region.fields(self);
        for id in fields.into_iter().skip_while(|&id| id != anchor.field) {
            let text = self.get(id).map_or("", |f| f.shown());
            let start = if id == anchor.field { anchor.offset as usize } else { 0 };
            let end = if id == focus.field { focus.offset as usize } else { text.len() };
            if id != anchor.field {
                out.push('\n');
            }
            out.push_str(text.get(start..end).unwrap_or_default());
            if id == focus.field {
                break;
            }
        }
        out
    }

    /// Makes everything in the regions that holds no field untouchable for the caret.
    pub(crate) fn seal(&mut self, store: &NodeStore, live: &HashMap<NodeId, Element>) {
        for (&id, region) in &mut self.regions {
            let mut sealed = HashSet::default();
            seal(store, id, &mut sealed);
            for id in region.sealed.difference(&sealed) {
                if let Some(el) = live.get(id) {
                    let _ = el.remove_attribute("contenteditable");
                    let _ = el.remove_attribute(NO_TEXT);
                }
            }
            for id in sealed.difference(&region.sealed) {
                if let Some(el) = live.get(id) {
                    let _ = el.set_attribute("contenteditable", "false");
                    let _ = el.set_attribute(NO_TEXT, "");
                }
            }
            region.sealed = sealed;
        }
    }
}

/// Collects the outermost nodes below `node` without a field; `true` when `node` has one.
fn seal(store: &NodeStore, node: NodeId, out: &mut HashSet<NodeId>) -> bool {
    if store.try_row::<TextInput>(node).is_some_and(is_rich) {
        return true;
    }
    let mut without = Vec::new();
    let mut found = false;
    for &child in store.children(node) {
        if seal(store, child, out) {
            found = true;
        } else {
            without.push(child);
        }
    }
    if found || store.has::<TextRegion>(node) {
        out.extend(without);
        return true;
    }
    false
}

/// Whether `node` comes before the place `(parent, offset)`, being inside of `parent`.
fn is_before(node: &Node, parent: &Node, offset: u32) -> bool {
    match parent.child_nodes().get(offset) {
        Some(child) => !child.contains(Some(node)) && !follows(&child, node),
        None => true,
    }
}

impl Rich {
    /// The region with the focus.
    pub(super) fn focused_region(&self) -> Option<NodeId> {
        let fields = self.fields();
        fields.regions.iter().find(|(_, r)| r.has_focus()).map(|(&id, _)| id)
    }

    /// The region that `ev` is for, when the region itself takes it.
    pub(crate) fn region_at(&self, ev: &web_sys::Event) -> Option<NodeId> {
        let target = ev.composed_path().get(0).dyn_into::<Node>().ok()?;
        self.fields().region_on(&target)
    }

    fn ask(&self, region: NodeId, command: TextCommand, range: RegionSelection, text: &str, html: &str) {
        let command = RegionCommand {
            command,
            range,
            text,
            html,
        };
        self.sinks
            .emit(|q, sid, ts| q.push_text_command(sid, region, ts, command));
    }

    fn may_write(&self, region: NodeId) -> bool {
        self.fields().region(region).is_some_and(|r| !r.read_only)
    }

    /// The document has one history, and the app keeps it.
    pub(super) fn region_undo(&self, region: NodeId, forward: bool) {
        let command = if forward { TextCommand::Redo } else { TextCommand::Undo };
        let Some(range) = self.region_range(region).filter(|_| self.may_write(region)) else {
            return;
        };
        self.ask(region, command, range, "", "");
    }

    /// The selection of a region from its start to its end.
    fn region_range(&self, region: NodeId) -> Option<RegionSelection> {
        let fields = self.fields();
        Some(fields.in_order(fields.region_selection(region)?))
    }

    /// The range an input event is about.
    fn region_target(&self, region: NodeId, input: &web_sys::InputEvent) -> Option<RegionSelection> {
        let given = input.get_target_ranges().get(0);
        let of_event = given.dyn_into::<web_sys::StaticRange>().ok().and_then(|r| {
            let fields = self.fields();
            let region = fields.region(region)?;
            let caret = r.collapsed();
            Some(RegionSelection {
                anchor: region.place(&fields, &r.start_container(), r.start_offset(), false)?,
                focus: region.place(&fields, &r.end_container(), r.end_offset(), !caret)?,
            })
        });
        // A range between two fields holds nothing: its ends would be in the wrong order.
        let of_event = of_event.map(|range| self.fields().in_order(range));
        of_event.or_else(|| self.region_range(region))
    }

    /// `beforeinput` in a region.
    pub(super) fn region_input(&self, region: NodeId, ev: &web_sys::Event) {
        if !ev.cancelable() || self.ime.is_composing() {
            return;
        }
        ev.prevent_default();
        let Some(input) = ev.dyn_ref::<web_sys::InputEvent>() else {
            return;
        };
        let kind = input.input_type();
        if matches!(kind.as_str(), "historyUndo" | "historyRedo") {
            return self.menu_step(ev.time_stamp(), kind == "historyRedo");
        }
        let Some(mut range) = self.region_target(region, input).filter(|_| self.may_write(region)) else {
            return;
        };
        let (mut text, mut html) = (String::new(), String::new());
        let command = match kind.as_str() {
            "insertParagraph" | "insertLineBreak" => {
                text.push('\n');
                TextCommand::Insert
            }
            "insertFromPaste" | "insertFromDrop" | "insertFromYank" | "insertFromPasteAsQuotation" => {
                text = inserted(input);
                let data = input.data_transfer().and_then(|d| d.get_data("text/html").ok());
                html = data.unwrap_or_default();
                TextCommand::Paste
            }
            _ if kind.starts_with("delete") => {
                if range.is_caret() {
                    range = self.fields().to_neighbor(region, range.focus, !kind.ends_with("Forward"));
                }
                TextCommand::Delete
            }
            _ if kind.starts_with("insert") => {
                text = inserted(input);
                TextCommand::Insert
            }
            // Formatting is the app's: it hears the keys.
            _ => return,
        };
        let alone = range.anchor.field == range.focus.field
            && match command {
                TextCommand::Insert => kind == "insertLineBreak" || !text.contains(['\n', '\r']),
                TextCommand::Delete => !range.is_caret(),
                _ => false,
            };
        if !alone {
            return self.ask(region, command, range, &text, &html);
        }
        let node = range.anchor.field;
        let rules = self.fields().get(node).map(|f| f.rules);
        if let Some(rules) = rules.filter(|r| r.editable) {
            let within = TextSelection::new(range.anchor.offset, range.focus.offset);
            self.replace(node, within, &text, rules);
        }
    }

    /// After the browser wrote something in a region: see [`Rich::settle`].
    pub(crate) fn settle_region(&self, region: NodeId) {
        self.fields().guard.take_back();
        let at = self.fields().region_selection(region);
        if let Some(at) = at.filter(|_| !self.ime.is_composing()) {
            self.settle(at.focus.field);
        }
    }

    /// Three clicks select a paragraph. Chrome goes on to the start of the next one, and typing would
    /// join both.
    pub(super) fn whole_field(&self, ev: &web_sys::Event) {
        let clicks = ev.dyn_ref::<web_sys::UiEvent>().map_or(0, |e| e.detail());
        let Some(region) = self.focused_region().filter(|_| clicks >= 3) else {
            return;
        };
        let mut fields = self.fields();
        let Some(RegionSelection { anchor, focus }) = fields.region_selection(region) else {
            return;
        };
        if focus.offset == 0 && focus.field != anchor.field {
            let end = fields.to_neighbor(region, focus, true).anchor;
            fields.select_region(region, RegionSelection { anchor, focus: end });
            // The user selected this, so the app hears of it.
            if let Some(region) = fields.regions.get_mut(&region) {
                region.reported = None;
            }
        }
    }

    /// Copies from a region, when `ev` is about one; `true` then.
    pub(super) fn region_copy(&self, ev: &web_sys::Event, cut: bool) -> bool {
        let Some(target) = ev.composed_path().get(0).dyn_into::<Element>().ok() else {
            return false;
        };
        let Some(region) = self.fields().region_around(&target) else {
            return false;
        };
        let is_control = matches!(target.tag_name().as_str(), "INPUT" | "TEXTAREA");
        let range = self.region_range(region).filter(|r| !is_control && !r.is_caret());
        let data = ev.dyn_ref::<web_sys::ClipboardEvent>().and_then(|e| e.clipboard_data());
        let Some((range, data)) = range.zip(data) else {
            return true;
        };
        ev.prevent_default();
        let text = self.fields().text_in(region, range);
        let _ = data.set_data("text/plain", &text);
        let cut = cut && self.may_write(region);
        let command = if cut { TextCommand::Cut } else { TextCommand::Copy };
        self.ask(region, command, range, &text, "");
        true
    }

    /// The field of a region that the browser composes in. It would merge the elements of a selection
    /// over several fields, so the app deletes that one first.
    pub(crate) fn composes_in(&self, ev: &web_sys::Event, starts: bool) -> Option<(NodeId, Element)> {
        let region = self.region_at(ev)?;
        if !starts {
            return self.fields().composing_in(region, &self.ime);
        }
        let range = self.region_range(region)?;
        if range.anchor.field != range.focus.field && self.may_write(region) {
            let start = RegionSelection::caret(range.anchor);
            self.fields().select_region(region, start);
            self.ask(region, TextCommand::Delete, range, "", "");
        }
        let fields = self.fields();
        let node = fields.region_selection(region)?.focus.field;
        Some((node, fields.get(node)?.element().clone()))
    }

    /// Tells the app where the selection of the region with the focus is.
    pub(crate) fn report_region(&self) {
        if self.ime.is_composing() {
            return;
        }
        let moved = {
            let mut fields = self.fields();
            let focused = fields.regions.iter().find(|(_, r)| r.has_focus());
            let Some((&id, reported)) = focused.map(|(id, r)| (id, r.reported)) else {
                return;
            };
            let now = fields.region_selection(id);
            if now.is_none() || now == reported {
                return;
            }
            if let Some(region) = fields.regions.get_mut(&id) {
                region.reported = now;
            }
            now.map(|now| (id, now))
        };
        let Some((id, selection)) = moved else {
            return;
        };
        let event = TextRegionEvent::SelectionChange.event_id();
        let listens = self
            .sinks
            .state()
            .borrow()
            .listens_slot(TextRegion::slot(), id, event);
        if listens {
            self.sinks
                .emit(|q, sid, ts| q.push_region_selection(sid, id, ts, selection));
        }
    }
}
