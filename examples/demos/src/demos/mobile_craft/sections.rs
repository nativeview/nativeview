//! Visual sections of the mobile-craft screen: top bar with stroke-cutout bell, horizontal
//! presence strip, electric-blue curved-ripple live hero card, and topics/inbox elevated card.

use std::rc::Rc;

use nativeview_abi::{ColorRgba, FlexAlign, FlexJustify, InteractionEvent};
use nativeview_haptics::{NodeHapticExt, PressHaptic};
use nativeview_motion::value::{use_animated_signal, with_spring};
use nativeview_physics::SpringSpec;
use nativeview_reactive::LocalSignal;
use nativeview_shader::NodeShaderExt;
use nativeview_style::{BorderStyle, DashPattern, TypedStyle};
use nativeview_tables::StylePatchExt;
use nativeview_tables::paint::GradientStop;
use nativeview_tables::tables::{
    AriaRole, AriaTriState, BoxShadow, CursorKind, FlexWrap, Interaction, Overflow,
    OverscrollBehavior, PointerEvents, Scrollbars, TextOverflow, UserSelect, WhiteSpace,
};
use nativeview_ui::parts::{ReducedMotion, Rgba, is_activation_key, use_trait};
use nativeview_ui::{
    Avatar, AvatarGroup, AvatarItem, AvatarRing, BadgeAnchor, BadgeAnchorPlacement, Icon, IconSize,
    IconSource, IconTile, IndicatorBadge, IndicatorTone, InputKind, NativeTextInput, Theme,
    use_theme,
};
use nativeview_view::{
    AnyView, AriaProps, IntoAnyView, Node, Show, Text, table_fn, use_node_rect, use_node_ref,
};

use super::shaders::{RIPPLE_POINTER_DEFAULT, RippleCardParams};
use super::{
    INBOX_ITEMS, MobileCraftState, NavTab, PEOPLE, TOPICS, buzzing_headline, icons, palette,
    portrait_view, topic_matches,
};

pub(crate) const ELECTRIC_BLUE: ColorRgba = ColorRgba::rgb(0x2F, 0x7D, 0xF6);
const LIVE_MINT: ColorRgba = ColorRgba::rgb(0x3C, 0xF2, 0x8E);
const ONLINE_GREEN: ColorRgba = ColorRgba::rgb(0x00, 0xC8, 0x53);
const OVERFLOW_INK_BG: ColorRgba = ColorRgba::rgb(0x14, 0x14, 0x16);

#[inline]
pub(crate) fn focusable() -> impl nativeview_view::Modifier {
    table_fn(|tx, id| {
        tx.edit::<Interaction>(id).focusable(true).tab_index(Some(0));
    })
}

#[inline]
pub(crate) fn on_activate<F: Fn() + 'static>(node: Node, action: F) -> Node {
    let act: Rc<dyn Fn()> = Rc::new(action);
    let key_act = Rc::clone(&act);
    node.on_press(move |_| act())
        .on_key(InteractionEvent::KeyDown, move |cx| {
            if is_activation_key(cx.event()) {
                cx.prevent_default();
                cx.stop_propagation();
                key_act();
            }
        })
}

#[inline]
pub(crate) fn with_focus_ring(st: TypedStyle) -> TypedStyle {
    st.on_focus_visible_with(|f| f.outline_width(2.0).outline_color(ELECTRIC_BLUE).outline_offset(2.0))
}

#[inline]
pub(crate) fn scaled_font(theme: &Theme, base_px: f32) -> f32 {
    base_px * theme.text_scale.clamp(0.85, 2.0)
}
#[inline]
fn invited_ink(theme: &Theme) -> ColorRgba { if theme.is_dark() { ColorRgba::rgb(0x4A, 0xDE, 0x80) } else { ColorRgba::rgb(0x0E, 0x7A, 0x3A) } }
#[inline]
fn inline_text_btn() -> TypedStyle { with_focus_ring(TypedStyle::new().padding_xy(8.0, 4.0).radius(999.0).cursor(CursorKind::Pointer)) }
#[inline]
fn hairline_divider() -> Node { Node::new().style(move || TypedStyle::new().width_pct(100.0).height_px(1.0).bg(palette(&use_theme()).divider)) }

fn accent_chip_style(theme: &Theme, pad_x: f32, pad_y: f32) -> TypedStyle {
    with_focus_ring(TypedStyle::row().align_items(FlexAlign::Center).gap(6.0).padding_xy(pad_x, pad_y).radius(999.0)
        .bg(if theme.is_dark() { ColorRgba::rgba(0x3B, 0x8B, 0xF6, 44) } else { ColorRgba::rgb(0xE8, 0xF1, 0xFF) })
        .border(1.0, ELECTRIC_BLUE.with_alpha(if theme.is_high_contrast() { 180 } else { 64 }))
        .cursor(CursorKind::Pointer).user_select(UserSelect::None))
}

fn accent_link_text(size: f32) -> TypedStyle {
    let t = use_theme();
    TypedStyle::new().font_size(scaled_font(&t, size)).font_weight(600).white_space(WhiteSpace::NoWrap).color(palette(&t).accent_ink)
}

fn hero_pill_btn(bg: ColorRgba, border: ColorRgba, pad_x: f32) -> TypedStyle {
    with_focus_ring(TypedStyle::row().align_items(FlexAlign::Center).gap(6.0).padding_xy(pad_x, 6.0).radius(999.0)
        .bg(bg).border(1.0, border).cursor(CursorKind::Pointer).user_select(UserSelect::None).on_active_with(|a| a.scale(0.95)))
}

fn circle_icon_btn_style(theme: &Theme, active: bool) -> TypedStyle {
    let (dark, hc, dim) = (theme.is_dark(), theme.is_high_contrast(), theme.scaled_control_px(44.0));
    let bg = if active {
        if dark { ColorRgba::rgba(0x3B, 0x8B, 0xF6, 46) } else { ColorRgba::rgb(0xEB, 0xF3, 0xFF) }
    } else if dark { ColorRgba::rgb(0x1B, 0x1E, 0x26) } else { ColorRgba::WHITE };
    let border = if active { ELECTRIC_BLUE.with_alpha(if hc { 180 } else { 96 }) }
        else if dark { ColorRgba::rgba(0xFF, 0xFF, 0xFF, if hc { 96 } else { 22 }) }
        else { ColorRgba::rgba(0x0F, 0x17, 0x2A, if hc { 92 } else { 16 }) };
    let shadow = BoxShadow::new(0.0, 2.0, 10.0, if dark { Rgba::new(0, 0, 0, 90) } else { Rgba::new(15, 23, 42, 16) });
    with_focus_ring(
        TypedStyle::row().width_px(dim).height_px(dim).radius(dim * 0.5)
            .align_items(FlexAlign::Center).justify_content(FlexJustify::Center)
            .bg(bg).border(1.0, border).box_shadows([shadow])
            .cursor(CursorKind::Pointer).user_select(UserSelect::None).on_active_with(|a| a.scale(0.94)),
    )
}

/// Top action row: active filter pill on inline-start, circular Search and stroke-cutout Bell
/// buttons on inline-end.
pub(crate) fn top_bar(state: MobileCraftState) -> AnyView {
    let filter_slot = Node::new()
        .style(TypedStyle::row().align_items(FlexAlign::Center))
        .child(Show::new(move || state.focused_person.get().is_some(), move || {
            on_activate(
                Node::new()
                    .test_id("mobile-craft-filter-chip")
                    .aria(AriaProps::new().role(AriaRole::Button).label("Clear person filter"))
                    .with(focusable()).haptic(PressHaptic::Selection)
                    .style(move || accent_chip_style(&use_theme(), 11.0, 6.0)),
                move || state.focused_person.set(None),
            )
            .child(Text(move || state.focused_person.get().and_then(|i| PEOPLE.get(i)).map(|p| format!("Showing {}  ×", p.name)).unwrap_or_default())
                .style(move || accent_link_text(12.5)))
        }));

    let search_btn = on_activate(
        Node::new()
            .test_id("mobile-craft-search-btn")
            .aria(AriaProps::new().role(AriaRole::Button).label("Search topics").expanded(move || AriaTriState::from(state.search_open.get())))
            .with(focusable()).haptic(PressHaptic::Selection)
            .style(move || circle_icon_btn_style(&use_theme(), state.search_open.get())),
        move || state.toggle_search(),
    )
    .child(Icon::builder().icon(IconSource::from(icons::search())).size(IconSize::Px(20.0)).tint(move || Some(palette(&use_theme()).ink)).build());

    let bell_glyph = Icon::builder().icon(IconSource::from(icons::bell())).size(IconSize::Px(20.5))
        .tint(move || Some(palette(&use_theme()).ink)).build();
    let bell_anchor = BadgeAnchor::builder()
        .anchor(bell_glyph.into_any_view())
        .badge(IndicatorBadge::builder().tone(IndicatorTone::Custom(ELECTRIC_BLUE))
            .size(move || use_theme().scaled_control_px(9.2)).build().into_any_view())
        .placement(BadgeAnchorPlacement::TopEnd)
        .offset(move || { let t = use_theme(); (t.scaled_control_px(-2.5), t.scaled_control_px(3.8)) })
        .badge_size(move || use_theme().scaled_control_px(9.2))
        .cutout_gap(move || Some(use_theme().scaled_control_px(2.1)))
        .visible(move || state.unread_notifications.get() > 0).build();

    let bell_btn = on_activate(
        Node::new()
            .test_id("mobile-craft-bell-btn")
            .aria(AriaProps::new().role(AriaRole::Button)
                .expanded(move || AriaTriState::from(state.notif_banner_open.get()))
                .label(move || {
                    let n = state.unread_notifications.get();
                    if n == 0 { "Notifications, all read".to_owned() } else { format!("Notifications, {n} unread") }
                }))
            .with(focusable()).haptic(PressHaptic::Selection)
            .style(move || circle_icon_btn_style(&use_theme(), state.notif_banner_open.get())),
        move || state.toggle_notifications(),
    )
    .child(bell_anchor);

    Node::new()
        .style(TypedStyle::row().width_pct(100.0).flex_shrink(0.0).align_items(FlexAlign::Center).justify_content(FlexJustify::SpaceBetween).padding_x(20.0).padding_top(6.0))
        .children((filter_slot, Node::new().style(TypedStyle::row().align_items(FlexAlign::Center).gap(10.0)).children((search_btn, bell_btn))))
        .into_any_view()
}

/// Optional collapsible search input and notification status strip directly below the top bar.
pub(crate) fn interactive_bars(state: MobileCraftState) -> AnyView {
    let search_bar = Show::new(move || state.search_open.get(), move || {
        Node::new()
            .test_id("mobile-craft-search-bar")
            .style(move || {
                let t = use_theme();
                let p = palette(&t);
                TypedStyle::row().width_pct(100.0).align_items(FlexAlign::Center).gap(8.0)
                    .min_height_px(t.scaled_control_px(44.0)).padding_xy(14.0, 6.0).margin_top(10.0)
                    .radius(16.0).squircle().bg(p.card).border(1.0, p.card_border).overflow_clip()
            })
            .children((
                Icon::builder().icon(IconSource::from(icons::search())).size(IconSize::Px(16.0)).tint(move || Some(palette(&use_theme()).muted)).build(),
                Node::new().style(TypedStyle::row().flex_1().min_width_px(0.0)).child(
                    NativeTextInput::new()
                        .accessibility_label("Filter topics").input_kind(InputKind::Search).placeholder("Filter topics or people...")
                        .value(move || state.search_query.get()).value_gen(move || state.search_gen.get())
                        .on_change(move |next: String| state.search_query.set(next))
                        .on_key_down(Rc::new(move |cx| { if cx.event().key() == "Escape" { cx.prevent_default(); state.close_search(); } }))
                        .nv_style(move || { let t = use_theme(); Some(TypedStyle::new().width_pct(100.0).bg(ColorRgba::TRANSPARENT).border(0.0, ColorRgba::TRANSPARENT).color(palette(&t).ink).font_size(scaled_font(&t, 14.5)).padding(0.0).ring_none()) }),
                ),
                on_activate(
                    Node::new().aria(AriaProps::new().role(AriaRole::Button).label("Close search"))
                        .with(focusable()).haptic(PressHaptic::Selection).style(inline_text_btn()),
                    move || state.close_search(),
                )
                .child(Text("Done").style(move || accent_link_text(13.0))),
            ))
    });

    let notif_strip = Show::new(move || state.notif_banner_open.get(), move || {
        Node::new()
            .test_id("mobile-craft-notif-strip")
            .style(move || {
                let p = palette(&use_theme());
                TypedStyle::row().width_pct(100.0).align_items(FlexAlign::Center).justify_content(FlexJustify::SpaceBetween)
                    .gap(8.0).padding_xy(14.0, 10.0).margin_top(10.0).radius(16.0).squircle().bg(p.card).border(1.0, p.card_border).overflow_clip()
            })
            .children((
                Text(move || match state.unread_notifications.get() {
                    0 => "All caught up — bell stroke restored".to_owned(),
                    n => format!("{n} unread mentions in #halden-website"),
                }).style(move || { let t = use_theme(); TypedStyle::new().flex_1().min_width_px(0.0).font_size(scaled_font(&t, 13.0)).font_weight(500).color(palette(&t).ink) }),
                on_activate(
                    Node::new().aria(AriaProps::new().role(AriaRole::Button).label("Toggle unread notifications"))
                        .with(focusable()).haptic(PressHaptic::Selection).style(inline_text_btn()),
                    move || state.unread_notifications.set(if state.unread_notifications.peek() > 0 { 0 } else { 2 }),
                )
                .child(Text(move || if state.unread_notifications.get() > 0 { "Mark read" } else { "Restore dot" }).style(move || accent_link_text(12.5))),
            ))
    });

    Node::new().style(TypedStyle::col().width_pct(100.0).flex_shrink(0.0).padding_x(20.0)).children((search_bar, notif_strip)).into_any_view()
}

/// Two-tone editorial greeting header matching Photo 1.
pub(crate) fn greeting(state: MobileCraftState) -> AnyView {
    Node::new()
        .style(TypedStyle::col().width_pct(100.0).flex_shrink(0.0).padding_x(20.0).padding_top(10.0).gap(2.0))
        .children((
            Text("Hey Mia,").style(move || { let t = use_theme(); TypedStyle::new().font_size(scaled_font(&t, 27.0)).line_height_ratio(1.18).font_weight(600).letter_spacing(-0.75).color(palette(&t).ink) }),
            Text(move || buzzing_headline(state.buzzing_count())).style(move || { let t = use_theme(); TypedStyle::new().font_size(scaled_font(&t, 24.0)).line_height_ratio(1.22).font_weight(500).letter_spacing(-0.55).color(palette(&t).muted) }),
        ))
        .into_any_view()
}

/// Horizontal presence strip: rounded-dash `Invite` button + ringed portraits with transparent
/// green online cutout on Ines.
pub(crate) fn presence_strip(state: MobileCraftState) -> AnyView {
    let invite_btn = on_activate(
        Node::new()
            .test_id("mobile-craft-invite-btn").group()
            .aria(AriaProps::new().role(AriaRole::Button).label("Invite teammate").pressed(move || AriaTriState::from(state.invited.get())))
            .with(focusable()).haptic(PressHaptic::Selection)
            .style(TypedStyle::col().align_items(FlexAlign::Center).gap(7.0).flex_shrink(0.0)
                .cursor(CursorKind::Pointer).user_select(UserSelect::None).on_active_with(|a| a.scale(0.95))),
        move || state.invited.set(!state.invited.peek()),
    )
    .children((
            Node::new()
                .style(move || {
                    let theme = use_theme();
                    let (dark, hc, invited) = (theme.is_dark(), theme.is_high_contrast(), state.invited.get());
                    let dash_col = if invited { ONLINE_GREEN }
                        else if dark { ColorRgba::rgba(0x94, 0xA3, 0xB8, if hc { 210 } else { 128 }) }
                        else { ColorRgba::rgba(0x9C, 0xA3, 0xAF, if hc { 225 } else { 168 }) };
                    TypedStyle::row().width_px(64.5).height_px(64.5).radius(32.25).padding(3.0)
                        .align_items(FlexAlign::Center).justify_content(FlexJustify::Center)
                        .border(1.75, dash_col).border_style(BorderStyle::Dashed)
                        .border_dash(DashPattern::rounded_even(6.0, 5.5))
                        .on_group_focus_visible_with(|f| f.outline_width(2.0).outline_color(ELECTRIC_BLUE).outline_offset(2.0))
                })
                .child(
                    Node::new()
                        .style(move || {
                            let dark = use_theme().is_dark();
                            let (top, bot) = if dark { (ColorRgba::rgb(0x23, 0x26, 0x30), ColorRgba::rgb(0x16, 0x18, 0x1F)) }
                                else { (ColorRgba::rgb(0xEC, 0xEE, 0xF2), ColorRgba::WHITE) };
                            TypedStyle::row().width_px(55.0).height_px(55.0).radius(27.5).flex_shrink(0.0)
                                .align_items(FlexAlign::Center).justify_content(FlexJustify::Center)
                                .linear_gradient(180.0, vec![GradientStop::new(0.0, top), GradientStop::new(1.0, bot)])
                                .box_shadows([BoxShadow::new(0.0, 1.0, 3.0, Rgba::new(15, 23, 42, if dark { 72 } else { 14 })).inset()])
                        })
                        .child(Icon::builder()
                            .icon(move || if state.invited.get() { IconSource::from(icons::check()) } else { IconSource::from(icons::user_plus()) })
                            .size(IconSize::Px(22.0))
                            .tint(move || { let t = use_theme(); Some(if state.invited.get() { invited_ink(&t) } else { palette(&t).muted }) }).build()),
                ),
            Text(move || if state.invited.get() { "Invited" } else { "Invite" }).style(move || {
                let t = use_theme();
                TypedStyle::new().font_size(scaled_font(&t, 13.0)).font_weight(500)
                    .color(if state.invited.get() { invited_ink(&t) } else { palette(&t).muted })
            }),
        ));

    let people_nodes: Vec<AnyView> = PEOPLE.iter().enumerate().map(|(idx, person)| {
        let is_focused = move || state.focused_person.get() == Some(idx);
        let ring_color = person.ring_color;
        let avatar = Avatar::builder()
            .name(person.name).size(55.0).picture(portrait_view(idx)).inset_ring(true)
            .ring(move || if is_focused() { AvatarRing::custom(ELECTRIC_BLUE, 2.0, 2.75) } else { AvatarRing::custom(ring_color, 2.5, 2.25) })
            .decorative(true).build();
        let visual: AnyView = if person.online {
            BadgeAnchor::builder()
                .anchor(avatar.into_any_view())
                .badge(IndicatorBadge::builder().tone(IndicatorTone::Custom(ONLINE_GREEN)).size(13.0).build().into_any_view())
                .placement(BadgeAnchorPlacement::BottomEnd).offset((-9.5, -9.5)).badge_size(13.0).cutout_gap(2.6)
                .build().into_any_view()
        } else {
            avatar.into_any_view()
        };

        on_activate(
            Node::new()
                .test_id(format!("mobile-craft-person-{}", person.slug)).group()
                .aria(AriaProps::new().role(AriaRole::Button).label(format!("Filter activity by {}", person.name)).pressed(move || AriaTriState::from(is_focused())))
                .with(focusable()).haptic(PressHaptic::Selection)
                .style(TypedStyle::col().align_items(FlexAlign::Center).gap(7.0).flex_shrink(0.0)
                    .cursor(CursorKind::Pointer).user_select(UserSelect::None).on_active_with(|a| a.scale(0.95))),
            move || state.toggle_person(idx),
        )
        .children((
                Node::new().style(TypedStyle::row().radius(999.0).overflow(Overflow::Visible)
                    .on_group_focus_visible_with(|f| f.outline_width(2.0).outline_color(ELECTRIC_BLUE).outline_offset(2.0))).child(visual),
                Text(person.name).style(move || {
                    let t = use_theme();
                    let p = palette(&t);
                    TypedStyle::new().font_size(scaled_font(&t, 13.0)).font_weight(if is_focused() { 600 } else { 500 })
                        .color(if is_focused() { p.accent_ink } else { p.ink })
                }),
            ))
            .into_any_view()
    }).collect();

    Node::new()
        .style(TypedStyle::row().width_pct(100.0).flex_shrink(0.0).align_items(FlexAlign::FlexStart).gap(10.0)
            .padding_x(18.0).padding_top(18.0).padding_bottom(6.0).overflow_x(Overflow::Auto)
            .scrollbars(Scrollbars::Never).overscroll_behavior_x(OverscrollBehavior::None)
            .fading_edge_length(24.0))
        .children((invite_btn, people_nodes))
        .into_any_view()
}

/// Electric-blue "Live now" hero card powered by the 6-target WESL curved-ripple shader and
/// `AvatarGroup` with transparent crescent cutouts.
pub(crate) fn live_hero_card(state: MobileCraftState) -> AnyView {
    let (card_ref, hovered, pressed) = (use_node_ref(), LocalSignal::new(false), LocalSignal::new(false));
    let (card_rect, pointer) = (use_node_rect(card_ref), LocalSignal::new(RIPPLE_POINTER_DEFAULT));
    let smooth_hover = use_animated_signal(0.0_f32, move || with_spring(if hovered.get() { 1.0 } else { 0.0 }, SpringSpec::snappy()));
    let smooth_press = use_animated_signal(0.0_f32, move || with_spring(if pressed.get() { 1.0 } else { 0.0 }, SpringSpec::snappy()));

    let live_pill = Node::new()
        .style(move || {
            let t = use_theme();
            let bg = if t.is_dark() { ColorRgba::rgba(0x06, 0x0F, 0x29, 108) } else { ColorRgba::rgba(0x09, 0x16, 0x3A, 82) };
            let border = ColorRgba::rgba(0xFF, 0xFF, 0xFF, if t.is_high_contrast() { 160 } else { 62 });
            TypedStyle::row().align_items(FlexAlign::Center).gap(8.0).padding_xy(12.0, 6.0).radius(999.0)
                .bg(bg).border(1.0, border)
        })
        .children((
            IndicatorBadge::builder().tone(IndicatorTone::Custom(LIVE_MINT)).size(8.0).pulse(true).build(),
            Text(move || if state.joined_live.get() { "In room" } else { "Live now" })
                .style(move || TypedStyle::new().font_size(scaled_font(&use_theme(), 13.5)).font_weight(600).letter_spacing(-0.15).color(ColorRgba::WHITE)),
        ));

    let action_pill = on_activate(
        Node::new()
            .test_id("mobile-craft-live-action")
            .aria(AriaProps::new().role(AriaRole::Button).label(move || {
                if !state.joined_live.get() { "Join Brand refresh review" } else if state.mic_muted.get() { "Unmute microphone" } else { "Mute microphone" }
            }))
            .with(focusable()).haptic(PressHaptic::Selection)
            .style(move || {
                let t = use_theme();
                let bg = if t.is_dark() { ColorRgba::rgba(0x06, 0x0F, 0x29, 124) } else { ColorRgba::rgba(0x09, 0x16, 0x3A, 96) };
                let border = ColorRgba::rgba(0xFF, 0xFF, 0xFF, if t.is_high_contrast() { 168 } else { 64 });
                hero_pill_btn(bg, border, 11.0)
            }),
        move || { if state.joined_live.peek() { state.mic_muted.set(!state.mic_muted.peek()); } else { state.joined_live.set(true); } },
    )
    .children((
        Icon::builder()
            .icon(move || if !state.joined_live.get() { IconSource::from(icons::headphones()) } else if state.mic_muted.get() { IconSource::from(icons::mic_off()) } else { IconSource::from(icons::mic()) })
            .size(IconSize::Px(14.5)).tint(Some(ColorRgba::WHITE)).build(),
        Text(move || if !state.joined_live.get() { "Join" } else if state.mic_muted.get() { "Muted" } else { "Live" })
            .style(move || TypedStyle::new().font_size(scaled_font(&use_theme(), 12.5)).font_weight(600).color(ColorRgba::WHITE)),
    ));

    let leave_pill = Show::new(move || state.joined_live.get(), move || {
        on_activate(
            Node::new().test_id("mobile-craft-live-leave")
                .aria(AriaProps::new().role(AriaRole::Button).label("Leave Brand refresh review"))
                .with(focusable()).haptic(PressHaptic::Selection)
                .style(move || {
                    let t = use_theme();
                    let bg = if t.is_dark() { ColorRgba::rgba(0x06, 0x0F, 0x29, 108) } else { ColorRgba::rgba(0x09, 0x16, 0x3A, 82) };
                    let border = ColorRgba::rgba(0xFF, 0xFF, 0xFF, if t.is_high_contrast() { 160 } else { 64 });
                    hero_pill_btn(bg, border, 10.0)
                }),
            move || { state.joined_live.set(false); state.mic_muted.set(false); },
        )
        .child(Text("Leave").style(move || TypedStyle::new().font_size(scaled_font(&use_theme(), 12.5)).font_weight(600).color(ColorRgba::WHITE)))
    });

    let participants = AvatarGroup::builder()
        .items(vec![
            AvatarItem::new("Theo").picture(|| portrait_view(1)),
            AvatarItem::new("Ines").picture(|| portrait_view(0)),
            AvatarItem::new("Kai").picture(|| portrait_view(2)),
        ])
        .max(4).extra_count(move || if state.joined_live.get() { 2 } else { 1 })
        .size(40.0).overlap_ratio(0.26).cutout_gap(2.5).inset_ring(false)
        .overflow_bg(OVERFLOW_INK_BG).overflow_color(ColorRgba::WHITE)
        .test_id("mobile-craft-live-avatars").build();

    Node::new()
        .node_ref(card_ref).test_id("mobile-craft-live-card")
        .aria(AriaProps::new().role(AriaRole::Region).label("Brand refresh review live audio room"))
        .on_pointer(InteractionEvent::PointerEnter, move |_| hovered.set(true))
        .on_pointer(InteractionEvent::PointerLeave, move |_| { hovered.set(false); pressed.set(false); })
        .on_pointer(InteractionEvent::PointerDown, move |_| pressed.set(true))
        .on_pointer(InteractionEvent::PointerUp, move |_| pressed.set(false))
        .on_pointer(InteractionEvent::PointerCancel, move |_| pressed.set(false))
        .on_pointer(InteractionEvent::PointerMove, move |cx| {
            let ev = cx.event();
            if let Some((nx, ny)) = ev.target_norm_x().zip(ev.target_norm_y()) {
                pointer.set([nx.clamp(0.0, 1.0), ny.clamp(0.0, 1.0)]);
            } else if let Some(r) = card_rect.peek() && r.width > 1.0 && r.height > 1.0 {
                pointer.set([((ev.x() - r.x) / r.width).clamp(0.0, 1.0), ((ev.y() - r.y) / r.height).clamp(0.0, 1.0)]);
            }
        })
        .style(move || {
            let dark = use_theme().is_dark();
            let stops = if dark {
                vec![GradientStop::new(0.0, ColorRgba::rgb(0x16, 0x46, 0xC4)), GradientStop::new(0.55, ColorRgba::rgb(0x1D, 0x54, 0xD8)), GradientStop::new(1.0, ColorRgba::rgb(0x25, 0x63, 0xEB))]
            } else {
                vec![GradientStop::new(0.0, ColorRgba::rgb(0x18, 0x52, 0xD6)), GradientStop::new(0.55, ColorRgba::rgb(0x1D, 0x5F, 0xE0)), GradientStop::new(1.0, ColorRgba::rgb(0x22, 0x68, 0xE8))]
            };
            TypedStyle::col().position_relative().width_pct(100.0).padding(22.0).gap(16.0)
                .radius(28.0).squircle().overflow_clip().user_select(UserSelect::None).linear_gradient(145.0, stops)
                .box_shadows([
                    BoxShadow::new(0.0, 1.0, 0.0, Rgba::new(255, 255, 255, 58)).inset(),
                    BoxShadow::new(0.0, 14.0, 30.0, Rgba::new(36, 107, 255, if dark { 52 } else { 42 })),
                ])
        })
        .children((
            Node::new().test_id("mobile-craft-ripple-shader").aria(AriaProps::new().hidden(true))
                .shader(move || {
                    let reduced = use_trait::<ReducedMotion>();
                    RippleCardParams {
                        time_s: 0.0, dark: if use_theme().is_dark() { 1.0 } else { 0.0 },
                        hover: smooth_hover.get(), press: smooth_press.get(), pointer: pointer.get(),
                        animate: !reduced, paused: reduced,
                    }.into_view()
                })
                .style(TypedStyle::new().position_absolute().inset_top_px(0.0).inset_right_px(0.0)
                    .inset_bottom_px(0.0).inset_left_px(0.0).pointer_events(PointerEvents::None)),
            Node::new().style(TypedStyle::row().position_relative().z_index(1).width_pct(100.0).flex_wrap(FlexWrap::Wrap)
                .align_items(FlexAlign::Center).justify_content(FlexJustify::SpaceBetween).gap(8.0))
                .children((live_pill, Node::new().style(TypedStyle::row().flex_wrap(FlexWrap::Wrap).align_items(FlexAlign::Center).gap(6.0)).children((action_pill, leave_pill)))),
            Node::new().style(TypedStyle::col().position_relative().z_index(1).gap(4.0)).children((
                Text("Brand refresh review").style(move || TypedStyle::new().font_size(scaled_font(&use_theme(), 22.0)).line_height_ratio(1.18).font_weight(600).letter_spacing(-0.5).color(ColorRgba::WHITE)),
                Text(move || if state.joined_live.get() { "You & Theo are talking in #halden-website" } else { "Theo is talking in #halden-website" })
                    .style(move || TypedStyle::new().font_size(scaled_font(&use_theme(), 14.5)).line_height_ratio(1.3).color(ColorRgba::WHITE)),
            )),
            Node::new().style(TypedStyle::row().position_relative().z_index(1).padding_top(2.0)).child(participants),
        ))
        .into_any_view()
}

/// Elevated "Topics" / "Inbox" continuous-squircle card with `IconTile` rows, hairline dividers,
/// and interactive thread expansion.
pub(crate) fn topics_card(state: MobileCraftState) -> AnyView {
    let tab_body = Show::new(move || state.active_tab.get() == NavTab::Home, move || {
        let topic_rows: Vec<AnyView> = TOPICS.iter().enumerate().map(|(idx, topic)| {
            let is_selected = move || state.selected_topic.get() == Some(idx);
            let is_visible = move || (idx < 3 || state.composed_topic.get()) && topic_matches(topic, state.focused_person.get(), &state.search_query.get());
            let has_prior = move || {
                let (f, q, c) = (state.focused_person.get(), state.search_query.get(), state.composed_topic.get());
                (0..idx).any(|p| (p < 3 || c) && topic_matches(&TOPICS[p], f, &q))
            };
            let is_buzzing = move || (state.buzzing_mask.get() & (1_u8 << idx)) != 0;

            Show::new(is_visible, move || {
                Node::new().test_id(format!("mobile-craft-topic-{}", topic.slug)).style(TypedStyle::col().width_pct(100.0)).children((
                    Show::new(has_prior, hairline_divider),
                    on_activate(
                        Node::new()
                            .aria(AriaProps::new().role(AriaRole::Button).label(topic.title).expanded(move || AriaTriState::from(is_selected())))
                            .with(focusable()).haptic(PressHaptic::Selection)
                            .style(move || {
                                let hbg = if use_theme().is_dark() { ColorRgba::rgba(0xFF, 0xFF, 0xFF, 10) } else { ColorRgba::rgba(0x0F, 0x17, 0x2A, 7) };
                                with_focus_ring(TypedStyle::col().padding_xy(8.0, 14.0).margin_x(-8.0).gap(8.0).radius(16.0)
                                    .cursor(CursorKind::Pointer).on_hover_with(move |h| h.bg(hbg)))
                            }),
                        move || state.open_topic(idx),
                    )
                    .children((
                        Node::new().style(TypedStyle::row().width_pct(100.0).align_items(FlexAlign::Center).gap(14.0)).children((
                            IconTile::builder().icon(IconSource::from((topic.icon)())).tone(topic.tone).size(48.0).build(),
                            Node::new().style(TypedStyle::col().flex_1().min_width_px(0.0).gap(3.0)).children((
                                Text(topic.title).style(move || {
                                    let (t, buzz) = (use_theme(), is_buzzing());
                                    let p = palette(&t);
                                    TypedStyle::new().font_size(scaled_font(&t, 16.5)).font_weight(if buzz { 600 } else { 400 })
                                        .letter_spacing(-0.3).color(if buzz { p.ink } else { p.ink_secondary })
                                }),
                                Node::new().style(TypedStyle::row().width_pct(100.0).min_width_px(0.0).align_items(FlexAlign::Center).gap(4.0)).children((
                                    Text(format!("{}:", topic.sender)).style(move || {
                                        let (t, buzz) = (use_theme(), is_buzzing());
                                        let p = palette(&t);
                                        TypedStyle::new().font_size(scaled_font(&t, 14.5)).font_weight(if buzz { 500 } else { 400 })
                                            .white_space(WhiteSpace::NoWrap).color(if buzz { p.ink } else { p.muted })
                                    }),
                                    Text(topic.preview).style(move || {
                                        let t = use_theme();
                                        TypedStyle::new().flex_1().min_width_px(0.0).font_size(scaled_font(&t, 14.5))
                                            .white_space(WhiteSpace::NoWrap).max_lines(1).overflow_clip().text_overflow(TextOverflow::Ellipsis).color(palette(&t).muted)
                                    }),
                                )),
                            )),
                            Show::new(is_buzzing, move || {
                                IndicatorBadge::builder().tone(IndicatorTone::Custom(ELECTRIC_BLUE)).size(8.5).build()
                            }),
                        )),
                        Show::new(is_selected, move || {
                            Node::new()
                                .style(move || { let p = palette(&use_theme()); TypedStyle::row().width_pct(100.0).padding_xy(12.0, 10.0).radius(14.0).squircle().bg(p.canvas).border(1.0, p.card_border) })
                                .child(Text(topic.detail).style(move || { let t = use_theme(); TypedStyle::new().font_size(scaled_font(&t, 13.0)).line_height_ratio(1.4).color(palette(&t).muted) }))
                        }),
                    )),
                ))
            }).into_any_view()
        }).collect();

        let empty_topics = Show::new(
            move || {
                let (f, q, c) = (state.focused_person.get(), state.search_query.get(), state.composed_topic.get());
                !TOPICS.iter().enumerate().any(|(i, t)| (i < 3 || c) && topic_matches(t, f, &q))
            },
            move || {
                Node::new().test_id("mobile-craft-topics-empty")
                    .style(TypedStyle::col().width_pct(100.0).align_items(FlexAlign::Center).padding_y(24.0).gap(10.0))
                    .children((
                        Text("No matching topics").style(move || { let t = use_theme(); TypedStyle::new().font_size(scaled_font(&t, 14.5)).font_weight(500).color(palette(&t).muted) }),
                        on_activate(
                            Node::new().test_id("mobile-craft-clear-filters")
                                .aria(AriaProps::new().role(AriaRole::Button).label("Clear filters"))
                                .with(focusable()).haptic(PressHaptic::Selection)
                                .style(move || accent_chip_style(&use_theme(), 12.0, 7.0)),
                            move || { state.focused_person.set(None); state.close_search(); },
                        )
                        .child(Text("Clear filters").style(move || accent_link_text(13.0))),
                    ))
            },
        );
        Node::new().style(TypedStyle::col().width_pct(100.0)).children((topic_rows, empty_topics))
    }).fallback(move || {
        let inbox_rows: Vec<AnyView> = INBOX_ITEMS.iter().enumerate().map(|(idx, item)| {
            Node::new().style(TypedStyle::col().width_pct(100.0)).children((
                Show::new(idx > 0, hairline_divider),
                Node::new().style(TypedStyle::row().width_pct(100.0).padding_y(14.0).align_items(FlexAlign::Center).gap(14.0)).children((
                    IconTile::builder().icon(IconSource::from((item.icon)())).tone(item.tone).size(48.0).build(),
                    Node::new().style(TypedStyle::col().flex_1().min_width_px(0.0).gap(3.0)).children((
                        Text(item.title).style(move || { let t = use_theme(); TypedStyle::new().font_size(scaled_font(&t, 15.5)).font_weight(600).color(palette(&t).ink) }),
                        Text(item.preview).style(move || { let t = use_theme(); TypedStyle::new().font_size(scaled_font(&t, 14.0)).white_space(WhiteSpace::NoWrap).max_lines(1).overflow_clip().text_overflow(TextOverflow::Ellipsis).color(palette(&t).muted) }),
                    )),
                )),
            )).into_any_view()
        }).collect();
        Node::new().style(TypedStyle::col().width_pct(100.0)).children(inbox_rows)
    });

    Node::new()
        .test_id("mobile-craft-topics-card")
        .style(move || {
            let t = use_theme();
            let p = palette(&t);
            TypedStyle::col().width_pct(100.0).padding(20.0).radius(28.0).squircle().bg(p.card).border(1.0, p.card_border)
                .box_shadows([BoxShadow::new(0.0, 6.0, 24.0, if t.is_dark() { Rgba::new(0, 0, 0, 86) } else { Rgba::new(15, 23, 42, 12) })])
        })
        .children((
            Node::new().style(TypedStyle::row().width_pct(100.0).align_items(FlexAlign::Center).justify_content(FlexJustify::SpaceBetween).padding_bottom(6.0)).children((
                Text(move || match state.active_tab.get() { NavTab::Home => "Topics", NavTab::Inbox => "Inbox" })
                    .style(move || { let t = use_theme(); TypedStyle::new().font_size(scaled_font(&t, 19.0)).font_weight(600).letter_spacing(-0.4).color(palette(&t).ink) }),
                Text(move || match state.active_tab.get() {
                    NavTab::Home => format!("{} buzzing", state.buzzing_count()),
                    NavTab::Inbox => format!("{} unread", state.unread_notifications.get()),
                }).style(move || { let t = use_theme(); TypedStyle::new().font_size(scaled_font(&t, 12.5)).font_weight(500).color(palette(&t).muted) }),
            )),
            tab_body,
        ))
        .into_any_view()
}
