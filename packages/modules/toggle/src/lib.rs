//! Semantic switch and toggle schema (`nv.toggle`) for [Native View Engine](https://docs.rs/nativeview).
//!
//! `nativeview-toggle` defines the [`Toggle`] sparse table, [`ToggleValue`] authoring struct,
//! single-source default capsule geometry ([`TOGGLE_CAPSULE_WIDTH`], [`TOGGLE_CAPSULE_HEIGHT`]),
//! and optional `ToggleMeasureHook` (behind the `layout` feature) consumed by the Apple
//! (`NSSwitch`/`UISwitch`/SwiftUI/WidgetKit), Android (`Switch`/Compose/`RemoteViews`), Web
//! (`<input type="checkbox" role="switch">`), Skia, GTK4 (`GtkSwitch`), Qt, Windows, and Flutter
//! host leaves.
//!
//! ![nativeview-toggle Switch, Checkbox, and Radio Styles](https://nativeview.org/assets/docs/module-toggle.svg)
//!
//! ## Quickstart
//!
//! ```rust
//! use nativeview_store::{ChangeSet, NodeId, NodeStore, Rgba};
//! use nativeview_toggle::{Toggle, ToggleValue};
//!
//! fn main() {
//!     let mut store = NodeStore::new();
//!     let mut tx = store.tx();
//!     let node = tx.create();
//!     tx.set_children(NodeId::ROOT, &[node]);
//!
//!     ToggleValue {
//!         checked: true,
//!         disabled: false,
//!         label: "Airplane Mode".to_owned(),
//!         tint: Some(Rgba::rgb(52, 199, 89)),
//!     }
//!     .write(&mut tx, node);
//!     tx.commit_into(&mut ChangeSet::default());
//!
//!     let row = store.try_row::<Toggle>(node).expect("toggle row");
//!     assert!(row.checked());
//!     assert!(!row.disabled());
//!     assert_eq!(row.label(), "Airplane Mode");
//!     assert_eq!(row.tint(), Some(Rgba::rgb(52, 199, 89)));
//! }
//! ```
//!
//! ## Platforms & Guides
//!
//! Standalone `nv.toggle` nodes (no visual children) lower to native OS switches on macOS, iOS,
//! Android, Compose, Web, GTK4, Qt, Windows, Flutter, and Skia; nodes with visual children defer
//! rendering to their child tree while keeping accessibility state synced. See the
//! [Toggle module guide](https://nativeview.org/docs/modules/toggle) for recipes, intrinsic layout
//! sizing, host registration, and headless testing.

#![cfg_attr(docsrs, feature(doc_cfg))]
#![doc(html_logo_url = "https://nativeview.org/assets/docs/logo.svg")]
#![doc(html_favicon_url = "https://nativeview.org/assets/docs/favicon.svg")]
#![warn(missing_docs)]

#[cfg(feature = "layout")]
pub mod layout_hooks;
pub mod policy;

use nativeview_store::{NvTable, Rgba, Str};

#[cfg(feature = "layout")]
pub use layout_hooks::ToggleMeasureHook;

/// Default switch capsule track width in logical points.
pub const TOGGLE_CAPSULE_WIDTH: f32 = policy::toggle_capsule_width();
/// Default switch capsule track height in logical points.
pub const TOGGLE_CAPSULE_HEIGHT: f32 = policy::toggle_capsule_height();

/// Semantic toggle switch node table (`nv.toggle`).
///
/// # Examples
///
/// ```rust
/// use nativeview_store::{ChangeSet, NodeId, NodeStore};
/// use nativeview_toggle::{Toggle, ToggleValue};
///
/// let mut store = NodeStore::new();
/// let mut tx = store.tx();
/// let node = tx.create();
/// tx.set_children(NodeId::ROOT, &[node]);
/// ToggleValue {
///     checked: true,
///     disabled: false,
///     label: "Wi-Fi".to_owned(),
///     tint: None,
/// }
/// .write(&mut tx, node);
/// tx.commit_into(&mut ChangeSet::default());
///
/// assert!(store.try_row::<Toggle>(node).unwrap().checked());
/// ```
#[derive(NvTable)]
#[nv_table(name = "nv.toggle", storage = "sparse", flags = "publish", priority = 95)]
pub struct Toggle {
    /// Whether the switch is currently in the "on" / active state.
    #[effect(paint, semantics)]
    pub checked: bool,
    /// Whether user interaction is disabled on the switch.
    #[effect(paint, semantics)]
    pub disabled: bool,
    /// Accessible and/or visible text label attached directly to the switch row.
    #[effect(paint, semantics)]
    pub label: Str,
    /// Optional custom accent tint color for the active track.
    #[effect(paint)]
    pub tint: Option<Rgba>,
}

#[cfg(doctest)]
mod mdx_doctests {
    #[doc = include_str!("../docs/index.mdx")]
    pub struct Index;
}

#[cfg(test)]
mod tests {
    use super::*;
    use nativeview_store::{ChangeSet, NodeId, NodeStore};

    #[test]
    fn toggle_table_defaults_and_row_roundtrip() {
        let mut store = NodeStore::new();
        let mut tx = store.tx();
        let def_n = tx.create();
        let n = tx.create();
        tx.set_children(NodeId::ROOT, &[def_n, n]);
        let _ = tx.edit::<Toggle>(def_n);
        let authored = ToggleValue {
            checked: true,
            disabled: true,
            label: "Airplane Mode".to_owned(),
            tint: Some(Rgba::rgb(52, 199, 89)),
        };
        authored.write(&mut tx, n);
        let mut changes = ChangeSet::default();
        tx.commit_into(&mut changes);

        let def_row = store.try_row::<Toggle>(def_n).expect("default toggle row");
        assert!(!def_row.checked());
        assert!(!def_row.disabled());
        assert_eq!(def_row.label(), "");
        assert_eq!(def_row.tint(), None);

        let row = store.try_row::<Toggle>(n).expect("written toggle row");
        assert!(row.checked());
        assert!(row.disabled());
        assert_eq!(row.label(), "Airplane Mode");
        assert_eq!(row.tint(), Some(Rgba::rgb(52, 199, 89)));
    }
}
