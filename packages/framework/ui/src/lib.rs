//! Accessible, themeable, zero-external-CSS UI component library (`nativeview-ui`) built directly
//! on `nativeview-view`, `nativeview-reactive`, `nativeview-style`, and `nativeview-interop`.
//!
//! `nativeview-ui` provides the ready-to-use design system, accessible components, headless state
//! machines, focus management, keyboard shortcuts, and form controllers re-exported by the
//! `nativeview` umbrella crate. Every component derives its colors, typography, spacing, and
//! motion from compile-time OKLCH [`Theme`] presets verified against WCAG 2.1 and APCA contrast
//! contracts.
//!
//! ![NativeView UI theme tokens and component showcase](https://nativeview.org/assets/docs/ui-theme-showcase.svg)
//!
//! # Quick Start
//!
//! Wrap your root view in [`ThemeProvider`], read active tokens anywhere with [`use_theme`], and
//! compose accessible components such as [`Card`], [`Form`], `FormField`, `FormSubmitButton`,
//! and `Button`:
//!
//! ```rust
//! # #[cfg(all(feature = "button", feature = "text-input"))]
//! # fn main() {
//! use nativeview_reactive::Signal;
//! use nativeview_ui::{
//!     use_theme, Button, ButtonVariant, Card, CardVariant, Form, FormField, FormSubmitButton,
//!     Row, Theme, ThemeProvider,
//! };
//! use nativeview_view::{view, IntoAnyView, Text};
//!
//! fn profile_card() -> impl nativeview_view::View {
//!     let dark = Signal::new(true);
//!
//!     view! {
//!         ThemeProvider(theme: move || if dark.get() { Theme::DARK } else { Theme::LIGHT }) {
//!             Card(variant: CardVariant::Elevated) {
//!                 Text(move || {
//!                     let theme = use_theme();
//!                     if theme.is_dark() { "Profile (Dark)" } else { "Profile (Light)" }
//!                 })
//!                 Form(on_submit: move |_payload| {}) {
//!                     FormField(name: "email", label: "Work email", placeholder: "ada@nativeview.org")
//!                     Row {
//!                         FormSubmitButton(variant: ButtonVariant::Primary) { "Save profile" }
//!                         Button(
//!                             variant: ButtonVariant::Ghost,
//!                             on_press: move |()| dark.set(!dark.get()),
//!                         ) {
//!                             "Toggle theme"
//!                         }
//!                     }
//!                 }
//!             }
//!         }
//!     }
//! }
//! # use nativeview_abi::{FrameId, SurfaceId};
//! # use nativeview_backend_headless::HeadlessBackend;
//! # use nativeview_view::ReactiveSurface;
//! # let mut surface = ReactiveSurface::new(SurfaceId::ROOT, profile_card);
//! # let mut headless = HeadlessBackend::new();
//! # surface.commit_to(FrameId(1), &mut headless).unwrap();
//! # assert!(surface.store().live_nodes().count() > 0);
//! # }
//! # #[cfg(not(all(feature = "button", feature = "text-input")))]
//! # fn main() {}
//! ```
//!
//! # Customizing Themes & Headless Forms
//!
//! [`Theme`] is `Copy` and generated in `const fn` OKLCH math, so deriving custom accents,
//! densities, or Dynamic Type scales performs zero heap allocations:
//!
//! ```rust
//! use nativeview_ui::{Accent, Appearance, FormState, Skin, ThemeConfig, ThemeMode, UiDensity};
//!
//! let mut cfg = ThemeConfig::new(Skin::Precision);
//! cfg.mode = ThemeMode::Dark;
//! cfg.accent = Some(Accent::CYAN);
//! cfg.density = UiDensity::Compact;
//!
//! let theme = cfg.resolve(Appearance::LIGHT);
//! assert!(theme.is_dark());
//!
//! let mut form = FormState::new();
//! form.register_field("name", String::new())
//!     .with_validator(|s| (!s.is_empty()).then_some(()).ok_or_else(|| "Name is required".into()));
//! assert!(!form.submit());
//! assert_eq!(form.visible_error("name"), Some("Name is required"));
//! ```
//!
//! # Feature Flags
//!
//! All optional widget crates are strictly opt-in behind individual features (e.g. `button`,
//! `text-input`, `icons`, `linking`, `shortcuts`, `checkbox`, `toggle`, `select`, `slider`,
//! `stepper`, `segmented-control`, `progress`, `date-picker`, `date-text`,
//! `time-picker`, `color-picker`, `charts`, `gauge`, `dial`, `svg`, `image`, `adaptive-paint`,
//! `haptics`, `context-menu`) and ergonomic group features. Core theming, layout (`Theme`,
//! `ThemeProvider`, `UiProvider`, `Card`, `Stack`, `Row`, `Col`, `Table`, `SplitPane`,
//! `FormState`, `Form`) work even with `--no-default-features`.
//!
//! | Feature | Default | Description |
//! | --- | --- | --- |
//! | `core-controls` | Yes | Everyday interactive controls: `button`, `text-input`, `icons`, `linking`, and `shortcuts` |
//! | `web-html` | Yes | Semantic HTML5 `<form>`, `<dialog>`, `<details>`, `<table>`, and `popover` attributes on Web |
//! | `web-dom` | Yes | Browser DOM bindings (`wasm-bindgen`, `web-sys`) on `wasm32`; disable for non-browser WASM guests |
//! | `forms` | No | Form controls: `checkbox`, `toggle`, `select`, `slider`, `stepper`, `segmented-control`, `progress` |
//! | `pickers` | No | Native date, time, live date-text, and color pickers: `date-picker`, `date-text`, `time-picker`, `color-picker` |
//! | `data-viz` | No | Data visualization & vector graphics: `charts`, `gauge`, `dial`, `svg` |
//! | `media` | No | Images, adaptive OS paint colors, and declarative haptics: `image`, `adaptive-paint`, `haptics` |
//! | `collections` | No | Enables `CollectionView`: the records of a `nativeview-collection` as a table or a list |
//! | `virtual-list` | No | Re-exports `nativeview-virtual-list` (`VirtualList`, `VirtualGrid`, `VirtualMasonry`, `VirtualGrid2D`, `SliverScrollView`, `FenwickSizeTree`) and enables virtualized `TreeView`, `CodeEditor`, and (with `overlays` + `text-input`) `CommandPalette` |
//! | `overlays` | No | Top-layer dialogs, sheets, popovers, dropdowns, context menus, tooltips, toasts, select, date pickers, and (with `text-input`) `Combobox` |
//! | `motion` | No | Spring-driven disclosure and accordion components |
//! | `all-widgets` | No | Enables all widget groups (`core-controls`, `forms`, `pickers`, `data-viz`, `media`) plus `virtual-list`, `overlays`, `motion`, and `web-html` |
//! | `spatial-focus` | No | Re-exports 2D geometric TV/D-pad spatial focus navigation from `nativeview-tv` |
//!
//! # Architecture & Key Modules
//!
//! - [`theme`] — Compile-time OKLCH design tokens ([`Theme`], [`ThemeConfig`], [`ThemeProvider`],
//!   [`use_theme`], [`Accent`], [`Polarity`], WCAG & APCA contrast math).
//! - [`components`] — Accessible UI components grouped into layout ([`Stack`], [`Row`], [`Col`],
//!   [`Card`], `TabsRoot`, [`SplitPane`]), inputs (`Button`, `IconButton`, `Input`,
//!   `Checkbox`, `Switch`, `RadioGroup`, [`Slider`], [`RangeSlider`], [`Form`]), primitives
//!   (`Icon`, `Image`, `Link`, `Progress`, `Gauge`, `ChartView`), tables ([`Table`]),
//!   overlays, feedback, selection, date pickers, and virtual lists.
//! - [`form`] — Headless typed [`FormState`], [`FieldState`], [`FormController`], and binary
//!   crash-atomic draft persistence ([`FormDraftStore`]).
//! - [`focus`] — Deterministic [`FocusScope`], [`FocusTrap`], and [`RovingFocus`] keyboard engines.
//! - `shortcuts` (`feature = "shortcuts"`) — Store-backed declarative keyboard shortcuts
//!   (`ShortcutProvider`, `ShortcutScope`, `use_shortcut`, `ShortcutHint`).
//! - [`surface`] — Zero-allocation atomic [`TypedSurfaceStyle`] and [`TypedTextStyle`] helpers on
//!   [`TypedStyle`].
//! - `text_editing` (`feature = "text-input"`) — What every editor on a native text input shares:
//!   selection, undo steps, IME and key guards, input rules, and mentions (`TextEditorState`).
//! - [`undo_redo`] — Bounded, coalescing, transactional [`UndoRedoStack`] and reactive
//!   [`use_undo_redo`] / [`UndoRedoHandle`].
//! - [`audit`] — Rendered-tree WCAG contrast and Forced Colors accessibility audits.
//! - [`prelude`] — Curated re-exports for ergonomic imports in application views.

#![cfg_attr(docsrs, feature(doc_cfg))]
#![doc(html_logo_url = "https://nativeview.org/assets/docs/logo.svg")]
#![doc(html_favicon_url = "https://nativeview.org/assets/docs/favicon.svg")]
#![warn(missing_docs)]
#![cfg_attr(not(test), deny(clippy::unwrap_used, clippy::expect_used))]

#[cfg(feature = "ai")]
pub mod ai;
pub mod audit;
pub mod components;
#[cfg(feature = "origins")]
mod dev_registry;
pub mod focus;
pub mod form;
pub use form::controller as form_controller;
pub use form::draft as form_draft;
pub mod parts;
#[cfg(feature = "overlays")]
pub mod positioning;
pub mod presentation;
pub use nativeview_primitives as primitives;
pub mod provider;
pub mod recipes;
#[cfg(feature = "shortcuts")]
pub mod shortcuts;
#[cfg(feature = "spatial-focus")]
pub mod spatial_focus {
    //! Re-exports the canonical 2D geometric spatial focus engine from `nativeview-tv`.
    pub use nativeview_tv::{
        FocusDirection, FocusOutcome, RemoteAction, RemoteInput, RemoteTimestampUs,
        ScrollAdjustment, ScrollRegion, SpatialFocusEngine, SpatialFocusGroupId, SpatialFocusNode,
        SpatialRect,
    };
}
#[cfg(feature = "source-catalog")]
pub mod source;
pub mod surface;
#[cfg(feature = "text-input")]
pub mod text_editing;
pub mod theme;
pub mod typeahead;
pub mod undo_redo;

mod exports;
pub use exports::*;

pub mod prelude;
#[cfg(feature = "origins")]
pub use dev_registry::register_dev_components;
#[cfg(all(test, not(target_arch = "wasm32")))]
nativeview_test_support::install_counting_allocator!();
