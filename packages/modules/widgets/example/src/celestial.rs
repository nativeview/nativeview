//! Interactive Daytime / Moon animated Live Activity (`kind = "celestial"`).
//!
//! Covers all 8 `WidgetFamily::LiveActivity*` surfaces (Lock Screen, Dynamic Island Compact
//! Leading/Trailing, Minimal, and Expanded Leading/Trailing/Center/Bottom) with sky gradients,
//! dotted horizon arc SVG, glowing orb positioned via `Transform` + `BoxShadow`, numeric text
//! transitions, monospaced digits, and an interactive Daytime/Moon toggle `Button`.

use std::sync::LazyLock;

use nativeview_abi::{ColorRgba, FlexAlign, FlexJustify};
use nativeview_reactive::Memo;
use nativeview_style::TypedStyle;
use nativeview_svg::{SvgPicture, SvgValue};
use nativeview_svg_macros::svg_picture;
use nativeview_tables::paint::{BackgroundFill, GradientStop};
use nativeview_tables::tables::BoxShadow;
use nativeview_ui::{Button, ButtonSize, ButtonVariant, PressAction};
use nativeview_view::{IntoAnyView, Modifier, ModifierList, View, component, table_fn, view};
use nativeview_widgets::{
    WidgetAnimCurve, WidgetContentTransition, WidgetFamily, WidgetPresenceTransition,
};
use nativeview_widgets_view::{
    use_widget_entry, widget_press_action_for_domain, widget_style, widget_style_modifier,
};

use crate::model::{CelestialMode, DemoDomain, toggle_celestial};

pub static HORIZON_ARC_SVG: LazyLock<SvgPicture> =
    LazyLock::new(|| svg_picture!("assets/horizon-arc.svg"));
pub static SUN_HORIZON_SVG: LazyLock<SvgPicture> =
    LazyLock::new(|| svg_picture!("assets/sun-horizon.svg"));
pub static MOON_CRESCENT_SVG: LazyLock<SvgPicture> =
    LazyLock::new(|| svg_picture!("assets/moon-crescent.svg"));

struct CelestialPalette {
    title: &'static str,
    stat: &'static str,
    countdown: &'static str,
    short_time: &'static str,
    subtitle: &'static str,
    sky_top: ColorRgba,
    sky_bottom: ColorRgba,
    orb_top: ColorRgba,
    orb_bottom: ColorRgba,
    orb_glow: ColorRgba,
    horizon_icon_tint: ColorRgba,
    arc_tint: ColorRgba,
    compact_text: ColorRgba,
    toggle_icon_tint: ColorRgba,
    orb_lock_x: f32,
    orb_lock_y: f32,
    orb_expanded_x: f32,
    orb_expanded_y: f32,
}

const DAYTIME_PALETTE: CelestialPalette = CelestialPalette {
    title: "Daytime",
    stat: "82% done",
    countdown: "sets in 2 hr, 26 min",
    short_time: "2h 26m",
    subtitle: "Sunset at 6:44 PM",
    sky_top: ColorRgba::rgba(29, 99, 184, 255),
    sky_bottom: ColorRgba::rgba(23, 52, 110, 255),
    orb_top: ColorRgba::rgba(254, 240, 138, 255),
    orb_bottom: ColorRgba::rgba(249, 115, 22, 255),
    orb_glow: ColorRgba::rgba(251, 146, 60, 235),
    horizon_icon_tint: ColorRgba::rgba(253, 186, 116, 255),
    arc_tint: ColorRgba::rgba(255, 255, 255, 145),
    compact_text: ColorRgba::rgba(253, 230, 138, 255),
    toggle_icon_tint: ColorRgba::rgba(226, 232, 240, 255),
    orb_lock_x: 192.0,
    orb_lock_y: 22.0,
    orb_expanded_x: 184.0,
    orb_expanded_y: 18.0,
};

const MOON_PALETTE: CelestialPalette = CelestialPalette {
    title: "Almost full",
    stat: "80.4% lit",
    countdown: "sets in 9 hr, 7 min",
    short_time: "9h 7m",
    subtitle: "Full moon in 4 days",
    sky_top: ColorRgba::rgba(22, 20, 43, 255),
    sky_bottom: ColorRgba::rgba(37, 31, 66, 255),
    orb_top: ColorRgba::rgba(248, 250, 252, 255),
    orb_bottom: ColorRgba::rgba(203, 213, 225, 255),
    orb_glow: ColorRgba::rgba(199, 210, 254, 225),
    horizon_icon_tint: ColorRgba::rgba(224, 231, 255, 255),
    arc_tint: ColorRgba::rgba(199, 210, 254, 130),
    compact_text: ColorRgba::rgba(224, 231, 255, 255),
    toggle_icon_tint: ColorRgba::rgba(253, 224, 71, 255),
    orb_lock_x: 136.0,
    orb_lock_y: 4.0,
    orb_expanded_x: 128.0,
    orb_expanded_y: 4.0,
};

const WHITE: ColorRgba = ColorRgba::rgba(255, 255, 255, 255);
const MUTED_WHITE: ColorRgba = ColorRgba::rgba(255, 255, 255, 190);
const SUBTLE_WHITE: ColorRgba = ColorRgba::rgba(255, 255, 255, 170);
const GLASS_FILL: ColorRgba = ColorRgba::rgba(255, 255, 255, 42);
const GLASS_BORDER: ColorRgba = ColorRgba::rgba(255, 255, 255, 76);

#[inline]
fn palette_for(mode: CelestialMode) -> &'static CelestialPalette {
    match mode {
        CelestialMode::Daytime => &DAYTIME_PALETTE,
        CelestialMode::Moon => &MOON_PALETTE,
    }
}

fn reactive_svg_mod(
    mode: Memo<CelestialMode>,
    pick: fn(CelestialMode) -> (&'static LazyLock<SvgPicture>, ColorRgba),
) -> impl Modifier {
    table_fn(move |tx, node| {
        let (pic, tint) = pick(mode.get());
        let row = SvgValue {
            picture: Some((**pic).clone()),
            tint: Some(tint.into()),
            mirror_directional: false,
        };
        row.write(tx, node);
    })
}

fn orb_style(mode: CelestialMode, size: f32, glow_blur: f32) -> TypedStyle {
    let p = palette_for(mode);
    let fill = BackgroundFill::linear(
        135.0,
        vec![
            GradientStop::new(0.0, p.orb_top),
            GradientStop::new(1.0, p.orb_bottom),
        ],
    );
    TypedStyle::new()
        .width_px(size)
        .height_px(size)
        .radius(size * 0.5)
        .background_fill(fill)
        .box_shadows([BoxShadow::new(0.0, 0.0, glow_blur, p.orb_glow.into())])
}

fn toggle_button_view(mode: Memo<CelestialMode>, size_px: f32, icon_px: f32) -> impl View {
    let radius = size_px * 0.5;
    view! {
        Button(
            variant: ButtonVariant::Ghost,
            size: ButtonSize::Sm,
            accessibility_label: move || match mode.get() {
                CelestialMode::Daytime => "Switch to Moon view",
                CelestialMode::Moon => "Switch to Daytime view",
            },
            action: PressAction::from_modifier(
                widget_press_action_for_domain::<DemoDomain>(toggle_celestial()),
            ),
            with: ModifierList::new().with(
                widget_style()
                    .key_str("celestial-toggle-btn")
                    .anim_curve(WidgetAnimCurve::SpringSnappy)
                    .anim_duration_ms(400),
            ),
            nv_style: TypedStyle::new()
                .width_px(size_px)
                .height_px(size_px)
                .radius(radius)
                .background(GLASS_FILL)
                .border(1.0, GLASS_BORDER)
                .flex_row()
                .align_items(FlexAlign::Center)
                .justify_content(FlexJustify::Center),
        ) {
            Node(
                with: (
                    reactive_svg_mod(mode, |m| match m {
                        CelestialMode::Daytime => (&MOON_CRESCENT_SVG, DAYTIME_PALETTE.toggle_icon_tint),
                        CelestialMode::Moon => (&SUN_HORIZON_SVG, MOON_PALETTE.toggle_icon_tint),
                    }),
                    widget_style()
                        .key_str("celestial-toggle-icon")
                        .presence_transition(WidgetPresenceTransition::BlurReplace)
                        .anim_curve(WidgetAnimCurve::SpringSnappy)
                        .anim_duration_ms(450),
                ),
                style: TypedStyle::new().width_px(icon_px).height_px(icon_px),
            )
        }
    }
}

fn arc_stage_view(mode: Memo<CelestialMode>, compact: bool) -> impl View {
    let arc_w = if compact { 236.0 } else { 256.0 };
    let arc_h = if compact { 38.0 } else { 46.0 };
    let orb_size = if compact { 18.0 } else { 22.0 };
    let glow_blur = if compact { 12.0 } else { 16.0 };
    let btn_size = if compact { 30.0 } else { 34.0 };
    let icon_size = if compact { 15.0 } else { 17.0 };

    view! {
        Node(
            style: TypedStyle::new()
                .flex_row()
                .align_items(FlexAlign::Center)
                .justify_content(FlexJustify::SpaceBetween)
                .width_pct(100.0)
                .height_px(arc_h),
        ) {
            Node(
                style: TypedStyle::new()
                    .position_relative()
                    .width_px(arc_w)
                    .height_px(arc_h),
            ) {
                Node(
                    with: (
                        reactive_svg_mod(mode, |m| (&HORIZON_ARC_SVG, palette_for(m).arc_tint)),
                        widget_style().key_str("celestial-arc"),
                    ),
                    style: TypedStyle::new().width_px(arc_w).height_px(arc_h),
                )
                Node(
                    with: widget_style()
                        .key_str("celestial-orb")
                        .presence_transition(WidgetPresenceTransition::BlurReplace)
                        .anim_curve(WidgetAnimCurve::SpringSnappy)
                        .anim_duration_ms(600),
                    style: move || {
                        let m = mode.get();
                        let p = palette_for(m);
                        let (tx, ty) = if compact {
                            (p.orb_expanded_x, p.orb_expanded_y)
                        } else {
                            (p.orb_lock_x, p.orb_lock_y)
                        };
                        orb_style(m, orb_size, glow_blur)
                            .position_absolute()
                            .inset_left_px(0.0)
                            .inset_top_px(0.0)
                            .translate_x(tx)
                            .translate_y(ty)
                    },
                )
            }
            {toggle_button_view(mode, btn_size, icon_size)}
        }
    }
}

fn lock_screen_view(mode: Memo<CelestialMode>) -> impl View {
    view! {
        Node(
            with: widget_style_modifier(
                widget_style()
                    .container_relative_shape()
                    .key_str("celestial-lock-root")
                    .anim_curve(WidgetAnimCurve::SpringSnappy)
                    .anim_duration_ms(600)
                    .into_value(),
            ),
            style: move || {
                let p = palette_for(mode.get());
                let sky = BackgroundFill::linear(
                    150.0,
                    vec![
                        GradientStop::new(0.0, p.sky_top),
                        GradientStop::new(1.0, p.sky_bottom),
                    ],
                );
                TypedStyle::new()
                    .flex_col()
                    .justify_content(FlexJustify::SpaceBetween)
                    .gap(4.0)
                    .padding_x(16.0)
                    .padding_y(12.0)
                    .width_pct(100.0)
                    .height_pct(100.0)
                    .background_fill(sky)
            },
        ) {
            Node(
                style: TypedStyle::new()
                    .flex_col()
                    .gap(2.0)
                    .width_pct(100.0),
            ) {
                Node(
                    style: TypedStyle::new()
                        .flex_row()
                        .align_items(FlexAlign::Center)
                        .justify_content(FlexJustify::SpaceBetween)
                        .width_pct(100.0),
                ) {
                    Node(
                        style: TypedStyle::new()
                            .flex_row()
                            .align_items(FlexAlign::Center)
                            .gap(6.0),
                    ) {
                        Text(
                            move || palette_for(mode.get()).title,
                            with: widget_style()
                                .key_str("celestial-title")
                                .content_transition(WidgetContentTransition::Interpolate)
                                .anim_curve(WidgetAnimCurve::SpringSnappy)
                                .anim_duration_ms(500),
                            style: TypedStyle::new()
                                .font_size(17.0)
                                .font_weight(700)
                                .color(WHITE),
                        )
                        Text(
                            move || palette_for(mode.get()).stat,
                            with: widget_style()
                                .key_str("celestial-stat")
                                .content_transition(WidgetContentTransition::NumericText)
                                .monospaced_digit()
                                .anim_curve(WidgetAnimCurve::SpringSnappy)
                                .anim_duration_ms(500),
                            style: TypedStyle::new()
                                .font_size(13.0)
                                .font_weight(500)
                                .color(MUTED_WHITE),
                        )
                    }
                    Node(
                        style: TypedStyle::new()
                            .flex_row()
                            .align_items(FlexAlign::Center)
                            .gap(5.0),
                    ) {
                        Text(
                            move || palette_for(mode.get()).countdown,
                            with: widget_style()
                                .key_str("celestial-countdown")
                                .content_transition(WidgetContentTransition::NumericText)
                                .monospaced_digit()
                                .anim_curve(WidgetAnimCurve::SpringSnappy)
                                .anim_duration_ms(500),
                            style: TypedStyle::new()
                                .font_size(12.0)
                                .font_weight(500)
                                .color(MUTED_WHITE),
                        )
                        Node(
                            with: (
                                reactive_svg_mod(mode, |m| match m {
                                    CelestialMode::Daytime => {
                                        (&SUN_HORIZON_SVG, DAYTIME_PALETTE.horizon_icon_tint)
                                    }
                                    CelestialMode::Moon => {
                                        (&MOON_CRESCENT_SVG, MOON_PALETTE.horizon_icon_tint)
                                    }
                                }),
                                widget_style()
                                    .key_str("celestial-horizon-icon")
                                    .presence_transition(WidgetPresenceTransition::BlurReplace)
                                    .anim_curve(WidgetAnimCurve::SpringSnappy)
                                    .anim_duration_ms(500),
                            ),
                            style: TypedStyle::new().width_px(16.0).height_px(16.0),
                        )
                    }
                }
                Text(
                    move || palette_for(mode.get()).subtitle,
                    with: widget_style()
                        .key_str("celestial-subtitle")
                        .content_transition(WidgetContentTransition::Opacity)
                        .anim_duration_ms(400),
                    style: TypedStyle::new()
                        .font_size(12.0)
                        .font_weight(400)
                        .color(SUBTLE_WHITE),
                )
            }
            {arc_stage_view(mode, false)}
        }
    }
}

fn compact_leading_view(mode: Memo<CelestialMode>) -> impl View {
    view! {
        Node(
            with: widget_style()
                .anim_curve(WidgetAnimCurve::SpringSnappy)
                .anim_duration_ms(600),
            style: TypedStyle::new()
                .flex_row()
                .align_items(FlexAlign::Center)
                .justify_content(FlexJustify::Center)
                .padding_x(6.0)
                .width_pct(100.0)
                .height_pct(100.0),
        ) {
            Node(
                with: widget_style()
                    .key_str("celestial-compact-orb")
                    .presence_transition(WidgetPresenceTransition::BlurReplace)
                    .anim_curve(WidgetAnimCurve::SpringSnappy)
                    .anim_duration_ms(600),
                style: move || orb_style(mode.get(), 18.0, 10.0),
            )
        }
    }
}

fn compact_trailing_view(mode: Memo<CelestialMode>) -> impl View {
    view! {
        Node(
            with: widget_style()
                .anim_curve(WidgetAnimCurve::SpringSnappy)
                .anim_duration_ms(500),
            style: TypedStyle::new()
                .flex_row()
                .align_items(FlexAlign::Center)
                .justify_content(FlexJustify::Center)
                .padding_x(6.0)
                .width_pct(100.0)
                .height_pct(100.0),
        ) {
            Text(
                move || palette_for(mode.get()).short_time,
                with: widget_style()
                    .key_str("celestial-compact-time")
                    .monospaced_digit()
                    .content_transition(WidgetContentTransition::NumericText)
                    .anim_curve(WidgetAnimCurve::SpringSnappy)
                    .anim_duration_ms(500),
                style: move || {
                    TypedStyle::new()
                        .font_size(12.0)
                        .font_weight(600)
                        .color(palette_for(mode.get()).compact_text)
                },
            )
        }
    }
}

fn minimal_view(mode: Memo<CelestialMode>) -> impl View {
    view! {
        Node(
            with: widget_style()
                .anim_curve(WidgetAnimCurve::SpringSnappy)
                .anim_duration_ms(600),
            style: TypedStyle::new()
                .flex_row()
                .align_items(FlexAlign::Center)
                .justify_content(FlexJustify::Center)
                .width_pct(100.0)
                .height_pct(100.0),
        ) {
            Node(
                with: widget_style()
                    .key_str("celestial-minimal-orb")
                    .presence_transition(WidgetPresenceTransition::BlurReplace)
                    .anim_curve(WidgetAnimCurve::SpringSnappy)
                    .anim_duration_ms(600),
                style: move || orb_style(mode.get(), 16.0, 8.0),
            )
        }
    }
}

fn expanded_leading_view(mode: Memo<CelestialMode>) -> impl View {
    view! {
        Node(
            with: widget_style()
                .anim_curve(WidgetAnimCurve::SpringSnappy)
                .anim_duration_ms(500),
            style: TypedStyle::new()
                .flex_col()
                .justify_content(FlexJustify::Center)
                .gap(2.0)
                .padding_x(8.0)
                .padding_y(4.0)
                .width_pct(100.0)
                .height_pct(100.0),
        ) {
            Text(
                move || palette_for(mode.get()).title,
                with: widget_style()
                    .key_str("celestial-exp-title")
                    .content_transition(WidgetContentTransition::Interpolate)
                    .anim_duration_ms(500),
                style: TypedStyle::new()
                    .font_size(15.0)
                    .font_weight(700)
                    .color(WHITE),
            )
            Text(
                move || palette_for(mode.get()).stat,
                with: widget_style()
                    .key_str("celestial-exp-stat")
                    .content_transition(WidgetContentTransition::NumericText)
                    .monospaced_digit()
                    .anim_duration_ms(500),
                style: TypedStyle::new()
                    .font_size(12.0)
                    .font_weight(500)
                    .color(MUTED_WHITE),
            )
        }
    }
}

fn expanded_trailing_view(mode: Memo<CelestialMode>) -> impl View {
    view! {
        Node(
            with: widget_style()
                .anim_curve(WidgetAnimCurve::SpringSnappy)
                .anim_duration_ms(500),
            style: TypedStyle::new()
                .flex_row()
                .align_items(FlexAlign::Center)
                .justify_content(FlexJustify::FlexEnd)
                .gap(5.0)
                .padding_x(8.0)
                .padding_y(4.0)
                .width_pct(100.0)
                .height_pct(100.0),
        ) {
            Text(
                move || palette_for(mode.get()).countdown,
                with: widget_style()
                    .key_str("celestial-exp-countdown")
                    .content_transition(WidgetContentTransition::NumericText)
                    .monospaced_digit()
                    .anim_duration_ms(500),
                style: TypedStyle::new()
                    .font_size(11.0)
                    .font_weight(500)
                    .color(MUTED_WHITE),
            )
            Node(
                with: (
                    reactive_svg_mod(mode, |m| match m {
                        CelestialMode::Daytime => {
                            (&SUN_HORIZON_SVG, DAYTIME_PALETTE.horizon_icon_tint)
                        }
                        CelestialMode::Moon => {
                            (&MOON_CRESCENT_SVG, MOON_PALETTE.horizon_icon_tint)
                        }
                    }),
                    widget_style()
                        .key_str("celestial-exp-icon")
                        .presence_transition(WidgetPresenceTransition::BlurReplace)
                        .anim_duration_ms(500),
                ),
                style: TypedStyle::new().width_px(15.0).height_px(15.0),
            )
        }
    }
}

fn expanded_center_view(mode: Memo<CelestialMode>) -> impl View {
    view! {
        Node(
            with: widget_style()
                .anim_curve(WidgetAnimCurve::SpringSnappy)
                .anim_duration_ms(450),
            style: TypedStyle::new()
                .flex_row()
                .align_items(FlexAlign::Center)
                .justify_content(FlexJustify::Center)
                .padding_x(6.0)
                .width_pct(100.0)
                .height_pct(100.0),
        ) {
            Text(
                move || palette_for(mode.get()).subtitle,
                with: widget_style()
                    .key_str("celestial-exp-center")
                    .content_transition(WidgetContentTransition::Opacity)
                    .anim_duration_ms(450),
                style: TypedStyle::new()
                    .font_size(11.0)
                    .font_weight(500)
                    .color(SUBTLE_WHITE),
            )
        }
    }
}

fn expanded_bottom_view(mode: Memo<CelestialMode>) -> impl View {
    view! {
        Node(
            with: widget_style()
                .key_str("celestial-exp-bottom")
                .anim_curve(WidgetAnimCurve::SpringSnappy)
                .anim_duration_ms(600),
            style: TypedStyle::new()
                .flex_col()
                .justify_content(FlexJustify::Center)
                .padding_x(12.0)
                .padding_y(6.0)
                .width_pct(100.0)
                .height_pct(100.0),
        ) {
            {arc_stage_view(mode, true)}
        }
    }
}

/// Interactive Daytime / Moon Live Activity supporting all 8 Live Activity families.
#[component]
pub fn CelestialLiveActivity() -> impl View {
    let entry = use_widget_entry();
    let mode = Memo::new(move || {
        entry.with(|snap| {
            snap.decode_state::<DemoDomain>()
                .map(|d| d.celestial_mode)
                .unwrap_or_default()
        })
    });
    let family = entry.with(|snap| snap.family);

    match family {
        WidgetFamily::LiveActivityDynamicIslandCompactLeading => {
            compact_leading_view(mode).into_any_view()
        }
        WidgetFamily::LiveActivityDynamicIslandCompactTrailing => {
            compact_trailing_view(mode).into_any_view()
        }
        WidgetFamily::LiveActivityDynamicIslandMinimal => minimal_view(mode).into_any_view(),
        WidgetFamily::LiveActivityDynamicIslandExpandedLeading => {
            expanded_leading_view(mode).into_any_view()
        }
        WidgetFamily::LiveActivityDynamicIslandExpandedTrailing => {
            expanded_trailing_view(mode).into_any_view()
        }
        WidgetFamily::LiveActivityDynamicIslandExpandedCenter => {
            expanded_center_view(mode).into_any_view()
        }
        WidgetFamily::LiveActivityDynamicIslandExpandedBottom => {
            expanded_bottom_view(mode).into_any_view()
        }
        _ => lock_screen_view(mode).into_any_view(),
    }
}
