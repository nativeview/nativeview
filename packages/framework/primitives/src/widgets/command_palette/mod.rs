//! Headless fuzzy command palette engine ([`CommandItem`], [`CommandPaletteAction`],
//! [`CommandPaletteState`], [`fuzzy_score`], [`COMMAND_PALETTE_PAGE_STEP`]).

pub mod fuzzy;
pub mod state;

pub use fuzzy::fuzzy_score;
pub use state::{
    COMMAND_PALETTE_PAGE_STEP, CommandItem, CommandPaletteAction, CommandPaletteState,
};
