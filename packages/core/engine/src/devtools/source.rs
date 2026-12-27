//! Changes of the source while the app runs.
//!
//! `nv dev` has the source, so it answers a [`SourceRequest`]. The app never gets one: it is told
//! what is different now and shows it.

use nativeview_codec::NvCodec;
use serde::{Deserialize, Serialize};

use super::component_page::ComponentQuery;
use super::origin::SourcePlace;
use super::types::{DevToolsResponse, NodeDetailInfo};

/// Something to do with the source of the running app.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, NvCodec)]
pub enum SourceRequest {
    /// Asks what stands at places, and where it is now.
    Read(Vec<SourceQuestion>),
    /// Shows a change on screen without saving it, as while a pointer drags a value.
    Preview(SourceEdit),
    /// Shows what is saved again.
    EndPreview,
    /// Saves a change.
    Edit(SourceEdit),
    /// Takes the last saved change back.
    Undo,
    /// Makes the change again that was taken back last.
    Redo,
    /// Opens a place in the editor of the developer.
    Open(SourcePlace),
    /// Inspects a component's source metadata (props, recipe, call sites, shared styles).
    Component(ComponentQuery),
}

/// A place that a tool asks about.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, NvCodec)]
pub struct SourceQuestion {
    /// The place, as the app reports it.
    pub place: SourcePlace,
    /// An input that the component at the place is given there. `None` asks for what stands there
    /// itself.
    pub input: Option<String>,
    /// Where that component is defined.
    pub component: Option<SourcePlace>,
}

impl SourceQuestion {
    /// Asks for what stands at `place` itself.
    pub fn about(place: &mut SourcePlace) -> (Self, &mut SourcePlace) {
        (Self { place: place.clone(), input: None, component: None }, place)
    }
}

impl NodeDetailInfo {
    /// Every place in here, with what a tool wants to know about it.
    pub fn questions(&mut self) -> Vec<(SourceQuestion, &mut SourcePlace)> {
        let mut asked: Vec<_> = self.place.iter_mut().map(SourceQuestion::about).collect();
        for component in &mut self.components {
            let defined = component.defined.clone();
            asked.extend(component.inputs.iter_mut().map(|(name, place)| {
                let question =
                    SourceQuestion { place: place.clone(), input: Some(name.clone()), component: defined.clone() };
                (question, place)
            }));
            asked.extend(component.defined.iter_mut().chain(&mut component.used).map(SourceQuestion::about));
        }
        let fields = self.tables.iter_mut().flat_map(|table| &mut table.fields);
        asked.extend(fields.flat_map(|field| &mut field.places).map(SourceQuestion::about));
        asked
    }
}

/// A change at one place.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, NvCodec)]
pub struct SourceEdit {
    /// Where, as the app reports it.
    pub place: SourcePlace,
    /// What changes there.
    pub change: SourceChange,
    /// Where the component at the place is defined, when it is one.
    pub component: Option<SourcePlace>,
}

/// What changes at a place.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, NvCodec)]
pub enum SourceChange {
    /// Takes classes out of a class string and adds others. The first added one stands where the first
    /// removed one was, and so on.
    Classes {
        /// Classes that are in the string.
        remove: Vec<String>,
        /// Classes to add.
        add: Vec<String>,
    },
    /// Replaces the text of a string, or the first argument of `Text(..)`.
    Text(String),
    /// Somebody typed over [`SourcePlace::value`]. It is written the way the value is: inside of the
    /// quotes of a string, and otherwise as a Rust expression.
    Type {
        /// The input that was asked for ([`SourceQuestion::input`]).
        input: Option<String>,
        /// What was typed.
        text: String,
    },
    /// Gives a named input a value, which is a Rust expression.
    Input {
        /// Name of the input.
        name: String,
        /// The new value.
        value: String,
    },
    /// Replaces an argument by its number, from 0: `4.0` in `padding(4.0)`.
    Argument {
        /// Number of the argument.
        index: u32,
        /// A Rust expression.
        value: String,
    },
    /// Takes a named input away, so it has its default again.
    RemoveInput(String),
    /// Derives a first variant (emitting a `recipe!`) or adds another variant to the component,
    /// switching the selected call site when one is given.
    AddVariant {
        /// PascalCase name of the new variant (e.g. `"Compact"`).
        name: String,
    },
}

/// What came of a [`SourceRequest`].
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, NvCodec)]
pub struct SourceAnswer {
    /// The places of [`SourceRequest::Read`], with what stands there.
    pub places: Vec<SourcePlace>,
    /// Files that changed on disk.
    pub saved: Vec<String>,
    /// Why the change is on screen only after a build. A saved change is built at once, a preview is
    /// not shown.
    pub needs_build: Option<String>,
    /// Whether [`SourceRequest::Undo`] has something to take back.
    pub can_undo: bool,
    /// Whether [`SourceRequest::Redo`] has something to make again.
    pub can_redo: bool,
    /// Style expressions inside the component that remain shared across all variants
    /// (`TypedStyle` chains, helper functions, `const` styles, or dynamic `class:` / `style:`).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub shared: Vec<SourcePlace>,
    /// When the inspected component or recipe is a local copy from a library recorded under
    /// `[ui.copied.*]` in `nativeview.toml`, describes its origin (e.g. `"Customized · nativeview-ui v0.1.0"`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub customized: Option<String>,
}

/// Answer of an app that is asked itself.
pub(super) fn not_in_the_app() -> DevToolsResponse {
    DevToolsResponse::Error {
        code: 501,
        message: "only `nv dev` can change the source, and the app is not connected to it".to_owned(),
    }
}
