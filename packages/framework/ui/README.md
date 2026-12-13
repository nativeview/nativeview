<!-- Generated from src/lib.rs by `cargo xtask docs sync`. Do not edit manually. -->

# `nativeview-ui`

[![crates.io](https://img.shields.io/crates/v/nativeview-ui.svg)](https://crates.io/crates/nativeview-ui)
[![docs.rs](https://docs.rs/nativeview-ui/badge.svg)](https://docs.rs/nativeview-ui)
[![MIT licensed](https://img.shields.io/badge/license-MIT-blue.svg)](https://github.com/nativeview/nativeview/blob/main/LICENSE)

Part of **[Native View Engine](https://nativeview.org)** — most applications can depend on the [`nativeview`](https://crates.io/crates/nativeview) umbrella crate.

[Docs](https://nativeview.org/docs) · [API Reference](https://docs.rs/nativeview-ui) · [Repository](https://github.com/nativeview/nativeview/tree/main/packages/framework/ui)

Accessible, themeable, zero-external-CSS UI component library (`nativeview-ui`) built directly
on `nativeview-view`, `nativeview-reactive`, `nativeview-style`, and `nativeview-interop`.

`nativeview-ui` provides the ready-to-use design system, accessible components, headless state
machines, focus management, keyboard shortcuts, and form controllers re-exported by the
`nativeview` umbrella crate. Every component derives its colors, typography, spacing, and
motion from compile-time OKLCH [`Theme`](https://docs.rs/nativeview-ui/latest/nativeview_ui/?search=Theme) presets verified against WCAG 2.1 and APCA contrast
contracts.

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="https://nativeview.org/assets/docs/ui-theme-showcase-dark.svg">
  <source media="(prefers-color-scheme: light)" srcset="https://nativeview.org/assets/docs/ui-theme-showcase-light.svg">
  <img alt="NativeView UI theme tokens and component showcase" src="https://nativeview.org/assets/docs/ui-theme-showcase-light.svg">
</picture>

# Quick Start

Wrap your root view in [`ThemeProvider`](https://docs.rs/nativeview-ui/latest/nativeview_ui/?search=ThemeProvider), read active tokens anywhere with [`use_theme`](https://docs.rs/nativeview-ui/latest/nativeview_ui/?search=use_theme), and
compose accessible components such as [`Card`](https://docs.rs/nativeview-ui/latest/nativeview_ui/?search=Card), [`Form`](https://docs.rs/nativeview-ui/latest/nativeview_ui/?search=Form), [`FormField`](https://docs.rs/nativeview-ui/latest/nativeview_ui/?search=FormField), [`FormSubmitButton`](https://docs.rs/nativeview-ui/latest/nativeview_ui/?search=FormSubmitButton),
and [`Button`](https://docs.rs/nativeview-ui/latest/nativeview_ui/?search=Button):

```rust
use nativeview_reactive::Signal;
use nativeview_ui::{
    use_theme, Button, ButtonVariant, Card, CardVariant, Form, FormField, FormSubmitButton,
    Row, Theme, ThemeProvider,
};
use nativeview_view::{view, IntoAnyView, Text};

fn profile_card() -> impl nativeview_view::View {
    let dark = Signal::new(true);

    view! {
        ThemeProvider(theme: move || if dark.get() { Theme::DARK } else { Theme::LIGHT }) {
            Card(variant: CardVariant::Elevated) {
                Text(move || {
                    let theme = use_theme();
                    if theme.is_dark() { "Profile (Dark)" } else { "Profile (Light)" }
                })
                Form(on_submit: move |_payload| {}) {
                    FormField(name: "email", label: "Work email", placeholder: "ada@nativeview.org")
                    Row {
                        FormSubmitButton(variant: ButtonVariant::Primary) { "Save profile" }
                        Button(
                            variant: ButtonVariant::Ghost,
                            on_press: move |()| dark.set(!dark.get()),
                        ) {
                            "Toggle theme"
                        }
                    }
                }
            }
        }
    }
}
```

# Customizing Themes & Headless Forms

[`Theme`](https://docs.rs/nativeview-ui/latest/nativeview_ui/?search=Theme) is `Copy` and generated in `const fn` OKLCH math, so deriving custom accents,
densities, or Dynamic Type scales performs zero heap allocations:

```rust
use nativeview_ui::{Accent, Appearance, AppBrand, FormState, ThemeConfig, ThemeMode, UiDensity};

let mut cfg = ThemeConfig::new(AppBrand::Default);
cfg.mode = ThemeMode::Dark;
cfg.accent = Some(Accent::CYAN);
cfg.density = UiDensity::Compact;

let theme = cfg.resolve(Appearance::LIGHT);
assert!(theme.is_dark());

let mut form = FormState::new();
form.register_field("name", String::new())
    .with_validator(|s| (!s.is_empty()).then_some(()).ok_or_else(|| "Name is required".into()));
assert!(!form.submit());
assert_eq!(form.visible_error("name"), Some("Name is required"));
```

# Feature Flags

All optional widget crates are strictly opt-in behind individual features (e.g. `button`,
`text-input`, `icons`, `linking`, `shortcuts`, `checkbox`, `toggle`, `select`, `slider`,
`stepper`, `segmented-control`, `progress`, `base64`, `date-picker`, `date-text`,
`time-picker`, `color-picker`, `charts`, `gauge`, `svg`, `image`, `adaptive-paint`,
`haptics`, `context-menu`) and ergonomic group features. Core theming, layout (`Theme`,
`ThemeProvider`, `UiProvider`, `Card`, `Stack`, `Row`, `Col`, `Table`, `SplitPane`,
`FormState`, `Form`) work even with `--no-default-features`.

| Feature | Default | Description |
| --- | --- | --- |
| `core-controls` | Yes | Everyday interactive controls: `button`, `text-input`, `icons`, `linking`, and `shortcuts` |
| `web-html` | Yes | Semantic HTML5 `<form>`, `<dialog>`, `<details>`, `<table>`, and `popover` attributes on Web |
| `web-dom` | Yes | Browser DOM bindings (`wasm-bindgen`, `web-sys`) on `wasm32`; disable for non-browser WASM guests |
| `forms` | No | Form controls & KV draft encoding: `checkbox`, `toggle`, `select`, `slider`, `stepper`, `segmented-control`, `progress`, `base64` |
| `pickers` | No | Native date, time, live date-text, and color pickers: `date-picker`, `date-text`, `time-picker`, `color-picker` |
| `data-viz` | No | Data visualization & vector graphics: `charts`, `gauge`, `svg` |
| `media` | No | Images, adaptive OS paint colors, and declarative haptics: `image`, `adaptive-paint`, `haptics` |
| `virtual-list` | No | Re-exports `nativeview-virtual-list` (`VirtualList`, `VirtualGrid`, `VirtualMasonry`, `VirtualGrid2D`, `SliverScrollView`, `FenwickSizeTree`) and enables virtualized `DataGrid`, `TreeView`, `CommandPalette`, and `CodeEditor` |
| `overlays` | No | Top-layer dialogs, sheets, popovers, dropdowns, context menus, tooltips, toasts, select, combobox, and date pickers |
| `motion` | No | Spring-driven disclosure and accordion components |
| `all-widgets` | No | Enables all widget groups (`core-controls`, `forms`, `pickers`, `data-viz`, `media`) plus `virtual-list`, `overlays`, `motion`, and `web-html` |
| `spatial-focus` | No | Re-exports 2D geometric TV/D-pad spatial focus navigation from `nativeview-tv` |

# Architecture & Key Modules

- [`theme`](https://docs.rs/nativeview-ui/latest/nativeview_ui/?search=theme) — Compile-time OKLCH design tokens ([`Theme`](https://docs.rs/nativeview-ui/latest/nativeview_ui/?search=Theme), [`ThemeConfig`](https://docs.rs/nativeview-ui/latest/nativeview_ui/?search=ThemeConfig), [`ThemeProvider`](https://docs.rs/nativeview-ui/latest/nativeview_ui/?search=ThemeProvider),
  [`use_theme`](https://docs.rs/nativeview-ui/latest/nativeview_ui/?search=use_theme), [`Accent`](https://docs.rs/nativeview-ui/latest/nativeview_ui/?search=Accent), [`Polarity`](https://docs.rs/nativeview-ui/latest/nativeview_ui/?search=Polarity), WCAG & APCA contrast math).
- [`components`](https://docs.rs/nativeview-ui/latest/nativeview_ui/?search=components) — Accessible UI components grouped into layout ([`Stack`](https://docs.rs/nativeview-ui/latest/nativeview_ui/?search=Stack), [`Row`](https://docs.rs/nativeview-ui/latest/nativeview_ui/?search=Row), [`Col`](https://docs.rs/nativeview-ui/latest/nativeview_ui/?search=Col),
  [`Card`](https://docs.rs/nativeview-ui/latest/nativeview_ui/?search=Card), [`TabsRoot`](https://docs.rs/nativeview-ui/latest/nativeview_ui/?search=TabsRoot), [`SplitPane`](https://docs.rs/nativeview-ui/latest/nativeview_ui/?search=SplitPane)), inputs ([`Button`](https://docs.rs/nativeview-ui/latest/nativeview_ui/?search=Button), [`IconButton`](https://docs.rs/nativeview-ui/latest/nativeview_ui/?search=IconButton), [`Input`](https://docs.rs/nativeview-ui/latest/nativeview_ui/?search=Input),
  [`Checkbox`](https://docs.rs/nativeview-ui/latest/nativeview_ui/?search=Checkbox), [`Switch`](https://docs.rs/nativeview-ui/latest/nativeview_ui/?search=Switch), [`RadioGroup`](https://docs.rs/nativeview-ui/latest/nativeview_ui/?search=RadioGroup), [`Slider`](https://docs.rs/nativeview-ui/latest/nativeview_ui/?search=Slider), [`RangeSlider`](https://docs.rs/nativeview-ui/latest/nativeview_ui/?search=RangeSlider), [`Form`](https://docs.rs/nativeview-ui/latest/nativeview_ui/?search=Form)), primitives
  ([`Icon`](https://docs.rs/nativeview-ui/latest/nativeview_ui/?search=Icon), [`Image`](https://docs.rs/nativeview-ui/latest/nativeview_ui/?search=Image), [`Link`](https://docs.rs/nativeview-ui/latest/nativeview_ui/?search=Link), [`Progress`](https://docs.rs/nativeview-ui/latest/nativeview_ui/?search=Progress), [`Gauge`](https://docs.rs/nativeview-ui/latest/nativeview_ui/?search=Gauge), [`ChartView`](https://docs.rs/nativeview-ui/latest/nativeview_ui/?search=ChartView)), tables ([`Table`](https://docs.rs/nativeview-ui/latest/nativeview_ui/?search=Table)),
  overlays, feedback, selection, date pickers, and virtual lists.
- [`form`](https://docs.rs/nativeview-ui/latest/nativeview_ui/?search=form) — Headless typed [`FormState`](https://docs.rs/nativeview-ui/latest/nativeview_ui/?search=FormState), [`FieldState`](https://docs.rs/nativeview-ui/latest/nativeview_ui/?search=FieldState), [`FormController`](https://docs.rs/nativeview-ui/latest/nativeview_ui/?search=FormController), and binary
  crash-atomic draft persistence ([`FormDraftStore`](https://docs.rs/nativeview-ui/latest/nativeview_ui/?search=FormDraftStore)).
- [`focus`](https://docs.rs/nativeview-ui/latest/nativeview_ui/?search=focus) — Deterministic [`FocusScope`](https://docs.rs/nativeview-ui/latest/nativeview_ui/?search=FocusScope), [`FocusTrap`](https://docs.rs/nativeview-ui/latest/nativeview_ui/?search=FocusTrap), and [`RovingFocus`](https://docs.rs/nativeview-ui/latest/nativeview_ui/?search=RovingFocus) keyboard engines.
- [`shortcuts`](https://docs.rs/nativeview-ui/latest/nativeview_ui/?search=shortcuts) — Store-backed declarative keyboard shortcuts ([`ShortcutProvider`](https://docs.rs/nativeview-ui/latest/nativeview_ui/?search=ShortcutProvider),
  [`ShortcutScope`](https://docs.rs/nativeview-ui/latest/nativeview_ui/?search=ShortcutScope), [`use_shortcut`](https://docs.rs/nativeview-ui/latest/nativeview_ui/?search=use_shortcut), [`ShortcutHint`](https://docs.rs/nativeview-ui/latest/nativeview_ui/?search=ShortcutHint)).
- [`surface`](https://docs.rs/nativeview-ui/latest/nativeview_ui/?search=surface) — Zero-allocation atomic [`TypedSurfaceStyle`](https://docs.rs/nativeview-ui/latest/nativeview_ui/?search=TypedSurfaceStyle) and [`TypedTextStyle`](https://docs.rs/nativeview-ui/latest/nativeview_ui/?search=TypedTextStyle) helpers on
  [`TypedStyle`](https://docs.rs/nativeview-ui/latest/nativeview_ui/?search=TypedStyle).
- [`undo_redo`](https://docs.rs/nativeview-ui/latest/nativeview_ui/?search=undo_redo) — Bounded, coalescing, transactional [`UndoRedoStack`](https://docs.rs/nativeview-ui/latest/nativeview_ui/?search=UndoRedoStack) and reactive
  [`use_undo_redo`](https://docs.rs/nativeview-ui/latest/nativeview_ui/?search=use_undo_redo) / [`UndoRedoHandle`](https://docs.rs/nativeview-ui/latest/nativeview_ui/?search=UndoRedoHandle).
- [`audit`](https://docs.rs/nativeview-ui/latest/nativeview_ui/?search=audit) — Rendered-tree WCAG contrast and Forced Colors accessibility audits.
- [`prelude`](https://docs.rs/nativeview-ui/latest/nativeview_ui/?search=prelude) — Curated re-exports for ergonomic imports in application views.

## License

Licensed under the [MIT License](https://github.com/nativeview/nativeview/blob/main/LICENSE).
