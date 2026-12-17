//! Motion section card animating corner shapes: one tile morphs between `round`, `squircle`,
//! `bevel`, `scoop`, and `notch` corners (and two corner radii) with `transition_shape`, and a
//! second tile toggles its corner curve between circular and continuous.

use nativeview_abi::FlexAlign;
use nativeview_reactive::LocalSignal;
use nativeview_style::TypedStyle;
use nativeview_tables::shape::CornerKind;
use nativeview_tables::tables::CornerCurve;
use nativeview_tables::FlexWrap;
use nativeview_ui::{use_theme, Button, ButtonSize, ButtonVariant};
use nativeview_view::{component, view, AnyView, View};

use crate::i18n_copy::copy;
use crate::sections::DemoStage;
use crate::shell::AppHandle;

const KINDS: [(&str, CornerKind); 5] = [
    ("Round", CornerKind::Round),
    ("Squircle", CornerKind::Squircle),
    ("Bevel", CornerKind::Bevel),
    ("Scoop", CornerKind::Scoop),
    ("Notch", CornerKind::Notch),
];
const TILE: f32 = 132.0;
const MORPH_MS: u32 = 700;

fn row() -> TypedStyle {
    TypedStyle::new().flex_row().flex_wrap(FlexWrap::Wrap).align_items(FlexAlign::Center).gap(10.0)
}

fn kind_buttons(kind: LocalSignal<usize>, pseudo: impl Fn() -> bool + Copy + 'static) -> Vec<AnyView> {
    KINDS
        .iter()
        .enumerate()
        .map(|(i, &(name, _))| {
            AnyView::new(view! {
                Button(
                    test_id: format!("ks-corner-kind-{}", name.to_ascii_lowercase()),
                    variant: move || if kind.get() == i { ButtonVariant::Primary } else { ButtonVariant::Secondary },
                    size: ButtonSize::Sm,
                    on_press: move |()| kind.set(i),
                ) {
                    Text(move || copy(name, pseudo()))
                }
            })
        })
        .collect()
}

/// Corner-shape transitions card of the Motion section.
#[component]
pub fn CornerShapeCard(handle: AppHandle) -> impl View {
    let pseudo = move || handle.read_state().pseudo_locale;
    let kind = LocalSignal::new(0usize);
    let large = LocalSignal::new(true);
    let continuous = LocalSignal::new(false);
    let buttons = kind_buttons(kind, pseudo);
    let t = move |s: &'static str| move || copy(s, pseudo());

    view! {
        DemoStage(test_id: "ks-corner-shape-card", title: t("Corner Shape Transitions")) {
            Text(
                t("transition_shape() animates corner radii and corner shapes; kinds interpolate along the CSS superellipse scale."),
                style: move || TypedStyle::new().font_size(12.0).color(use_theme().text.tertiary),
            )
            Node(style: row()) {
                {buttons}
                Button(
                    test_id: "ks-corner-radius",
                    variant: ButtonVariant::Secondary,
                    size: ButtonSize::Sm,
                    on_press: move |()| large.set(!large.peek()),
                ) {
                    Text(move || copy(if large.get() { "Radius 40" } else { "Radius 16" }, pseudo()))
                }
                Button(
                    test_id: "ks-corner-curve",
                    variant: ButtonVariant::Secondary,
                    size: ButtonSize::Sm,
                    on_press: move |()| continuous.set(!continuous.peek()),
                ) {
                    Text(move || copy(if continuous.get() { "Continuous curve" } else { "Circular curve" }, pseudo()))
                }
            }
            Node(style: row().gap(24.0)) {
                Node(
                    test_id: "ks-corner-tile",
                    style: move || {
                        let theme = use_theme();
                        TypedStyle::new()
                            .width_px(TILE)
                            .height_px(TILE)
                            .bg(theme.status.accent.solid)
                            .border(3.0, theme.status.accent.on_solid)
                            .radius(if large.get() { 40.0 } else { 16.0 })
                            .corner_shape(KINDS[kind.get()].1)
                            .transition_shape()
                            .duration_ms(MORPH_MS)
                    },
                ) {}
                Node(
                    test_id: "ks-corner-curve-tile",
                    style: move || {
                        TypedStyle::new()
                            .width_px(TILE)
                            .height_px(TILE)
                            .bg(use_theme().status.success.solid)
                            .radius(36.0)
                            .corner_curve(if continuous.get() { CornerCurve::Continuous } else { CornerCurve::Circular })
                            .transition_shape()
                            .duration_ms(MORPH_MS)
                    },
                ) {}
            }
        }
    }
}
