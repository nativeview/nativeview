//! Re-exports the canonical headless [`ComboboxState`] state machine from
//! [`nativeview_primitives::combobox`] so `nativeview-ui` and `nativeview-primitives` share a
//! single source of truth.

pub use nativeview_primitives::combobox::{
    default_combobox_filter, ComboboxAction, ComboboxOption, ComboboxState,
};
