//! Stacked 3-card Cove wallet deck sharing `.layout_id(...)` with the splash fan so each card
//! flies and un-tilts from its splash angle (`-14°`, `-3°`, `+8°`) into the home stack.

use nativeview_abi::{ColorRgba, FlexAlign, FlexJustify};
use nativeview_motion::{
    MotionPose, NodeMotionExt, SpringSpec, TransitionProperty, TransitionSpec,
};
use nativeview_reactive::LocalSignal;
use nativeview_style::TypedStyle;
use nativeview_tables::tables::AriaRole;
use nativeview_tables::transform::Transform2D;
use nativeview_view::{view, AriaProps, View};

use crate::cards::{
    everyday_card_style, savings_card_style, travel_card_style, travel_dual_circles,
    travel_globe_arcs, WalletCard, ANGLE_EVERYDAY, ANGLE_SAVINGS, ANGLE_TRAVEL, CARD_ID_EVERYDAY,
    CARD_ID_SAVINGS, CARD_ID_TRAVEL,
};

/// Renders the stacked 3-card wallet deck on the home screen.
pub fn stacked_wallet_deck(selected_card: LocalSignal<WalletCard>) -> impl View {
    view! {
        Node(
            test_id: "cove-wallet-stack",
            style: TypedStyle::new()
                .position_relative()
                .width_pct(100.0)
                .height_px(244.0),
        ) {
            // Card 1: Everyday (pearl white)
            Node(
                test_id: "cove-card-everyday",
                aria: AriaProps::new().role(AriaRole::Button).label("Everyday card, balance $2,340.18"),
                layout_id: CARD_ID_EVERYDAY,
                layout_spring: SpringSpec::snappy(),
                starting_pose: MotionPose::new().transform(Transform2D::rotate(ANGLE_EVERYDAY)),
                transition: TransitionSpec::spring(TransitionProperty::Transform, SpringSpec::snappy()),
                style: move || {
                    let lift = if selected_card.get() == WalletCard::Everyday { -5.0 } else { 0.0 };
                    everyday_card_style(18.0)
                        .position_absolute()
                        .inset_left_px(0.0)
                        .inset_right_px(0.0)
                        .inset_top_px(0.0)
                        .height_px(112.0)
                        .padding_xy(16.0, 12.0)
                        .translate_y(lift)
                        .z_index(1)
                },
                on_press: move |_| selected_card.set(WalletCard::Everyday),
            ) {
                Node(
                    style: TypedStyle::row()
                        .width_pct(100.0)
                        .align(FlexAlign::Center)
                        .justify(FlexJustify::SpaceBetween),
                ) {
                    Node(style: TypedStyle::row().align(FlexAlign::Center).gap(8.0)) {
                        Text(
                            "Everyday",
                            style: TypedStyle::new()
                                .color(ColorRgba::rgb(15, 23, 42))
                                .font_size(14.0)
                                .font_weight(700),
                        )
                        Text(
                            "•• 4821",
                            style: TypedStyle::new()
                                .color(ColorRgba::rgb(100, 116, 139))
                                .font_size(12.0)
                                .font_weight(600),
                        )
                    }
                    Text(
                        "$2,340.18",
                        style: TypedStyle::new()
                            .color(ColorRgba::rgb(15, 23, 42))
                            .font_size(15.0)
                            .font_weight(700),
                    )
                }
            }

            // Card 2: Savings (warm coral-peach)
            Node(
                test_id: "cove-card-savings",
                aria: AriaProps::new().role(AriaRole::Button).label("Savings card, Japan trip, balance $12,906.00"),
                layout_id: CARD_ID_SAVINGS,
                layout_spring: SpringSpec::snappy(),
                starting_pose: MotionPose::new().transform(Transform2D::rotate(ANGLE_SAVINGS)),
                transition: TransitionSpec::spring(TransitionProperty::Transform, SpringSpec::snappy()),
                style: move || {
                    let lift = if selected_card.get() == WalletCard::Savings { -5.0 } else { 0.0 };
                    savings_card_style(18.0)
                        .position_absolute()
                        .inset_left_px(0.0)
                        .inset_right_px(0.0)
                        .inset_top_px(46.0)
                        .height_px(116.0)
                        .padding_xy(16.0, 12.0)
                        .translate_y(lift)
                        .z_index(2)
                },
                on_press: move |_| selected_card.set(WalletCard::Savings),
            ) {
                Node(
                    style: TypedStyle::row()
                        .width_pct(100.0)
                        .align(FlexAlign::Center)
                        .justify(FlexJustify::SpaceBetween),
                ) {
                    Node(style: TypedStyle::row().align(FlexAlign::Center).gap(8.0)) {
                        Text(
                            "Savings",
                            style: TypedStyle::new()
                                .color(ColorRgba::rgb(42, 18, 10))
                                .font_size(14.0)
                                .font_weight(700),
                        )
                        Text(
                            "Japan trip",
                            style: TypedStyle::new()
                                .color(ColorRgba::rgb(124, 58, 35))
                                .font_size(12.0)
                                .font_weight(600),
                        )
                    }
                    Text(
                        "$12,906.00",
                        style: TypedStyle::new()
                            .color(ColorRgba::rgb(42, 18, 10))
                            .font_size(15.0)
                            .font_weight(700),
                    )
                }
            }

            // Card 3: Travel card (golden yellow, front hero card)
            Node(
                test_id: "cove-card-travel",
                aria: AriaProps::new().role(AriaRole::Button).label("Travel card EUR, balance €410.25"),
                layout_id: CARD_ID_TRAVEL,
                layout_spring: SpringSpec::snappy(),
                starting_pose: MotionPose::new().transform(Transform2D::rotate(ANGLE_TRAVEL)),
                transition: TransitionSpec::spring(TransitionProperty::Transform, SpringSpec::snappy()),
                style: move || {
                    let lift = if selected_card.get() == WalletCard::Travel { -3.0 } else { 0.0 };
                    travel_card_style(20.0)
                        .position_absolute()
                        .inset_left_px(0.0)
                        .inset_right_px(0.0)
                        .inset_top_px(92.0)
                        .height_px(152.0)
                        .justify(FlexJustify::SpaceBetween)
                        .padding_xy(18.0, 14.0)
                        .translate_y(lift)
                        .z_index(3)
                },
                on_press: move |_| selected_card.set(WalletCard::Travel),
            ) {
                {travel_globe_arcs(124.0, -30.0, -24.0)}

                // Top row: label + EUR chip + masked pan
                Node(
                    style: TypedStyle::row()
                        .position_relative()
                        .z_index(1)
                        .width_pct(100.0)
                        .align(FlexAlign::Center)
                        .justify(FlexJustify::SpaceBetween),
                ) {
                    Node(style: TypedStyle::row().align(FlexAlign::Center).gap(8.0)) {
                        Text(
                            "Travel card",
                            style: TypedStyle::new()
                                .color(ColorRgba::rgb(24, 24, 27))
                                .font_size(14.0)
                                .font_weight(700),
                        )
                        Node(
                            style: TypedStyle::row()
                                .align(FlexAlign::Center)
                                .justify(FlexJustify::Center)
                                .padding_xy(7.0, 2.0)
                                .radius(999.0)
                                .bg(ColorRgba::rgba(24, 24, 27, 26)),
                        ) {
                            Text(
                                "EUR",
                                style: TypedStyle::new()
                                    .color(ColorRgba::rgb(24, 24, 27))
                                    .font_size(10.0)
                                    .font_weight(700),
                            )
                        }
                    }
                    Text(
                        "•• 7710",
                        style: TypedStyle::new()
                            .color(ColorRgba::rgb(87, 74, 18))
                            .font_size(12.0)
                            .font_weight(600),
                    )
                }

                // Middle balance block
                Node(style: TypedStyle::col().position_relative().z_index(1).gap(2.0)) {
                    Text(
                        "€410.25",
                        style: TypedStyle::new()
                            .color(ColorRgba::rgb(24, 24, 27))
                            .font_size(28.0)
                            .font_weight(700)
                            .letter_spacing(-0.6),
                    )
                    Text(
                        "Available · no fees abroad",
                        style: TypedStyle::new()
                            .color(ColorRgba::rgb(87, 74, 18))
                            .font_size(12.0)
                            .font_weight(500),
                    )
                }

                // Bottom holder + dual circles mark
                Node(
                    style: TypedStyle::row()
                        .position_relative()
                        .z_index(1)
                        .width_pct(100.0)
                        .align(FlexAlign::Center)
                        .justify(FlexJustify::SpaceBetween),
                ) {
                    Text(
                        "Sam Rivera · 08/29",
                        style: TypedStyle::new()
                            .color(ColorRgba::rgb(63, 52, 11))
                            .font_size(12.0)
                            .font_weight(600),
                    )
                    Node(style: TypedStyle::row().align(FlexAlign::Center)) {
                        {travel_dual_circles(16.0)}
                    }
                }
            }
        }
    }
}
