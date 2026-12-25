//! Changing the source from the DevTools.

use std::rc::Rc;

use nativeview_engine::devtools::{
    DevToolsRequest, DevToolsResponse, NodeDetailInfo, SourceAnswer, SourcePlace, SourceQuestion, SourceRequest,
};
use nativeview_reactive::{untrack, LocalSignal, ReadSignal};

use super::value::{source_values, Value};
use crate::state::DevToolsState;

/// Gets the answer to a request about the source.
pub type SourceReply = Box<dyn FnOnce(DevToolsResponse)>;

/// Sends a request about the source to `nv dev`, and the answer to the reply, at once or later.
pub type SourceFn = Rc<dyn Fn(SourceRequest, SourceReply)>;

/// What is being changed.
#[derive(Clone, Copy)]
pub(crate) struct SourceEditing {
    /// Whether `nv dev` answers. Without it places are only named.
    is_connected: LocalSignal<bool>,
    /// The values of the node `of`. They stay on screen while the same node is read again, so that
    /// nobody loses the field they type in.
    values: LocalSignal<Vec<Value>>,
    of: LocalSignal<Option<u32>>,
    /// The value somebody types over, and what is typed so far.
    draft: LocalSignal<Option<(Value, String)>>,
    /// The last change is on screen after a build, and a note says so.
    is_building: LocalSignal<bool>,
    /// Whether the last change can be taken back, and the last one made again.
    can_undo: LocalSignal<bool>,
    can_redo: LocalSignal<bool>,
    /// Counts answers, so inputs show what is in the source now.
    answers: LocalSignal<u32>,
}

impl SourceEditing {
    pub(crate) fn new() -> Self {
        Self {
            is_connected: LocalSignal::new(false),
            values: LocalSignal::new(Vec::new()),
            of: LocalSignal::new(None),
            draft: LocalSignal::new(None),
            is_building: LocalSignal::new(false),
            can_undo: LocalSignal::new(false),
            can_redo: LocalSignal::new(false),
            answers: LocalSignal::new(0),
        }
    }
}

impl DevToolsState {
    /// Asks `nv dev`. The DevTools of a host that has no connection of its own ask through the
    /// transport, which passes `nv dev` anyway.
    fn ask_source(&self, request: SourceRequest, then: impl FnOnce(&Self, Result<SourceAnswer, String>) + 'static) {
        let state = self.clone();
        let reply = move |response| {
            let answer = match response {
                DevToolsResponse::Source(answer) => Ok(answer),
                DevToolsResponse::Error { message, .. } => Err(message),
                _ => Err("`nv dev` gave another answer than expected".to_owned()),
            };
            then(&state, answer);
        };
        match self.source_fn() {
            Some(ask) => ask(request, Box::new(reply)),
            None => reply(self.request(&DevToolsRequest::Source(request))),
        }
    }

    /// Finds out whether `nv dev` is there, and what it can take back.
    fn connect_source(&self) {
        self.ask_source(SourceRequest::Read(Vec::new()), |state, answer| {
            state.source.is_connected.set(answer.is_ok());
            if let Ok(answer) = answer {
                state.steps_changed(&answer);
            }
        });
    }

    /// The app was read again, which it is after a build.
    pub(crate) fn source_refreshed(&self) {
        if untrack(|| self.source.is_building.get()) {
            self.source.is_building.set(false);
            self.status_note.set(None);
        }
        if !untrack(|| self.source.is_connected.get()) {
            self.connect_source();
        }
    }

    /// Whether the source can be opened and changed from here.
    pub(crate) fn has_source(&self) -> bool {
        self.source.is_connected.get()
    }

    /// The values of the selected node that can be typed over.
    pub(crate) fn source_values(&self) -> ReadSignal<Vec<Value>> {
        self.source.values.read_only()
    }

    /// Opens `place` in the developer's editor.
    pub fn open_source(&self, place: &SourcePlace) {
        self.ask_source(SourceRequest::Open(place.clone()), |state, answer| state.status_error.set(answer.err()));
    }

    /// Takes the last change of the source back.
    pub fn undo_source(&self) {
        self.change_source(SourceRequest::Undo);
    }

    /// Makes the change of the source again that was taken back last.
    pub fn redo_source(&self) {
        self.change_source(SourceRequest::Redo);
    }

    /// Whether [`Self::undo_source`] and [`Self::redo_source`] have something to do.
    pub fn source_steps(&self) -> (bool, bool) {
        (self.source.can_undo.get(), self.source.can_redo.get())
    }

    fn change_source(&self, request: SourceRequest) {
        self.source.draft.set(None);
        self.ask_source(request, |state, answer| match answer {
            Ok(answer) => state.source_changed(answer),
            Err(why) => {
                state.status_error.set(Some(why));
                state.source_answered();
                // Somebody else may have changed the file, and then there is nothing to undo.
                state.connect_source();
            }
        });
    }

    fn steps_changed(&self, answer: &SourceAnswer) {
        self.source.can_undo.set(answer.can_undo);
        self.source.can_redo.set(answer.can_redo);
    }

    fn source_changed(&self, answer: SourceAnswer) {
        self.steps_changed(&answer);
        self.status_error.set(None);
        self.source.is_building.set(answer.needs_build.is_some());
        let note = format_saved_note(&answer.saved, answer.needs_build.as_deref());
        self.status_note.set(note);
        if let Some(id) = untrack(|| self.selected_id.get()) {
            self.fetch_detail(id);
        }
        self.source_answered();
    }

    fn source_answered(&self) {
        self.source.answers.set(untrack(|| self.source.answers.get()).wrapping_add(1));
    }

    /// Counts up when the inputs have to show what is in the source.
    pub(crate) fn source_answers(&self) -> u32 {
        self.source.answers.get()
    }

    /// Shows `value` with `text` on screen, while somebody types.
    pub(crate) fn preview_source(&self, value: &Value, text: &str) {
        if self.is_drafted(value, text) {
            return;
        }
        self.source.draft.set(Some((value.clone(), text.to_owned())));
        self.ask_source(SourceRequest::Preview(value.with(text)), |state, answer| {
            // Half a word is no class, and no reason to complain yet.
            let why = answer.map_or_else(Some, |answer| answer.needs_build);
            state.status_note.set(why.map(|why| format!("Not on screen yet: {why}")));
        });
    }

    /// Saves `value` with `text`. Without a change nothing is saved.
    pub(crate) fn save_source(&self, value: &Value, text: &str) {
        if text == value.text {
            self.cancel_source();
        } else {
            self.change_source(SourceRequest::Edit(value.with(text)));
        }
    }

    /// Saves what somebody typed over `value`, when they leave it.
    pub(crate) fn leave_source(&self, value: &Value) {
        if let Some((drafted, text)) = untrack(|| self.source.draft.get())
            && drafted.is_at(value)
        {
            self.save_source(value, &text);
        }
    }

    /// Shows what is saved again, and forgets what was typed.
    pub(crate) fn cancel_source(&self) {
        if untrack(|| self.source.draft.get()).is_some() {
            self.source.draft.set(None);
            self.status_note.set(None);
            self.ask_source(SourceRequest::EndPreview, |state, _| state.source_answered());
        }
    }

    fn is_drafted(&self, value: &Value, text: &str) -> bool {
        untrack(|| self.source.draft.get()).map_or(text == value.text, |(v, t)| v.is_at(value) && t == text)
    }

    /// `detail` was read. Where the app was asked without passing `nv dev`, that is asked now for what
    /// stands at the places.
    pub(crate) fn read_source(&self, mut detail: NodeDetailInfo) {
        let node = detail.node_id;
        if untrack(|| self.source.of.get()) != Some(node) {
            // What was typed belongs to the node before.
            self.cancel_source();
            self.source.of.set(Some(node));
            self.source.values.set(Vec::new());
        }
        if self.source_fn().is_none() {
            self.source.values.set(source_values(&detail));
            return;
        }
        // A class sets many fields, and is asked for once.
        let mut asked: Vec<SourceQuestion> = Vec::new();
        let mut answers = Vec::new();
        for (question, _) in detail.questions() {
            let at = asked.iter().position(|known| *known == question).unwrap_or(asked.len());
            if at == asked.len() {
                asked.push(question);
            }
            answers.push(at);
        }
        self.ask_source(SourceRequest::Read(asked), move |state, answer| {
            let Ok(answer) = answer else { return };
            for ((_, place), at) in detail.questions().into_iter().zip(answers) {
                if let Some(read) = answer.places.get(at) {
                    *place = read.clone();
                }
            }
            // Another node may be selected by now.
            if untrack(|| state.detail.with(|d| d.as_ref().map(|d| d.node_id))) == Some(node) {
                state.source.values.set(source_values(&detail));
                state.detail.set(Some(detail));
            }
        });
    }
}

fn format_saved_note(saved: &[String], needs_build: Option<&str>) -> Option<String> {
    let prefix = if saved.len() > 1 {
        let names: Vec<&str> = saved
            .iter()
            .map(|p| p.rsplit(['/', '\\']).next().unwrap_or(p.as_str()))
            .collect();
        Some(format!("Saved {} files ({})", names.len(), names.join(", ")))
    } else {
        None
    };
    match (prefix, needs_build) {
        (Some(p), Some(why)) => Some(format!("{p}. It is on screen after a build: {why}")),
        (Some(p), None) => Some(p),
        (None, Some(why)) => Some(format!("Saved. It is on screen after a build: {why}")),
        (None, None) => None,
    }
}
