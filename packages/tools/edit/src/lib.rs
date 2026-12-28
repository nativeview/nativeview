//! Edits of Rust source for tools: DevTools, Studio, and coding agents.
//!
//! - An [`Edit`] says what changes at a place (a class, a text, an input), and only the bytes of that
//!   value change. Comments and formatting stay.
//! - A [`Document`] is one source file while an app built from it runs. It finds a place of the
//!   running app again after the text changed.
//! - A [`Project`] holds tracked [`Document`]s keyed by path, applies atomic multi-file edits, and
//!   keeps a single unified cross-file undo/redo history.
//! - [`live_edits`] compares the source an app was built from with the source of now, and says what
//!   the app has to show without a build.
//! - [`read`] says what stands at a place, and which value somebody can type over.
//! - [`params`] reads the inputs of a component from its `#[component]` function.
//!
//! ```rust
//! use std::path::Path;
//! use nativeview_edit::{Edit, Input, Project};
//!
//! let path = Path::new("src/card.rs");
//! let source = "view! { Card(title: \"Plans\", class: \"p-4 gap-2\") } // main card";
//! let mut project = Project::new();
//! project.insert(path, source);
//! project.built(1);
//! // The running app reports lines and columns of build 1.
//! let column = |of: &str| source.find(of).unwrap() as u32 + 1;
//!
//! let class = project.find(path, 1, 1, column("\"p-4")).unwrap();
//! project.edit(path, class, &[], &Edit::Classes { remove: vec!["p-4".into()], add: vec!["p-6".into()] })?;
//! let card = project.find(path, 1, 1, column("Card")).unwrap();
//! project.edit(path, card, &[], &Edit::Set { input: Input::Named("wide".into()), value: "true".into() })?;
//! assert_eq!(
//!     project.document(path).unwrap().text(),
//!     "view! { Card(title: \"Plans\", class: \"p-6 gap-2\", wide: true) } // main card"
//! );
//!
//! project.undo();
//! project.undo();
//! assert_eq!(project.document(path).unwrap().text(), source);
//! # Ok::<(), nativeview_edit::EditError>(())
//! ```

#![warn(missing_docs)]

mod change;
mod document;
mod edit;
mod literal;
mod live;
mod project;
mod read;
mod rollback;
mod signature;
mod source;
mod structure;
#[cfg(test)]
mod tests;
mod variant;

pub use change::{Change, Hunk, Patch};
pub use document::Document;
pub use edit::{Edit, EditError, Input, made_by_position};
pub use live::{LiveEdit, NeedsBuild, live_edits, live_edits_with_elements};
pub use project::{DiskOp, Project, RollbackOutcome, StepId, StepOp};
pub use read::{Asked, Code, Value, read};
pub use signature::{Param, component, is_literal, params};
pub use structure::{
    ElementId, ElementMap, MovedRange, ParsedSite, PlaceMove, Placement, StructuralApplied,
    StructuralEdit, TreeNode, TreeNodeId, ViewForest, ViewNodeKind, compute_place_moves,
    plan_extract_component, plan_insert, plan_move, plan_remove, plan_unwrap, plan_wrap,
};
pub use variant::{
    ComponentAxisSummary, ComponentPropSummary, ComponentRecipeSummary, ComponentSummary,
    ComponentUseSummary, SharedStyle, VariantAdded, component_has_recipe, enclosing_component,
    shared_styles,
};
