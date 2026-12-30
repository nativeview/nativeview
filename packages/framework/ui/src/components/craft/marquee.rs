//! Measured dual-track continuous horizontal [`Marquee`] strip composed over
//! [`nativeview_primitives::craft::MarqueeController`] (`on_layout` measured width with zero seam
//! jump, seamless RTL & reverse polarity, pause-on-hover + pause-on-focus, and `ReducedMotion`
//! fallback that stops the loop, resets offset, and unmounts the clone track).

use nativeview_abi::InteractionEvent;
use nativeview_interop::traits::{HostToolkit, ReducedMotion, use_trait};
use nativeview_primitives::craft::{DEFAULT_MARQUEE_SPEED_PX_PER_SEC, MarqueeController};
use nativeview_reactive::{
    Callback, LocalSignal, StoredValue, Task, create_effect, on_cleanup, untrack,
};
use nativeview_style::{StyleSpec, TypedStyle, tw};
use nativeview_tables::LayoutDirection;
use nativeview_tables::tables::PointerEvents;
use nativeview_view::{
    AriaProps, ChildrenFn, ModifierList, Node, OptProp, OptTextProp, Prop, Show, View, component,
    use_node_rect, use_node_ref, use_style_env,
};

use crate::parts::{InteractionProps, now_ms, sleep_ms, use_is_rtl};

/// Measured dual-track continuous horizontal marquee strip with live `on_layout` width tracking,
/// zero seam jumps across resizes, RTL & reverse support, pause-on-hover, pause-on-focus, and
/// `ReducedMotion` fallback.
///
/// `children` are mirrored into a non-interactive clone track (`data-slot="marquee-track-clone"`,
/// marked `aria-hidden`, `inert`, and `pointer-events: none`) alongside the live-measured primary
/// track (`data-slot="marquee-track"`). Under `ReducedMotion`, the frame loop stops, `offset_px`
/// resets to `0.0`, and the clone track is unmounted.
#[component]
#[allow(clippy::too_many_arguments)]
pub fn Marquee(
    #[prop(default = true)] pause_on_hover: bool,
    #[prop(default = true)] pause_on_focus: bool,
    #[prop(default = DEFAULT_MARQUEE_SPEED_PX_PER_SEC)] speed_px_per_sec: f32,
    #[prop(default = 16.0)] gap_px: f32,
    #[prop(default = false)] reverse: Prop<bool>,
    #[prop(default = false)] paused: Prop<bool>,
    #[prop(default)] direction: OptProp<LayoutDirection>,
    #[prop(optional)] controller: Option<MarqueeController>,
    #[prop(optional)] tick_dt_s: Option<LocalSignal<f32>>,
    #[prop(default)] test_id: OptTextProp,
    #[prop(default)] class: Prop<StyleSpec>,
    #[prop(default)] nv_style: OptProp<TypedStyle>,
    #[prop(default)] with: ModifierList,
    children: ChildrenFn,
) -> impl View {
    let has_external_ctrl = controller.is_some();
    let controller = controller.unwrap_or_else(|| MarqueeController::new(speed_px_per_sec));
    let paused_reactive = paused.is_reactive();
    let reverse_copy = reverse.into_copy();
    let paused_copy = paused.into_copy();
    let direction_copy = direction.into_copy();
    let class_copy = class.into_copy();
    let nv_style_copy = nv_style.into_copy();
    let gap = if gap_px.is_finite() && gap_px >= 0.0 {
        gap_px
    } else {
        16.0
    };

    let root_ref = use_node_ref();
    let root_rect = use_node_rect(root_ref);
    let track_ref = use_node_ref();
    let track_rect = use_node_rect(track_ref);
    create_effect(move || {
        let root_w = root_rect
            .get()
            .map_or(0.0, |r| if r.width.is_finite() { r.width } else { 0.0 });
        if let Some(rect) = track_rect.get() {
            let eff = rect.width.max(root_w);
            controller.set_measured_width(eff);
        }
    });

    // Preserve a caller's pre-paused external `MarqueeController` on initial mount unless `paused`
    // was explicitly set `true` or is reactive.
    let initial_paused = untrack(|| paused_copy.get());
    if !has_external_ctrl || paused_reactive || initial_paused {
        create_effect(move || {
            controller.set_paused(paused_copy.get());
        });
    }

    let is_reduced = move || use_trait::<ReducedMotion>() || use_style_env().reduced_motion;
    let reduced_sig = LocalSignal::new(untrack(is_reduced));
    create_effect(move || {
        let reduced = is_reduced();
        if reduced_sig.try_with_untracked(|r| *r).ok() != Some(reduced) {
            let _ = reduced_sig.try_set(reduced);
        }
        if reduced {
            controller.reset();
        }
    });

    if let Some(dt_sig) = tick_dt_s {
        create_effect(move || {
            let dt = dt_sig.get();
            let reduced = reduced_sig.try_with_untracked(|r| *r).unwrap_or(false);
            controller.advance(dt, reduced);
        });
    } else {
        let task_slot: StoredValue<Option<Task>> = StoredValue::new(None);
        on_cleanup(move || {
            let _ = task_slot.try_write(|slot| {
                if let Some(t) = slot.take() {
                    t.cancel();
                }
            });
        });
        create_effect(move || {
            let is_live = use_trait::<HostToolkit>() != HostToolkit::Headless;
            let idle = !is_live || controller.is_paused() || is_reduced();
            if idle {
                let _ = task_slot.try_write(|slot| {
                    if let Some(t) = slot.take() {
                        t.cancel();
                    }
                });
                return;
            }
            let already_running = task_slot.try_with(|slot| slot.is_some()).unwrap_or(false);
            if already_running {
                return;
            }
            let task = nativeview_reactive::spawn(async move {
                let mut last_ms = now_ms();
                loop {
                    sleep_ms(16).await;
                    if !controller.is_alive() {
                        break;
                    }
                    let now = now_ms();
                    let dt_s = ((now - last_ms) / 1000.0).clamp(0.001, 0.1) as f32;
                    last_ms = now;
                    let reduced = reduced_sig.try_with_untracked(|r| *r).unwrap_or(true);
                    controller.advance(dt_s, reduced);
                }
                let _ = task_slot.try_write(|slot| slot.take());
            });
            let _ = task_slot.try_write(|slot| *slot = task);
        });
    }

    let track_style = move || {
        let mut st = TypedStyle::new().gap(gap).padding_inline_end(gap);
        if let Some(r) = root_rect.get()
            && r.width.is_finite()
            && r.width > 1.0
        {
            st = st.min_width_px(r.width);
        }
        st
    };

    let primary_track = Node::new()
        .node_ref(track_ref)
        .data_slot("marquee-track")
        .class(tw!("flex-row items-center shrink-0"))
        .style(track_style)
        .child(children.call());

    // Place the inert clone BEFORE `primary_track` when `reverse == true` and AFTER when
    // `reverse == false` so the interactive, accessible `primary_track` ALWAYS occupies the
    // visible viewport at `offset == 0` across LTR/RTL and forward/reverse! Under `ReducedMotion`,
    // both clone slots unmount leaving only `primary_track`.
    let leading_children = children.clone();
    let leading_clone = Show::new(
        move || !is_reduced() && reverse_copy.get(),
        move || {
            Node::new()
                .data_slot("marquee-track-clone")
                .aria(AriaProps::new().hidden(true))
                .with(InteractionProps::new().inert(true))
                .class(tw!("flex-row items-center shrink-0"))
                .style(move || track_style().pointer_events(PointerEvents::None))
                .child(leading_children.call())
        },
    );

    let trailing_children = children.clone();
    let trailing_clone = Show::new(
        move || !is_reduced() && !reverse_copy.get(),
        move || {
            Node::new()
                .data_slot("marquee-track-clone")
                .aria(AriaProps::new().hidden(true))
                .with(InteractionProps::new().inert(true))
                .class(tw!("flex-row items-center shrink-0"))
                .style(move || track_style().pointer_events(PointerEvents::None))
                .child(trailing_children.call())
        },
    );

    let strip = Node::new()
        .data_slot("marquee-strip")
        .class(tw!("flex-row items-center shrink-0"))
        .style(move || {
            let reduced = is_reduced();
            let is_rtl = use_is_rtl(direction_copy.get());
            let tx = controller.translate_x(is_rtl, reverse_copy.get(), reduced);
            TypedStyle::new().translate_x(tx)
        })
        .child(leading_clone)
        .child(primary_track)
        .child(trailing_clone);

    let mut root = Node::new()
        .node_ref(root_ref)
        .test_id(test_id)
        .data_slot("marquee")
        .with(with)
        .class(move || {
            tw!("flex-row w-full overflow-hidden rounded-lg border border-border bg-surface p-3")
                .merge(class_copy.get())
        })
        .style(move || {
            let mut s = TypedStyle::new();
            if let Some(dir) = direction_copy.get() {
                s = s.direction(dir);
            }
            s.merge_opt(nv_style_copy.get().as_ref())
        });
    if pause_on_hover {
        on_cleanup(move || controller.set_hover_paused(false));
        root = root
            .on_pointer(InteractionEvent::PointerEnter, move |_| {
                controller.set_hover_paused(true);
            })
            .on_pointer(InteractionEvent::PointerLeave, move |_| {
                controller.set_hover_paused(false);
            });
    }
    if pause_on_focus {
        root = root
            .with(InteractionProps::new().focusable(true).tab_index(0i16))
            .with(crate::parts::standard::FocusWithin(Callback::new(
                move |inside| {
                    controller.set_focus_paused(inside);
                },
            )));
        on_cleanup(move || controller.set_focus_paused(false));
    }
    root.child(strip)
}
