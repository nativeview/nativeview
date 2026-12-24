//! Reactive split and tab-group view builders for [`super::DockLayout`].

use std::cell::Cell;
use std::rc::Rc;

use nativeview_abi::{FlexAlign, FlexJustify, InteractionEvent};
use nativeview_reactive::{Callback, CopyProp, Memo, StoredValue};
use nativeview_style::TypedStyle;
use nativeview_tables::tables::{
    AriaOrientation, AriaRole, AriaTriState, CursorKind, Display, Overflow,
};
use nativeview_view::{AnyView, AriaProps, Match, Node, Text};

use crate::components::interactive::{with_pressable_states, InteractionProps};
use crate::components::pan::{PanNodeExt, PanPhase};
use crate::focus::Orientation;
use crate::theme::use_theme;

use super::ops::collect_group_ids;
use super::state::{
    DockAction, DockGroupId, DockNode, DockPanel, DockSplitId, MAX_DOCK_DEPTH, MAX_SPLIT_RATIO,
    MIN_SPLIT_RATIO,
};
use super::{DockHandle, DockPanelRenderer};

pub(super) struct DockRenderCtx<K: Clone + Eq + 'static> {
    pub(super) dock: DockHandle<K>,
    pub(super) render_panel: DockPanelRenderer<K>,
    pub(super) divider_size: CopyProp<f32>,
    pub(super) keyboard_step_ratio: CopyProp<f32>,
    pub(super) on_action: Option<Callback<DockAction<K>>>,
}

impl<K: Clone + Eq + 'static> Copy for DockRenderCtx<K> {}

impl<K: Clone + Eq + 'static> Clone for DockRenderCtx<K> {
    #[inline]
    fn clone(&self) -> Self {
        *self
    }
}

impl<K: Clone + Eq + 'static> DockRenderCtx<K> {
    fn emit(&self, action: DockAction<K>) {
        if let Some(cb) = self.on_action {
            cb.call(action);
        }
    }
}

pub(super) fn render_node<K: Clone + Eq + 'static>(
    ctx: DockRenderCtx<K>,
    base_id: &str,
    node: &DockNode<K>,
    depth: usize,
) -> AnyView {
    if depth > MAX_DOCK_DEPTH {
        return AnyView::empty();
    }
    match node {
        DockNode::Group { id, panels, .. } => render_group(ctx, base_id, *id, panels.clone()),
        DockNode::Split {
            id,
            orientation,
            first,
            second,
            ..
        } => {
            let mut first_groups = Vec::new();
            let mut second_groups = Vec::new();
            collect_group_ids(first, &mut first_groups);
            collect_group_ids(second, &mut second_groups);
            let first_view = render_node(ctx, base_id, first, depth + 1);
            let second_view = render_node(ctx, base_id, second, depth + 1);
            render_split(
                ctx,
                base_id,
                *id,
                *orientation,
                first_groups,
                second_groups,
                first_view,
                second_view,
            )
        }
    }
}

#[inline]
fn apply_split_ratio<K: Clone + Eq + 'static>(
    ctx: DockRenderCtx<K>,
    split_id: DockSplitId,
    target: f32,
) {
    if ctx.dock.set_split_ratio(split_id, target)
        && let Some(actual) = ctx.dock.split_ratio(split_id)
    {
        ctx.emit(DockAction::Resized {
            split: split_id,
            ratio: actual,
        });
    }
}

#[inline]
fn pane_flex_style(grow: f32) -> TypedStyle {
    TypedStyle::new()
        .flex_grow(grow)
        .flex_shrink(1.0)
        .flex_basis_px(0.0)
        .min_width_px(0.0)
        .min_height_px(0.0)
        .overflow_mode(Overflow::Hidden)
}

#[allow(clippy::too_many_arguments)]
fn render_split<K: Clone + Eq + 'static>(
    ctx: DockRenderCtx<K>,
    base_id: &str,
    split_id: DockSplitId,
    orientation: Orientation,
    first_groups: Vec<DockGroupId>,
    second_groups: Vec<DockGroupId>,
    first_view: AnyView,
    second_view: AnyView,
) -> AnyView {
    let is_horiz = orientation == Orientation::Horizontal;
    let axis_extent = Rc::new(Cell::new(800.0_f32));
    let drag_start_ratio = StoredValue::new(0.5_f32);

    let split_dom_id = format!("{base_id}-split-{}", split_id.0);
    let first_pane_dom_id = format!("{base_id}-pane-{}-first", split_id.0);
    let second_pane_dom_id = format!("{base_id}-pane-{}-second", split_id.0);
    let divider_dom_id = format!("{base_id}-divider-{}", split_id.0);

    let first_groups_rc = Rc::new(first_groups);
    let second_groups_rc = Rc::new(second_groups);

    let fg1 = Rc::clone(&first_groups_rc);
    let sg1 = Rc::clone(&second_groups_rc);
    let first_style = Memo::new(move || {
        let _ = ctx.dock.maximize_rev_signal().get();
        if let Some(mg) = ctx.dock.maximized_group() {
            if sg1.contains(&mg) {
                return TypedStyle::new().display(Display::None);
            }
            if fg1.contains(&mg) {
                return pane_flex_style(1.0);
            }
        }
        let _ = ctx.dock.ratio_rev_signal().get();
        pane_flex_style(ctx.dock.split_ratio(split_id).unwrap_or(0.5))
    });

    let fg2 = Rc::clone(&first_groups_rc);
    let sg2 = Rc::clone(&second_groups_rc);
    let second_style = Memo::new(move || {
        let _ = ctx.dock.maximize_rev_signal().get();
        if let Some(mg) = ctx.dock.maximized_group() {
            if fg2.contains(&mg) {
                return TypedStyle::new().display(Display::None);
            }
            if sg2.contains(&mg) {
                return pane_flex_style(1.0);
            }
        }
        let _ = ctx.dock.ratio_rev_signal().get();
        let ratio = ctx.dock.split_ratio(split_id).unwrap_or(0.5);
        pane_flex_style((1.0 - ratio).max(0.0))
    });

    let divider_aria = AriaProps::new()
        .role(AriaRole::Separator)
        .label(if is_horiz {
            "Resize horizontal dock split"
        } else {
            "Resize vertical dock split"
        })
        .controls(first_pane_dom_id.clone())
        .orientation(if is_horiz {
            AriaOrientation::Vertical
        } else {
            AriaOrientation::Horizontal
        })
        .value_min(Some(MIN_SPLIT_RATIO * 100.0))
        .value_max(Some(MAX_SPLIT_RATIO * 100.0))
        .value_now(move || {
            let _ = ctx.dock.ratio_rev_signal().get();
            Some((ctx.dock.split_ratio(split_id).unwrap_or(0.5) * 100.0).round())
        })
        .value_text(move || {
            let _ = ctx.dock.ratio_rev_signal().get();
            let pct = (ctx.dock.split_ratio(split_id).unwrap_or(0.5) * 100.0).round() as i32;
            Some(format!("{pct}%"))
        });

    let extent_for_layout = Rc::clone(&axis_extent);
    let extent_for_pan = Rc::clone(&axis_extent);
    let fg_div = first_groups_rc;
    let sg_div = second_groups_rc;

    let divider = Node::new()
        .debug_id(divider_dom_id.clone())
        .test_id(divider_dom_id)
        .aria(divider_aria)
        .with(InteractionProps::new().focusable(true).tab_index(0i16))
        .style(move || {
            let _ = ctx.dock.maximize_rev_signal().get();
            if let Some(mg) = ctx.dock.maximized_group()
                && (fg_div.contains(&mg) || sg_div.contains(&mg))
            {
                return TypedStyle::new().display(Display::None);
            }
            let theme = use_theme();
            let ds = ctx.divider_size.get().max(2.0);
            let mut sb = with_pressable_states(
                TypedStyle::new()
                    .flex_shrink(0.0)
                    .capture_on_primary_down()
                    .background(theme.border.default)
                    .cursor(if is_horiz {
                        CursorKind::ColResize
                    } else {
                        CursorKind::RowResize
                    }),
                &theme,
                theme.border.default,
                false,
            );
            sb = if is_horiz {
                sb.width_px(ds).height_pct(100.0)
            } else {
                sb.height_px(ds).width_pct(100.0)
            };
            sb
        })
        .on_pan(move |ev| match ev.phase {
            PanPhase::Start => {
                drag_start_ratio.set(ctx.dock.split_ratio(split_id).unwrap_or(0.5));
            }
            PanPhase::Move => {
                let ds = ctx.divider_size.get().max(2.0);
                let usable = (extent_for_pan.get() - ds).max(1.0);
                let delta = if is_horiz { ev.total_dx } else { ev.total_dy };
                if delta.is_finite() {
                    apply_split_ratio(ctx, split_id, drag_start_ratio.get() + delta / usable);
                }
            }
            PanPhase::Cancel => apply_split_ratio(ctx, split_id, drag_start_ratio.get()),
            PanPhase::End => {}
        })
        .on_key(InteractionEvent::KeyDown, move |ev_cx| {
            let key = ev_cx.event().key();
            let step = ctx.keyboard_step_ratio.get().clamp(0.01, 0.25);
            let cur = ctx.dock.split_ratio(split_id).unwrap_or(0.5);
            let next = match (is_horiz, key) {
                (true, "ArrowLeft") | (false, "ArrowUp") => Some(cur - step),
                (true, "ArrowRight") | (false, "ArrowDown") => Some(cur + step),
                (_, "Home") => Some(MIN_SPLIT_RATIO),
                (_, "End") => Some(MAX_SPLIT_RATIO),
                _ => None,
            };
            if let Some(target) = next {
                ev_cx.prevent_default();
                ev_cx.stop_propagation();
                apply_split_ratio(ctx, split_id, target);
            }
        });

    AnyView::new(
        Node::new()
            .debug_id(split_dom_id.clone())
            .test_id(split_dom_id)
            .style(move || {
                let base = if is_horiz {
                    TypedStyle::new().flex_row().align_items(FlexAlign::Stretch)
                } else {
                    TypedStyle::new().flex_col().align_items(FlexAlign::Stretch)
                };
                base.width_pct(100.0)
                    .height_pct(100.0)
                    .min_width_px(0.0)
                    .min_height_px(0.0)
            })
            .on_layout(move |ev_cx| {
                let ev = ev_cx.event();
                let ext = if is_horiz { ev.width() } else { ev.height() };
                if ext.is_finite() && ext > 0.0 {
                    extent_for_layout.set(ext);
                }
            })
            .child(
                Node::new()
                    .debug_id(first_pane_dom_id.clone())
                    .test_id(first_pane_dom_id)
                    .style(first_style)
                    .child(first_view),
            )
            .child(divider)
            .child(
                Node::new()
                    .debug_id(second_pane_dom_id.clone())
                    .test_id(second_pane_dom_id)
                    .style(second_style)
                    .child(second_view),
            ),
    )
}

pub(super) fn render_group<K: Clone + Eq + 'static>(
    ctx: DockRenderCtx<K>,
    base_id: &str,
    group_id: DockGroupId,
    panels: Vec<DockPanel<K>>,
) -> AnyView {
    let group_dom_id = format!("{base_id}-group-{}", group_id.0);
    let tablist_dom_id = format!("{base_id}-tablist-{}", group_id.0);
    let tablist_label = format!("Dock group {} panels", group_id.0);
    let tabpanel_dom_id = format!("{base_id}-panel-{}", group_id.0);
    let max_btn_dom_id = format!("{base_id}-maximize-{}", group_id.0);
    let panel_count = panels.len();

    let active_idx_memo = Memo::new(move || {
        let _ = ctx.dock.tab_rev_signal().get();
        ctx.dock.active_tab_index(group_id)
    });

    let is_group_maximized = Memo::new(move || {
        let _ = ctx.dock.maximize_rev_signal().get();
        ctx.dock.maximized_group() == Some(group_id)
    });

    let active_tab_id_prefix = format!("{base_id}-tab-{}-", group_id.0);
    let active_tab_id_for_panel = active_tab_id_prefix.clone();

    let mut tab_nodes: Vec<AnyView> = Vec::with_capacity(panel_count);
    for (idx, panel) in panels.iter().enumerate() {
        let tab_dom_id = format!("{active_tab_id_prefix}{idx}");
        let close_dom_id = format!("{base_id}-close-{}-{idx}", group_id.0);
        let panel_id = panel.id.clone();
        let panel_id_for_key_close = panel.id.clone();
        let panel_id_for_close = panel.id.clone();
        let panel_title = panel.title.clone();
        let close_label = format!("Close {}", panel.title);
        let closable = panel.closable;
        let controls_panel_id = tabpanel_dom_id.clone();

        let is_active = Memo::new(move || active_idx_memo.get() == idx);

        let tab_btn = Node::new()
            .debug_id(tab_dom_id.clone())
            .test_id(tab_dom_id)
            .aria(
                AriaProps::new()
                    .role(AriaRole::Tab)
                    .selected(move || {
                        Some(if is_active.get() {
                            AriaTriState::True
                        } else {
                            AriaTriState::False
                        })
                    })
                    .controls(controls_panel_id),
            )
            .with(
                InteractionProps::new()
                    .focusable(true)
                    .tab_index(move || if is_active.get() { 0i16 } else { -1i16 }),
            )
            .style(move || {
                let theme = use_theme();
                let active = is_active.get();
                let bg = if active {
                    theme.surface.base
                } else {
                    theme.surface.subtle
                };
                with_pressable_states(
                    TypedStyle::new()
                        .flex_row()
                        .align_items(FlexAlign::Center)
                        .padding_xy(theme.spacing.sm, theme.spacing.xs)
                        .background(bg)
                        .cursor(CursorKind::Pointer)
                        .font_size(theme.typography.label.size)
                        .color(if active {
                            theme.text.primary
                        } else {
                            theme.text.secondary
                        }),
                    &theme,
                    bg,
                    false,
                )
            })
            .on_press(move |_| {
                if ctx.dock.select_tab(group_id, idx) {
                    ctx.emit(DockAction::Activated {
                        group: group_id,
                        panel: panel_id.clone(),
                    });
                }
            })
            .on_key(InteractionEvent::KeyDown, move |ev_cx| {
                let ev = ev_cx.event();
                if ev.is_composing() || ev.meta() || ev.alt() {
                    return;
                }
                let key = ev.key();
                if closable
                    && ((key == "Delete" && !ev.ctrl())
                        || ((key == "w" || key == "W") && ev.ctrl()))
                {
                    ev_cx.prevent_default();
                    ev_cx.stop_propagation();
                    if ctx.dock.close_panel(&panel_id_for_key_close) {
                        ctx.emit(DockAction::Closed {
                            panel: panel_id_for_key_close.clone(),
                        });
                    }
                    return;
                }
                if ev.ctrl() {
                    return;
                }
                let cur = ctx.dock.active_tab_index(group_id);
                let next_idx = match key {
                    "ArrowRight" if panel_count > 1 => Some((cur + 1) % panel_count),
                    "ArrowLeft" if panel_count > 1 => Some((cur + panel_count - 1) % panel_count),
                    "Home" => Some(0),
                    "End" if panel_count > 0 => Some(panel_count - 1),
                    _ => None,
                };
                if let Some(target_idx) = next_idx {
                    ev_cx.prevent_default();
                    ev_cx.stop_propagation();
                    if ctx.dock.select_tab(group_id, target_idx)
                        && let Some(pid) = ctx.dock.active_panel(group_id)
                    {
                        ctx.emit(DockAction::Activated {
                            group: group_id,
                            panel: pid,
                        });
                    }
                }
            })
            .child(Text(panel_title));

        let mut tab_item = Node::new()
            .aria(AriaProps::new().role(AriaRole::Presentation))
            .style(move || {
                let theme = use_theme();
                let bg = if is_active.get() {
                    theme.surface.base
                } else {
                    theme.surface.subtle
                };
                TypedStyle::new()
                    .flex_row()
                    .align_items(FlexAlign::Center)
                    .gap(2.0)
                    .background(bg)
            })
            .child(tab_btn);

        if closable {
            let close_btn = Node::new()
                .debug_id(close_dom_id.clone())
                .test_id(close_dom_id)
                .aria(AriaProps::new().role(AriaRole::Button).label(close_label))
                .with(InteractionProps::new().focusable(true).tab_index(-1i16))
                .style(move || {
                    let theme = use_theme();
                    with_pressable_states(
                        TypedStyle::new()
                            .padding_xy(4.0, 2.0)
                            .border_radius(theme.radius.sm)
                            .cursor(CursorKind::Pointer)
                            .font_size(theme.typography.caption.size)
                            .color(theme.text.tertiary),
                        &theme,
                        theme.surface.subtle,
                        false,
                    )
                })
                .on_press(move |ev_cx| {
                    ev_cx.stop_propagation();
                    if ctx.dock.close_panel(&panel_id_for_close) {
                        ctx.emit(DockAction::Closed {
                            panel: panel_id_for_close.clone(),
                        });
                    }
                })
                .child(Text("×"));
            tab_item = tab_item.child(close_btn);
        }
        tab_nodes.push(AnyView::new(tab_item));
    }

    let maximize_btn = Node::new()
        .debug_id(max_btn_dom_id.clone())
        .test_id(max_btn_dom_id)
        .aria(
            AriaProps::new()
                .role(AriaRole::Button)
                .label(move || {
                    Some(if is_group_maximized.get() {
                        "Restore dock group"
                    } else {
                        "Maximize dock group"
                    })
                })
                .pressed(move || {
                    Some(if is_group_maximized.get() {
                        AriaTriState::True
                    } else {
                        AriaTriState::False
                    })
                }),
        )
        .with(InteractionProps::new().focusable(true).tab_index(0i16))
        .style(move || {
            let theme = use_theme();
            with_pressable_states(
                TypedStyle::new()
                    .padding_xy(theme.spacing.xs, 2.0)
                    .border_radius(theme.radius.sm)
                    .cursor(CursorKind::Pointer)
                    .font_size(theme.typography.caption.size)
                    .color(theme.text.tertiary),
                &theme,
                theme.surface.subtle,
                false,
            )
        })
        .on_press(move |_| {
            if ctx.dock.toggle_maximize(group_id) {
                ctx.emit(DockAction::Maximized {
                    group: ctx.dock.maximized_group(),
                });
            }
        })
        .child(Match::new(is_group_maximized, |&maximized| {
            if maximized {
                AnyView::new(Text("Restore"))
            } else {
                AnyView::new(Text("Maximize"))
            }
        }));

    let mut tablist = Node::new()
        .debug_id(tablist_dom_id.clone())
        .test_id(tablist_dom_id)
        .aria(
            AriaProps::new()
                .role(AriaRole::TabList)
                .label(tablist_label)
                .orientation(AriaOrientation::Horizontal),
        )
        .with(InteractionProps::new().roving_focus_group(true))
        .style(move || {
            let theme = use_theme();
            TypedStyle::new()
                .flex_row()
                .align_items(FlexAlign::Center)
                .gap(2.0)
                .flex_grow(1.0)
                .min_width_px(0.0)
                .overflow_mode(Overflow::Hidden)
                .background(theme.surface.subtle)
        });
    for tab in tab_nodes {
        tablist = tablist.child(tab);
    }

    let header = Node::new()
        .style(move || {
            let theme = use_theme();
            TypedStyle::new()
                .flex_row()
                .align_items(FlexAlign::Center)
                .justify_content(FlexJustify::SpaceBetween)
                .width_pct(100.0)
                .flex_shrink(0.0)
                .padding_xy(theme.spacing.xs, 0.0)
                .background(theme.surface.subtle)
                .border_width(1.0)
                .border_color(theme.border.subtle)
        })
        .child(tablist)
        .child(maximize_btn);

    let panels_for_body = panels;
    let active_panel_memo = Memo::new(move || {
        let idx = active_idx_memo.get();
        panels_for_body.get(idx).map(|p| p.id.clone())
    });

    let body = Node::new()
        .debug_id(tabpanel_dom_id.clone())
        .test_id(tabpanel_dom_id)
        .aria(
            AriaProps::new()
                .role(AriaRole::TabPanel)
                .labelled_by(move || {
                    Some(format!("{active_tab_id_for_panel}{}", active_idx_memo.get()))
                }),
        )
        .with(InteractionProps::new().focusable(true).tab_index(0i16))
        .style(move || {
            let theme = use_theme();
            TypedStyle::new()
                .flex_col()
                .flex_grow(1.0)
                .width_pct(100.0)
                .min_width_px(0.0)
                .min_height_px(0.0)
                .overflow_mode(Overflow::Hidden)
                .background(theme.surface.base)
        })
        .child(Match::new(active_panel_memo, move |maybe_id| match maybe_id {
            Some(pid) => ctx.render_panel.render(pid.clone()),
            None => AnyView::empty(),
        }));

    AnyView::new(
        Node::new()
            .debug_id(group_dom_id.clone())
            .test_id(group_dom_id)
            .style(move || {
                let theme = use_theme();
                TypedStyle::new()
                    .flex_col()
                    .width_pct(100.0)
                    .height_pct(100.0)
                    .min_width_px(0.0)
                    .min_height_px(0.0)
                    .overflow_mode(Overflow::Hidden)
                    .background(theme.surface.base)
            })
            .child(header)
            .child(body),
    )
}
