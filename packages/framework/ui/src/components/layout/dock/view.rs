//! Reactive split and tab-group view builders for [`super::DockLayout`].

use std::cell::Cell;
use std::rc::Rc;

use nativeview_abi::{FlexAlign, InteractionEvent};
use nativeview_reactive::{Callback, CopyProp, Memo, StoredValue};
use nativeview_style::TypedStyle;
use nativeview_tables::tables::{AriaOrientation, AriaRole, CursorKind, Display, Overflow};
use nativeview_view::{AnyView, AriaProps, Node};

use crate::components::interactive::{InteractionProps, with_pressable_states};
use crate::components::pan::{PanNodeExt, PanPhase};
use crate::focus::Orientation;
use crate::theme::use_theme;

use super::group::render_group;
use super::ops::collect_group_ids;
use super::state::{
    DockAction, DockGroupId, DockNode, DockSplitId, MAX_DOCK_DEPTH, MAX_SPLIT_RATIO,
    MIN_SPLIT_RATIO,
};
use super::{DockHandle, DockPanelRenderer};

/// Shared render context threaded through recursive [`render_node`] calls.
pub struct DockRenderCtx<K: Clone + Eq + 'static> {
    /// Active dock layout state handle.
    pub dock: DockHandle<K>,
    /// Panel content renderer callback.
    pub render_panel: DockPanelRenderer<K>,
    /// Resize splitter thickness in logical px.
    pub divider_size: CopyProp<f32>,
    /// Keyboard split resize step fraction.
    pub keyboard_step_ratio: CopyProp<f32>,
    /// Optional dock action observer callback.
    pub on_action: Option<Callback<DockAction<K>>>,
}

impl<K: Clone + Eq + 'static> Copy for DockRenderCtx<K> {}

impl<K: Clone + Eq + 'static> Clone for DockRenderCtx<K> {
    #[inline]
    fn clone(&self) -> Self {
        *self
    }
}

impl<K: Clone + Eq + 'static> DockRenderCtx<K> {
    pub(super) fn emit(&self, action: DockAction<K>) {
        if let Some(cb) = self.on_action {
            cb.call(action);
        }
    }
}

/// Recursively renders a [`DockNode`] split or tab group using `ctx`.
pub fn render_node<K: Clone + Eq + 'static>(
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
