//! Typed drag-and-drop ([`DragProps`]) and scroll-container ([`ScrollProps`]) modifiers
//! writing directly into `DragDrop` and `Scroll` word tables.

use std::cell::Cell;
use std::rc::Rc;

use nativeview_abi::{EventFlags, ScrollEvent};
use nativeview_reactive::{
    Signal, Trigger, create_effect_with_payload_in_scope, current_scope_id, on_activate_in_scope,
    on_cleanup, try_use_context, untrack,
};
use nativeview_store::{NodeId, NvTable};
use nativeview_style::{
    OVERRIDE_FADING_EDGE_LENGTH, OVERRIDE_OVERFLOW_ANCHOR, OVERRIDE_OVERSCROLL_X,
    OVERRIDE_OVERSCROLL_Y, OVERRIDE_SCROLL_AXES, OVERRIDE_SCROLL_OWNED, OVERRIDE_SCROLL_PADDING,
    OVERRIDE_SCROLL_SNAP_AXIS, OVERRIDE_SCROLL_SNAP_STRICTNESS, OVERRIDE_SCROLLBARS,
};
use nativeview_tables::tables::{
    DragAcceptMask, DragDrop, DropEffect, MaintainVisibleContentPosition, OverflowAnchor,
    OverscrollBehavior, Scroll, ScrollAxes, ScrollSnapAxis, ScrollSnapStrictness, Scrollbars,
};

use crate::context::{MountCx, with_mount_cx};
use crate::events::TypedEventModifier;
use crate::modifier::Modifier;
use crate::prop::{IntoOptProp, IntoOptTextProp, IntoProp, OptProp, OptTextProp, Prop};
use crate::scroll_to::scroll_to_and_wait;

use super::aria::{bind_opt_prop, bind_opt_text, bind_prop};
use super::ScrollMemory;
use super::scroll_memory::Seek;

/// Typed drag-and-drop configuration modifier writing directly to [`DragDrop`].
#[derive(Default)]
pub struct DragProps {
    /// Whether this node can initiate drag gestures.
    pub draggable: Option<Prop<bool>>,
    /// Accepted payload types when acting as a drop target.
    pub accept: Option<Prop<DragAcceptMask>>,
    /// Preferred visual cursor and transfer drop effect.
    pub drop_effect: Option<Prop<DropEffect>>,
    /// Optional MIME type carried by drags started from this node.
    pub drag_mime: Option<OptTextProp>,
    /// Optional serialized string payload carried by drags started from this node.
    pub drag_data: Option<OptTextProp>,
}

impl DragProps {
    /// Creates an empty [`DragProps`] builder.
    #[inline]
    pub fn new() -> Self {
        Self::default()
    }

    /// Sets whether this node is draggable.
    #[inline]
    pub fn draggable<M>(mut self, v: impl IntoProp<bool, M>) -> Self {
        self.draggable = Some(v.into_prop());
        self
    }

    /// Sets the [`DragAcceptMask`] of payload categories this drop target accepts.
    #[inline]
    pub fn accept<M>(mut self, v: impl IntoProp<DragAcceptMask, M>) -> Self {
        self.accept = Some(v.into_prop());
        self
    }

    /// Sets the preferred [`DropEffect`] advertised during drag-over.
    #[inline]
    pub fn drop_effect<M>(mut self, v: impl IntoProp<DropEffect, M>) -> Self {
        self.drop_effect = Some(v.into_prop());
        self
    }

    /// Sets the optional MIME type for drags initiated from this node.
    #[inline]
    pub fn drag_mime<M>(mut self, v: impl IntoOptTextProp<M>) -> Self {
        self.drag_mime = Some(v.into_opt_text_prop());
        self
    }

    /// Sets the optional drag data string for drags initiated from this node.
    #[inline]
    pub fn drag_data<M>(mut self, v: impl IntoOptTextProp<M>) -> Self {
        self.drag_data = Some(v.into_opt_text_prop());
        self
    }
}

impl Modifier for DragProps {
    fn apply(self, cx: &mut MountCx<'_>, node: NodeId) {
        bind_prop(cx, node, self.draggable, |tx, n, v| {
            tx.edit::<DragDrop>(n).draggable(v);
        });
        bind_prop(cx, node, self.accept, |tx, n, v| {
            tx.edit::<DragDrop>(n).accept(v);
        });
        bind_prop(cx, node, self.drop_effect, |tx, n, v| {
            tx.edit::<DragDrop>(n).drop_effect(v);
        });
        bind_opt_text(cx, node, self.drag_mime, |tx, n, v| {
            if v.is_some() || tx.store().has::<DragDrop>(n) {
                tx.edit::<DragDrop>(n).drag_mime(v.unwrap_or(""));
            }
        });
        bind_opt_text(cx, node, self.drag_data, |tx, n, v| {
            if v.is_some() || tx.store().has::<DragDrop>(n) {
                tx.edit::<DragDrop>(n).drag_data(v.unwrap_or(""));
            }
        });
    }
}

/// Typed scroll-container configuration modifier writing directly to [`Scroll`].
#[derive(Default)]
pub struct ScrollProps {
    /// Enabled scroll axes (`None`, `Vertical`, `Horizontal`, `Both`).
    pub axes: Option<Prop<ScrollAxes>>,
    /// Scrollbar visibility policy.
    pub scrollbars: Option<Prop<Scrollbars>>,
    /// Horizontal overscroll chaining / bounce behavior.
    pub overscroll_behavior_x: Option<Prop<OverscrollBehavior>>,
    /// Vertical overscroll chaining / bounce behavior.
    pub overscroll_behavior_y: Option<Prop<OverscrollBehavior>>,
    /// Scroll-anchoring behavior when content above the viewport changes size.
    pub overflow_anchor: Option<Prop<OverflowAnchor>>,
    /// Whether viewport-aligned paging snap is enabled.
    pub paging: Option<Prop<bool>>,
    /// Whether rubber-band edge bounce is enabled.
    pub bounce: Option<Prop<bool>>,
    /// Synchronous pre-paint scroll-anchor preservation configuration (`maintainVisibleContentPosition`).
    pub maintain_visible_content_position: Option<OptProp<MaintainVisibleContentPosition>>,
    /// Scroll container fading-edge length in logical pixels (`0.0` = disabled).
    pub fading_edge_length: Option<Prop<f32>>,
    /// Active item-level scroll-snap axes (`None`, `X`, `Y`, `Both`).
    pub scroll_snap_axis: Option<Prop<ScrollSnapAxis>>,
    /// Scroll-snap strictness (`Proximity`, `Mandatory`).
    pub scroll_snap_strictness: Option<Prop<ScrollSnapStrictness>>,
    /// Scroll-snap snapport top inset in logical pixels.
    pub scroll_padding_top: Option<Prop<f32>>,
    /// Scroll-snap snapport right inset in logical pixels.
    pub scroll_padding_right: Option<Prop<f32>>,
    /// Scroll-snap snapport bottom inset in logical pixels.
    pub scroll_padding_bottom: Option<Prop<f32>>,
    /// Scroll-snap snapport left inset in logical pixels.
    pub scroll_padding_left: Option<Prop<f32>>,
    /// Automatically persist and restore this scroll container's `(x, y)` offset in `StateSlab`.
    ///
    /// Enabled by default (`None` => `true`); call [`.restore_scroll(false)`](Self::restore_scroll)
    /// to opt out (e.g. for virtualized lists that restore via semantic anchors).
    pub restore_scroll: Option<bool>,
}

impl ScrollProps {
    /// Creates an empty [`ScrollProps`] builder.
    #[inline]
    pub fn new() -> Self {
        Self::default()
    }

    /// Sets the scrollable axes (`ScrollAxes`).
    #[inline]
    pub fn axes<M>(mut self, v: impl IntoProp<ScrollAxes, M>) -> Self {
        self.axes = Some(v.into_prop());
        self
    }

    /// Sets the [`Scrollbars`] visibility mode.
    #[inline]
    pub fn scrollbars<M>(mut self, v: impl IntoProp<Scrollbars, M>) -> Self {
        self.scrollbars = Some(v.into_prop());
        self
    }

    /// Sets horizontal [`OverscrollBehavior`].
    #[inline]
    pub fn overscroll_behavior_x<M>(mut self, v: impl IntoProp<OverscrollBehavior, M>) -> Self {
        self.overscroll_behavior_x = Some(v.into_prop());
        self
    }

    /// Sets vertical [`OverscrollBehavior`].
    #[inline]
    pub fn overscroll_behavior_y<M>(mut self, v: impl IntoProp<OverscrollBehavior, M>) -> Self {
        self.overscroll_behavior_y = Some(v.into_prop());
        self
    }

    /// Sets the [`OverflowAnchor`] policy.
    #[inline]
    pub fn overflow_anchor<M>(mut self, v: impl IntoProp<OverflowAnchor, M>) -> Self {
        self.overflow_anchor = Some(v.into_prop());
        self
    }

    /// Enables or disables page-aligned scrolling.
    #[inline]
    pub fn paging<M>(mut self, v: impl IntoProp<bool, M>) -> Self {
        self.paging = Some(v.into_prop());
        self
    }

    /// Enables or disables edge rubber-band bounce.
    #[inline]
    pub fn bounce<M>(mut self, v: impl IntoProp<bool, M>) -> Self {
        self.bounce = Some(v.into_prop());
        self
    }

    /// Configures or disables synchronous pre-paint `maintainVisibleContentPosition` anchoring.
    #[inline]
    pub fn maintain_visible_content_position<M>(
        mut self,
        v: impl IntoOptProp<MaintainVisibleContentPosition, M>,
    ) -> Self {
        self.maintain_visible_content_position = Some(v.into_opt_prop());
        self
    }

    /// Sets scroll container fading-edge length in logical pixels (`0.0` disables fading edges).
    #[inline]
    pub fn fading_edge_length<M>(mut self, v: impl IntoProp<f32, M>) -> Self {
        self.fading_edge_length = Some(v.into_prop());
        self
    }

    /// Sets item-level scroll-snap axes (`None`, `X`, `Y`, `Both`).
    #[inline]
    pub fn scroll_snap_axis<M>(mut self, v: impl IntoProp<ScrollSnapAxis, M>) -> Self {
        self.scroll_snap_axis = Some(v.into_prop());
        self
    }

    /// Sets item-level scroll-snap strictness (`Proximity`, `Mandatory`).
    #[inline]
    pub fn scroll_snap_strictness<M>(mut self, v: impl IntoProp<ScrollSnapStrictness, M>) -> Self {
        self.scroll_snap_strictness = Some(v.into_prop());
        self
    }

    /// Sets uniform scroll-snap snapport padding on all four edges in logical pixels.
    #[inline]
    pub fn scroll_padding(mut self, px: f32) -> Self {
        self.scroll_padding_top = Some(Prop::Static(px));
        self.scroll_padding_right = Some(Prop::Static(px));
        self.scroll_padding_bottom = Some(Prop::Static(px));
        self.scroll_padding_left = Some(Prop::Static(px));
        self
    }

    /// Sets `scroll-padding-top` in logical pixels.
    #[inline]
    pub fn scroll_padding_top<M>(mut self, v: impl IntoProp<f32, M>) -> Self {
        self.scroll_padding_top = Some(v.into_prop());
        self
    }

    /// Sets `scroll-padding-right` in logical pixels.
    #[inline]
    pub fn scroll_padding_right<M>(mut self, v: impl IntoProp<f32, M>) -> Self {
        self.scroll_padding_right = Some(v.into_prop());
        self
    }

    /// Sets `scroll-padding-bottom` in logical pixels.
    #[inline]
    pub fn scroll_padding_bottom<M>(mut self, v: impl IntoProp<f32, M>) -> Self {
        self.scroll_padding_bottom = Some(v.into_prop());
        self
    }

    /// Sets `scroll-padding-left` in logical pixels.
    #[inline]
    pub fn scroll_padding_left<M>(mut self, v: impl IntoProp<f32, M>) -> Self {
        self.scroll_padding_left = Some(v.into_prop());
        self
    }

    /// Enables or disables automatic `StateSlab` scroll-offset persistence and restoration.
    ///
    /// Enabled by default (`true`). Pass `false` for containers that manage semantic scroll
    /// restoration themselves (such as `VirtualList`, `VirtualGrid2D`, or `SliverScrollView`).
    #[inline]
    pub fn restore_scroll(mut self, enabled: bool) -> Self {
        self.restore_scroll = Some(enabled);
        self
    }
}

impl Modifier for ScrollProps {
    fn apply(self, cx: &mut MountCx<'_>, node: NodeId) {
        let mut extra = OVERRIDE_SCROLL_OWNED;
        if self.axes.is_some() {
            extra |= OVERRIDE_SCROLL_AXES;
        }
        if self.scrollbars.is_some() {
            extra |= OVERRIDE_SCROLLBARS;
        }
        if self.overscroll_behavior_x.is_some() {
            extra |= OVERRIDE_OVERSCROLL_X;
        }
        if self.overscroll_behavior_y.is_some() {
            extra |= OVERRIDE_OVERSCROLL_Y;
        }
        if self.overflow_anchor.is_some() {
            extra |= OVERRIDE_OVERFLOW_ANCHOR;
        }
        if self.fading_edge_length.is_some() {
            extra |= OVERRIDE_FADING_EDGE_LENGTH;
        }
        if self.scroll_snap_axis.is_some() {
            extra |= OVERRIDE_SCROLL_SNAP_AXIS;
        }
        if self.scroll_snap_strictness.is_some() {
            extra |= OVERRIDE_SCROLL_SNAP_STRICTNESS;
        }
        if self.scroll_padding_top.is_some()
            || self.scroll_padding_right.is_some()
            || self.scroll_padding_bottom.is_some()
            || self.scroll_padding_left.is_some()
        {
            extra |= OVERRIDE_SCROLL_PADDING;
        }
        if extra != 0 {
            cx.mark_style_override(node, |m| {
                m.extra |= extra;
            });
        }
        // A `ScrollProps` modifier declares a scroll container: materialise the `Scroll` row even
        // when every field keeps its default, then re-sync any passive `Scroll` subscriptions
        // registered earlier on this node (e.g. `.haptic_snap(...)` before `.scroll(...)`).
        cx.tx.edit::<Scroll>(node);
        cx.events
            .resync_table_listeners(&mut cx.tx, node, Scroll::DESC.key);
        bind_prop(cx, node, self.axes, |tx, n, v| {
            tx.edit::<Scroll>(n).axes(v);
        });
        bind_prop(cx, node, self.scrollbars, |tx, n, v| {
            tx.edit::<Scroll>(n).scrollbars(v);
        });
        bind_prop(cx, node, self.overscroll_behavior_x, |tx, n, v| {
            tx.edit::<Scroll>(n).overscroll_behavior_x(v);
        });
        bind_prop(cx, node, self.overscroll_behavior_y, |tx, n, v| {
            tx.edit::<Scroll>(n).overscroll_behavior_y(v);
        });
        bind_prop(cx, node, self.overflow_anchor, |tx, n, v| {
            tx.edit::<Scroll>(n).overflow_anchor(v);
        });
        bind_prop(cx, node, self.paging, |tx, n, v| {
            tx.edit::<Scroll>(n).paging(v);
        });
        bind_prop(cx, node, self.bounce, |tx, n, v| {
            tx.edit::<Scroll>(n).bounce(v);
        });
        bind_opt_prop(
            cx,
            node,
            self.maintain_visible_content_position,
            |tx, n, v| {
                tx.edit::<Scroll>(n)
                    .set_maintain_visible_content_position(v);
            },
        );
        bind_prop(cx, node, self.fading_edge_length, |tx, n, v| {
            let safe = if v.is_finite() { v.max(0.0) } else { 0.0 };
            tx.edit::<Scroll>(n).fading_edge_length(safe);
        });
        bind_prop(cx, node, self.scroll_snap_axis, |tx, n, v| {
            tx.edit::<Scroll>(n).scroll_snap_axis(v);
        });
        bind_prop(cx, node, self.scroll_snap_strictness, |tx, n, v| {
            tx.edit::<Scroll>(n).scroll_snap_strictness(v);
        });
        fn to_u16_pad(v: f32) -> u16 {
            if v.is_finite() {
                v.clamp(0.0, u16::MAX as f32).round() as u16
            } else {
                0
            }
        }
        bind_prop(cx, node, self.scroll_padding_top, |tx, n, v| {
            tx.edit::<Scroll>(n).scroll_padding_top(to_u16_pad(v));
        });
        bind_prop(cx, node, self.scroll_padding_right, |tx, n, v| {
            tx.edit::<Scroll>(n).scroll_padding_right(to_u16_pad(v));
        });
        bind_prop(cx, node, self.scroll_padding_bottom, |tx, n, v| {
            tx.edit::<Scroll>(n).scroll_padding_bottom(to_u16_pad(v));
        });
        bind_prop(cx, node, self.scroll_padding_left, |tx, n, v| {
            tx.edit::<Scroll>(n).scroll_padding_left(to_u16_pad(v));
        });
        if self.restore_scroll.unwrap_or(true) {
            keep_scroll_offset(cx, node);
        }
    }
}

/// What an enclosing [`ScrollMemory`] asked a container for.
#[derive(Clone, Copy, Default, PartialEq)]
enum Asked {
    #[default]
    Nothing,
    /// To go to the persisted offset. That can be the start; showing a hidden view that never moved is no such request.
    Place,
    /// To stay where it is, although its content may still grow.
    Stay,
}

/// Persists the offset of scroll container `node` and brings it back: after the view was rebuilt,
/// after it was hidden, and when an enclosing [`ScrollMemory`] returns to an earlier one.
fn keep_scroll_offset(cx: &mut MountCx<'_>, node: NodeId) {
    let scope = current_scope_id();
    let saved_offset = Signal::new((0.0f32, 0.0f32));
    let returned = Trigger::new_in_scope(scope);
    let asked = Rc::new(Cell::new(Asked::Nothing));
    // Where it is, also on its way to `saved_offset`.
    let place = Rc::new(Cell::new((0.0f32, 0.0f32)));

    let memory = saved_offset
        .persistent_key()
        .and_then(|key| Some((key, try_use_context::<ScrollMemory>()?)));
    let memory = memory.map(|(container, memory)| {
        let (asked, here) = (Rc::clone(&asked), Rc::clone(&place));
        let seek: Seek = Rc::new(move |place| {
            asked.set(if place.is_some() { Asked::Place } else { Asked::Stay });
            saved_offset.set(place.unwrap_or(here.get()));
            returned.notify();
        });
        let (id, awaited) = memory.enter(container, Some(place.get()), Some(saved_offset.peek()), seek);
        if let Some(awaited) = awaited {
            saved_offset.set(awaited);
        }
        let gone = memory.clone();
        on_cleanup(move || gone.leave(id));
        (id, memory)
    });

    let (x, y) = saved_offset.peek();
    if is_scrolled(x, y) {
        cx.on_node_post_mount(node, move |tx| {
            let already_requested = tx
                .store()
                .try_row::<Scroll>(node)
                .is_some_and(|sc| sc.requested_scroll_seq() != 0);
            if !already_requested {
                scroll_to_and_wait(tx, node, (x, y));
            }
        });
    }
    on_activate_in_scope(scope, move || returned.notify());
    let mut initialized = false;
    create_effect_with_payload_in_scope(scope, move |payload| {
        returned.track();
        if !std::mem::replace(&mut initialized, true) {
            return;
        }
        let (x, y) = saved_offset.peek();
        let asked = asked.take();
        if asked == Asked::Nothing && !is_scrolled(x, y) {
            return;
        }
        untrack(|| {
            let _ = with_mount_cx(payload, |cx| {
                if !cx.tx.store().is_live(node) {
                    return;
                }
                if asked == Asked::Stay {
                    cx.tx.edit::<Scroll>(node).requested_scroll_held_seq(0);
                } else {
                    scroll_to_and_wait(&mut cx.tx, node, (x, y));
                }
            });
        });
    });
    let save = move |next: (f32, f32)| {
        if saved_offset.peek() != next {
            saved_offset.set(next);
        }
    };
    let waiting = memory.clone();
    let moved = Rc::new(move |next: (f32, f32), is_held: bool| {
        place.set(next);
        // As long as its content is too small, it is not where people left it.
        if !is_held {
            save(next);
        }
        if let Some((id, memory)) = &memory {
            memory.moved(*id, next, !is_held);
        }
    });
    let asked_by_app = Rc::clone(&moved);
    cx.node_rects.scrolls.follow(node, Rc::new(move |target, is_held| {
        if !is_held {
            return asked_by_app(target, false);
        }
        save(target);
        if let Some((id, memory)) = &waiting {
            memory.waits(*id, target);
        }
    }));
    TypedEventModifier::<Scroll> {
        event: ScrollEvent::Scroll,
        listener: Rc::new(move |ev_cx| {
            let ev = ev_cx.event();
            let (x, y) = (ev.x(), ev.y());
            if x.is_finite() && y.is_finite() {
                // From right to left, `x` goes from 0 down.
                moved((x, y.max(0.0)), ev.flags().contains(EventFlags::SCROLL_HELD));
            }
        }),
    }
    .apply(cx, node);
}

fn is_scrolled(x: f32, y: f32) -> bool {
    x.is_finite() && y.is_finite() && (x != 0.0 || y > 0.0)
}
