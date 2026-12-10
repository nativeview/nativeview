//! Tri-state native checkbox primitive (`nv.checkbox`) for
//! [Native View Engine](https://docs.rs/nativeview).
//!
//! `nativeview-checkbox` defines the [`Checkbox`] node table (`state`, `disabled`, `label`,
//! `tint`), the [`CheckboxState`] tri-state enum (`Unchecked`, `Checked`, `Indeterminate`),
//! shared cross-host geometry and color defaults in [`policy`], and the opt-in
//! `CheckboxMeasureHook` (`feature = "layout"`).
//!
//! ## Quickstart
//!
//! ```rust
//! use nativeview_checkbox::{Checkbox, CheckboxState, CheckboxValue};
//! use nativeview_store::{ChangeSet, NodeId, NodeStore, Rgba};
//!
//! fn main() {
//!     let mut store = NodeStore::new();
//!     let mut tx = store.tx();
//!     let node = tx.create();
//!     tx.set_children(NodeId::ROOT, &[node]);
//!
//!     CheckboxValue {
//!         state: CheckboxState::Indeterminate,
//!         disabled: false,
//!         label: "Select all".to_owned(),
//!         tint: Some(Rgba::rgb(37, 99, 235)),
//!     }
//!     .write(&mut tx, node);
//!     tx.commit_into(&mut ChangeSet::default());
//!
//!     let row = store.try_row::<Checkbox>(node).expect("checkbox row");
//!     assert_eq!(row.state(), CheckboxState::Indeterminate);
//!     assert_eq!(row.state().as_aria_str(), "mixed");
//!     assert_eq!(row.state().toggled(), CheckboxState::Checked);
//!     assert!(!row.disabled());
//!     assert_eq!(row.label(), "Select all");
//!     assert_eq!(row.tint(), Some(Rgba::rgb(37, 99, 235)));
//! }
//! ```
//!
//! ## Platform Support
//!
//! Supported across macOS (AppKit `NSButton` / SwiftUI `Toggle`), iOS (UIKit / SwiftUI SF Symbol
//! `Button`), Android (`CheckBox` / Jetpack Compose `TriStateCheckbox`), Windows (Win32
//! `BS_3STATE` / Direct2D fallback), Linux (GTK4 `GtkCheckButton`, Qt Widgets `QCheckBox`, Qt
//! Quick `QQuickPaintedItem`), Web (`<input type="checkbox">` with ARIA and IDL sync), Flutter
//! (Material `Checkbox` overlay / `Canvas` fallback), Skia, and headless `NodeStore` tests.
//!
//! See the [Checkbox Guide](https://nativeview.org/docs/modules/checkbox) (`docs/index.mdx`) for
//! `view!` integration (`NativeCheckbox`), accessibility rules, `CheckboxMeasureHook`, host
//! registration, and troubleshooting.

#![cfg_attr(docsrs, feature(doc_cfg))]
#![doc(html_logo_url = "https://nativeview.org/assets/docs/logo.svg")]
#![doc(html_favicon_url = "https://nativeview.org/assets/docs/favicon.svg")]
#![warn(missing_docs)]

#[cfg(feature = "layout")]
pub mod layout_hooks;
pub mod policy;
mod types;

use nativeview_abi::Key64;
use nativeview_store::{NvTable, Rgba, Str};

#[cfg(feature = "layout")]
pub use layout_hooks::CheckboxMeasureHook;
pub use types::CheckboxState;

/// Semantic tri-state checkbox node table (`nv.checkbox`).
#[derive(NvTable)]
#[nv_table(name = "nv.checkbox", storage = "sparse", flags = "publish", priority = 93)]
pub struct Checkbox {
    /// Current tri-state value (`Unchecked`, `Checked`, `Indeterminate`).
    #[effect(paint, semantics)]
    pub state: CheckboxState,
    /// Whether user interaction is disabled on the checkbox.
    #[effect(paint, semantics)]
    pub disabled: bool,
    /// Accessible fallback label attached directly to the checkbox row.
    #[effect(paint, semantics)]
    pub label: Str,
    /// Optional custom accent tint color for active (`Checked` / `Indeterminate`) states.
    #[effect(paint)]
    pub tint: Option<Rgba>,
}

const _: () = assert!(Checkbox::DESC.key.0 == Key64::of("nv.checkbox").0);
const _: () = assert!(Checkbox::DESC.fields.len() == 4);
const _: () = assert!(core::mem::size_of::<CheckboxState>() == 1);

#[cfg(doctest)]
mod mdx_doctests {
    #[doc = include_str!("../docs/index.mdx")]
    mod index {}
}

#[cfg(test)]
mod tests {
    use super::*;
    use nativeview_store::{ChangeSet, NodeId, NodeStore};

    #[test]
    fn checkbox_table_defaults_and_row_roundtrip() {
        let mut store = NodeStore::new();
        let mut tx = store.tx();
        let def_n = tx.create();
        let n = tx.create();
        tx.set_children(NodeId::ROOT, &[def_n, n]);
        let _ = tx.edit::<Checkbox>(def_n);
        CheckboxValue {
            state: CheckboxState::Indeterminate,
            disabled: true,
            label: "Select all".to_owned(),
            tint: Some(Rgba::rgb(16, 185, 129)),
        }
        .write(&mut tx, n);
        tx.commit_into(&mut ChangeSet::default());

        let def_row = store.try_row::<Checkbox>(def_n).expect("default checkbox row");
        assert_eq!(def_row.state(), CheckboxState::Unchecked);
        assert!(!def_row.disabled());
        assert_eq!(def_row.label(), "");
        assert_eq!(def_row.tint(), None);

        let row = store.try_row::<Checkbox>(n).expect("written checkbox row");
        assert_eq!(row.state(), CheckboxState::Indeterminate);
        assert!(row.disabled());
        assert_eq!(row.label(), "Select all");
        assert_eq!(row.tint(), Some(Rgba::rgb(16, 185, 129)));
    }

    #[test]
    fn checkbox_state_helpers_and_parse_roundtrip() {
        assert!(!CheckboxState::Unchecked.is_checked());
        assert!(CheckboxState::Checked.is_checked());
        assert!(!CheckboxState::Indeterminate.is_checked());
        assert!(CheckboxState::Indeterminate.is_indeterminate());
        assert_eq!(CheckboxState::Unchecked.as_aria_str(), "false");
        assert_eq!(CheckboxState::Checked.as_aria_str(), "true");
        assert_eq!(CheckboxState::Indeterminate.as_aria_str(), "mixed");
        assert_eq!(CheckboxState::Unchecked.toggled(), CheckboxState::Checked);
        assert_eq!(CheckboxState::Indeterminate.toggled(), CheckboxState::Checked);
        assert_eq!(CheckboxState::Checked.toggled(), CheckboxState::Unchecked);
        assert!(CheckboxState::Indeterminate.toggled_bool());
        assert!(!CheckboxState::Checked.toggled_bool());
        assert_eq!(CheckboxState::from(true), CheckboxState::Checked);
        assert_eq!(CheckboxState::from(false), CheckboxState::Unchecked);

        for s in [
            CheckboxState::Unchecked,
            CheckboxState::Checked,
            CheckboxState::Indeterminate,
        ] {
            assert_eq!(CheckboxState::parse(s.keyword()), Some(s));
            assert_eq!(CheckboxState::parse(s.as_aria_str()), Some(s));
            assert_eq!(CheckboxState::parse(&s.keyword().to_ascii_uppercase()), Some(s));
        }
        assert_eq!(CheckboxState::parse("bogus"), None);
    }
}
