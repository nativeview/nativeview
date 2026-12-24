//! Motion section card for filter lists: a tile whose `filter` toggles blur, saturation, hue,
//! contrast, brightness and invert with `transition_filter` (every chip keeps its slot at an
//! identity value when off, so any toggle interpolates), a frosted `backdrop_filter` panel over a
//! moving stripe pattern, and a slider that scrubs the same interpolation the transition runs
//! (`FilterList::interpolate`), plus a die-cut "sticker" outline: a white drop shadow with a
//! spread (a dilated silhouette) under the artwork, then a soft shadow under both.

use nativeview_reactive::LocalSignal;
use nativeview_style::{Filter, FilterList, TypedStyle};
use nativeview_tables::paint::GradientStop;
use nativeview_abi::ColorRgba;
use nativeview_ui::{use_theme, Accent, Button, ButtonSize, ButtonVariant, Slider};
use nativeview_view::{component, view, AnyView, View};

use crate::i18n_copy::copy;
use crate::sections::animation_card::row;
use crate::sections::DemoStage;
use crate::shell::AppHandle;

/// One chip: its label and the function it turns on (its identity value when off).
const CHIPS: [(&str, Filter, Filter); 7] = [
    ("Blur", Filter::Blur(0.0), Filter::Blur(8.0)),
    ("Saturation", Filter::Saturate(1.0), Filter::Saturate(3.0)),
    ("Hue", Filter::HueRotate(0.0), Filter::HueRotate(180.0)),
    ("Contrast", Filter::Contrast(1.0), Filter::Contrast(1.8)),
    ("Brightness", Filter::Brightness(1.0), Filter::Brightness(1.6)),
    ("Invert", Filter::Invert(0.0), Filter::Invert(1.0)),
    ("Motion", Filter::DirectionalBlur { angle: 90.0, blur: 0.0 }, Filter::DirectionalBlur { angle: 90.0, blur: 6.0 }),
];
const TILE: f32 = 132.0;
/// The artwork's hues: the theme's accent presets, so every function has vivid color to act on.
const RED: ColorRgba = Accent::RED.srgb();
const AMBER: ColorRgba = Accent::AMBER.srgb();
const GREEN: ColorRgba = Accent::GREEN.srgb();
const BLUE: ColorRgba = Accent::BLUE.srgb();
const VIOLET: ColorRgba = Accent::VIOLET.srgb();
const MORPH_MS: u32 = 600;

/// The tile's list for the chips in `on` (bit `i` = chip `i`): every chip keeps its slot.
fn list_of(on: u8) -> FilterList {
    CHIPS
        .iter()
        .enumerate()
        .map(|(i, &(_, off, active))| if on & (1 << i) != 0 { active } else { off })
        .collect()
}

#[expect(clippy::disallowed_methods, reason = "once per mounted button")]
fn chip_buttons(on: LocalSignal<u8>, pseudo: impl Fn() -> bool + Copy + 'static) -> Vec<AnyView> {
    let none = AnyView::new(view! {
        Button(
            test_id: "ks-filter-none",
            variant: move || if on.get() == 0 { ButtonVariant::Primary } else { ButtonVariant::Secondary },
            size: ButtonSize::Sm,
            on_press: move |()| on.set(0),
        ) {
            Text(move || copy("None", pseudo()))
        }
    });
    core::iter::once(none)
        .chain(CHIPS.iter().enumerate().map(|(i, &(name, ..))| {
            AnyView::new(view! {
                Button(
                    test_id: format!("ks-filter-{}", name.to_ascii_lowercase()),
                    variant: move || if on.get() & (1 << i) != 0 { ButtonVariant::Primary } else { ButtonVariant::Secondary },
                    size: ButtonSize::Sm,
                    on_press: move |()| on.set(on.peek() ^ (1 << i)),
                ) {
                    Text(move || copy(name, pseudo()))
                }
            })
        }))
        .collect()
}

/// A colorful tile: a diagonal gradient with three discs, so every function reads clearly.
fn artwork(test_id: &'static str, filter: impl Fn() -> TypedStyle + 'static) -> impl View {
    let disc = |c: ColorRgba| TypedStyle::new().width_px(34.0).height_px(34.0).radius(17.0).bg(c);
    view! {
        Node(
            test_id: test_id,
            style: move || {
                filter()
                    .width_px(TILE)
                    .height_px(TILE)
                    .radius(20.0)
                    .flex_row()
                    .gap(6.0)
                    .align_items(nativeview_abi::FlexAlign::Center)
                    .justify_content(nativeview_abi::FlexJustify::Center)
                    .linear_gradient(135.0, [
                        GradientStop::new(0.0, RED),
                        GradientStop::new(0.5, AMBER),
                        GradientStop::new(1.0, BLUE),
                    ])
            },
        ) {
            Node(style: disc(GREEN)) {}
            Node(style: disc(VIOLET)) {}
            Node(style: disc(ColorRgba::WHITE)) {}
        }
    }
}

/// Three discs on a transparent box with a sticker outline: `spread` grows the white silhouette.
fn sticker(on: LocalSignal<u8>) -> impl View {
    let disc = |c: ColorRgba| TypedStyle::new().width_px(34.0).height_px(34.0).radius(17.0).bg(c);
    view! {
        Node(
            test_id: "ks-filter-sticker",
            style: move || {
                let spread = if on.get() != 0 { 6.0 } else { 0.0 };
                let shadow = use_theme().scrim.with_alpha(90);
                TypedStyle::new()
                    .filter([
                        Filter::DropShadow { x: 0.0, y: 0.0, blur: 0.0, spread, color: ColorRgba::WHITE.into() },
                        Filter::DropShadow { x: 0.0, y: 4.0, blur: 6.0, spread: 0.0, color: shadow.into() },
                    ])
                    .transition_filter()
                    .duration_ms(MORPH_MS)
                    .height_px(TILE)
                    .padding(16.0)
                    .flex_row()
                    .gap(10.0)
                    .align_items(nativeview_abi::FlexAlign::Center)
            },
        ) {
            Node(style: disc(RED)) {}
            Node(style: disc(BLUE)) {}
            Node(style: disc(VIOLET)) {}
        }
    }
}

/// Hard-edged vertical stripes, so a backdrop blur over them is easy to see.
fn stripes() -> Vec<GradientStop> {
    const COLORS: [ColorRgba; 6] = [RED, AMBER, GREEN, BLUE, VIOLET, ColorRgba::WHITE];
    let n = 12;
    (0..n)
        .flat_map(|i| {
            let c = COLORS[i % COLORS.len()];
            let (a, b) = (i as f32 / n as f32, (i + 1) as f32 / n as f32);
            [GradientStop::new(a, c), GradientStop::new(b, c)]
        })
        .collect()
}

/// Filter lists card of the Motion section.
#[component]
pub fn FiltersCard(handle: AppHandle) -> impl View {
    let pseudo = move || handle.read_state().pseudo_locale;
    let on = LocalSignal::new(0u8);
    let scrub = LocalSignal::new(0.0_f64);
    let t = move |s: &'static str| move || copy(s, pseudo());
    let chips = chip_buttons(on, pseudo);
    let all_on = list_of(0b111_1111);

    view! {
        DemoStage(test_id: "ks-filters-card", title: t("Filters")) {
            Text(
                t("filter and backdrop-filter lists animate with transition_filter(); each chip keeps its function at an identity value when off, so every toggle interpolates (on the web the SVG-backed Motion blur switches without a transition)."),
                style: move || TypedStyle::new().font_size(12.0).color(use_theme().text.tertiary),
            )
            Node(style: row()) {
                {chips}
            }
            Node(style: row().gap(24.0).align_items(nativeview_abi::FlexAlign::FlexStart)) {
                {artwork("ks-filter-tile", move || {
                    TypedStyle::new().filter(list_of(on.get())).transition_filter().duration_ms(MORPH_MS)
                })}
                Node(
                    test_id: "ks-backdrop-stage",
                    style: move || {
                        TypedStyle::new()
                            .width_px(220.0)
                            .height_px(TILE)
                            .radius(20.0)
                            .overflow(nativeview_tables::tables::Overflow::Hidden)
                            .linear_gradient(90.0, stripes())
                            .padding(24.0)
                    },
                ) {
                    Node(
                        test_id: "ks-backdrop-glass",
                        style: move || {
                            let blur = if on.get() != 0 { 14.0 } else { 0.0 };
                            TypedStyle::new()
                                .width_pct(100.0)
                                .height_pct(100.0)
                                .radius(14.0)
                                .bg(ColorRgba::WHITE.with_alpha(46))
                                .border(1.0, ColorRgba::WHITE.with_alpha(120))
                                .backdrop_blur(blur)
                                .backdrop_saturate(if on.get() != 0 { 1.8 } else { 1.0 })
                                .transition_filter()
                                .duration_ms(MORPH_MS)
                        },
                    ) {
                        Text(t("Glass"), style: TypedStyle::new().font_size(18.0).font_weight(600).padding(12.0))
                    }
                }
                {sticker(on)}
                {artwork("ks-filter-scrub-tile", move || {
                    let f = scrub.get() as f32;
                    TypedStyle::new().filter(list_of(0).interpolate(&all_on, f).unwrap_or(all_on))
                })}
            }
            Slider(
                test_id: "ks-filter-scrub",
                label: t("Scrub none → all"),
                show_value: true,
                min: 0.0,
                max: 1.0,
                step: 0.01,
                value: scrub,
                on_change: move |v: f64| scrub.set(v),
            )
        }
    }
}
