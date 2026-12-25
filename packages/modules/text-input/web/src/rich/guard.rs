//! What a browser still does after an event was canceled.
//!
//! Chrome on Android calls some deletions cancelable and makes them anyway, right after the event:
//! a keyboard that deletes next to the caret would take two letters instead of one, and at the edge
//! of a block it would merge two elements that belong to the renderer. So for the rest of the task
//! every change of the page inside the field is taken back, step by step in reverse, unless it comes
//! from a commit.

use std::sync::{Arc, Mutex, MutexGuard};

use wasm_bindgen::JsCast;
use wasm_bindgen::prelude::Closure;
use web_sys::{Element, MutationObserver, MutationRecord, Node};

use super::dom::selection_of;

/// Shared by the handlers of a surface and its commits.
#[derive(Debug, Clone, Default)]
pub(crate) struct Guard(Arc<Mutex<State>>);

#[derive(Debug, Default)]
struct State {
    /// The element that is watched until the task ends.
    host: Option<Element>,
    /// Where the selection belongs.
    selection: Option<(Node, u32, Node, u32)>,
    /// Whether the browser went on although the event was canceled. Then it also puts the caret where
    /// it belongs after its own change, as the last thing it does.
    went_on: bool,
    observer: Option<MutationObserver>,
    task_end: Option<js_sys::Function>,
}

impl Guard {
    fn state(&self) -> MutexGuard<'_, State> {
        self.0.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Watches `host` until the task ends. Call it when everything the event asked for is done.
    pub(crate) fn arm(&self, host: &Element) {
        let Some(window) = web_sys::window() else {
            return;
        };
        let mut state = self.state();
        if state.observer.is_none() {
            let guard = Arc::downgrade(&self.0);
            let callback = Closure::<dyn Fn(js_sys::Array)>::new(move |records| {
                if let Some(state) = guard.upgrade() {
                    Self(state).undo(&records);
                }
            });
            // The page frees both once nothing calls them any more.
            let callback: js_sys::Function = callback.into_js_value().unchecked_into();
            state.observer = MutationObserver::new(&callback).ok();
            let guard = Arc::downgrade(&self.0);
            let task_end = Closure::<dyn Fn()>::new(move || {
                if let Some(state) = guard.upgrade() {
                    Self(state).disarm();
                }
            });
            state.task_end = Some(task_end.into_js_value().unchecked_into());
        }
        let (Some(observer), Some(task_end)) = (&state.observer, &state.task_end) else {
            return;
        };
        let init = web_sys::MutationObserverInit::new();
        init.set_child_list(true);
        init.set_character_data(true);
        init.set_character_data_old_value(true);
        init.set_subtree(true);
        let _ = observer.observe_with_options(host, &init);
        let _ = window.set_timeout_with_callback(task_end);
        state.selection = place(host);
        state.host = Some(host.clone());
    }

    /// Takes back what the browser has done so far.
    pub(crate) fn take_back(&self) {
        let records = self.records();
        self.undo(&records);
    }

    /// The browser reports an edit. After a canceled event there should be none, so this is its own,
    /// even if it found nothing left to change.
    pub(crate) fn browser_edited(&self) {
        self.take_back();
        let mut state = self.state();
        state.went_on |= state.host.is_some();
    }

    /// Everything since the last [`Self::take_back`] was a commit: it stays.
    pub(crate) fn keep(&self) {
        let _ = self.records();
        let mut state = self.state();
        if let Some(host) = &state.host {
            state.selection = place(host);
        }
    }

    fn records(&self) -> js_sys::Array {
        let state = self.state();
        let observer = state.observer.as_ref().filter(|_| state.host.is_some());
        observer.map_or_else(js_sys::Array::new, MutationObserver::take_records)
    }

    /// The task is over: what changes now is somebody's.
    pub(crate) fn disarm(&self) {
        self.take_back();
        let mut state = self.state();
        if std::mem::take(&mut state.went_on) {
            state.select();
        }
        state.host = None;
        state.selection = None;
        if let Some(observer) = &state.observer {
            observer.disconnect();
        }
    }

    fn undo(&self, records: &js_sys::Array) {
        if records.length() == 0 {
            return;
        }
        for record in records.iter().collect::<Vec<_>>().into_iter().rev() {
            undo(record.unchecked_ref());
        }
        // Not to be undone in turn.
        let _ = self.records();
        let mut state = self.state();
        state.went_on = true;
        state.select();
    }
}

impl State {
    fn select(&self) {
        let selection = self.host.as_ref().and_then(selection_of);
        if let Some((s, (anchor, at, focus, to))) = selection.zip(self.selection.as_ref()) {
            let _ = s.set_base_and_extent(anchor, *at, focus, *to);
        }
    }
}

fn place(host: &Element) -> Option<(Node, u32, Node, u32)> {
    let s = selection_of(host)?;
    let ends = (
        s.anchor_node()?,
        s.anchor_offset(),
        s.focus_node()?,
        s.focus_offset(),
    );
    (host.contains(Some(&ends.0)) && host.contains(Some(&ends.2))).then_some(ends)
}

fn undo(record: &MutationRecord) {
    let Some(target) = record.target() else {
        return;
    };
    if record.type_() == "characterData" {
        target.set_node_value(record.old_value().as_deref());
        return;
    }
    let (added, removed) = (record.added_nodes(), record.removed_nodes());
    for node in (0..added.length()).filter_map(|ix| added.get(ix)) {
        if node.parent_node().as_ref() == Some(&target) {
            let _ = target.remove_child(&node);
        }
    }
    let before = record.next_sibling();
    for node in (0..removed.length()).filter_map(|ix| removed.get(ix)) {
        let _ = target.insert_before(&node, before.as_ref());
    }
}
