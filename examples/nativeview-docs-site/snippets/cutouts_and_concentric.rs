#![allow(dead_code)]

//! Compiled source for the cutout, concentric-radii, and dashed-border code blocks
//! on `docs/content/guides/shapes.mdx`.

use nativeview_abi::{ColorRgba, FlexAlign, FlexJustify};
use nativeview_reactive::LocalSignal;
use nativeview_style::{BorderStyle, BoxShape, DashPattern, DimCoord, MaskImage, TypedStyle};
use nativeview_ui::{
    Avatar, AvatarGroup, AvatarItem, AvatarRing, BadgeAnchor, BadgeAnchorPlacement, Icon, IconSize,
    IconSource, IconTile, IconTileTone, IndicatorBadge, IndicatorTone, Radius, use_theme,
};
use nativeview_view::{IntoAnyView, Node, Text, View, component, use_display_corner_radii};

// region: cutout_mask_direct
#[component]
pub fn CutoutPreviewCard() -> impl View {
    let corner_hole = BoxShape::circle(DimCoord::new(1.0, -8.0), DimCoord::new(0.0, 8.0), 10.0);

    Node::new()
        .style(move || {
            let theme = use_theme();
            TypedStyle::col()
                .width_px(220.0)
                .padding(16.0)
                .radius(20.0)
                .squircle()
                .bg(theme.status.accent.solid)
                .mask_image(MaskImage::cutout_one(corner_hole.clone()))
        })
        .child(Text("Brand refresh review").style(TypedStyle::new().color(ColorRgba::WHITE)))
}
// endregion: cutout_mask_direct

// region: cutout_avatar_group
#[component]
pub fn LiveRoomParticipants() -> impl View {
    let joined = LocalSignal::new(false);

    AvatarGroup::builder()
        .items(vec![
            AvatarItem::new("Theo").bg(ColorRgba::rgb(0xFF, 0xDF, 0xA8)),
            AvatarItem::new("Ines").bg(ColorRgba::rgb(0xFF, 0xD6, 0xE7)),
            AvatarItem::new("Kai").bg(ColorRgba::rgb(0xC9, 0xEC, 0xFF)),
        ])
        .max(4)
        .extra_count(move || if joined.get() { 2 } else { 1 })
        .size(40.0)
        .overlap_ratio(0.26)
        .cutout_gap(2.5)
        .overflow_bg(ColorRgba::rgb(0x14, 0x14, 0x16))
        .overflow_color(ColorRgba::WHITE)
        .build()
}
// endregion: cutout_avatar_group

// region: badge_anchor_cutout
#[component]
pub fn NotificationBell() -> impl View {
    let unread = LocalSignal::new(true);
    let bell_icon = IconSource::from_stroked_paths(
        24.0,
        24.0,
        1.8,
        &[
            "M18 8a6 6 0 0 0-12 0c0 7-3 9-3 9h18s-3-2-3-9",
            "M13.73 21a2 2 0 0 1-3.46 0",
        ],
    );

    let anchor = Icon::builder()
        .icon(bell_icon)
        .size(IconSize::Px(20.0))
        .tint(move || Some(use_theme().text.primary))
        .build();

    let dot = IndicatorBadge::builder()
        .tone(IndicatorTone::Accent)
        .size(9.0)
        .build();

    Node::new()
        .on_press(move |_| unread.set(!unread.peek()))
        .child(
            BadgeAnchor::builder()
                .anchor(anchor.into_any_view())
                .badge(dot.into_any_view())
                .placement(BadgeAnchorPlacement::TopEnd)
                .offset((-2.5, 3.8))
                .badge_size(9.0)
                .cutout_gap(2.1)
                .visible(move || unread.get())
                .build(),
        )
}
// endregion: badge_anchor_cutout

// region: dashed_ring_even
#[component]
pub fn InvitePresencePair() -> impl View {
    let invite_circle = Node::new()
        .style(move || {
            let theme = use_theme();
            TypedStyle::row()
                .width_px(64.0)
                .height_px(64.0)
                .radius(32.0)
                .padding(3.0)
                .align_items(FlexAlign::Center)
                .justify_content(FlexJustify::Center)
                .border(1.75, theme.border.strong)
                .border_style(BorderStyle::Dashed)
                .border_dash(DashPattern::rounded_even(6.0, 5.5))
        })
        .child(Text("Invite"));

    let teammate = Avatar::builder()
        .name("Ines")
        .size(55.0)
        .ring(AvatarRing::dashed())
        .build();

    Node::new()
        .style(TypedStyle::row().align_items(FlexAlign::Center).gap(14.0))
        .children((invite_circle, teammate))
}
// endregion: dashed_ring_even

// region: concentric_nested_radii
#[component]
pub fn FloatingTabDock() -> impl View {
    Node::new()
        .style(move || {
            let theme = use_theme();
            let screen = use_display_corner_radii();
            let outer_r = if screen.bottom_left > 0.0 {
                Radius::inner_min(screen.bottom_left, 14.0, 32.0)
            } else {
                34.0
            };

            TypedStyle::row()
                .align_items(FlexAlign::Center)
                .gap(4.0)
                .padding(6.0)
                .radius(outer_r)
                .squircle()
                .bg(theme.surface.raised)
                .border(1.0, theme.border.default)
        })
        .children((
            Node::new()
                .style(move || {
                    let theme = use_theme();
                    let floor = Radius::inner(theme.radius.xl, 6.0);
                    TypedStyle::row()
                        .padding_xy(20.0, 8.0)
                        .rounded_concentric_min(floor)
                        .squircle()
                        .bg(theme.surface.subtle)
                })
                .child(Text("Home")),
            Node::new()
                .style(
                    TypedStyle::row()
                        .padding_xy(20.0, 8.0)
                        .rounded_concentric()
                        .squircle(),
                )
                .child(Text("Inbox")),
        ))
}
// endregion: concentric_nested_radii

// region: icon_tile_squircle
#[component]
pub fn TopicIconRow() -> impl View {
    let globe = IconSource::from_stroked_paths(
        24.0,
        24.0,
        1.75,
        &[
            "M12 3a9 9 0 1 0 0 18 9 9 0 0 0 0-18Z",
            "M3.5 12h17",
            "M12 3a13 13 0 0 1 0 18",
            "M12 3a13 13 0 0 0 0 18",
        ],
    );
    let lock = IconSource::from_stroked_paths(
        24.0,
        24.0,
        1.75,
        &[
            "M5 11h14a2 2 0 0 1 2 2v6a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2v-6a2 2 0 0 1 2-2Z",
            "M8 11V7a4 4 0 0 1 8 0v4",
        ],
    );

    Node::new()
        .style(TypedStyle::row().align_items(FlexAlign::Center).gap(12.0))
        .children((
            IconTile::builder()
                .icon(globe)
                .tone(IconTileTone::Purple)
                .size(48.0)
                .label("Website topic")
                .build(),
            IconTile::builder()
                .icon(lock)
                .tone(IconTileTone::Green)
                .size(48.0)
                .label("Private topic")
                .build(),
        ))
}
// endregion: icon_tile_squircle
