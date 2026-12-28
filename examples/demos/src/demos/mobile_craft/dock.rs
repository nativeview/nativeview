//! Concentric floating bottom navigation dock (`Home` / `Inbox`) backed by
//! `TabsRoot` / `TabList(FloatingPill)` / `TabTrigger`, paired with the circular quick-compose
//! button.

use nativeview_abi::{ColorRgba, FlexAlign, FlexJustify};
use nativeview_haptics::{NodeHapticExt, PressHaptic, press_haptic_modifier};
use nativeview_reactive::Callback;
use nativeview_style::TypedStyle;
use nativeview_tables::StylePatchExt;
use nativeview_tables::paint::GradientStop;
use nativeview_tables::tables::{
    AriaRole, AriaTriState, BoxShadow, CursorKind, FlexWrap, PointerEvents, UserSelect, WhiteSpace,
};
use nativeview_ui::parts::Rgba;
use nativeview_ui::{
    Icon, IconSize, IconSource, Radius, TabList, TabListVariant, TabTrigger, TabsRoot, use_theme,
};
use nativeview_view::{
    AnyView, AriaProps, IntoAnyView, ModifierList, Node, Text, use_display_corner_radii,
    use_safe_area_insets,
};

use super::sections::{ELECTRIC_BLUE, focusable, on_activate, scaled_font, with_focus_ring};
use super::{MobileCraftState, NavTab, icons, palette};

/// Bottom-anchored concentric floating pill navigation bar (`Home` / `Inbox`) paired with the
/// circular quick-compose action button.
pub(crate) fn floating_bottom_dock(state: MobileCraftState) -> AnyView {
    let nav_tab = |tab: NavTab, val: &'static str, label: &'static str, tid: &'static str| {
        let selected = move || state.active_tab.get() == tab;
        let content = Node::new()
            .style(
                TypedStyle::col()
                    .align_items(FlexAlign::Center)
                    .justify_content(FlexJustify::Center)
                    .gap(2.5),
            )
            .children((
                Icon::builder()
                    .icon(move || match (tab, selected()) {
                        (NavTab::Home, true) => IconSource::from(icons::home_filled()),
                        (NavTab::Home, false) => IconSource::from(icons::home_outline()),
                        (NavTab::Inbox, true) => IconSource::from(icons::inbox_filled()),
                        (NavTab::Inbox, false) => IconSource::from(icons::inbox_outline()),
                    })
                    .size(IconSize::Px(22.0))
                    .tint(move || {
                        let p = palette(&use_theme());
                        Some(if selected() { p.ink } else { p.muted })
                    })
                    .build(),
                Text(label).style(move || {
                    let t = use_theme();
                    let p = palette(&t);
                    TypedStyle::new()
                        .font_size(scaled_font(&t, 12.0).min(18.0))
                        .font_weight(if selected() { 600 } else { 500 })
                        .white_space(WhiteSpace::NoWrap)
                        .color(if selected() { p.ink } else { p.muted })
                }),
            ));
        TabTrigger::builder()
            .value(val)
            .test_id(tid)
            .with(ModifierList::new().with(press_haptic_modifier(PressHaptic::Selection)))
            .nv_style(move || {
                let t = use_theme();
                let active_bg = if t.is_dark() {
                    ColorRgba::rgba(0xFF, 0xFF, 0xFF, 32)
                } else {
                    ColorRgba::rgba(0x0F, 0x17, 0x2A, 18)
                };
                let border_col = if selected() && t.is_high_contrast() {
                    t.border.strong
                } else {
                    ColorRgba::TRANSPARENT
                };
                let pad_x = (24.0 / t.text_scale.max(1.0)).max(12.0);
                let min_w = t.scaled_control_px(82.0).min(88.0);
                Some(with_focus_ring(
                    TypedStyle::col()
                        .align_items(FlexAlign::Center)
                        .justify_content(FlexJustify::Center)
                        .min_width_px(min_w)
                        .padding_xy(pad_x, 6.0)
                        .rounded_concentric_min(28.0)
                        .border(1.0, border_col)
                        .bg(if selected() { active_bg } else { ColorRgba::TRANSPARENT })
                        .cursor(CursorKind::Pointer)
                        .user_select(UserSelect::None),
                ))
            })
            .children(AnyView::new(content))
            .build()
    };

    let nav_capsule = TabsRoot::builder()
        .has_panels(false)
        .default_value("home")
        .value(move || match state.active_tab.get() {
            NavTab::Home => "home",
            NavTab::Inbox => "inbox",
        })
        .on_change(Callback::new(move |next: String| {
            state
                .active_tab
                .set(if next == "inbox" { NavTab::Inbox } else { NavTab::Home });
        }))
        .on_reselect(Callback::new(move |_tab: String| {
            state.focused_person.set(None);
            state.close_search();
            state.selected_topic.set(None);
            let next = state.scroll_top_seq.peek().wrapping_add(1).max(1);
            state.scroll_top_seq.set(next);
        }))
        .nv_style(
            TypedStyle::row()
                .width_auto()
                .min_width_px(0.0)
                .flex_shrink(1.0)
                .gap(0.0)
                .pointer_events(PointerEvents::None),
        )
        .children(AnyView::new(
            TabList::builder()
                .variant(TabListVariant::FloatingPill)
                .test_id("mobile-craft-nav-capsule")
                .accessibility_label("Primary navigation")
                .nv_style(move || {
                    let t = use_theme();
                    let (dark, hc, corners) = (
                        t.is_dark(),
                        t.is_high_contrast(),
                        use_display_corner_radii(),
                    );
                    let outer_r = if corners.bottom_left > 0.0 {
                        Radius::inner_min(corners.bottom_left, 14.0, 32.0)
                    } else {
                        34.0
                    };
                    let mut st = TypedStyle::row()
                        .width_auto()
                        .flex_wrap(FlexWrap::NoWrap)
                        .align_items(FlexAlign::Center)
                        .gap(4.0)
                        .padding(6.0)
                        .min_width_px(0.0)
                        .flex_shrink(1.0)
                        .radius(outer_r)
                        .bg(if hc {
                            t.surface.base
                        } else if dark {
                            ColorRgba::rgba(0x1C, 0x1F, 0x28, 238)
                        } else {
                            ColorRgba::rgba(0xFF, 0xFF, 0xFF, 242)
                        })
                        .pointer_events(PointerEvents::Auto)
                        .border(
                            if hc { 2.0 } else { 1.0 },
                            if hc {
                                t.border.strong
                            } else if dark {
                                ColorRgba::rgba(0xFF, 0xFF, 0xFF, 28)
                            } else {
                                ColorRgba::rgba(0x0F, 0x17, 0x2A, 20)
                            },
                        );
                    if hc {
                        st = st.box_shadows([]);
                    } else {
                        st = st.box_shadows([
                            BoxShadow::new(0.0, 1.0, 0.0, Rgba::new(255, 255, 255, if dark { 28 } else { 210 })).inset(),
                            BoxShadow::new(0.0, 10.0, 28.0, Rgba::new(15, 23, 42, if dark { 115 } else { 22 })),
                        ]);
                    }
                    Some(st)
                })
                .children(AnyView::new((
                    nav_tab(NavTab::Home, "home", "Home", "mobile-craft-tab-home"),
                    nav_tab(NavTab::Inbox, "inbox", "Inbox", "mobile-craft-tab-inbox"),
                )))
                .build(),
        ))
        .build();

    let compose_btn = on_activate(
        Node::new()
            .test_id("mobile-craft-compose-btn")
            .aria(
                AriaProps::new()
                    .role(AriaRole::Button)
                    .label(move || {
                        if state.composed_topic.get() { "Remove new topic" } else { "New topic" }
                    })
                    .pressed(move || AriaTriState::from(state.composed_topic.get())),
            )
            .with(focusable())
            .haptic(PressHaptic::Selection)
            .style(move || {
                let dim = use_theme().scaled_control_px(62.0).min(74.0);
                with_focus_ring(
                    TypedStyle::row()
                        .width_px(dim)
                        .height_px(dim)
                        .radius(dim * 0.5)
                        .flex_shrink(0.0)
                        .align_items(FlexAlign::Center)
                        .justify_content(FlexJustify::Center)
                        .pointer_events(PointerEvents::Auto)
                        .bg(ELECTRIC_BLUE)
                        .border(1.0, ColorRgba::rgba(0xFF, 0xFF, 0xFF, 58))
                        .box_shadows([
                            BoxShadow::new(0.0, 1.0, 0.0, Rgba::new(255, 255, 255, 76)).inset(),
                            BoxShadow::new(0.0, 10.0, 24.0, Rgba::new(47, 125, 246, 82)),
                        ])
                        .cursor(CursorKind::Pointer)
                        .on_active_with(|a| a.scale(0.93)),
                )
            }),
        move || state.toggle_compose(),
    )
    .child(
        Icon::builder()
            .icon(move || {
                if state.composed_topic.get() {
                    IconSource::from(icons::check())
                } else {
                    IconSource::from(icons::plus())
                }
            })
            .size(IconSize::Px(22.0))
            .tint(Some(ColorRgba::WHITE))
            .build(),
    );

    let fade_scrim = Node::new()
        .aria(AriaProps::new().hidden(true))
        .style(move || {
            let safe = use_safe_area_insets();
            let c = palette(&use_theme()).canvas;
            TypedStyle::new()
                .position_absolute()
                .inset_bottom_px(0.0)
                .inset_left_px(0.0)
                .inset_right_px(0.0)
                .height_px(136.0 + safe.bottom)
                .pointer_events(PointerEvents::None)
                .linear_gradient(
                    180.0,
                    vec![
                        GradientStop::new(0.0, ColorRgba::rgba(c.r, c.g, c.b, 0)),
                        GradientStop::new(0.34, ColorRgba::rgba(c.r, c.g, c.b, 196)),
                        GradientStop::new(0.62, ColorRgba::rgba(c.r, c.g, c.b, 248)),
                        GradientStop::new(1.0, ColorRgba::rgba(c.r, c.g, c.b, 255)),
                    ],
                )
        });

    let controls_row = Node::new()
        .style(move || {
            let safe = use_safe_area_insets();
            TypedStyle::row()
                .position_absolute()
                .inset_bottom_px((safe.bottom + 4.0).max(14.0))
                .inset_left_px(18.0)
                .inset_right_px(18.0)
                .align_items(FlexAlign::Center)
                .justify_content(FlexJustify::SpaceBetween)
                .gap(12.0)
                .pointer_events(PointerEvents::None)
        })
        .children((nav_capsule, compose_btn));

    (fade_scrim, controls_row).into_any_view()
}
