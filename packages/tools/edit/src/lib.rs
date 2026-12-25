//! Edits of Rust source for tools: DevTools, Studio, and coding agents.
//!
//! - An [`Edit`] says what changes at a place (a class, a text, an input), and only the bytes of that
//!   value change. Comments and formatting stay.
//! - A [`Document`] is a source file while an app built from it runs. It finds a place of the running
//!   app again after the text changed, and undoes edits to the byte.
//! - [`live_edits`] compares the source an app was built from with the source of now, and says what
//!   the app has to show without a build.
//! - [`read`] says what stands at a place, and which value somebody can type over.
//! - [`params`] reads the inputs of a component from its `#[component]` function.
//!
//! ```rust
//! use nativeview_edit::{Document, Edit, Input};
//!
//! let source = "view! { Card(title: \"Plans\", class: \"p-4 gap-2\") } // main card";
//! let mut document = Document::new(source);
//! document.built(1);
//! // The running app reports lines and columns of build 1.
//! let column = |of: &str| source.find(of).unwrap() as u32 + 1;
//!
//! let class = document.find(1, 1, column("\"p-4")).unwrap();
//! document.edit(class, &[], &Edit::Classes { remove: vec!["p-4".into()], add: vec!["p-6".into()] })?;
//! let card = document.find(1, 1, column("Card")).unwrap();
//! document.edit(card, &[], &Edit::Set { input: Input::Named("wide".into()), value: "true".into() })?;
//! assert_eq!(
//!     document.text(),
//!     "view! { Card(title: \"Plans\", class: \"p-6 gap-2\", wide: true) } // main card"
//! );
//!
//! document.undo();
//! document.undo();
//! assert_eq!(document.text(), source);
//! # Ok::<(), nativeview_edit::EditError>(())
//! ```

#![warn(missing_docs)]

mod change;
mod document;
mod edit;
mod literal;
mod live;
mod read;
mod signature;
mod source;
#[cfg(test)]
mod tests;

pub use change::{Change, Patch};
pub use document::Document;
pub use edit::{made_by_position, Edit, EditError, Input};
pub use live::{live_edits, LiveEdit, NeedsBuild};
pub use read::{read, Asked, Code, Value};
pub use signature::{component, is_literal, params, Param};
