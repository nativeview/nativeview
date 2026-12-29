//! Headless emoji picker catalog, Fitzpatrick skin-tone synthesis, fuzzy search, bounded MRU
//! recents, and 2D RTL-aware roving keyboard grid state machine.

pub mod catalog;
pub mod state;

pub use catalog::{
    EMOJI_CATALOG, EmojiCategory, EmojiEntry, SkinTone, apply_skin_tone, find_emoji_by_glyph,
    find_emoji_by_shortcode, find_emoji_index_by_shortcode,
};
pub use state::{
    DEFAULT_EMOJI_COLUMNS, DEFAULT_MAX_RECENT_EMOJIS, EmojiPickerAction, EmojiPickerHandle,
    EmojiPickerState, use_emoji_picker,
};
