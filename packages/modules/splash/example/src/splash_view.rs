//! Full-bleed Cove cobalt splash screen with 3 fanned shared-element cards, aligned to live
//! OS [`SplashMetrics`] when reported.

use nativeview_abi::{ColorRgba, FlexAlign, FlexJustify};
use nativeview_motion::{FadeOut, NodeMotionExt, Presence, PresenceMode, SpringSpec};
use nativeview_reactive::LocalSignal;
use nativeview_splash::SplashMetrics;
use nativeview_style::TypedStyle;
use nativeview_tables::paint::GradientStop;
use nativeview_tables::tables::AriaRole;
use nativeview_view::{view, AriaProps, View};

use crate::cards::{
    everyday_card_style, savings_card_style, travel_card_style, travel_dual_circles,
    travel_globe_arcs, CovePalette, HandoffMode, ANGLE_EVERYDAY, ANGLE_SAVINGS, ANGLE_TRAVEL,
    CARD_ID_EVERYDAY, CARD_ID_SAVINGS, CARD_ID_TRAVEL, DEFAULT_MARK_SIZE,
};

/// Renders the Cove in-app splash phase (`!ready`).
///
/// When `metrics.has_icon_rect` is `true`, the 3-card fan box aligns directly over
/// `(icon_x, icon_y, icon_width, icon_height)` so the OS launch screen hands off cleanly into the
/// live reactive cards; otherwise it centers naturally in the viewport.
pub fn splash_screen(
    metrics: SplashMetrics,
    ready: LocalSignal<bool>,
    dark_mode: LocalSignal<bool>,
    handoff_mode: LocalSignal<HandoffMode>,
) -> impl View {
    let has_rect = metrics.has_icon_rect && metrics.icon_width > 0.0 && metrics.icon_height > 0.0;
    let mark_w = if has_rect { metrics.icon_width } else { DEFAULT_MARK_SIZE };
    let mark_h = if has_rect { metrics.icon_height } else { DEFAULT_MARK_SIZE };
    let scale = (mark_w / DEFAULT_MARK_SIZE).clamp(0.5, 2.5);

    let card_w = 78.0 * scale;
    let card_h = 48.0 * scale;
    let dot_size = (10.0 * scale).clamp(7.0, 16.0);

    let fan_box_style = if has_rect {
        TypedStyle::new()
            .position_absolute()
            .inset_left_px(metrics.icon_x)
            .inset_top_px(metrics.icon_y)
            .width_px(mark_w)
            .height_px(mark_h)
    } else {
        TypedStyle::new()
            .position_relative()
            .width_px(mark_w)
            .height_px(mark_h)
    };

    let fan_view = view! {
        Node(
            test_id: "cove-splash-fan",
            aria: AriaProps::new().role(AriaRole::Button).label("Open Cove wallet"),
            style: fan_box_style,
            on_press: move |_| ready.set(true),
        ) {
            // Back card: Everyday (pearl white, -14 deg)
            Node(
                test_id: "cove-splash-card-everyday",
                layout_id: CARD_ID_EVERYDAY,
                layout_spring: SpringSpec::snappy(),
                style: everyday_card_style(10.0)
                    .position_absolute()
                    .inset_left_px(13.0 * scale)
                    .inset_top_px(22.0 * scale)
                    .width_px(card_w)
                    .height_px(card_h)
                    .rotate(ANGLE_EVERYDAY)
                    .z_index(1),
            ) {}

            // Middle card: Savings (coral-peach, -3 deg)
            Node(
                test_id: "cove-splash-card-savings",
                layout_id: CARD_ID_SAVINGS,
                layout_spring: SpringSpec::snappy(),
                style: savings_card_style(10.0)
                    .position_absolute()
                    .inset_left_px(17.0 * scale)
                    .inset_top_px(32.0 * scale)
                    .width_px(card_w)
                    .height_px(card_h)
                    .rotate(ANGLE_SAVINGS)
                    .z_index(2),
            ) {}

            // Front card: Travel card (golden yellow, +8 deg)
            Node(
                test_id: "cove-splash-card-travel",
                layout_id: CARD_ID_TRAVEL,
                layout_spring: SpringSpec::snappy(),
                style: travel_card_style(10.0)
                    .position_absolute()
                    .inset_left_px(21.0 * scale)
                    .inset_top_px(44.0 * scale)
                    .width_px(card_w)
                    .height_px(card_h)
                    .rotate(ANGLE_TRAVEL)
                    .z_index(3),
            ) {
                {travel_globe_arcs(48.0 * scale, -8.0 * scale, -14.0 * scale)}
                Node(
                    style: TypedStyle::new()
                        .position_absolute()
                        .inset_right_px(7.0 * scale)
                        .inset_bottom_px(6.0 * scale),
                ) {
                    {travel_dual_circles(dot_size)}
                }
            }
        }
    };

    let wordmark_style = if has_rect {
        TypedStyle::col()
            .position_absolute()
            .inset_left_px(0.0)
            .inset_right_px(0.0)
            .inset_top_px(metrics.icon_y + mark_h + 20.0)
            .align(FlexAlign::Center)
            .gap(6.0)
    } else {
        TypedStyle::col()
            .align(FlexAlign::Center)
            .margin_top(20.0)
            .gap(6.0)
    };

    let root_justify = if has_rect {
        FlexJustify::FlexStart
    } else {
        FlexJustify::Center
    };

    view! {
        Node(
            test_id: "cove-splash-screen",
            style: move || {
                let pal = CovePalette::resolve(dark_mode.get());
                TypedStyle::col()
                    .position_relative()
                    .width_pct(100.0)
                    .height_pct(100.0)
                    .align(FlexAlign::Center)
                    .justify(root_justify)
                    .bg(pal.cobalt)
                    .linear_gradient(
                        180.0,
                        vec![
                            GradientStop::new(0.0, pal.cobalt),
                            GradientStop::new(1.0, pal.cobalt_deep),
                        ],
                    )
            },
        ) {
            // Centered card fan + wordmark block (slightly above optical center when unanchored)
            Node(
                style: if has_rect {
                    TypedStyle::new().position_relative().width_pct(100.0).height_pct(100.0)
                } else {
                    TypedStyle::col()
                        .align(FlexAlign::Center)
                        .margin_bottom(84.0)
                },
            ) {
                {fan_view}

                {Presence::show(PresenceMode::Sync, move || !ready.get(), move || view! {
                    Node(
                        test_id: "cove-splash-wordmark",
                        style: wordmark_style.clone(),
                        exiting: FadeOut::new().duration_ms(180),
                    ) {
                        Text(
                            "Cove",
                            style: TypedStyle::new()
                                .color(ColorRgba::rgb(255, 255, 255))
                                .font_size(34.0)
                                .font_weight(700)
                                .letter_spacing(-0.8),
                        )
                        Text(
                            "Personal & travel wallet",
                            style: TypedStyle::new()
                                .color(ColorRgba::rgba(255, 255, 255, 190))
                                .font_size(14.0)
                                .font_weight(500),
                        )
                    }
                })}
            }

            // Bottom interactive handoff button + live splash mode caption
            Node(
                style: TypedStyle::col()
                    .position_absolute()
                    .inset_left_px(24.0)
                    .inset_right_px(24.0)
                    .inset_bottom_px(48.0)
                    .align(FlexAlign::Center)
                    .gap(12.0),
            ) {
                Node(
                    test_id: "cove-enter-btn",
                    aria: AriaProps::new().role(AriaRole::Button).label("Enter Cove wallet"),
                    style: TypedStyle::row()
                        .align(FlexAlign::Center)
                        .justify(FlexJustify::Center)
                        .gap(8.0)
                        .padding_xy(24.0, 12.0)
                        .radius(999.0)
                        .bg(ColorRgba::rgba(255, 255, 255, 48))
                        .border(1.0, ColorRgba::rgba(255, 255, 255, 76)),
                    on_press: move |_| ready.set(true),
                ) {
                    Text(
                        "Tap to enter",
                        style: TypedStyle::new()
                            .color(ColorRgba::rgb(255, 255, 255))
                            .font_size(14.0)
                            .font_weight(600),
                    )
                    Text(
                        "→",
                        style: TypedStyle::new()
                            .color(ColorRgba::rgba(255, 255, 255, 220))
                            .font_size(14.0)
                            .font_weight(700),
                    )
                }

                Text(
                    move || {
                        let mode = handoff_mode.get().label();
                        if has_rect {
                            format!(
                                "Aligned to OS icon {:.0}x{:.0} · Handoff: {mode}",
                                metrics.icon_width, metrics.icon_height
                            )
                        } else {
                            format!("Manual splash hold · Handoff: {mode}")
                        }
                    },
                    style: TypedStyle::new()
                        .color(ColorRgba::rgba(255, 255, 255, 152))
                        .font_size(11.0)
                        .font_weight(500),
                )
            }
        }
    }
}
