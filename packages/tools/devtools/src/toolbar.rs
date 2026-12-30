//! Top DevTools chrome toolbar (Picker toggle, Elements/Warnings tabs, overlay flags, dock mode
//! switcher for Mode B right/bottom ↔ Mode A detached pop-out, theme toggle, and close button).

use nativeview_abi::{FlexAlign, FlexJustify};
use nativeview_reactive::untrack;
use nativeview_style::TypedStyle;
use nativeview_tables::tables::{CursorKind, FlexWrap, Overflow, WhiteSpace};
use nativeview_view::{AnyView, ForKeyed, IntoAnyView, Node, Show, Text, View};

use crate::dock::DevToolsDockMode;
use crate::palette::DevToolsPalette;
use crate::state::{
    DevToolsState, DevToolsTab, OVERLAY_BOX_MODEL, OVERLAY_PAINT_FLASHES, OVERLAY_PICKER,
    OVERLAY_STACKING, OVERLAY_WARNINGS,
};
use crate::structure::actions::guarded_chip;

/// Keep related controls together on a single scrollable line. The outer toolbar can
/// still wrap between groups without taking the entire height of a shallow dock.
pub(crate) fn strip_style() -> TypedStyle {
    TypedStyle::new()
        .flex_row()
        .flex_shrink(0.0)
        .min_width_px(0.0)
        .max_width_pct(100.0)
        .overflow_x(Overflow::Auto)
        .overflow_y(Overflow::Hidden)
}

pub(crate) fn strip_items(gap: f32) -> Node {
    Node::new().style(
        TypedStyle::new()
            .flex_row()
            .flex_shrink(0.0)
            .white_space(WhiteSpace::NoWrap)
            .align_items(FlexAlign::Center)
            .gap(gap),
    )
}

fn group(content: Node) -> Node {
    Node::new().style(strip_style()).child(content)
}

fn chip_button(
    test_id: &'static str,
    label: impl Into<String>,
    active: impl Fn() -> bool + 'static,
    pal: impl Fn() -> DevToolsPalette + Copy + 'static,
    on_press: impl Fn() + 'static,
) -> AnyView {
    nativeview_view::devtools::kit::dt_chip_padded(
        test_id,
        label,
        active,
        move || pal().to_dt_palette(),
        7.0,
        3.0,
        on_press,
    )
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
    let s_tab_r = state.clone();
    let s_tab_r_on = state.clone();
    let s_tab_a = state.clone();
    let s_tab_a_on = state.clone();
    let s_tab_a_cnt = state.clone();
    let s_tab_t = state.clone();
    let s_tab_t_on = state.clone();
    let s_tab_w = state.clone();
    let s_tab_w_on = state.clone();
    let s_tab_w_cnt = state.clone();
    let s_plugins = state.clone();
    let s_plugin_tab = state.clone();
    let s_src_hist = state.clone();
    let s_undo_en = state.clone();
    let s_undo_go = state.clone();
    let s_redo_en = state.clone();
    let s_redo_go = state.clone();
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
        // Left group: Pick + Tabs
        .child(group(
            strip_items(4.0)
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
                                .bg(if active { p.accent } else { p.bg_elevated })
                                .border_width(1.0)
                                .border_color(if active { p.accent } else { p.border })
                                .text_color(if active { p.accent_fg } else { p.text })
                                .font_size(11.0)
                                .font_weight(if active { 600 } else { 500 })
                        })
                        .on_press(move |_| s_tab_el.active_tab.set(DevToolsTab::Elements))
                        .child(Text(move || {
                            let count = s_tab_el_cnt.tree.get().map_or(0, |t| t.total_live_nodes);
                            format!("Elements ({count})")
                        })),
                )
                .child(chip_button(
                    "nv-dt-tab-reactivity",
                    "Reactivity",
                    move || s_tab_r_on.active_tab.get() == DevToolsTab::Reactivity,
                    pal,
                    move || {
                        s_tab_r.active_tab.set(DevToolsTab::Reactivity);
                        s_tab_r.refresh_reactivity();
                    },
                ))
                .child(
                    Node::new()
                        .test_id("nv-dt-tab-a11y")
                        .style(move || {
                            let p = pal();
                            let active = s_tab_a_on.active_tab.get() == DevToolsTab::A11y;
                            let a = s_tab_a_on.a11y.get();
                            let has_err = a.error_count > 0;
                            let has_warn = a.warning_count > 0;
                            TypedStyle::new()
                                .cursor(CursorKind::Pointer)
                                .padding_xy(8.0, 3.0)
                                .border_radius(5.0)
                                .bg(if active {
                                    p.accent
                                } else if has_err {
                                    p.error_bg
                                } else if has_warn {
                                    p.warn_bg
                                } else {
                                    p.bg_elevated
                                })
                                .border_width(1.0)
                                .border_color(if active {
                                    p.accent
                                } else if has_err {
                                    p.error
                                } else if has_warn {
                                    p.warn
                                } else {
                                    p.border
                                })
                                .text_color(if active {
                                    p.accent_fg
                                } else if has_err {
                                    p.error
                                } else if has_warn {
                                    p.warn
                                } else {
                                    p.text
                                })
                                .font_size(11.0)
                                .font_weight(if active || has_err || has_warn {
                                    600
                                } else {
                                    500
                                })
                        })
                        .on_press(move |_| {
                            s_tab_a.active_tab.set(DevToolsTab::A11y);
                            s_tab_a.refresh_a11y();
                        })
                        .child(Text(move || {
                            let a = s_tab_a_cnt.a11y.get();
                            let total = a.error_count + a.warning_count;
                            if total == 0 {
                                "A11y".to_owned()
                            } else {
                                format!("A11y ({total})")
                            }
                        })),
                )
                .child(chip_button(
                    "nv-dt-tab-timeline",
                    "Perf",
                    move || s_tab_t_on.active_tab.get() == DevToolsTab::Timeline,
                    pal,
                    move || {
                        s_tab_t.active_tab.set(DevToolsTab::Timeline);
                        s_tab_t.refresh_timeline();
                    },
                ))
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
                                    p.accent
                                } else if has_warn {
                                    p.warn_bg
                                } else {
                                    p.bg_elevated
                                })
                                .border_width(1.0)
                                .border_color(if active {
                                    p.accent
                                } else if has_warn {
                                    p.warn
                                } else {
                                    p.border
                                })
                                .text_color(if active {
                                    p.accent_fg
                                } else if has_warn {
                                    p.warn
                                } else {
                                    p.text
                                })
                                .font_size(11.0)
                                .font_weight(if active || has_warn { 600 } else { 500 })
                        })
                        .on_press(move |_| s_tab_w.active_tab.set(DevToolsTab::Warnings))
                        .child(Text(move || {
                            let n = s_tab_w_cnt.warnings.get().len();
                            format!("Warnings ({n})")
                        })),
                )
                .child(ForKeyed::new(
                    move || {
                        s_plugins
                            .plugins
                            .get()
                            .into_iter()
                            .filter(|p| {
                                p.has_ui
                                    && p.id != crate::perf::PERF_PLUGIN_ID
                                    && p.id != crate::a11y::OS_A11Y_PLUGIN_ID
                                    && p.id != crate::reactivity::REACTIVE_VALUES_PLUGIN_ID
                            })
                            .map(|p| (p.id, p.title))
                            .collect::<Vec<_>>()
                    },
                    move |(id, title)| {
                        let pid_active = id.clone();
                        let pid_click = id.clone();
                        let s_act = s_plugin_tab.clone();
                        let s_clk = s_plugin_tab.clone();
                        Node::new()
                            .test_id(format!("nv-dt-tab-plugin-{id}"))
                            .style(move || {
                                let p_pal = pal();
                                let active = s_act.active_tab.get()
                                    == DevToolsTab::Plugin(pid_active.clone());
                                TypedStyle::new()
                                    .cursor(CursorKind::Pointer)
                                    .padding_xy(8.0, 3.0)
                                    .border_radius(5.0)
                                    .bg(if active {
                                        p_pal.accent
                                    } else {
                                        p_pal.bg_elevated
                                    })
                                    .border_width(1.0)
                                    .border_color(if active { p_pal.accent } else { p_pal.border })
                                    .text_color(if active { p_pal.accent_fg } else { p_pal.text })
                                    .font_size(11.0)
                                    .font_weight(if active { 600 } else { 500 })
                            })
                            .on_press(move |_| s_clk.select_plugin_tab(&pid_click))
                            .child(Text(title))
                            .into_any_view()
                    },
                )),
        ))
        // Middle group: Overlay flags + Refresh
        .child(group(
            strip_items(3.0)
                .child(flag_chip(
                    state.clone(),
                    pal,
                    "nv-dt-flag-box",
                    "Box",
                    OVERLAY_BOX_MODEL,
                ))
                .child(flag_chip(
                    state.clone(),
                    pal,
                    "nv-dt-flag-flash",
                    "Flash",
                    OVERLAY_PAINT_FLASHES,
                ))
                .child(flag_chip(
                    state.clone(),
                    pal,
                    "nv-dt-flag-stack",
                    "Stack",
                    OVERLAY_STACKING,
                ))
                .child(flag_chip(
                    state.clone(),
                    pal,
                    "nv-dt-flag-warn",
                    "Warn",
                    OVERLAY_WARNINGS,
                ))
                .child(Show::new(
                    move || s_src_hist.has_source(),
                    move || {
                        let u_en = s_undo_en.clone();
                        let u_go = s_undo_go.clone();
                        let r_en = s_redo_en.clone();
                        let r_go = s_redo_go.clone();
                        Node::new()
                            .style(
                                TypedStyle::new()
                                    .flex_row()
                                    .align_items(FlexAlign::Center)
                                    .gap(3.0),
                            )
                            .child(guarded_chip(
                                "nv-dt-undo",
                                "Undo",
                                "Undo source edit",
                                false,
                                (7.0, 3.0, 5.0, 11.0),
                                move || u_en.source_steps().0,
                                pal,
                                move || u_go.undo_source(),
                            ))
                            .child(guarded_chip(
                                "nv-dt-redo",
                                "Redo",
                                "Redo source edit",
                                false,
                                (7.0, 3.0, 5.0, 11.0),
                                move || r_en.source_steps().1,
                                pal,
                                move || r_go.redo_source(),
                            ))
                    },
                ))
                .child(chip_button(
                    "nv-dt-refresh",
                    "Refresh",
                    || false,
                    pal,
                    move || s_refresh.refresh(),
                )),
        ))
        // Right group: Dock mode (Right / Bottom / Pop out) + Theme + Close
        .child(group(
            strip_items(3.0)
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
                            s_theme.poll_active_plugin();
                        })
                        .child(Text(move || {
                            if s_theme_lbl.dark_mode.get() {
                                "Light"
                            } else {
                                "Dark"
                            }
                        })),
                )
                .child(Show::new(s_close.has_close_callback(), move || {
                    let s_c = s_close.clone();
                    chip_button("nv-dt-close", "×", || false, pal, move || s_c.close())
                })),
        ))
}
