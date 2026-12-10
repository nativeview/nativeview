//! Layout projection card of the Motion showcase:
//!
//! - a photo strip in a clipped horizontal scroll container whose tiles open a detail card through
//!   a shared element (`.layout_id_with(..)`, `ClipMorph`): the flight leaves the clipped strip in
//!   the top layer, the photo keeps its aspect ratio, and the corner badge (`PreserveAspect`) is
//!   never stretched; a toggle switches between `Morph` and `CrossFade`;
//! - a three-tab bar whose active pill is one shared element moving between tabs in place
//!   (`SharedLayer::InPlace`, so it stays underneath the labels); pressing tabs in quick
//!   succession retargets the flight and keeps its velocity;
//! - a chip row reordered with FLIP (`.layout()`).
//!
//! `LayoutGroup::provide` scopes the ids so other widgets using the same names never match.

use nativeview_abi::{ColorRgba, FlexAlign, FlexJustify};
use nativeview_motion::projection::{
    layout_id_modifier, LayoutAnimMode, LayoutGroup, SharedContentMode, SharedElementConfig, SharedLayer,
    SharedTransitionMode,
};
use nativeview_motion::NodeMotionExt;
use nativeview_reactive::LocalSignal;
use nativeview_style::TypedStyle;
use nativeview_tables::tables::{AriaRole, FlexWrap, ScrollAxes};
use nativeview_ui::{use_theme, Button, ButtonSize, ButtonVariant};
use nativeview_view::{component, view, AnyView, AriaProps, ForKeyed, KeyedRemount, ScrollProps, Show, View};

use crate::card_style;

/// Colors of the photo strip tiles.
pub const PHOTOS: [ColorRgba; 6] = [
    ColorRgba::rgb(37, 99, 235),
    ColorRgba::rgb(16, 185, 129),
    ColorRgba::rgb(234, 179, 8),
    ColorRgba::rgb(244, 63, 94),
    ColorRgba::rgb(168, 85, 247),
    ColorRgba::rgb(14, 165, 233),
];
/// Tab labels of the pill demo.
pub const TABS: [&str; 3] = ["Photos", "Albums", "Shared"];
/// Side of a photo strip tile, in logical px.
pub const TILE: f32 = 72.0;
const STRIP_WIDTH: f32 = 300.0;
const CHIPS: [&str; 4] = ["A", "B", "C", "D"];

fn photo_id(i: usize) -> String {
    format!("hero-photo-{i}")
}

fn photo_config(cross_fade: bool) -> SharedElementConfig {
    let transition = if cross_fade { SharedTransitionMode::CrossFade } else { SharedTransitionMode::Morph };
    SharedElementConfig::new().content(SharedContentMode::ClipMorph).transition(transition)
}

/// Corner badge that keeps its aspect ratio while the photo around it scales.
fn badge() -> impl View {
    view! {
        Node(
            style: TypedStyle::new()
                .position_absolute()
                .inset_top_px(6.0)
                .inset_right_px(6.0)
                .width_px(14.0)
                .height_px(14.0)
                .radius(7.0)
                .bg(ColorRgba::rgb(248, 250, 252)),
            layout_mode: LayoutAnimMode::PreserveAspect,
        ) {}
    }
}

fn photo_strip(selected: LocalSignal<Option<usize>>, cross_fade: bool) -> AnyView {
    let tiles: Vec<AnyView> = PHOTOS
        .into_iter()
        .enumerate()
        .map(|(i, color)| {
            AnyView::new(view! {
                Node(
                    test_id: format!("shared-tile-{i}"),
                    aria: AriaProps::new().role(AriaRole::Button).label(format!("Open photo {}", i + 1)),
                    style: TypedStyle::new()
                        .position_relative()
                        .flex_shrink(0.0)
                        .width_px(TILE)
                        .height_px(TILE)
                        .radius(10.0)
                        .bg(color),
                    with: layout_id_modifier(&photo_id(i), photo_config(cross_fade)),
                    on_press: move |_| selected.set(Some(i)),
                ) {
                    {badge()}
                }
            })
        })
        .collect();
    AnyView::new(view! {
        Node(
            test_id: "shared-strip",
            style: TypedStyle::row()
                .align(FlexAlign::Center)
                .gap(8.0)
                .width_px(STRIP_WIDTH)
                .height_px(TILE + 16.0)
                .padding_x(8.0)
                .radius(10.0)
                .overflow_clip()
                .bg(ColorRgba::rgb(15, 23, 42)),
            with: ScrollProps::new().axes(ScrollAxes::Horizontal),
        ) {
            {tiles}
        }
    })
}

fn detail(selected: LocalSignal<Option<usize>>, cross_fade: bool) -> AnyView {
    AnyView::new(view! {
        Node(
            test_id: "shared-detail-slot",
            style: TypedStyle::row().align(FlexAlign::Center).justify(FlexJustify::Center).width_px(320.0).height_px(150.0),
        ) {
            // Keyed on the selection: tapping another photo while one is open remounts the
            // detail with the new photo (and its `layout_id`), so it flies from that tile.
            {KeyedRemount::new(move || selected.get(), move |sel: &Option<usize>| match *sel {
                None => AnyView::new(view! {
                    Text("Tap a photo to open it", style: move || TypedStyle::new().color(use_theme().text.secondary).font_size(12.0))
                }),
                Some(i) => AnyView::new(view! {
                    Node(
                        test_id: "shared-detail",
                        aria: AriaProps::new().role(AriaRole::Button).label("Close photo"),
                        style: TypedStyle::col()
                            .position_relative()
                            .justify(FlexJustify::FlexEnd)
                            .width_px(300.0)
                            .height_px(140.0)
                            .padding(12.0)
                            .radius(16.0)
                            .bg(PHOTOS[i]),
                        with: layout_id_modifier(&photo_id(i), photo_config(cross_fade)),
                        on_press: move |_| selected.set(None),
                    ) {
                        {badge()}
                        Text(format!("Photo {}", i + 1), style: move || TypedStyle::new().color(use_theme().text.on_accent).font_size(14.0))
                    }
                }),
            })}
        }
    })
}

fn tab_bar(active: LocalSignal<usize>) -> Vec<AnyView> {
    TABS.into_iter()
        .enumerate()
        .map(|(i, text)| {
            AnyView::new(view! {
                Node(
                    test_id: format!("shared-tab-{i}"),
                    aria: AriaProps::new().role(AriaRole::Tab).label(text),
                    style: TypedStyle::row()
                        .position_relative()
                        .align(FlexAlign::Center)
                        .justify(FlexJustify::Center)
                        .width_px(92.0)
                        .height_px(32.0),
                    on_press: move |_| active.set(i),
                ) {
                    {Show::new(move || active.get() == i, || view! {
                        Node(
                            test_id: "shared-tab-pill",
                            style: TypedStyle::new()
                                .position_absolute()
                                .inset_top_px(0.0)
                                .inset_left_px(0.0)
                                .width_px(92.0)
                                .height_px(32.0)
                                .radius(16.0)
                                .bg(ColorRgba::rgb(37, 99, 235)),
                            // In place: the pill stays underneath the labels while it moves.
                            with: layout_id_modifier("tab-pill", SharedElementConfig::new().layer(SharedLayer::InPlace)),
                        ) {}
                    })}
                    // Stacked above the pill, also when the pill flies past this tab from a later one.
                    Text(text, style: move || TypedStyle::new().position_relative().z_index(1).color(use_theme().text.primary).font_size(12.0))
                }
            })
        })
        .collect()
}

/// Shared element, tab pill, and FLIP reorder card.
#[component]
pub fn SharedElementsCard() -> impl View {
    LayoutGroup::provide("motion-showcase-shared");
    let selected = LocalSignal::new(None::<usize>);
    let cross_fade = LocalSignal::new(false);
    let tab = LocalSignal::new(0usize);
    let order = LocalSignal::new(vec![0usize, 1, 2, 3]);
    let tabs = tab_bar(tab);

    view! {
        Node(test_id: "shared-card", style: move || card_style().gap(10.0)) {
            {KeyedRemount::new(move || cross_fade.get(), move |&fade| view! {
                Node(style: TypedStyle::row().align(FlexAlign::Center).gap(16.0)) {
                    {photo_strip(selected, fade)}
                    {detail(selected, fade)}
                }
            })}
            Node(style: TypedStyle::row().align(FlexAlign::Center).flex_wrap(FlexWrap::Wrap).gap(16.0)) {
                Node(
                    test_id: "shared-tabs",
                    style: move || TypedStyle::row().padding(4.0).radius(20.0).bg(use_theme().surface.base),
                ) {
                    {tabs}
                }
                Node(test_id: "shared-reorder", style: TypedStyle::row().align(FlexAlign::Center).gap(8.0)) {
                    {ForKeyed::new(move || order.get(), |i: usize| view! {
                        Node(
                            test_id: format!("shared-chip-{i}"),
                            style: TypedStyle::row()
                                .align(FlexAlign::Center)
                                .justify(FlexJustify::Center)
                                .width_px(36.0 + 12.0 * i as f32)
                                .height_px(32.0)
                                .radius(8.0)
                                .bg(PHOTOS[i]),
                            layout_mode: LayoutAnimMode::Bounds,
                        ) {
                            Text(CHIPS[i], style: move || TypedStyle::new().color(use_theme().text.on_accent).font_size(12.0))
                        }
                    })}
                }
            }
            Node(style: TypedStyle::row().align(FlexAlign::Center).gap(6.0)) {
                Button(
                    test_id: "shared-crossfade",
                    size: ButtonSize::Sm,
                    variant: ButtonVariant::Secondary,
                    on_press: move |()| cross_fade.set(!cross_fade.peek()),
                ) {
                    Text(move || if cross_fade.get() { "Mode: CrossFade" } else { "Mode: Morph" })
                }
                Button(
                    test_id: "shared-shuffle",
                    size: ButtonSize::Sm,
                    variant: ButtonVariant::Secondary,
                    on_press: move |()| order.with_mut(|v| v.rotate_right(1)),
                ) {
                    Text("Reorder chips")
                }
            }
        }
    }
}
