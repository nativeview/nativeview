//! Top DevTools chrome toolbar (Picker toggle, Elements/Warnings tabs, overlay flags, dock mode
//! switcher for Mode B right/bottom ↔ Mode A detached pop-out, theme toggle, and close button).

use nativeview_abi::{ColorRgba, FlexAlign, FlexJustify};
use nativeview_reactive::untrack;
use nativeview_style::TypedStyle;
use nativeview_tables::tables::{CursorKind, FlexWrap};
use nativeview_view::{AnyView, IntoAnyView, Node, Text, View};

use crate::dock::DevToolsDockMode;
use crate::palette::DevToolsPalette;
use crate::state::{
    DevToolsState, DevToolsTab, OVERLAY_BOX_MODEL, OVERLAY_PAINT_FLASHES, OVERLAY_PICKER,
    OVERLAY_STACKING, OVERLAY_WARNINGS,
};

fn chip_button(
    test_id: &'static str,
    label: impl Into<String>,
    active: impl Fn() -> bool + 'static,
    pal: impl Fn() -> DevToolsPalette + Copy + 'static,
    on_press: impl Fn() + 'static,
) -> impl View {
    let text = label.into();
    let active_fg = active;
    Node::new()
        .test_id(test_id)
        .style(move || {
            let p = pal();
            let is_on = active_fg();
            TypedStyle::new()
                .cursor(CursorKind::Pointer)
                .padding_xy(7.0, 3.0)
                .border_radius(5.0)
                .border_width(1.0)
                .border_color(if is_on { p.accent } else { p.border })
                .bg(if is_on { p.accent } else { p.bg_elevated })
                .align_items(FlexAlign::Center)
                .justify_content(FlexJustify::Center)
                .text_color(if is_on { p.accent_fg } else { p.text })
                .font_size(11.0)
                .font_weight(if is_on { 600 } else { 500 })
        })
        .on_press(move |_| on_press())
        .child(Text(text))
}

fn flag_chip(
    state: DevToolsState,
    pal: impl Fn() -> DevToolsPalette + Copy + 'static,
    test_id: &'static str,
    label: &'static str,
    bit: u8,
) -> AnyView {
    let s_chk = state.clone();
    chip_button(
        test_id,
        label,
        move || (s_chk.overlay_flags.get() & bit) != 0,
        pal,
        move || state.toggle_overlay_flag(bit),
    )
    .into_any_view()
}

/// Renders the compact DevTools top chrome bar.
pub(crate) fn toolbar_view(
    state: DevToolsState,
    pal: impl Fn() -> DevToolsPalette + Copy + 'static,
) -> impl View {
    let s_pick = state.clone();
    let s_pick_on = state.clone();
    let s_tab_el = state.clone();
    let s_tab_el_on = state.clone();
    let s_tab_el_cnt = state.clone();
    let s_tab_w = state.clone();
    let s_tab_w_on = state.clone();
    let s_tab_w_cnt = state.clone();
    let s_refresh = state.clone();
    let s_right = state.clone();
    let s_right_on = state.clone();
    let s_bottom = state.clone();
    let s_bottom_on = state.clone();
    let s_pop = state.clone();
    let s_pop_on = state.clone();
    let s_theme = state.clone();
    let s_theme_lbl = state.clone();
    let s_close = state.clone();

    Node::new()
        .test_id("nv-devtools-toolbar")
        .style(move || {
            let p = pal();
            TypedStyle::new()
                .flex_row()
                .flex_wrap(FlexWrap::Wrap)
                .flex_shrink(0.0)
                .align_items(FlexAlign::Center)
                .justify_content(FlexJustify::SpaceBetween)
                .gap(6.0)
                .padding_xy(8.0, 6.0)
                .bg(p.bg_subtle)
                .border_width(1.0)
                .border_color(p.border)
        })
        .child(
            // Left group: Pick + Tabs
            Node::new()
                .style(
                    TypedStyle::new()
                        .flex_row()
                        .flex_wrap(FlexWrap::Wrap)
                        .align_items(FlexAlign::Center)
                        .gap(4.0),
                )
                .child(chip_button(
                    "nv-dt-pick",
                    "Pick",
                    move || (s_pick_on.overlay_flags.get() & OVERLAY_PICKER) != 0,
                    pal,
                    move || s_pick.toggle_overlay_flag(OVERLAY_PICKER),
                ))
                .child(
                    Node::new()
                        .test_id("nv-dt-tab-elements")
                        .style(move || {
                            let p = pal();
                            let active = s_tab_el_on.active_tab.get() == DevToolsTab::Elements;
                            TypedStyle::new()
                                .cursor(CursorKind::Pointer)
                                .padding_xy(8.0, 3.0)
                                .border_radius(5.0)
                                .bg(if active { p.bg_selected } else { ColorRgba::TRANSPARENT })
                                .border_width(1.0)
                                .border_color(if active { p.accent } else { ColorRgba::TRANSPARENT })
                                .text_color(if active { p.text } else { p.text_muted })
                                .font_size(11.0)
                                .font_weight(if active { 600 } else { 500 })
                        })
                        .on_press(move |_| s_tab_el.active_tab.set(DevToolsTab::Elements))
                        .child(Text(move || {
                            let count = s_tab_el_cnt
                                .tree
                                .get()
                                .map_or(0, |t| t.total_live_nodes);
                            format!("Elements ({count})")
                        })),
                )
                .child(
                    Node::new()
                        .test_id("nv-dt-tab-warnings")
                        .style(move || {
                            let p = pal();
                            let active = s_tab_w_on.active_tab.get() == DevToolsTab::Warnings;
                            let has_warn = !s_tab_w_on.warnings.get().is_empty();
                            TypedStyle::new()
                                .cursor(CursorKind::Pointer)
                                .padding_xy(8.0, 3.0)
                                .border_radius(5.0)
                                .bg(if active {
                                    p.bg_selected
                                } else if has_warn {
                                    p.warn_bg
                                } else {
                                    ColorRgba::TRANSPARENT
                                })
                                .border_width(1.0)
                                .border_color(if active {
                                    p.accent
                                } else if has_warn {
                                    p.warn
                                } else {
                                    ColorRgba::TRANSPARENT
                                })
                                .text_color(if has_warn {
                                    p.warn
                                } else if active {
                                    p.text
                                } else {
                                    p.text_muted
                                })
                                .font_size(11.0)
                                .font_weight(if active || has_warn { 600 } else { 500 })
                        })
                        .on_press(move |_| s_tab_w.active_tab.set(DevToolsTab::Warnings))
                        .child(Text(move || {
                            let n = s_tab_w_cnt.warnings.get().len();
                            format!("Warnings ({n})")
                        })),
                ),
        )
        .child(
            // Middle group: Overlay flags + Refresh
            Node::new()
                .style(
                    TypedStyle::new()
                        .flex_row()
                        .flex_wrap(FlexWrap::Wrap)
                        .align_items(FlexAlign::Center)
                        .gap(3.0),
                )
                .child(flag_chip(state.clone(), pal, "nv-dt-flag-box", "Box", OVERLAY_BOX_MODEL))
                .child(flag_chip(state.clone(), pal, "nv-dt-flag-flash", "Flash", OVERLAY_PAINT_FLASHES))
                .child(flag_chip(state.clone(), pal, "nv-dt-flag-stack", "Stack", OVERLAY_STACKING))
                .child(flag_chip(state.clone(), pal, "nv-dt-flag-warn", "Warn", OVERLAY_WARNINGS))
                .child(chip_button(
                    "nv-dt-refresh",
                    "Refresh",
                    || false,
                    pal,
                    move || s_refresh.refresh(),
                )),
        )
        .child(
            // Right group: Dock mode (Right / Bottom / Pop out) + Theme + Close
            Node::new()
                .style(
                    TypedStyle::new()
                        .flex_row()
                        .flex_wrap(FlexWrap::Wrap)
                        .align_items(FlexAlign::Center)
                        .gap(3.0),
                )
                .child(chip_button(
                    "nv-dt-dock-right",
                    "Right",
                    move || s_right_on.dock_mode.get() == DevToolsDockMode::Right,
                    pal,
                    move || s_right.set_dock_mode(DevToolsDockMode::Right),
                ))
                .child(chip_button(
                    "nv-dt-dock-bottom",
                    "Bottom",
                    move || s_bottom_on.dock_mode.get() == DevToolsDockMode::Bottom,
                    pal,
                    move || s_bottom.set_dock_mode(DevToolsDockMode::Bottom),
                ))
                .child(chip_button(
                    "nv-dt-dock-detached",
                    "Pop out",
                    move || s_pop_on.dock_mode.get() == DevToolsDockMode::Detached,
                    pal,
                    move || s_pop.set_dock_mode(DevToolsDockMode::Detached),
                ))
                .child(
                    Node::new()
                        .test_id("nv-dt-theme")
                        .style(move || {
                            let p = pal();
                            TypedStyle::new()
                                .cursor(CursorKind::Pointer)
                                .padding_xy(6.0, 3.0)
                                .border_radius(5.0)
                                .border_width(1.0)
                                .border_color(p.border)
                                .bg(p.bg_elevated)
                                .text_color(p.text_muted)
                                .font_size(11.0)
                        })
                        .on_press(move |_| {
                            let cur = untrack(|| s_theme.dark_mode.get());
                            s_theme.dark_mode.set(!cur);
                        })
                        .child(Text(move || {
                            if s_theme_lbl.dark_mode.get() {
                                "Light"
                            } else {
                                "Dark"
                            }
                        })),
                )
                .child(chip_button(
                    "nv-dt-close",
                    "×",
                    || false,
                    pal,
                    move || s_close.close(),
                )),
        )
}
