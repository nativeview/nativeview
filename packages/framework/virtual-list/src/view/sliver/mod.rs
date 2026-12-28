//! Headless composable [`SliverScrollView`] uniting heterogeneous slivers (`Box`, `StickyHeader`,
//! `List`, `Grid`, `Masonry`, and `Custom`) into one unified scroll container backed by
//! [`crate::SliverCoordinator`].

pub mod builders;
pub mod controller;
pub mod descriptors;
mod engine;
mod items;
mod render;

pub use builders::{
    SliverCustomBuilder, SliverGridBuilder, SliverListBuilder, SliverMasonryBuilder,
};
pub use controller::{SliverController, SliverControllerConfig};
pub use descriptors::Sliver;

use std::sync::Arc;

use nativeview_abi::InteractionEvent;
use nativeview_reactive::{create_effect, untrack};
use nativeview_style::TypedStyle;
use nativeview_tables::layout_ext::LayoutDirection;
use nativeview_tables::tables::{Overflow, OverflowAnchor, Position, Scroll, ScrollAxes};
use nativeview_view::{
    IntoAnyView, ModifierList, Node, OptProp, OptTextProp, ScrollProps, component,
    on_dispatch_batch_end, table_effect,
};

use crate::anchor::UserScrollState;
use crate::layout::{Axis, InlineDirection};
use crate::sticky::StickyMode;
use crate::view::aria::{AriaConfig, build_container_aria};
use crate::view::engine::types::ScrollCommand;
use crate::view::hold::{HoldAxis, hold};
use crate::view::measure::LayoutMark;
use crate::view::rendering::{RowContent, ScrollEdge};
use crate::view::pos_finite;
use crate::view::slot::on_scroll_settled;
use crate::view::sliver::render::{
    build_sliver_boxes, build_sliver_items, build_sliver_sticky_overlay,
};

#[inline]
fn apply_overrides(ctrl: SliverController, axis: Axis, main: Option<f32>, cross: Option<f32>) {
    let m = pos_finite(main).unwrap_or(0.0);
    let c = pos_finite(cross).unwrap_or(0.0);
    if m > 0.0 || c > 0.0 {
        match axis {
            Axis::Vertical => ctrl.on_viewport_layout(c, m, 0),
            Axis::Horizontal => ctrl.on_viewport_layout(m, c, 0),
        }
    }
}

/// Composable Flutter-style unified scroll container backed by [`crate::SliverCoordinator`].
///
/// Combines [`Sliver::box_view`], [`Sliver::sticky_header`], [`Sliver::list`], [`Sliver::grid`],
/// [`Sliver::masonry`], and [`Sliver::custom`] sections into a single scroll container with
/// dynamic `.on_resize(...)` measurement feedback, MVCP anchor preservation, and smooth
/// Push/Stack sticky headers.
#[component]
#[allow(clippy::too_many_arguments)]
pub fn SliverScrollView(
    /// Optional externally created [`SliverController`].
    #[prop(optional, strip_option)]
    controller: Option<SliverController>,
    /// Ordered list of declarative [`Sliver`] sections in this unified scroll timeline.
    #[prop(default)]
    slivers: Vec<Sliver>,
    /// Unified scroll axis (`Vertical` default or `Horizontal`).
    #[prop(default)]
    axis: Axis,
    /// Inline layout direction (`Ltr` default or `Rtl`).
    #[prop(default)]
    direction: InlineDirection,
    /// Main-axis gap inserted between consecutive slivers in logical pixels.
    #[prop(default)]
    sliver_gap: f32,
    /// Leading content padding before sliver `0` in logical pixels.
    #[prop(default)]
    padding_start: f32,
    /// Trailing content padding after the final sliver in logical pixels.
    #[prop(default)]
    padding_end: f32,
    /// Default sticky header collision/stacking mode (`Push` default).
    #[prop(default)]
    sticky_mode: StickyMode,
    /// Symmetric viewport overscan margin in logical pixels (default `240.0`).
    #[prop(default = 240.0f32)]
    overscan_px: f32,
    /// Preserves visible scroll anchor when slivers above the viewport resize (default `true`).
    #[prop(default = true)]
    mvcp_enabled: bool,
    /// What a row shows until its content is mounted (see [`RowContent`] for the platform default).
    /// Ignored when `controller` is set, which carries its own.
    #[prop(default)]
    row_content: RowContent,
    /// What happens when the browser scrolls past the placed rows. Ignored when `controller` is set.
    #[prop(default)]
    scroll_edge: ScrollEdge,
    /// Optional explicit main-axis viewport length override.
    #[prop(default)]
    viewport_override: OptProp<f32>,
    /// Optional explicit cross-axis viewport length override.
    #[prop(default)]
    viewport_cross_override: OptProp<f32>,
    /// Optional WAI-ARIA configuration for the scroll container.
    #[prop(default)]
    aria: AriaConfig,
    /// Optional `test_id` applied to the scroll container and sub-elements.
    #[prop(default)]
    test_id: OptTextProp,
    /// Optional user [`TypedStyle`] merged onto the outer wrapper.
    #[prop(default)]
    nv_style: OptProp<TypedStyle>,
    /// Optional extra [`ModifierList`] attached to the scroll container.
    #[prop(default)]
    with: ModifierList,
) -> impl nativeview_view::View {
    let vp_ov = viewport_override.into_copy();
    let vp_cross_ov = viewport_cross_override.into_copy();
    let nv_style = nv_style.into_copy();

    let base_id: Option<Arc<str>> = untrack(|| test_id.get().map(|s| Arc::from(s.as_ref())));

    let ctrl = match controller {
        Some(existing) => existing,
        None => SliverController::new(SliverControllerConfig {
            axis,
            direction,
            sliver_gap,
            padding_start,
            padding_end,
            sticky_mode,
            overscan_px,
            mvcp_enabled,
            row_content,
            scroll_edge,
        }),
    };

    let cfg = ctrl.config();
    let eff_axis = cfg.axis;
    let eff_dir = cfg.direction;
    let signals = ctrl.signals();

    ctrl.install_slivers(slivers);

    untrack(|| apply_overrides(ctrl, eff_axis, vp_ov.get(), vp_cross_ov.get()));
    create_effect(move || apply_overrides(ctrl, eff_axis, vp_ov.get(), vp_cross_ov.get()));

    let boxes_view = build_sliver_boxes(ctrl, eff_axis, base_id.clone());
    let mark = LayoutMark::new();
    let items_view = build_sliver_items(ctrl, eff_axis, mark, base_id.clone());

    let scrolled = on_scroll_settled(move || {
        // A finger resting on the content has not let go.
        if ctrl.user_scroll_state() != UserScrollState::Dragging {
            ctrl.set_user_scroll_state(UserScrollState::Idle);
        }
    });

    let rows = (boxes_view, items_view).into_any_view();
    let rows = if let Some(placed) = signals.placed {
        hold(
            rows,
            &[HoldAxis {
                axis: eff_axis,
                direction: eff_dir,
                placed,
                viewport: signals.viewport_main,
                frozen: None,
            }],
        )
    } else {
        rows
    };
    let mut canvas = Node::new();
    if let Some(ref id) = base_id {
        canvas = canvas.test_id(format!("{id}-canvas"));
    }
    canvas = canvas
        .style(move || {
            let total = signals.total_extent.get() as f32;
            let base = TypedStyle::new()
                .position(Position::Relative)
                .flex_shrink(0.0);
            match eff_axis {
                Axis::Vertical => base.width_pct(100.0).height_px(total),
                Axis::Horizontal => base.height_pct(100.0).width_px(total),
            }
        })
        .child(rows);

    let scroll_axes = match eff_axis {
        Axis::Vertical => ScrollAxes::Vertical,
        Axis::Horizontal => ScrollAxes::Horizontal,
    };

    let mut scroll_node = Node::new();
    if let Some(ref id) = base_id {
        scroll_node = scroll_node.debug_id(id.to_string()).test_id(id.to_string());
    }
    if let Some(container_aria) = build_container_aria(&aria, eff_axis) {
        scroll_node = scroll_node.aria(container_aria);
    }

    scroll_node = scroll_node
        .with(
            ScrollProps::new()
                .axes(scroll_axes)
                .overflow_anchor(OverflowAnchor::None)
                .restore_scroll(false),
        )
        .with(table_effect(
            move || signals.total_extent.get() as f32,
            move |tx, node, &total| match eff_axis {
                Axis::Vertical => {
                    tx.edit::<Scroll>(node)
                        .virtual_total_height(Some(total))
                        .virtual_total_width(None);
                }
                Axis::Horizontal => {
                    tx.edit::<Scroll>(node)
                        .virtual_total_width(Some(total))
                        .virtual_total_height(None);
                }
            },
        ))
        .with(table_effect(
            move || signals.scroll_cmd.get(),
            |tx, node, &cmd: &ScrollCommand| {
                if cmd.seq != 0 {
                    tx.edit::<Scroll>(node)
                        .requested_scroll_x(cmd.req_x)
                        .requested_scroll_y(cmd.req_y)
                        .requested_scroll_seq(cmd.seq);
                }
            },
        ))
        .with(with)
        .style(move || {
            let mut s = TypedStyle::new()
                .width_pct(100.0)
                .height_pct(100.0)
                .overflow_anchor(OverflowAnchor::None);
            if eff_dir == InlineDirection::Rtl {
                s = s.direction(LayoutDirection::Rtl);
            }
            s
        })
        .with(on_dispatch_batch_end(
            move |id| ctrl.set_post_dispatch_hook(id),
            move || ctrl.flush_pending_measurements(),
        ))
        .on_resize(move |cx| {
            let ev = cx.event();
            let (mut w, mut h) = (ev.width(), ev.height());
            if let Some(m) = pos_finite(untrack(|| vp_ov.get())) {
                match eff_axis {
                    Axis::Vertical => h = m,
                    Axis::Horizontal => w = m,
                }
            }
            if let Some(c) = pos_finite(untrack(|| vp_cross_ov.get())) {
                match eff_axis {
                    Axis::Vertical => w = c,
                    Axis::Horizontal => h = c,
                }
            }
            let now_ms = ev.timestamp().0 / 1_000;
            ctrl.on_viewport_layout(w, h, now_ms);
        })
        .on_scroll(move |cx| {
            let ev = cx.event();
            let now_ms = ev.timestamp().0 / 1_000;
            let offset = match eff_axis {
                Axis::Vertical => f64::from(ev.y()),
                Axis::Horizontal => match eff_dir {
                    InlineDirection::Ltr => f64::from(ev.x()),
                    InlineDirection::Rtl => -f64::from(ev.x()),
                },
            };
            ctrl.on_host_scroll(offset, now_ms);
            scrolled();
        })
        .on_scroll_snap(move |cx| {
            let now_ms = cx.event().timestamp().0 / 1_000;
            ctrl.set_user_scroll_state(UserScrollState::Idle);
            ctrl.tick(now_ms);
        })
        .on_scroll_prepare(move |cx| {
            let ev = cx.event();
            let now_ms = ev.timestamp().0 / 1_000;
            ctrl.on_prepare_rect(ev.x(), ev.y(), ev.width(), ev.height(), now_ms);
        })
        .on_pointer(InteractionEvent::PointerDown, move |_| {
            ctrl.set_user_scroll_state(UserScrollState::Dragging);
        })
        .on_pointer(InteractionEvent::PointerUp, move |_| {
            ctrl.set_user_scroll_state(UserScrollState::Idle);
        })
        .on_pointer(InteractionEvent::PointerCancel, move |_| {
            ctrl.set_user_scroll_state(UserScrollState::Idle);
        })
        .child((canvas, mark.node()));

    let sticky_overlay = build_sliver_sticky_overlay(ctrl, base_id.clone());
    let mut wrapper = Node::new();
    if let Some(ref id) = base_id {
        wrapper = wrapper.test_id(format!("{id}-wrapper"));
    }
    wrapper
        .style(move || {
            let m_ov = pos_finite(vp_ov.get());
            let c_ov = pos_finite(vp_cross_ov.get());
            let base = TypedStyle::new()
                .position(Position::Relative)
                .overflow(Overflow::Hidden);
            let sized = match eff_axis {
                Axis::Vertical => {
                    let s = match c_ov {
                        Some(w) => base.width_px(w),
                        None => base.width_pct(100.0),
                    };
                    match m_ov {
                        Some(h) => s.height_px(h),
                        None => s.height_pct(100.0),
                    }
                }
                Axis::Horizontal => {
                    let s = match c_ov {
                        Some(h) => base.height_px(h),
                        None => base.height_pct(100.0),
                    };
                    match m_ov {
                        Some(w) => s.width_px(w),
                        None => s.width_pct(100.0),
                    }
                }
            };
            nv_style.with(|extra| sized.merge_opt(extra.as_ref()))
        })
        .child((scroll_node, sticky_overlay))
        .into_any_view()
}
