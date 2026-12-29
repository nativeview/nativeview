//! Composable [`ScrollArea`] with `Auto | Always | Never | ThinOverlay` scrollbars.
//!
//! In `ThinOverlay` mode (default), hides native viewport scrollbars and renders thin pill thumbs
//! over `PointerEvents::None` sibling overlays strictly outside any `fading_edge_length` mask:
//! touch gestures pass straight through to `viewport`'s `CoreRecognizer::ScrollDrag`, while
//! fine-pointer hover/jump/1:1 drag run in a pre-dispatch `ViewInputInterceptor` with real W3C
//! pointer capture, inverse-transform + ancestor-scroll local mapping, and gesture-correlated
//! `Press` suppression. Fades on idle (`800ms`, zero-alloc `FrameJob`, instant under
//! `ReducedMotion`), flips vertical thumb side in RTL, and defaults `overscroll_behavior_x` to
//! `Contain`.

mod ancestors;
#[doc(hidden)]
pub mod interceptor;
pub mod state;

use std::rc::Rc;

use nativeview_interop::traits::CanHover;
use nativeview_primitives::ScrollAffordance;
use nativeview_reactive::{LocalSignal, Memo, StoredValue, create_effect, untrack};
use nativeview_store::Length;
use nativeview_style::{StyleSpec, TypedStyle, tw};
use nativeview_tables::LayoutDirection;
use nativeview_tables::tables::{
    Interaction, Layout, OverscrollBehavior, PointerCaptureMode, PointerEvents, Position, Scroll,
    ScrollAxes, Visual,
};
use nativeview_view::{
    AnyView, FrameJobHandle, ModifierList, Node, NodeRef, OptProp, OptTextProp, Prop, ScrollProps,
    View, component, register_frame_job, table_effect, table_fn, use_node_rect, use_node_ref,
};

use self::interceptor::{IdleFadeJob, ScrollAreaHookMod, ThumbDragMeta};
pub use self::state::{
    DEFAULT_SCROLLBAR_IDLE_MS, ScrollAreaScrollbar, ScrollAreaState, ScrollThumbMetrics,
    THIN_THUMB_HOVER_PX, THIN_THUMB_MIN_LEN_PX, THIN_THUMB_REST_PX, THIN_TRACK_HIT_PX,
    THIN_TRACK_INSET_PX,
};
use crate::parts::{ReducedMotion, Rgba, use_instance_id, use_is_rtl, use_trait};
use crate::theme::use_theme;

/// Composable scroll container with thin overlay pill thumbs over transparent pass-through tracks,
/// fading-edge clearance, RTL side placement, native viewport touch scrolling, and back-swipe
/// containment.
#[component]
#[allow(clippy::too_many_arguments)]
pub fn ScrollArea(
    #[prop(default = ScrollAxes::Vertical)] axes: Prop<ScrollAxes>,
    #[prop(default = ScrollAreaScrollbar::ThinOverlay)] scrollbars: Prop<ScrollAreaScrollbar>,
    #[prop(default)] overscroll_x: OptProp<OverscrollBehavior>,
    #[prop(default)] overscroll_y: OptProp<OverscrollBehavior>,
    #[prop(default = 0.0)] fading_edge_length: Prop<f32>,
    #[prop(default = 0.0)] scroll_padding: Prop<f32>,
    #[prop(default = true)] bounce: Prop<bool>,
    #[prop(default = true)] reserve_scrollbar_gutter: Prop<bool>,
    #[prop(default = false)] horizontal_affordance: Prop<bool>,
    #[prop(default)] direction: OptProp<LayoutDirection>,
    #[prop(optional, strip_option)] viewport_ref: Option<NodeRef>,
    #[prop(default)] test_id: OptTextProp,
    #[prop(default)] class: Prop<StyleSpec>,
    #[prop(default)] nv_style: OptProp<TypedStyle>,
    #[prop(default)] with: ModifierList,
    children: AnyView,
) -> impl View {
    let (axes_copy, bars_copy, ob_x_copy, ob_y_copy) = (
        axes.into_copy(),
        scrollbars.into_copy(),
        overscroll_x.into_copy(),
        overscroll_y.into_copy(),
    );
    let (fade_copy, pad_copy, bounce_copy, reserve_gutter_copy, afford_copy) = (
        fading_edge_length.into_copy(),
        scroll_padding.into_copy(),
        bounce.into_copy(),
        reserve_scrollbar_gutter.into_copy(),
        horizontal_affordance.into_copy(),
    );
    let (dir_copy, class_copy, nv_style_copy) = (
        direction.into_copy(),
        class.into_copy(),
        nv_style.into_copy(),
    );
    let tid_str = untrack(|| test_id.get()).map(std::borrow::Cow::into_owned);
    let base_id = use_instance_id("nv-scroll-area", tid_str.as_deref());
    let (viewport_id, v_track_id, v_thumb_id, h_track_id, h_thumb_id) = (
        format!("{base_id}-viewport"),
        format!("{base_id}-v-track"),
        format!("{base_id}-v-thumb"),
        format!("{base_id}-h-track"),
        format!("{base_id}-h-thumb"),
    );

    let vp_ref = viewport_ref.unwrap_or_else(use_node_ref);
    let vp_rect = use_node_rect(vp_ref);
    let can_hover_sig = LocalSignal::new(untrack(use_trait::<CanHover>));
    let state = LocalSignal::new(untrack(|| {
        let mut s = ScrollAreaState::new(axes_copy.get(), bars_copy.get());
        s.is_rtl = use_is_rtl(dir_copy.get());
        s.coarse_touch = !can_hover_sig.get();
        s
    }));
    let pending_seek = StoredValue::new((Option::<f32>::None, Option::<f32>::None));
    let seek_ver = LocalSignal::new(0u32);
    let idle_job = register_frame_job(IdleFadeJob { state });
    let drag = StoredValue::new(ThumbDragMeta::default());

    create_effect(move || {
        let ax = axes_copy.get();
        let mode = bars_copy.get();
        let rtl = use_is_rtl(dir_copy.get());
        let rect = vp_rect.get();
        let can_hover = use_trait::<CanHover>();
        can_hover_sig.set(can_hover);
        state.with_mut(|s| {
            s.axes = ax;
            s.mode = mode;
            s.is_rtl = rtl;
            if can_hover {
                s.coarse_touch = false;
            } else {
                s.coarse_touch = true;
                s.v_hovered = false;
                s.h_hovered = false;
            }
            if let Some(r) = rect {
                s.set_viewport(r.width, r.height);
            }
        });
    });

    let idle_for_seek = idle_job.clone();
    let schedule_idle_fade = move |job: &Option<FrameJobHandle>| {
        if !state.with_untracked(|s| s.mode.uses_thin_overlay()) {
            return;
        }
        if let Some(h) = job.as_ref() {
            h.request_after(DEFAULT_SCROLLBAR_IDLE_MS as u32);
        }
    };

    let seek_axis: Rc<dyn Fn(bool, f32)> = Rc::new(move |vertical: bool, target: f32| {
        let _ = pending_seek.try_write(|(rx, ry)| {
            if vertical {
                *ry = Some(target);
            } else {
                *rx = Some(target);
            }
        });
        seek_ver.with_mut(|v| *v = v.wrapping_add(1).max(1));
        state.with_mut(|s| {
            if vertical {
                s.scroll_y = target;
            } else {
                s.scroll_x = target;
            }
            s.scroll_active = true;
        });
        schedule_idle_fade(&idle_for_seek);
    });

    let seek_mod = table_effect(
        Prop::Derived(Box::new(move || seek_ver.get())),
        move |tx, node, &ver: &u32| {
            if ver == 0 {
                return;
            }
            let (rx, ry) = pending_seek
                .try_write(std::mem::take)
                .unwrap_or((None, None));
            if rx.is_none() && ry.is_none() {
                return;
            }
            let next_seq = tx
                .store()
                .try_row::<Scroll>(node)
                .map_or(0, |sc| sc.requested_scroll_seq())
                .wrapping_add(1)
                .max(1);
            tx.edit::<Scroll>(node)
                .requested_scroll_x(rx)
                .requested_scroll_y(ry)
                .requested_scroll_seq(next_seq);
        },
    );

    let scroll_props = ScrollProps::new()
        .axes(Prop::Derived(Box::new(move || axes_copy.get())))
        .scrollbars(Prop::Derived(Box::new(move || {
            bars_copy.get().to_core_scrollbars()
        })))
        .overscroll_behavior_x(Prop::Derived(Box::new(move || {
            ob_x_copy.get().unwrap_or_else(|| {
                if axes_copy.get().allow().0 {
                    OverscrollBehavior::Contain
                } else {
                    OverscrollBehavior::Auto
                }
            })
        })))
        .overscroll_behavior_y(Prop::Derived(Box::new(move || {
            ob_y_copy.get().unwrap_or(OverscrollBehavior::Auto)
        })))
        .fading_edge_length(Prop::Derived(Box::new(move || fade_copy.get())))
        .scroll_padding_top(Prop::Derived(Box::new(move || pad_copy.get())))
        .scroll_padding_right(Prop::Derived(Box::new(move || pad_copy.get())))
        .scroll_padding_bottom(Prop::Derived(Box::new(move || pad_copy.get())))
        .scroll_padding_left(Prop::Derived(Box::new(move || pad_copy.get())))
        .bounce(Prop::Derived(Box::new(move || bounce_copy.get())));

    let gutter_memo = Memo::new(move || {
        if !reserve_gutter_copy.get() {
            return (0.0f32, false);
        }
        let ts = use_theme().text_scale;
        state.with(|s| (s.inline_end_gutter_px(ts), s.is_rtl))
    });
    let gutter_mod = table_effect(
        Prop::Derived(Box::new(move || gutter_memo.get())),
        |tx, node, &(gutter_px, is_rtl): &(f32, bool)| {
            let row = tx.edit::<Layout>(node);
            if gutter_px > 0.0 {
                if is_rtl {
                    row.padding_left(Length::points(gutter_px))
                        .padding_right(Length::points(0.0));
                } else {
                    row.padding_right(Length::points(gutter_px))
                        .padding_left(Length::points(0.0));
                }
            } else {
                row.padding_left(Length::points(0.0))
                    .padding_right(Length::points(0.0));
            }
        },
    );

    let idle_for_scroll = idle_job.clone();
    let mut viewport = Node::new()
        .test_id(viewport_id)
        .node_ref(vp_ref)
        .with(scroll_props)
        .with(seek_mod)
        .with(gutter_mod)
        .style(move || {
            let mut s = TypedStyle::col()
                .width_pct(100.0)
                .height_pct(100.0)
                .min_width_px(0.0)
                .min_height_px(0.0);
            if let Some(d) = dir_copy.get() {
                s = s.direction(d);
            }
            s
        })
        .on_resize(move |cx| {
            let ev = cx.event();
            state.with_mut(|s| s.set_viewport(ev.width(), ev.height()));
        })
        .on_scroll(move |cx| {
            let ev = cx.event();
            state.with_mut(|s| s.on_scroll(ev.x(), ev.y(), ev.width(), ev.height()));
            schedule_idle_fade(&idle_for_scroll);
        })
        .child(children);
    if untrack(|| afford_copy.get()) {
        viewport = viewport.with(ScrollAffordance::horizontal());
    }

    let v_track_static = table_fn(|tx, node| {
        tx.edit::<Layout>(node)
            .position(Position::Absolute)
            .inset_top(Length::points(0.0))
            .inset_bottom(Length::points(0.0))
            .width(Length::points(THIN_TRACK_HIT_PX));
        tx.edit::<Interaction>(node)
            .pointer_events(Some(PointerEvents::None));
    });
    let h_track_static = table_fn(|tx, node| {
        tx.edit::<Layout>(node)
            .position(Position::Absolute)
            .inset_left(Length::points(0.0))
            .inset_right(Length::points(0.0))
            .inset_bottom(Length::points(0.0))
            .height(Length::points(THIN_TRACK_HIT_PX));
        tx.edit::<Interaction>(node)
            .pointer_events(Some(PointerEvents::None));
    });
    let v_track_side = table_effect(
        Prop::Derived(Box::new(move || state.with(|s| s.vertical_on_left()))),
        |tx, node, &on_left| {
            tx.edit::<Layout>(node)
                .inset_left(if on_left {
                    Length::points(0.0)
                } else {
                    Length::AUTO
                })
                .inset_right(if on_left {
                    Length::AUTO
                } else {
                    Length::points(0.0)
                });
        },
    );
    let thumb_pt_v = table_fn(|tx, node| {
        tx.edit::<Interaction>(node)
            .pointer_events(Some(PointerEvents::None))
            .capture_mode(PointerCaptureMode::None);
    });
    let thumb_pt_h = table_fn(|tx, node| {
        tx.edit::<Interaction>(node)
            .pointer_events(Some(PointerEvents::None))
            .capture_mode(PointerCaptureMode::None);
    });

    let v_geom = table_effect(
        Prop::Derived(Box::new(move || {
            let theme = use_theme();
            let (m, on_left, dragging) =
                state.with(|s| (s.vertical_thumb(), s.vertical_on_left(), s.v_dragging));
            (
                m,
                on_left,
                if dragging {
                    theme.text.secondary
                } else {
                    theme.text.tertiary
                },
            )
        })),
        |tx, node, &(m, on_left, color)| {
            let cross = (THIN_TRACK_HIT_PX - m.thickness_px) * 0.5;
            tx.edit::<Layout>(node)
                .position(Position::Absolute)
                .inset_top(Length::points(m.offset_px))
                .inset_left(if on_left {
                    Length::points(cross)
                } else {
                    Length::AUTO
                })
                .inset_right(if on_left {
                    Length::AUTO
                } else {
                    Length::points(cross)
                })
                .width(Length::points(m.thickness_px))
                .height(Length::points(m.length_px));
            tx.edit::<Visual>(node)
                .background(Rgba::from(color))
                .border_radius(m.thickness_px * 0.5)
                .opacity(if m.visible { m.opacity } else { 0.0 });
        },
    );
    let h_geom = table_effect(
        Prop::Derived(Box::new(move || {
            let theme = use_theme();
            let (m, dragging) = state.with(|s| (s.horizontal_thumb(), s.h_dragging));
            (
                m,
                if dragging {
                    theme.text.secondary
                } else {
                    theme.text.tertiary
                },
            )
        })),
        |tx, node, &(m, color)| {
            let cross = (THIN_TRACK_HIT_PX - m.thickness_px) * 0.5;
            tx.edit::<Layout>(node)
                .position(Position::Absolute)
                .inset_left(Length::points(m.offset_px))
                .inset_bottom(Length::points(cross))
                .width(Length::points(m.length_px))
                .height(Length::points(m.thickness_px));
            tx.edit::<Visual>(node)
                .background(Rgba::from(color))
                .border_radius(m.thickness_px * 0.5)
                .opacity(if m.visible { m.opacity } else { 0.0 });
        },
    );

    let v_track = Node::new()
        .test_id(v_track_id)
        .data_slot("scroll-area-track-y")
        .with(v_track_static)
        .with(v_track_side)
        .child(
            Node::new()
                .test_id(v_thumb_id)
                .data_slot("scroll-area-thumb-y")
                .style(move || {
                    if use_trait::<ReducedMotion>() {
                        TypedStyle::new()
                    } else {
                        TypedStyle::new().transition_opacity()
                    }
                })
                .with(thumb_pt_v)
                .with(v_geom),
        );
    let h_track = Node::new()
        .test_id(h_track_id)
        .data_slot("scroll-area-track-x")
        .with(h_track_static)
        .child(
            Node::new()
                .test_id(h_thumb_id)
                .data_slot("scroll-area-thumb-x")
                .style(move || {
                    if use_trait::<ReducedMotion>() {
                        TypedStyle::new()
                    } else {
                        TypedStyle::new().transition_opacity()
                    }
                })
                .with(thumb_pt_h)
                .with(h_geom),
        );

    Node::new()
        .test_id(base_id)
        .data_slot("scroll-area")
        .with(with)
        .with(ScrollAreaHookMod {
            vp_ref,
            vp_rect,
            state,
            drag,
            can_hover: can_hover_sig,
            seek: seek_axis,
            idle_job,
        })
        .class(move || tw!("relative min-w-0 min-h-0").merge(class_copy.get()))
        .style_opt(nv_style_copy)
        .child(viewport)
        .child(v_track)
        .child(h_track)
}
