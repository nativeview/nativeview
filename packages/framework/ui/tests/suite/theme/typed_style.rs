//! Deep tests for `nativeview-ui` direct `TypedStyle` emission:
//! - `SurfaceStyleExt` full-surface/full-text helpers & `TypedStyle::merge`/`merge_opt`
//! - `nativeview-ui` components merging user `nv_style` overrides deterministically
//!   on top of base component styles, plus state-transition resets (`disabled`, `focused`,
//!   `checked`, `error`) with zero stale styles and zero leaked `"style"` raw props.

#[allow(dead_code)]
use crate::common;

use common::UiHarness;
use nativeview_abi::{ColorRgba, Dimension, EdgeInsets, FlexAlign, FlexDirection, FlexJustify};
use nativeview_reactive::Signal;
use nativeview_store::Length;
use nativeview_tables::tables::{
    BoxShadow, FlexWrap, Overflow, OverflowWrap, TextAlign, TextDecoration, WhiteSpace,
};
use nativeview_ui::prelude::*;
use nativeview_view::{component, view, View};

#[test]
fn typed_style_surface_and_merge_preserve_unset_base_fields() {
    let base = TypedStyle::new()
        .width_pct(100.0)
        .height_px(44.0)
        .flex_row()
        .justify_content(FlexJustify::SpaceBetween)
        .align_items(FlexAlign::Center)
        .gap(8.0)
        .padding_xy(14.0, 6.0)
        .margin(4.0)
        .z_index(50)
        .overflow_mode(Overflow::Hidden)
        .surface(TypedSurfaceStyle {
            background: ColorRgba::rgb(0x1e, 0x29, 0x3b),
            border_width: 2.0,
            border_color: ColorRgba::rgb(0x60, 0xa5, 0xfa),
            border_radius: 10.0,
            opacity: 0.75,
            box_shadow: Some(BoxShadow::new(
                0.0,
                4.0,
                12.0,
                nativeview_store::Rgba::new(0, 0, 0, 89),
            )),
        })
        .text_style(TypedTextStyle {
            color: ColorRgba::rgb(0xf8, 0xfa, 0xfc),
            font_size: 16.0,
            font_weight: 600,
            text_align: TextAlign::Center,
            opacity: 0.75,
        });

    let override_style = TypedStyle::new()
        .padding(20.0)
        .radius(22.0)
        .overflow_x(Overflow::Auto)
        .flex_wrap(FlexWrap::Wrap)
        .font_family("monospace")
        .line_height_ratio(1.5)
        .white_space(WhiteSpace::PreWrap)
        .overflow_wrap(OverflowWrap::BreakWord)
        .text_decoration(TextDecoration::UNDERLINE);

    let merged = base.clone().merge_opt(Some(&override_style));
    assert_eq!(merged.layout().width, Dimension::Percent(100.0));
    assert_eq!(merged.layout().flex_direction, FlexDirection::Row);
    assert_eq!(merged.layout().padding, EdgeInsets::all(20.0));
    assert_eq!(merged.style().border_radius, 22.0);
    assert_eq!(merged.style().background, ColorRgba::rgb(0x1e, 0x29, 0x3b));
    assert_eq!(
        merged.overflow_value(),
        Some((Overflow::Auto, Overflow::Hidden))
    );
    assert_eq!(merged.flex_wrap, Some(FlexWrap::Wrap));
    assert_eq!(merged.extra().and_then(|e| e.font_family.as_deref()), Some("monospace"));
    assert_eq!(merged.line_height, Some(Length::percent(150.0)));
    assert_eq!(merged.white_space, Some(WhiteSpace::PreWrap));
    assert_eq!(merged.overflow_wrap, Some(OverflowWrap::BreakWord));
    assert_eq!(merged.text_decoration, Some(TextDecoration::UNDERLINE));
    assert_eq!(base.clone().merge_opt(None), base);
}

fn emerald() -> Accent {
    Accent::from_srgb(ColorRgba::rgb(0x10, 0xb9, 0x81))
}

#[component]
fn OverrideAndStateResetApp() -> impl View {
    let use_override = Signal::new(true);
    let disabled = Signal::new(false);
    let checked = Signal::new(false);
    let has_error = Signal::new(false);
    let dark = Signal::new(false);

    view! {
        ThemeProvider(
            theme: move || {
                if dark.get() {
                    Theme::DARK.with_accent(emerald())
                } else {
                    Theme::LIGHT
                }
            },
        ) {
            Col(test_id: "root", padding: 12.0) {
                Button(
                    test_id: "styled-btn",
                    variant: ButtonVariant::Primary,
                    disabled: disabled,
                    nv_style: move || {
                        use_override
                            .get()
                            .then(|| TypedStyle::new().padding(20.0).radius(22.0))
                    },
                ) {
                    "Action"
                }
                Checkbox(
                    test_id: "state-cb",
                    checked: move || CheckboxState::from(checked.get()),
                    disabled: disabled,
                    label: "Agree",
                )
                Input(
                    id: "field",
                    test_id: "state-input",
                    error: move || has_error.get().then_some("Bad value"),
                    disabled: disabled,
                )
                Button(test_id: "toggle-override", on_press: move |()| use_override.update(|v| *v = !*v)) { "O" }
                Button(test_id: "toggle-disabled", on_press: move |()| disabled.update(|v| *v = !*v)) { "D" }
                Button(test_id: "toggle-checked", on_press: move |()| checked.update(|v| *v = !*v)) { "C" }
                Button(test_id: "toggle-error", on_press: move |()| has_error.update(|v| *v = !*v)) { "E" }
                Button(test_id: "toggle-dark", on_press: move |()| dark.update(|v| *v = !*v)) { "T" }
            }
        }
    }
}

#[test]
fn nv_ui_components_merge_style_overrides_and_reset_all_state_transitions_cleanly() {
    let mut h = UiHarness::new(|| OverrideAndStateResetApp::builder().build());

    // 1. User `style` override merges onto `Button`'s `nv_style` cleanly.
    let btn = h.find("styled-btn");
    assert_eq!(h.padding(btn), EdgeInsets::all(20.0));
    assert_eq!(h.border_radius(btn), 22.0);
    assert_eq!(h.bg(btn), Theme::LIGHT.status.accent.solid);
    assert_eq!(h.raw_str(btn, "style"), None);

    // 2. Declarative StateRules + CursorKind attach alongside user override padding=20 & radius=22.
    assert_eq!(
        h.cursor(btn),
        Some(nativeview_tables::interaction::CursorKind::Pointer)
    );
    assert!(h.has_state_rule(btn, nativeview_tables::interaction::InteractionState::HOVER));
    assert!(h.has_state_rule(btn, nativeview_tables::interaction::InteractionState::ACTIVE));
    assert!(h.has_state_rule(
        btn,
        nativeview_tables::interaction::InteractionState::FOCUS_VISIBLE
    ));
    assert!(h.has_state_rule(
        btn,
        nativeview_tables::interaction::InteractionState::DISABLED
    ));
    let resting = nativeview_ui::button_colors(&Theme::LIGHT, ButtonVariant::Primary, false, false);
    assert_eq!(h.border_width(btn), resting.border_width);
    assert_eq!(h.border_color(btn), resting.border);
    assert_eq!(h.padding(btn), EdgeInsets::all(20.0));
    assert_eq!(h.border_radius(btn), 22.0);

    // 3. Disabled -> opacity=0.5, re-enable -> opacity=1.0 (override stays intact throughout).
    h.press("toggle-disabled");
    assert!((h.opacity(btn) - 0.5).abs() < 1e-3);
    assert_eq!(h.border_radius(btn), 22.0);
    h.press("toggle-disabled");
    assert!((h.opacity(btn) - 1.0).abs() < 1e-3);

    // 4. Removing user `style` override restores exact theme radii & padding with zero raw "style" prop.
    h.press("toggle-override");
    assert_eq!(h.border_radius(btn), Theme::LIGHT.radius.md);
    assert_eq!(h.padding(btn), EdgeInsets::symmetric(8.0, 16.0));
    assert_eq!(h.raw_str(btn, "style"), None);

    // 5. Checkbox checked -> unchecked cleanly resets box fill & border.
    let cb = h.find("state-cb");
    let cb_box = h.children_of(cb)[0];
    assert_eq!(h.bg(cb_box), Theme::LIGHT.surface.base);
    h.press("toggle-checked");
    assert_eq!(h.bg(cb_box), Theme::LIGHT.status.accent.solid);
    h.press("toggle-checked");
    assert_eq!(h.bg(cb_box), Theme::LIGHT.surface.base);

    // 6. Input error -> valid swaps border_color (danger <-> border) at one constant width.
    let inp = h.find("state-input");
    assert_eq!(h.border_width(inp), 1.0);
    assert_eq!(h.border_color(inp), Theme::LIGHT.border.strong);
    h.press("toggle-error");
    assert_eq!(h.border_width(inp), 1.0);
    assert_eq!(
        h.border_color(inp),
        nativeview_ui::error_indicator(&Theme::LIGHT)
    );
    h.press("toggle-error");
    assert_eq!(h.border_width(inp), 1.0);
    assert_eq!(h.border_color(inp), Theme::LIGHT.border.strong);

    // 7. ThemeProvider propagates the runtime emerald accent override.
    h.press("toggle-dark");
    assert_eq!(
        h.bg(btn),
        Theme::DARK.with_accent(emerald()).status.accent.solid
    );
}
