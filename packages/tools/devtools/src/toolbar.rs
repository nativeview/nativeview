//! Top DevTools chrome toolbar (Picker toggle, Elements/Warnings tabs, overlay flags, dock mode
//! switcher for Mode B right/bottom ↔ Mode A detached pop-out, theme toggle, and close button).

use std::collections::BTreeMap;

use nativeview_abi::{FlexAlign, FlexJustify};
use nativeview_primitives::{
    ScrollAffordance, ScrollIntoViewBehavior, ScrollIntoViewController, ScrollIntoViewOptions,
    use_scroll_into_view_controller,
};
use nativeview_reactive::{LocalSignal, Memo, create_effect, on_cleanup, untrack};
use nativeview_style::TypedStyle;
use nativeview_tables::tables::{
    AriaRole, AriaTriState, CursorKind, FlexWrap, Overflow, ScrollAxes, Scrollbars, WhiteSpace,
};
use nativeview_view::{AriaProps, ForKeyed, Node, ScrollProps, Show, Text, View, WhenModifier};

use crate::dock::DevToolsDockMode;
use crate::palette::DevToolsPalette;
use crate::pressable::pressable;
use crate::state::{
    DevToolsState, DevToolsTab, OVERLAY_BOX_MODEL, OVERLAY_PAINT_FLASHES, OVERLAY_PICKER,
    OVERLAY_STACKING, OVERLAY_WARNINGS,
};
use crate::structure::actions::guarded_chip;

const RING_SPACE: f32 = 4.;
const EDGE_FADE: f32 = 20.;
const TAB_GAP: f32 = 4.;
const BUILTINS: [(DevToolsTab, &str); 5] = [
    (DevToolsTab::Elements, "Elements"),
    (DevToolsTab::Reactivity, "Reactivity"),
    (DevToolsTab::A11y, "A11y"),
    (DevToolsTab::Timeline, "Perf"),
    (DevToolsTab::Warnings, "Warnings"),
];

/// Pick and each tab are non-shrinking in both layouts. Their measured
/// widths therefore tell us whether two lines fit without trial reflows.
#[derive(Clone, Copy)]
struct TabWidths {
    available: LocalSignal<f32>,
    items: LocalSignal<BTreeMap<usize, f32>>,
}

impl TabWidths {
    fn new() -> Self {
        Self {
            available: LocalSignal::new(0.),
            items: LocalSignal::new(BTreeMap::new()),
        }
    }

    fn observe(self, index: usize, node: Node) -> Node {
        on_cleanup(move || {
            let _ = self.items.try_write(|items| items.remove(&index));
        });
        node.on_resize(move |cx| {
            let width = cx.event().width();
            self.items.with_mut(|items| {
                items.insert(index, width);
            });
        })
    }

    fn fits_two_lines(self) -> bool {
        let items = self.items.read();
        let Some(pick) = items.get(&0) else {
            return false;
        };
        let available = self.available.get() - 2. * RING_SPACE - pick - TAB_GAP;
        let mut remaining = available;
        let mut wrapped = false;
        for &width in items.values().skip(1) {
            if width > remaining {
                if wrapped || width > available {
                    return false;
                }
                wrapped = true;
                remaining = available;
            }
            remaining -= width + TAB_GAP;
        }
        true
    }
}

/// One scroll policy for toolbar groups and the structural action strip.
pub(crate) fn strip(compact: impl Fn() -> bool + Copy + 'static) -> Node {
    Node::new()
        .with(
            ScrollProps::new()
                .axes(move || {
                    if compact() {
                        ScrollAxes::Horizontal
                    } else {
                        ScrollAxes::None
                    }
                })
                .scrollbars(Scrollbars::Never)
                .fading_edge_length(move || if compact() { EDGE_FADE } else { 0. })
                .scroll_padding_left(EDGE_FADE)
                .scroll_padding_right(EDGE_FADE),
        )
        .with(WhenModifier::new(compact, ScrollAffordance::horizontal))
}

pub(crate) fn strip_style() -> TypedStyle {
    TypedStyle::new()
        .flex_row()
        .flex_shrink(0.)
        .min_width_px(0.)
        .max_width_pct(100.)
        .overflow_x(Overflow::Auto)
        .overflow_y(Overflow::Hidden)
}

fn items(style: TypedStyle, gap: f32) -> TypedStyle {
    style
        .white_space(WhiteSpace::NoWrap)
        .align_items(FlexAlign::Center)
        .gap(gap)
}

pub(crate) fn strip_items(gap: f32) -> Node {
    Node::new().style(items(TypedStyle::new().flex_row().flex_shrink(0.), gap))
}

fn group() -> Node {
    Node::new().style(items(TypedStyle::new().flex_row().flex_shrink(0.), 3.).padding(RING_SPACE))
}

/// Register every control before it can receive focus so its first Tab
/// already has geometry. The scroll padding reserves the faded edges.
fn control(reveal: ScrollIntoViewController, key: impl Into<String>) -> Node {
    Node::new()
        .with(reveal.item(key))
        .on_focus(move |cx| reveal.scroll_to_node(cx.current_target()))
}

fn chip_style(p: DevToolsPalette, active: bool, errors: bool, warnings: bool) -> TypedStyle {
    let (bg, fg, border) = if active {
        (p.accent, p.accent_fg, p.accent)
    } else if errors {
        (p.error_bg, p.error, p.error)
    } else if warnings {
        (p.warn_bg, p.warn, p.warn)
    } else {
        (p.bg_elevated, p.text, p.border)
    };
    TypedStyle::new()
        .flex_shrink(0.)
        .white_space(WhiteSpace::NoWrap)
        .cursor(CursorKind::Pointer)
        .padding_xy(7., 3.)
        .border_radius(5.)
        .border_width(1.)
        .border_color(border)
        .bg(bg)
        .text_color(fg)
        .font_size(11.)
        .font_weight(if active || errors || warnings {
            600
        } else {
            500
        })
}

fn chip_button(
    reveal: ScrollIntoViewController,
    test_id: &'static str,
    label: &'static str,
    active: impl Fn() -> bool + 'static,
    pal: impl Fn() -> DevToolsPalette + Copy + 'static,
    on_press: impl Fn() + Clone + 'static,
) -> Node {
    let node = control(reveal, test_id)
        .test_id(test_id)
        .style(move || chip_style(pal(), active(), false, false));
    pressable(node, AriaRole::Button, label, on_press).child(Text(label))
}

fn tab_key(tab: &DevToolsTab) -> String {
    match tab {
        DevToolsTab::Elements => "elements".into(),
        DevToolsTab::Reactivity => "reactivity".into(),
        DevToolsTab::A11y => "a11y".into(),
        DevToolsTab::Timeline => "timeline".into(),
        DevToolsTab::Warnings => "warnings".into(),
        DevToolsTab::Plugin(id) => format!("plugin-{id}"),
    }
}

fn tab_button(
    state: &DevToolsState,
    pal: impl Fn() -> DevToolsPalette + Copy + 'static,
    reveal: ScrollIntoViewController,
    tab: DevToolsTab,
    title: String,
) -> Node {
    let key = tab_key(&tab);
    let active = state.active_tab;
    let selected = tab.clone();
    let is_active = Memo::new(move || active.with(|current| *current == selected));
    let (a11y, warnings, tree) = (state.a11y, state.warnings, state.tree);
    let accessibility = tab == DevToolsTab::A11y;
    let diagnostics = tab == DevToolsTab::Warnings;
    let node = control(reveal, key.clone())
        .test_id(format!("nv-dt-tab-{key}"))
        .aria(AriaProps::new().selected(move || Some(AriaTriState::from(is_active.get()))))
        .style(move || {
            let error = accessibility && a11y.with(|a| a.error_count > 0);
            let warn = (accessibility && a11y.with(|a| a.warning_count > 0))
                || (diagnostics && warnings.with(|w| !w.is_empty()));
            chip_style(pal(), is_active.get(), error, warn)
        });
    let state = state.clone();
    let action = tab.clone();
    pressable(node, AriaRole::Tab, title.clone(), move || {
        if let DevToolsTab::Plugin(id) = &action {
            state.select_plugin_tab(id);
            return;
        }
        state.active_tab.set(action.clone());
        match action {
            DevToolsTab::Reactivity => state.refresh_reactivity(),
            DevToolsTab::A11y => state.refresh_a11y(),
            DevToolsTab::Timeline => state.refresh_timeline(),
            _ => {}
        }
    })
    .child(Text(move || {
        let count = match tab {
            DevToolsTab::Elements => {
                Some(tree.with(|t| t.as_ref().map_or(0, |t| t.total_live_nodes)) as usize)
            }
            DevToolsTab::A11y => a11y.with(|a| {
                let count = a.error_count + a.warning_count;
                (count > 0).then_some(count as usize)
            }),
            DevToolsTab::Warnings => Some(warnings.with(Vec::len)),
            _ => None,
        };
        count.map_or_else(|| title.clone(), |n| format!("{title} ({n})"))
    }))
}

fn flag_chip(
    reveal: ScrollIntoViewController,
    state: DevToolsState,
    pal: impl Fn() -> DevToolsPalette + Copy + 'static,
    test_id: &'static str,
    label: &'static str,
    bit: u8,
) -> Node {
    let s_chk = state.clone();
    chip_button(
        reveal,
        test_id,
        label,
        move || (s_chk.overlay_flags.get() & bit) != 0,
        pal,
        move || state.toggle_overlay_flag(bit),
    )
}

/// Renders the compact DevTools top chrome bar.
pub(crate) fn toolbar_view(
    state: DevToolsState,
    pal: impl Fn() -> DevToolsPalette + Copy + 'static,
) -> impl View {
    let s_pick = state.clone();
    let s_pick_on = state.clone();
    let tabs = TabWidths::new();
    let dock = state.dock_mode;
    // Keep the number of bands independent of height. In a right dock,
    // use a separate action strip when all tabs fit in at most two lines.
    // Extra plugins then scroll instead of displacing either pane.
    let compact =
        Memo::new(move || dock.get() != DevToolsDockMode::Right || !tabs.fits_two_lines());
    let reveal = use_scroll_into_view_controller(
        ScrollIntoViewOptions::nearest()
            .padding(RING_SPACE)
            .nested(false)
            .behavior(ScrollIntoViewBehavior::Instant),
    );
    let active = state.active_tab;
    let reveal_active = move || {
        if compact.get() {
            active.with(|tab| reveal.scroll_to_id(&tab_key(tab)));
        }
    };
    create_effect(reveal_active);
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

    let mut tab_list = Node::new()
        .test_id("nv-dt-tabs")
        .aria(
            AriaProps::new()
                .role(AriaRole::TabList)
                .label("DevTools panels"),
        )
        .style(move || {
            let style = items(TypedStyle::new().flex_row(), TAB_GAP);
            if compact.get() {
                style.flex_shrink(0.)
            } else {
                style
                    .min_width_px(0.)
                    .flex_shrink(1.)
                    .flex_wrap(FlexWrap::Wrap)
            }
        });
    for (index, (tab, label)) in BUILTINS.into_iter().enumerate() {
        tab_list = tab_list.child(tabs.observe(
            index + 1,
            tab_button(&state, pal, reveal, tab, label.into()),
        ));
    }
    let tab_list = tab_list.child(ForKeyed::new(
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
                .enumerate()
                .collect::<Vec<_>>()
        },
        move |(index, (id, title))| {
            tabs.observe(
                index + 1 + BUILTINS.len(),
                tab_button(&s_plugin_tab, pal, reveal, DevToolsTab::Plugin(id), title),
            )
        },
    ));
    let tools = strip(move || !compact.get())
        .with(reveal.container())
        .style(move || {
            let style = if compact.get() {
                TypedStyle::new().flex_row().flex_shrink(0.).flex_grow(1.)
            } else {
                strip_style().width_pct(100.)
            };
            style
                .align_items(FlexAlign::Center)
                .justify_content(FlexJustify::SpaceBetween)
                .column_gap(4.)
        });
    let controls = strip(move || compact.get())
        .with(reveal.container())
        .on_layout(move |cx| {
            tabs.available.set_if_changed(cx.event().width());
            untrack(reveal_active);
        })
        .style(move || {
            let style = if compact.get() {
                strip_style().align_items(FlexAlign::Center).column_gap(4.)
            } else {
                TypedStyle::new().flex_col().min_width_px(0.)
            };
            style.flex_grow(1.).flex_shrink(1.).flex_basis_px(0.)
        })
        .child(
            Node::new()
                .style(move || {
                    let style = items(TypedStyle::new().flex_row().flex_shrink(0.), TAB_GAP)
                        .align_items(FlexAlign::FlexStart)
                        .padding(RING_SPACE);
                    if compact.get() {
                        style
                    } else {
                        style.max_width_pct(100.)
                    }
                })
                .child(tabs.observe(
                    0,
                    chip_button(
                        reveal,
                        "nv-dt-pick",
                        "Pick",
                        move || (s_pick_on.overlay_flags.get() & OVERLAY_PICKER) != 0,
                        pal,
                        move || s_pick.toggle_overlay_flag(OVERLAY_PICKER),
                    ),
                ))
                .child(tab_list),
        )
        .child(
            tools
                .child(
                    group()
                        .child(flag_chip(
                            reveal,
                            state.clone(),
                            pal,
                            "nv-dt-flag-box",
                            "Box",
                            OVERLAY_BOX_MODEL,
                        ))
                        .child(flag_chip(
                            reveal,
                            state.clone(),
                            pal,
                            "nv-dt-flag-flash",
                            "Flash",
                            OVERLAY_PAINT_FLASHES,
                        ))
                        .child(flag_chip(
                            reveal,
                            state.clone(),
                            pal,
                            "nv-dt-flag-stack",
                            "Stack",
                            OVERLAY_STACKING,
                        ))
                        .child(flag_chip(
                            reveal,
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
                                            .flex_shrink(0.)
                                            .align_items(FlexAlign::Center)
                                            .gap(3.0),
                                    )
                                    .child(guarded_chip(
                                        control(reveal, "nv-dt-undo").test_id("nv-dt-undo"),
                                        "Undo",
                                        "Undo source edit",
                                        false,
                                        (7.0, 3.0, 5.0, 11.0),
                                        move || u_en.source_steps().0,
                                        pal,
                                        move || u_go.undo_source(),
                                    ))
                                    .child(guarded_chip(
                                        control(reveal, "nv-dt-redo").test_id("nv-dt-redo"),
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
                            reveal,
                            "nv-dt-refresh",
                            "Refresh",
                            || false,
                            pal,
                            move || s_refresh.refresh(),
                        )),
                )
                // Dock mode and theme scroll with the other controls.
                .child(
                    group()
                        .child(chip_button(
                            reveal,
                            "nv-dt-dock-right",
                            "Right",
                            move || s_right_on.dock_mode.get() == DevToolsDockMode::Right,
                            pal,
                            move || s_right.set_dock_mode(DevToolsDockMode::Right),
                        ))
                        .child(chip_button(
                            reveal,
                            "nv-dt-dock-bottom",
                            "Bottom",
                            move || s_bottom_on.dock_mode.get() == DevToolsDockMode::Bottom,
                            pal,
                            move || s_bottom.set_dock_mode(DevToolsDockMode::Bottom),
                        ))
                        .child(chip_button(
                            reveal,
                            "nv-dt-dock-detached",
                            "Pop out",
                            move || s_pop_on.dock_mode.get() == DevToolsDockMode::Detached,
                            pal,
                            move || s_pop.set_dock_mode(DevToolsDockMode::Detached),
                        ))
                        .child(
                            pressable(
                                control(reveal, "nv-dt-theme").test_id("nv-dt-theme").style(
                                    move || {
                                        let p = pal();
                                        TypedStyle::new()
                                            .flex_shrink(0.)
                                            .cursor(CursorKind::Pointer)
                                            .padding_xy(6.0, 3.0)
                                            .border_radius(5.0)
                                            .border_width(1.0)
                                            .border_color(p.border)
                                            .bg(p.bg_elevated)
                                            .text_color(p.text_muted)
                                            .font_size(11.0)
                                    },
                                ),
                                AriaRole::Button,
                                "Switch theme",
                                move || {
                                    let cur = untrack(|| s_theme.dark_mode.get());
                                    s_theme.dark_mode.set(!cur);
                                    s_theme.poll_active_plugin();
                                },
                            )
                            .child(Text(move || {
                                if s_theme_lbl.dark_mode.get() {
                                    "Light"
                                } else {
                                    "Dark"
                                }
                            })),
                        ),
                ),
        );

    Node::new()
        .test_id("nv-devtools-toolbar")
        .style(move || {
            let p = pal();
            TypedStyle::new()
                .flex_row()
                .flex_shrink(0.)
                .min_width_px(0.)
                .align_items(FlexAlign::FlexStart)
                .bg(p.bg_subtle)
                .border_width(1.)
                .border_color(p.border)
        })
        .child(controls)
        .child(Show::new(s_close.has_close_callback(), move || {
            let s_c = s_close.clone();
            pressable(
                Node::new()
                    .test_id("nv-dt-close")
                    .style(move || chip_style(pal(), false, false, false).margin(RING_SPACE)),
                AriaRole::Button,
                "Close DevTools",
                move || s_c.close(),
            )
            .child(Text("×"))
        }))
}
