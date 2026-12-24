//! What every editor on a native text input shares, whatever its text means.
//!
//! [`TextEditorState`] holds text, selection, and undo steps, and reconciles them with the host,
//! which owns the caret and IME composition while the user types. [`Mentions`] adds `@mention`
//! suggestions, [`TextKeyCommand`] the common key chords. An edit is a function from a text and a
//! selection to a [`TextSnapshot`].

mod keys;
mod mentions;
mod snapshot;
mod state;

pub use keys::{TextKeyCommand, editor_shortcut_modifier, shortcut_letter};
pub use mentions::{
    MentionListNames, MentionProvider, Mentions, active_mention_query, apply_mention_completion,
};
pub use snapshot::{
    TextSnapshot, caret_after_change, line_end, line_start, locate_insertion, selected_range,
    splice, to_u32,
};
pub use state::{TextEditKind, TextEditorState};
