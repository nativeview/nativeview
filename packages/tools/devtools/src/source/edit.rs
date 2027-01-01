//! Changing the source from the DevTools.

use std::rc::Rc;

use nativeview_engine::devtools::{
    DevToolsRequest, DevToolsResponse, NodeDetailInfo, SourceAnswer, SourceChange, SourceEdit,
    SourcePlace, SourceQuestion, SourceRequest,
};
use nativeview_reactive::{LocalSignal, ReadSignal, untrack};

use super::component_page::ComponentPageControlState;
use super::value::{Value, source_values};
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
    /// Styles in the component that remain shared across variants.
    shared: LocalSignal<Vec<SourcePlace>>,
    /// Customized library-copy origin badge for the selected component/recipe, if any.
    customized: LocalSignal<Option<String>>,
    /// Inline "New variant" form visibility, draft name, in-flight lock, inline error, and input generation.
    adding_variant: LocalSignal<bool>,
    variant_submitting: LocalSignal<bool>,
    variant_draft: LocalSignal<String>,
    variant_error: LocalSignal<Option<String>>,
    variant_gen: LocalSignal<u32>,
    /// Component Page overlay toggle and surroundings state.
    pub(crate) component_page: ComponentPageControlState,
    /// Structural editing overlays, component catalog, drag-drop, and focus tracking state.
    pub(crate) structure: crate::structure::types::StructureUiState,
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
            shared: LocalSignal::new(Vec::new()),
            customized: LocalSignal::new(None),
            adding_variant: LocalSignal::new(false),
            variant_submitting: LocalSignal::new(false),
            variant_draft: LocalSignal::new(String::new()),
            variant_error: LocalSignal::new(None),
            variant_gen: LocalSignal::new(0),
            component_page: ComponentPageControlState::new(),
            structure: crate::structure::types::StructureUiState::new(),
        }
    }
}

impl DevToolsState {
    /// Sends a raw [`SourceRequest`] to `nv dev` and hands the full [`DevToolsResponse`] to `then`.
    pub(crate) fn ask_raw_source(
        &self,
        request: SourceRequest,
        then: impl FnOnce(DevToolsResponse) + 'static,
    ) {
        match self.source_fn() {
            Some(ask) => ask(request, Box::new(then)),
            None => then(self.request(&DevToolsRequest::Source(request))),
        }
    }

    /// Asks `nv dev`. The DevTools of a host that has no connection of its own ask through the
    /// transport, which passes `nv dev` anyway.
    pub(crate) fn ask_source(
        &self,
        request: SourceRequest,
        then: impl FnOnce(&Self, Result<SourceAnswer, String>) + 'static,
    ) {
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
    pub(crate) fn connect_source(&self) {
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
            self.source.structure.verifying.set(false);
            self.status_note.set(None);
        }
        if !untrack(|| self.source.is_connected.get()) {
            self.connect_source();
        }
    }

    pub(crate) fn is_source_building(&self) -> bool {
        self.source.is_building.get()
    }

    pub(crate) fn source_clear_draft(&self) {
        self.source.draft.set(None);
    }

    pub(crate) fn has_source_draft(&self) -> bool {
        self.source.draft.with(Option::is_some)
    }

    /// Whether the source can be opened and changed from here.
    pub(crate) fn has_source(&self) -> bool {
        self.source.is_connected.get()
    }

    /// The values of the selected node that can be typed over.
    pub(crate) fn source_values(&self) -> ReadSignal<Vec<Value>> {
        self.source.values.read_only()
    }

    /// Styles in the selected component that remain shared across variants.
    pub(crate) fn source_shared(&self) -> ReadSignal<Vec<SourcePlace>> {
        self.source.shared.read_only()
    }

    /// Origin label when the selected component/recipe is a customized library copy.
    pub(crate) fn source_customized(&self) -> Option<String> {
        self.source.customized.get()
    }

    /// Whether a new variant can be created for the selected node's component.
    pub(crate) fn can_add_variant(&self) -> bool {
        self.has_source()
            && self.detail.with(|d| {
                d.as_ref()
                    .and_then(|d| d.components.last())
                    .is_some_and(|c| c.defined.is_some())
            })
    }

    pub(crate) fn adding_variant(&self) -> bool {
        self.source.adding_variant.get()
    }

    pub(crate) fn variant_submitting(&self) -> bool {
        self.source.variant_submitting.get()
    }

    pub(crate) fn variant_draft(&self) -> String {
        self.source.variant_draft.get()
    }

    pub(crate) fn variant_error(&self) -> Option<String> {
        self.source.variant_error.get()
    }

    pub(crate) fn variant_gen(&self) -> u32 {
        self.source.variant_gen.get()
    }

    /// Opens the inline "New variant" name input.
    pub(crate) fn begin_add_variant(&self) {
        if untrack(|| self.source.variant_submitting.get()) {
            return;
        }
        self.source.variant_draft.set(String::new());
        self.source.variant_error.set(None);
        self.source
            .variant_gen
            .set(untrack(|| self.source.variant_gen.get()).wrapping_add(1));
        self.source.adding_variant.set(true);
    }

    pub(crate) fn set_variant_draft(&self, text: String) {
        if untrack(|| self.source.variant_submitting.get()) {
            return;
        }
        self.source.variant_draft.set(text);
        if untrack(|| self.source.variant_error.with(Option::is_some)) {
            self.source.variant_error.set(None);
        }
    }

    /// Cancels and hides the inline "New variant" input (ignored while a build is in flight).
    pub(crate) fn cancel_add_variant(&self) {
        if untrack(|| self.source.variant_submitting.get()) {
            return;
        }
        self.source.adding_variant.set(false);
        self.source.variant_draft.set(String::new());
        self.source.variant_error.set(None);
    }

    /// Submits a `SourceChange::AddVariant` request for the selected component.
    pub(crate) fn submit_add_variant(&self, submitted: Option<&str>) {
        if untrack(|| self.source.variant_submitting.get()) {
            return;
        }
        let name = submitted
            .map(str::to_owned)
            .unwrap_or_else(|| untrack(|| self.source.variant_draft.get()));
        let name = name.trim().to_owned();
        if name.is_empty() {
            self.source.variant_error.set(Some(
                "Enter a PascalCase variant name (e.g. Compact)".into(),
            ));
            return;
        }
        let target = untrack(|| {
            self.detail.with(|d| {
                let comp = d.as_ref()?.components.last()?;
                let defined = comp.defined.clone()?;
                let place = comp.used.clone().unwrap_or_else(|| defined.clone());
                Some((place, defined))
            })
        });
        let Some((place, defined)) = target else {
            self.source.variant_error.set(Some(
                "Select a node inside a component to create a variant".into(),
            ));
            return;
        };
        self.source.draft.set(None);
        self.source.variant_error.set(None);
        self.source.variant_submitting.set(true);
        self.status_note
            .set(Some(format!("Building new variant `{name}`...")));
        let edit = SourceEdit {
            place,
            change: SourceChange::AddVariant { name },
            component: Some(defined),
        };
        self.ask_source(SourceRequest::edit(edit), |state, answer| {
            state.source.variant_submitting.set(false);
            match answer {
                Ok(answer) => {
                    state.source.adding_variant.set(false);
                    state.source.variant_draft.set(String::new());
                    state.source.variant_error.set(None);
                    state.source_changed(answer);
                }
                Err(why) => {
                    state.status_note.set(None);
                    state.source.variant_error.set(Some(why.clone()));
                    state.status_error.set(Some(why));
                    state.source_answered();
                    state.connect_source();
                }
            }
        });
    }

    /// Opens `place` in the developer's editor.
    pub fn open_source(&self, place: &SourcePlace) {
        self.ask_source(SourceRequest::Open(place.clone()), |state, answer| {
            state.status_error.set(answer.err())
        });
    }

    /// Takes the last change of the source back.
    pub fn undo_source(&self) {
        self.source.structure.verifying.set(false);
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

    pub(crate) fn steps_changed(&self, answer: &SourceAnswer) {
        self.source.can_undo.set(answer.can_undo);
        self.source.can_redo.set(answer.can_redo);
    }

    pub(crate) fn apply_source_answer_without_fetch(&self, answer: SourceAnswer) {
        self.steps_changed(&answer);
        self.status_error.set(None);
        self.source.shared.set(answer.shared.clone());
        if answer.customized.is_some() {
            self.source.customized.set(answer.customized.clone());
        }
        self.source.is_building.set(answer.needs_build.is_some());
        let note = format_saved_note(&answer.saved, answer.needs_build.as_deref());
        self.status_note.set(note);
        self.source_answered();
    }

    fn source_changed(&self, answer: SourceAnswer) {
        let focus = answer.focus_place.clone();
        self.apply_source_answer_without_fetch(answer);
        if let Some(place) = focus {
            self.set_pending_focus_place(place);
            self.refresh();
        } else if let Some(id) = untrack(|| self.selected_id.get()) {
            self.fetch_detail(id);
        }
    }

    pub(crate) fn source_answered(&self) {
        self.source
            .answers
            .set(untrack(|| self.source.answers.get()).wrapping_add(1));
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
        self.source
            .draft
            .set(Some((value.clone(), text.to_owned())));
        self.ask_source(SourceRequest::preview(value.with(text)), |state, answer| {
            // Half a word is no class, and no reason to complain yet.
            let why = answer.map_or_else(Some, |answer| answer.needs_build);
            state
                .status_note
                .set(why.map(|why| format!("Not on screen yet: {why}")));
        });
    }

    /// Saves `value` with `text`. Without a change nothing is saved.
    pub(crate) fn save_source(&self, value: &Value, text: &str) {
        if text == value.text {
            self.cancel_source();
        } else {
            self.change_source(SourceRequest::edit(value.with(text)));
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
            self.ask_source(SourceRequest::EndPreview, |state, _| {
                state.source_answered()
            });
        }
    }

    fn is_drafted(&self, value: &Value, text: &str) -> bool {
        untrack(|| self.source.draft.get())
            .map_or(text == value.text, |(v, t)| v.is_at(value) && t == text)
    }

    /// `detail` was read. Where the app was asked without passing `nv dev`, that is asked now for what
    /// stands at the places.
    pub(crate) fn read_source(&self, mut detail: NodeDetailInfo) {
        let node = detail.node_id.raw();
        if untrack(|| self.source.of.get()) != Some(node) {
            // What was typed belongs to the node before.
            self.cancel_source();
            self.cancel_add_variant();
            self.source.of.set(Some(node));
            self.source.values.set(Vec::new());
            self.source.shared.set(Vec::new());
            self.source.customized.set(None);
        }
        if self.source_fn().is_none() {
            self.source.values.set(source_values(&detail));
            return;
        }
        // A class sets many fields, and is asked for once.
        let mut asked: Vec<SourceQuestion> = Vec::new();
        let mut answers = Vec::new();
        for (question, _) in detail.questions() {
            let at = asked
                .iter()
                .position(|known| *known == question)
                .unwrap_or(asked.len());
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
            if untrack(|| state.detail.with(|d| d.as_ref().map(|d| d.node_id.raw()))) == Some(node)
            {
                state.source.values.set(source_values(&detail));
                state.source.shared.set(answer.shared);
                state.source.customized.set(answer.customized);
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
        Some(format!(
            "Saved {} files ({})",
            names.len(),
            names.join(", ")
        ))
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
