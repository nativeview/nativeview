//! Headless input masking engine (`MaskPattern`, `MaskToken`, `MaskSlotKind`,
//! `MaskValidationState`, `InputMaskState`, `InputMaskHandle`, `use_input_mask`).

mod edit_span;
pub mod pattern;
mod slot;
pub mod state;

pub use pattern::{
    MaskPattern, MaskSlotKind, MaskToken, MaskValidationState, byte_to_char, char_to_byte,
};
pub use state::{InputMaskHandle, InputMaskState, MaskEditResult, MaskSelection, use_input_mask};
