//! Quiet v2 Workbench popover (`ks-workbench-toggle` -> `ks-workbench-panel`):
//! Appearance (`Auto / Light / Dark`), Platform Look, OKLCH Accent swatches, Density,
//! Dynamic Type scale, Locale & RTL direction, Reduced Motion, and Layout Inspector.

use nativeview_abi::{ColorRgba, FlexAlign, FlexJustify, InteractionEvent};
use nativeview_interop::traits::{use_trait, ContainerSize};
use nativeview_reactive::{LocalSignal, Memo};
use nativeview_style::TypedStyle;
use nativeview_svg::SvgPicture;
use nativeview_tables::media::MediaQuery;
use nativeview_tables::tables::{
    AnchorPlacement, AriaRole, AriaTriState, CursorKind, FlexWrap, Overflow, ScrollAxes,
    TextTransform,
};
use nativeview_tables::{RowPatch, StylePatchExt};
use nativeview_ui::{themed_icon, use_theme, Layer, PlatformLook, Theme, ThemeMode};
use nativeview_view::{
    component, use_safe_area_insets, AnyView, AriaProps, Node, ScrollProps, Show, Text, View,
};

use crate::i18n_copy::copy;
use crate::icons;
use crate::shell::AppHandle;
use crate::state::{
    density_id, density_label, next_theme_mode, AccentPreset, DensityPreset, LocalePreset,
    TextScalePreset,
};

const WORKBENCH_LOOKS: [PlatformLook; 5] = [
    PlatformLook::Auto,
    PlatformLook::Apple,
    PlatformLook::Material,
    PlatformLook::Fluent,
    PlatformLook::Adwaita,
];

fn tri(on: bool) -> Option<AriaTriState> {
    Some(if on { AriaTriState::True } else { AriaTriState::False })
}

fn eyebrow_style(theme: &Theme) -> TypedStyle {
    TypedStyle::new()
        .font_size(theme.typography.caption.size)
        .font_weight(600)
        .color(theme.text.tertiary)
        .letter_spacing(0.4)
        .text_transform(TextTransform::Uppercase)
}

fn segmented_track_style(theme: &Theme) -> TypedStyle {
    TypedStyle::new()
        .width_pct(100.0)
        .flex_row()
        .flex_wrap(FlexWrap::Wrap)
        .gap(2.0)
        .padding(2.0)
        .radius(theme.radius.md)
        .bg(theme.surface.subtle)
        .border(1.0, theme.border.subtle)
}

fn segment_item_style(theme: &Theme, selected: bool) -> TypedStyle {
    let hover = theme.state.hover;
    let focus = theme.border.focus;
    let st = TypedStyle::new()
        .flex_grow(1.0)
        .flex_row()
        .align_items(FlexAlign::Center)
        .justify_content(FlexJustify::Center)
        .gap(5.0)
        .padding_xy(8.0, 5.0)
        .radius(theme.radius.sm)
        .cursor(CursorKind::Pointer)
        .transition_colors()
        .duration_ms(u32::from(theme.motion.fast_ms))
        .on_focus_visible_with(|p| p.outline(2.0, focus).outline_offset(-1.0));
    if selected {
        st.bg(theme.surface.base)
            .border(1.0, theme.border.strong)
            .color(theme.text.primary)
    } else {
        st.border(1.0, ColorRgba::TRANSPARENT)
            .color(theme.text.secondary)
            .on_hover_with(|p| p.bg(hover))
    }
}

fn segment_btn(
    test_id: String,
    aria_label: Option<String>,
    icon_pic: Option<SvgPicture>,
    label: impl Fn() -> String + 'static,
    selected: impl Fn() -> bool + Copy + 'static,
    on_press: impl Fn() + 'static,
) -> AnyView {
    let mut aria = AriaProps::new()
        .role(AriaRole::Button)
        .pressed(move || tri(selected()));
    if let Some(al) = aria_label {
        aria = aria.label(al);
    }
    AnyView::new(
        Node::new()
            .test_id(test_id)
            .aria(aria)
            .with(nativeview_view::modifier::focusable())
            .style(move || segment_item_style(&use_theme(), selected()))
            .on_press(move |_| on_press())
            .child(icon_pic.map(|pic| {
                themed_icon(pic, 13.0, move |t| {
                    if selected() { t.text.primary } else { t.text.secondary }
                })
            }))
            .child(Text(label).style(move || {
                let theme = use_theme();
                TypedStyle::new()
                    .font_size(theme.typography.caption.size)
                    .font_weight(500)
                    .color(if selected() { theme.text.primary } else { theme.text.secondary })
            })),
    )
}

fn switch_row(
    test_id: &'static str,
    aria_label: &'static str,
    label: impl Fn() -> String + 'static,
    on: impl Fn() -> bool + Copy + 'static,
    on_press: impl Fn() + 'static,
) -> AnyView {
    AnyView::new(
        Node::new()
            .test_id(test_id)
            .aria(AriaProps::new().role(AriaRole::Switch).label(aria_label).checked(move || tri(on())))
            .with(nativeview_view::modifier::focusable())
            .style(move || {
                let theme = use_theme();
                let (hover, focus) = (theme.state.hover, theme.border.focus);
                TypedStyle::new()
                    .width_pct(100.0)
                    .flex_row()
                    .align_items(FlexAlign::Center)
                    .justify_content(FlexJustify::SpaceBetween)
                    .padding_xy(8.0, 6.0)
                    .radius(theme.radius.sm)
                    .cursor(CursorKind::Pointer)
                    .transition_colors()
                    .duration_ms(u32::from(theme.motion.fast_ms))
                    .on_hover_with(|p| p.bg(hover))
                    .on_focus_visible_with(|p| p.outline(2.0, focus).outline_offset(-1.0))
            })
            .on_press(move |_| on_press())
            .child(Text(label).style(move || {
                let theme = use_theme();
                TypedStyle::new()
                    .font_size(theme.typography.ui.size)
                    .font_weight(500)
                    .color(theme.text.primary)
            }))
            .child(
                Node::new()
                    .style(move || {
                        let theme = use_theme();
                        let active = on();
                        TypedStyle::new()
                            .flex_row()
                            .align_items(FlexAlign::Center)
                            .justify_content(if active { FlexJustify::FlexEnd } else { FlexJustify::FlexStart })
                            .width_px(32.0)
                            .height_px(18.0)
                            .padding(2.0)
                            .radius(999.0)
                            .bg(if active { theme.text.primary } else { theme.state.active })
                            .border(1.0, if active { theme.text.primary } else { theme.border.strong })
                            .transition_all()
                            .duration_ms(u32::from(theme.motion.fast_ms))
                    })
                    .child(Node::new().style(move || {
                        let theme = use_theme();
                        let fill = if on() { theme.surface.base } else { theme.text.secondary };
                        TypedStyle::new().width_px(12.0).height_px(12.0).radius(999.0).bg(fill)
                    })),
            ),
    )
}

fn section_block(label: impl Fn() -> String + 'static, body: impl View + 'static) -> AnyView {
    AnyView::new(
        Node::new()
            .style(TypedStyle::new().width_pct(100.0).flex_col().gap(6.0))
            .child(Text(label).style(move || eyebrow_style(&use_theme())))
            .child(body),
    )
}

fn appearance_section(handle: AppHandle, pseudo: Memo<bool>) -> AnyView {
    let modes: Vec<AnyView> = ThemeMode::ALL
        .into_iter()
        .map(|mode| {
            let pic = match mode {
                ThemeMode::System => icons::MONITOR,
                ThemeMode::Light => icons::SUN,
                ThemeMode::Dark => icons::MOON,
            };
            segment_btn(
                format!("ks-theme-mode-{}", mode.as_str()),
                Some(format!("Theme {}", mode.label())),
                Some(pic),
                move || copy(mode.label(), pseudo.get()),
                move || handle.with_state(|st| st.theme_mode == mode),
                move || handle.update(|st| st.theme_mode = mode),
            )
        })
        .collect();

    let cycle_pill = Node::new()
        .test_id("ks-theme-toggle")
        .aria(AriaProps::new().role(AriaRole::Button).label("Cycle color theme"))
        .with(nativeview_view::modifier::focusable())
        .style(move || {
            let theme = use_theme();
            let hover = theme.state.hover;
            TypedStyle::new()
                .padding_xy(6.0, 2.0)
                .radius(theme.radius.sm)
                .bg(theme.surface.subtle)
                .border(1.0, theme.border.subtle)
                .cursor(CursorKind::Pointer)
                .on_hover_with(|p| p.bg(hover))
        })
        .on_press(move |_| handle.update(|st| st.theme_mode = next_theme_mode(st.theme_mode)))
        .child(
            Text(move || {
                let label = match handle.with_state(|st| st.theme_mode) {
                    ThemeMode::System => "Theme: Auto",
                    ThemeMode::Light => "Theme: Light",
                    ThemeMode::Dark => "Theme: Dark",
                };
                copy(label, pseudo.get())
            })
            .style(move || {
                let theme = use_theme();
                TypedStyle::new()
                    .font_size(theme.typography.caption.size)
                    .font_weight(500)
                    .color(theme.text.secondary)
            }),
        );

    let header = Node::new()
        .style(
            TypedStyle::new()
                .width_pct(100.0)
                .flex_row()
                .align_items(FlexAlign::Center)
                .justify_content(FlexJustify::SpaceBetween),
        )
        .child(Text(move || copy("Appearance", pseudo.get())).style(move || eyebrow_style(&use_theme())))
        .child(cycle_pill);

    AnyView::new(
        Node::new()
            .style(TypedStyle::new().width_pct(100.0).flex_col().gap(6.0))
            .child(header)
            .child(Node::new().style(move || segmented_track_style(&use_theme())).children(modes)),
    )
}

fn look_and_accent_sections(handle: AppHandle, pseudo: Memo<bool>) -> (AnyView, AnyView) {
    let looks: Vec<AnyView> = WORKBENCH_LOOKS
        .into_iter()
        .map(|look| {
            segment_btn(
                format!("ks-look-{}", look.as_str()),
                Some(format!("Platform look {}", look.label())),
                None,
                move || look.label().to_owned(),
                move || handle.with_state(|st| st.platform_look == look),
                move || handle.update(|st| st.platform_look = look),
            )
        })
        .collect();

    let accents: Vec<AnyView> = AccentPreset::ALL
        .into_iter()
        .map(|preset| {
            let selected = move || handle.with_state(|st| st.accent == preset);
            let swatch = preset.swatch_color();
            let check_ink = preset.swatch_ink();
            AnyView::new(
                Node::new()
                    .test_id(format!("ks-accent-{}", preset.id()))
                    .aria(
                        AriaProps::new()
                            .role(AriaRole::Button)
                            .label(format!("Accent {}", preset.label()))
                            .pressed(move || tri(selected())),
                    )
                    .with(nativeview_view::modifier::focusable())
                    .style(move || {
                        let theme = use_theme();
                        let on = selected();
                        let focus = theme.border.focus;
                        TypedStyle::new()
                            .width_px(24.0)
                            .height_px(24.0)
                            .align_items(FlexAlign::Center)
                            .justify_content(FlexJustify::Center)
                            .radius(999.0)
                            .bg(swatch)
                            .border(
                                if on { 2.0 } else { 1.0 },
                                if on { theme.text.primary } else { theme.border.default },
                            )
                            .cursor(CursorKind::Pointer)
                            .on_focus_visible_with(|p| p.outline(2.0, focus).outline_offset(1.0))
                    })
                    .on_press(move |_| handle.update(|st| st.accent = preset))
                    .child(Show::new(selected, move || {
                        themed_icon(icons::CHECK, 12.0, move |_| check_ink)
                    })),
            )
        })
        .collect();

    (
        section_block(
            move || copy("Platform Look", pseudo.get()),
            Node::new().style(move || segmented_track_style(&use_theme())).children(looks),
        ),
        section_block(
            move || copy("Accent", pseudo.get()),
            Node::new()
                .test_id("ks-accent-group")
                .style(TypedStyle::new().width_pct(100.0).flex_row().align_items(FlexAlign::Center).gap(8.0))
                .children(accents),
        ),
    )
}

fn density_and_scale_sections(handle: AppHandle, pseudo: Memo<bool>) -> (AnyView, AnyView) {
    let densities: Vec<AnyView> = DensityPreset::ALL
        .into_iter()
        .map(|preset| {
            segment_btn(
                format!("ks-density-{}", density_id(preset)),
                None,
                None,
                move || copy(density_label(preset), pseudo.get()),
                move || handle.with_state(|st| st.density == preset),
                move || handle.update(|st| st.density = preset),
            )
        })
        .collect();

    let scales: Vec<AnyView> = TextScalePreset::ALL
        .into_iter()
        .map(|preset| {
            segment_btn(
                format!("ks-text-scale-{}", preset.id()),
                None,
                None,
                move || preset.label().to_owned(),
                move || {
                    let theme = use_theme();
                    let ov = handle.with_state(|st| st.text_scale_override);
                    ov == Some(preset)
                        || (ov.is_none() && (theme.text_scale - preset.scale()).abs() < 0.05)
                },
                move || {
                    let next = (preset != TextScalePreset::Scale100).then_some(preset);
                    handle.update(|st| st.text_scale_override = next);
                },
            )
        })
        .collect();

    (
        section_block(
            move || copy("Density", pseudo.get()),
            Node::new()
                .test_id("ks-density-group")
                .style(move || segmented_track_style(&use_theme()))
                .children(densities),
        ),
        section_block(
            move || copy("Text Size", pseudo.get()),
            Node::new()
                .test_id("ks-text-scale-group")
                .style(move || segmented_track_style(&use_theme()))
                .children(scales),
        ),
    )
}

fn locale_section(handle: AppHandle, pseudo: Memo<bool>) -> AnyView {
    let locales: Vec<AnyView> = LocalePreset::ALL
        .into_iter()
        .map(|loc| {
            segment_btn(
                format!("ks-locale-{}", loc.tag()),
                None,
                None,
                move || loc.tag().to_owned(),
                move || handle.with_state(|st| st.locale == loc),
                move || handle.update(|st| st.locale = loc),
            )
        })
        .collect();

    let header = Node::new()
        .style(
            TypedStyle::new()
                .width_pct(100.0)
                .flex_row()
                .align_items(FlexAlign::Center)
                .justify_content(FlexJustify::SpaceBetween),
        )
        .child(Text(move || copy("Locale & Direction", pseudo.get())).style(move || eyebrow_style(&use_theme())))
        .child(
            Node::new()
                .style(TypedStyle::new().flex_row().align_items(FlexAlign::Center).gap(4.0))
                .child(
                    Text(move || if handle.with_state(|st| st.locale.is_rtl()) { "RTL" } else { "LTR" })
                        .test_id("ks-direction-badge")
                        .style(move || {
                            let theme = use_theme();
                            TypedStyle::new()
                                .font_size(theme.typography.caption.size)
                                .font_weight(600)
                                .color(theme.text.secondary)
                                .padding_xy(5.0, 1.0)
                                .radius(theme.radius.sm)
                                .bg(theme.surface.subtle)
                        }),
                )
                .child(
                    Node::new()
                        .test_id("ks-pseudo-toggle")
                        .aria(AriaProps::new().role(AriaRole::Button).pressed(move || tri(pseudo.get())))
                        .with(nativeview_view::modifier::focusable())
                        .style(move || {
                            let theme = use_theme();
                            let on = pseudo.get();
                            TypedStyle::new()
                                .padding_xy(6.0, 2.0)
                                .radius(theme.radius.sm)
                                .bg(if on { theme.state.active } else { theme.surface.subtle })
                                .border(1.0, if on { theme.border.strong } else { theme.border.subtle })
                                .cursor(CursorKind::Pointer)
                        })
                        .on_press(move |_| handle.update(|st| st.pseudo_locale = !st.pseudo_locale))
                        .child(
                            Text(move || if pseudo.get() { "Pseudo: ON" } else { "Pseudo" }).style(move || {
                                let theme = use_theme();
                                TypedStyle::new()
                                    .font_size(theme.typography.caption.size)
                                    .font_weight(500)
                                    .color(theme.text.primary)
                            }),
                        ),
                ),
        );

    AnyView::new(
        Node::new()
            .style(TypedStyle::new().width_pct(100.0).flex_col().gap(6.0))
            .child(header)
            .child(
                Node::new()
                    .test_id("ks-locale-group")
                    .style(move || segmented_track_style(&use_theme()))
                    .children(locales),
            ),
    )
}

fn workbench_panel(handle: AppHandle, pseudo: Memo<bool>, open: LocalSignal<bool>) -> AnyView {
    let (look_sec, accent_sec) = look_and_accent_sections(handle, pseudo);
    let (density_sec, scale_sec) = density_and_scale_sections(handle, pseudo);

    let toggles = Node::new()
        .style(TypedStyle::new().width_pct(100.0).flex_col().gap(2.0))
        .child(switch_row(
            "ks-reduced-motion-toggle",
            "Reduce motion",
            move || copy("Reduce Motion", pseudo.get()),
            move || handle.with_state(|st| st.reduced_motion),
            move || handle.update(|st| st.reduced_motion = !st.reduced_motion),
        ))
        .child(switch_row(
            "ks-inspector-toggle",
            "Toggle visual layout inspector",
            move || copy("Layout Inspector", pseudo.get()),
            move || handle.inspector_open.get(),
            move || {
                open.set(false);
                let _ = handle.toggle_inspector();
            },
        ));

    AnyView::new(
        Node::new()
            .style(TypedStyle::new().width_pct(100.0).flex_col().gap(14.0))
            .child(appearance_section(handle, pseudo))
            .child(look_sec)
            .child(accent_sec)
            .child(density_sec)
            .child(scale_sec)
            .child(locale_section(handle, pseudo))
            .child(toggles),
    )
}

/// Topbar Workbench trigger button + anchored popover panel.
#[component]
pub(crate) fn KitchenSinkWorkbench(handle: AppHandle, pseudo_memo: Memo<bool>) -> impl View {
    let open = LocalSignal::new(false);

    let trigger = Node::new()
        .test_id("ks-workbench-toggle")
        .anchor_name("ks-workbench-anchor")
        .aria(
            AriaProps::new()
                .role(AriaRole::Button)
                .label("Open workbench controls")
                .expanded(move || tri(open.get())),
        )
        .with(nativeview_view::modifier::focusable())
        .style(move || {
            let theme = use_theme();
            let is_open = open.get();
            let (hover, focus) = (theme.state.hover, theme.border.focus);
            let st = TypedStyle::new()
                .position_relative()
                .min_height_px(28.0)
                .flex_row()
                .align_items(FlexAlign::Center)
                .justify_content(FlexJustify::Center)
                .gap(6.0)
                .padding_xy(8.0, 0.0)
                .radius(theme.radius.sm)
                .bg(if is_open { theme.state.active } else { theme.surface.subtle })
                .border(1.0, if is_open { theme.border.strong } else { theme.border.default })
                .cursor(CursorKind::Pointer)
                .flex_shrink(0.0)
                .transition_colors()
                .duration_ms(u32::from(theme.motion.fast_ms))
                .on_hover_with(|p| p.bg(hover))
                .on_focus_visible_with(|p| p.outline(2.0, focus).outline_offset(1.0));
            if is_open { st.z_index(Layer::Popover.z()) } else { st }
        })
        .on_press(move |_| open.set(!open.get()))
        .child(themed_icon(icons::SLIDERS, 14.0, move |t| {
            if open.get() { t.text.primary } else { t.text.secondary }
        }))
        .child(
            Text(move || copy("Workbench", pseudo_memo.get()))
                .show_on(MediaQuery::min_width(640))
                .style(move || {
                    let theme = use_theme();
                    TypedStyle::new()
                        .font_size(theme.typography.label.size)
                        .font_weight(500)
                        .color(theme.text.primary)
                }),
        );

    Node::new()
        .test_id("ks-workbench")
        .style(TypedStyle::new().position_relative().flex_row().flex_shrink(0.0))
        .on_key(InteractionEvent::KeyDown, move |cx| {
            if open.peek() && matches!(cx.event().key(), "Escape" | "Esc") {
                cx.stop_propagation();
                open.set(false);
            }
        })
        .child(trigger)
        .child(Show::new(
            move || open.get(),
            move || {
                (
                    Node::new()
                        .test_id("ks-workbench-dismiss")
                        .style(
                            TypedStyle::new()
                                .position_fixed()
                                .inset_top_px(0.0)
                                .inset_right_px(0.0)
                                .inset_bottom_px(0.0)
                                .inset_left_px(0.0)
                                .z_index(Layer::Popover.z() - 1),
                        )
                        .on_press(move |_| open.set(false)),
                    Node::new()
                        .test_id("ks-workbench-panel")
                        .aria(AriaProps::new().role(AriaRole::Dialog).label("Workbench"))
                        .with(ScrollProps::new().axes(ScrollAxes::Vertical))
                        .anchor_target("ks-workbench-anchor")
                        .anchor_placement(AnchorPlacement::BottomEnd)
                        .anchor_offset(8.0)
                        .anchor_flip(true)
                        .anchor_shift(true)
                        .style(move || {
                            let theme = use_theme();
                            let safe = use_safe_area_insets();
                            let cs = use_trait::<ContainerSize>();
                            let topbar_h = theme.scaled_control_px(crate::toolbar::TOPBAR_HEIGHT_PX);
                            let max_h = if cs.height > 0.0 {
                                (cs.height - safe.top - safe.bottom - topbar_h - 28.0)
                                    .clamp(180.0, 640.0)
                            } else {
                                640.0
                            };
                            let base_w = (336.0 * theme.text_scale.clamp(1.0, 1.35)).min(420.0);
                            let w = if cs.width > 0.0 {
                                base_w.min((cs.width - safe.left - safe.right - 24.0).max(240.0))
                            } else {
                                base_w
                            };
                            let st = TypedStyle::new()
                                .position_fixed()
                                .width_px(w)
                                .max_height_px(max_h)
                                .overflow_y(Overflow::Auto)
                                .flex_col()
                                .padding(14.0)
                                .radius(theme.radius.lg)
                                .bg(theme.surface.overlay)
                                .border(1.0, theme.border.default)
                                .z_index(Layer::Popover.z())
                                .at(MediaQuery::max_width(420), RowPatch::new().width_px(w.min(304.0)));
                            match theme.elevation.overlay {
                                Some(shadow) => st.box_shadows([shadow]),
                                None => st,
                            }
                        })
                        .child(workbench_panel(handle, pseudo_memo, open)),
                )
            },
        ))
}
