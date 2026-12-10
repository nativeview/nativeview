//! Native button (`nv.button`) and unstyled pressable (`nv.pressable`) primitives for
//! [Native View Engine](https://nativeview.org).
//!
//! `nativeview-button` is a pure-spec capability module with zero backend or UI-kit dependencies:
//!
//! - [`Button`] (`nv.button`) — mounts a platform-native button control (`<button>` on Web,
//!   `NSButton`/`UIButton`/SwiftUI `Button` on Apple, `BUTTON` HWND on Windows, `GtkButton` on
//!   Linux, `QPushButton`/`QQuickPaintedItem` on Qt, `android.widget.Button`/Material 3 `Button`
//!   on Android, Material buttons on Flutter, and a rounded button on Skia) with `label`,
//!   `variant`, `size`, `role`, `disabled`, `loading`, and optional `tint`.
//! - [`Pressable`] (`nv.pressable`) — attaches native button accessibility, focus, keyboard
//!   activation, and `disabled`/`loading` semantics to arbitrary custom-styled children without
//!   imposing platform chrome.
//!
//! Enable the optional `layout` feature to register `ButtonMeasureHook` on `LaidOutScene` for
//! zero-allocation intrinsic label measurement.
//!
//! ## Quick Start
//!
//! ```rust
//! use nativeview_button::{
//!     Button, ButtonRole, ButtonSize, ButtonValue, ButtonVariant, Pressable, PressableValue,
//! };
//! use nativeview_store::{ChangeSet, NodeId, NodeStore, Rgba};
//!
//! fn main() {
//!     let mut store = NodeStore::new();
//!     let mut tx = store.tx();
//!     let btn = tx.create();
//!     let press = tx.create();
//!     tx.set_children(NodeId::ROOT, &[btn, press]);
//!
//!     ButtonValue {
//!         label: "Save".to_owned(),
//!         variant: ButtonVariant::Primary,
//!         size: ButtonSize::Md,
//!         role: ButtonRole::Submit,
//!         disabled: false,
//!         loading: false,
//!         tint: Some(Rgba::rgb(37, 99, 235)),
//!     }
//!     .write(&mut tx, btn);
//!
//!     PressableValue {
//!         role: ButtonRole::Button,
//!         disabled: false,
//!         loading: false,
//!     }
//!     .write(&mut tx, press);
//!     tx.commit_into(&mut ChangeSet::default());
//!
//!     let row = store.try_row::<Button>(btn).expect("button row");
//!     assert_eq!(row.label(), "Save");
//!     assert_eq!(row.variant(), ButtonVariant::Primary);
//!     assert_eq!(row.role(), ButtonRole::Submit);
//!     assert!(store.try_row::<Pressable>(press).is_some());
//! }
//! ```
//!
//! ## Guides
//!
//! See the [Button & Pressable module docs](https://nativeview.org/docs/modules/button) for
//! installation, `view!` usage, policy tokens, styling overrides, accessibility, and headless
//! testing.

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
pub use layout_hooks::ButtonMeasureHook;
pub use types::{ButtonRole, ButtonSize, ButtonVariant};

/// Native button node table (`nv.button`).
#[derive(NvTable)]
#[nv_table(name = "nv.button", storage = "sparse", flags = "publish", priority = 90)]
pub struct Button {
    /// Visible and accessible label text drawn by native buttons when no visual children exist.
    #[effect(measure, paint, semantics)]
    pub label: Str,
    /// Visual emphasis hierarchy (`Primary`, `Secondary`, `Ghost`, `Destructive`, `Outline`).
    #[effect(paint)]
    pub variant: ButtonVariant,
    /// Control size token (`Sm`, `Md`, `Lg`).
    #[effect(measure, paint)]
    #[default(ButtonSize::Md)]
    pub size: ButtonSize,
    /// Semantic button role (`Button`, `Submit`, `Reset`).
    #[effect(semantics)]
    pub role: ButtonRole,
    /// Whether user interaction is disabled.
    #[effect(paint, semantics)]
    pub disabled: bool,
    /// Whether the button is currently performing an asynchronous action (`aria-busy="true"`).
    #[effect(measure, paint, semantics)]
    pub loading: bool,
    /// Optional custom accent tint color.
    #[effect(paint)]
    pub tint: Option<Rgba>,
}

/// Unstyled native pressable node table (`nv.pressable`).
///
/// Gives any custom-styled container native button semantics (`<button>` with chrome reset on Web,
/// native button accessibility/focus/keyboard semantics on native hosts) without imposing platform
/// button chrome over its children.
#[derive(NvTable)]
#[nv_table(name = "nv.pressable", storage = "sparse", flags = "publish", priority = 92)]
pub struct Pressable {
    /// Semantic button role (`Button`, `Submit`, `Reset`).
    #[effect(semantics)]
    pub role: ButtonRole,
    /// Whether user interaction is disabled.
    #[effect(paint, semantics)]
    pub disabled: bool,
    /// Whether the pressable is currently performing an asynchronous action (`aria-busy="true"`).
    #[effect(paint, semantics)]
    pub loading: bool,
}

const _: () = assert!(Button::DESC.key.0 == Key64::of("nv.button").0);
const _: () = assert!(Pressable::DESC.key.0 == Key64::of("nv.pressable").0);
const _: () = assert!(Button::DESC.fields.len() == 7);
const _: () = assert!(Pressable::DESC.fields.len() == 3);
const _: () = assert!(core::mem::size_of::<ButtonVariant>() == 1);
const _: () = assert!(core::mem::size_of::<ButtonSize>() == 1);
const _: () = assert!(core::mem::size_of::<ButtonRole>() == 1);

#[cfg(doctest)]
mod mdx_doctests {
    #[doc = include_str!("../docs/index.mdx")]
    mod index {}

    #[doc = include_str!("../docs/getting-started.mdx")]
    mod getting_started {}

    #[doc = include_str!("../docs/styling-and-semantics.mdx")]
    mod styling_and_semantics {}

    #[doc = include_str!("../docs/testing-and-platforms.mdx")]
    mod testing_and_platforms {}
}

#[cfg(test)]
mod tests {
    use super::*;
    use nativeview_store::{ChangeSet, NodeId, NodeStore};

    #[test]
    fn button_and_pressable_defaults_and_roundtrip() {
        let mut store = NodeStore::new();
        let mut tx = store.tx();
        let def_btn = tx.create();
        let btn = tx.create();
        let def_press = tx.create();
        let press = tx.create();
        tx.set_children(NodeId::ROOT, &[def_btn, btn, def_press, press]);

        let _ = tx.edit::<Button>(def_btn);
        ButtonValue {
            label: "Delete".to_owned(),
            variant: ButtonVariant::Destructive,
            size: ButtonSize::Lg,
            role: ButtonRole::Submit,
            disabled: true,
            loading: true,
            tint: Some(Rgba::rgb(220, 38, 38)),
        }
        .write(&mut tx, btn);

        let _ = tx.edit::<Pressable>(def_press);
        PressableValue {
            role: ButtonRole::Reset,
            disabled: true,
            loading: true,
        }
        .write(&mut tx, press);

        tx.commit_into(&mut ChangeSet::default());

        let db = store.try_row::<Button>(def_btn).expect("default button");
        assert_eq!(db.label(), "");
        assert_eq!(db.variant(), ButtonVariant::Primary);
        assert_eq!(db.size(), ButtonSize::Md);
        assert_eq!(db.role(), ButtonRole::Button);
        assert!(!db.disabled());
        assert!(!db.loading());
        assert_eq!(db.tint(), None);

        let b = store.try_row::<Button>(btn).expect("written button");
        assert_eq!(b.label(), "Delete");
        assert_eq!(b.variant(), ButtonVariant::Destructive);
        assert_eq!(b.size(), ButtonSize::Lg);
        assert_eq!(b.role(), ButtonRole::Submit);
        assert!(b.disabled());
        assert!(b.loading());
        assert_eq!(b.tint(), Some(Rgba::rgb(220, 38, 38)));

        let dp = store.try_row::<Pressable>(def_press).expect("default pressable");
        assert_eq!(dp.role(), ButtonRole::Button);
        assert!(!dp.disabled());
        assert!(!dp.loading());

        let p = store.try_row::<Pressable>(press).expect("written pressable");
        assert_eq!(p.role(), ButtonRole::Reset);
        assert!(p.disabled());
        assert!(p.loading());
    }

    #[test]
    fn enum_keyword_parse_roundtrips() {
        for v in [
            ButtonVariant::Primary,
            ButtonVariant::Secondary,
            ButtonVariant::Ghost,
            ButtonVariant::Destructive,
            ButtonVariant::Outline,
        ] {
            assert_eq!(ButtonVariant::parse(v.keyword()), Some(v));
            assert_eq!(ButtonVariant::parse(&v.keyword().to_ascii_uppercase()), Some(v));
        }
        assert_eq!(ButtonVariant::parse("unknown"), None);

        for s in [ButtonSize::Sm, ButtonSize::Md, ButtonSize::Lg] {
            assert_eq!(ButtonSize::parse(s.keyword()), Some(s));
            assert_eq!(ButtonSize::parse(&s.keyword().to_ascii_uppercase()), Some(s));
        }
        assert_eq!(ButtonSize::parse("xl"), None);

        for r in [ButtonRole::Button, ButtonRole::Submit, ButtonRole::Reset] {
            assert_eq!(ButtonRole::parse(r.keyword()), Some(r));
            assert_eq!(ButtonRole::parse(&r.keyword().to_ascii_uppercase()), Some(r));
        }
        assert_eq!(ButtonRole::parse("menu"), None);
    }
}
