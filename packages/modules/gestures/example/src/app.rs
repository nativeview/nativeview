//! Root `view!` of the Gesture Lab: a header, the four panels in a wrapping grid inside the
//! page's scroll view, and the left-edge swipe strip above it.

use nativeview_abi::{FlexAlign, FlexJustify};
use nativeview_reactive::LocalSignal;
use nativeview_style::TypedStyle;
use nativeview_tables::tables::{FlexWrap, OverscrollBehavior, ScrollAxes};
use nativeview_ui::{AppBrand, Badge, BadgeVariant, ThemeConfig, ThemeProvider, use_theme};
use nativeview_view::{ScrollProps, View, component, use_safe_area_insets, view};

use crate::panels::chrome::caption_style;
use crate::panels::lab::{EDGE_STRIP_DP, edge_strip, lab_panel};
use crate::panels::reorder::reorder_panel;
use crate::panels::swipe::swipe_panel;
use crate::panels::transform::transform_panel;
use crate::state::{EdgeState, GestureLog};

/// The Gesture Lab. Follows the OS light / dark appearance.
#[component]
pub fn GestureShowcaseApp() -> impl View {
    let log = LocalSignal::new(GestureLog::default());
    let edge = LocalSignal::new(EdgeState::default());

    view! {
        ThemeProvider(config: ThemeConfig::new(AppBrand::Default)) {
            Node(
                test_id: "gestures-showcase-root",
                style: move || {
                    let t = use_theme();
                    TypedStyle::col()
                        .position_relative()
                        .width_pct(100.0)
                        .height_pct(100.0)
                        .bg(t.surface.canvas)
                },
            ) {
                Node(
                    test_id: "gestures-showcase-scroll",
                    with: ScrollProps::new()
                        .axes(ScrollAxes::Vertical)
                        .overscroll_behavior_y(OverscrollBehavior::Contain),
                    // Content stays inside the safe area (status bar, notch, home indicator,
                    // landscape cutouts); the page still scrolls under them.
                    style: move || {
                        let insets = use_safe_area_insets();
                        TypedStyle::col()
                            .width_pct(100.0)
                            .height_pct(100.0)
                            .padding_top(20.0 + insets.top)
                            .padding_right(EDGE_STRIP_DP + 8.0 + insets.right)
                            .padding_bottom(20.0 + insets.bottom)
                            .padding_left(EDGE_STRIP_DP + 8.0 + insets.left)
                            .gap(16.0)
                    },
                ) {
                    Node(
                        style: TypedStyle::row()
                            .width_pct(100.0)
                            .flex_shrink(0.0)
                            .align(FlexAlign::Center)
                            .justify(FlexJustify::SpaceBetween)
                            .flex_wrap(FlexWrap::Wrap)
                            .gap(8.0),
                    ) {
                        Node(style: TypedStyle::col().flex_shrink(1.0).min_width_px(0.0).gap(4.0)) {
                            Text("Gesture Lab", style: move || TypedStyle::new().font_size(22.0).font_weight(700).color(use_theme().text.primary))
                            Text(
                                "nativeview-gestures: composed recognizers running on this host's pointer, touch and trackpad input.",
                                style: caption_style,
                            )
                        }
                        Badge(
                            test_id: "gestures-event-count",
                            variant: BadgeVariant::Accent,
                            label: move || format!("{} gesture events", log.with(|l| l.total)),
                        )
                    }
                    Node(
                        style: TypedStyle::row()
                            .width_pct(100.0)
                            .flex_shrink(0.0)
                            .flex_wrap(FlexWrap::Wrap)
                            .align(FlexAlign::FlexStart)
                            .gap(16.0),
                    ) {
                        {transform_panel(log)}
                        {swipe_panel(log)}
                        {reorder_panel(log)}
                        {lab_panel(log, edge)}
                    }
                }
                {edge_strip(edge, log)}
            }
        }
    }
}
