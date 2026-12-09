//! Typed drag-and-drop ([`DragProps`]) and scroll-container ([`ScrollProps`]) modifiers
//! writing directly into `DragDrop` and `Scroll` word tables.

use nativeview_store::{NodeId, NvTable};
use nativeview_style::{
    OVERRIDE_FADING_EDGE_LENGTH, OVERRIDE_OVERFLOW_ANCHOR, OVERRIDE_OVERSCROLL_X,
    OVERRIDE_OVERSCROLL_Y,
};
use nativeview_tables::tables::{
    DragAcceptMask, DragDrop, DropEffect, MaintainVisibleContentPosition, OverflowAnchor,
    OverscrollBehavior, Scroll, ScrollAxes, Scrollbars,
};

use crate::context::MountCx;
use crate::modifier::Modifier;
use crate::prop::{IntoOptProp, IntoOptTextProp, IntoProp, OptProp, OptTextProp, Prop};

use super::aria::{bind_opt_prop, bind_opt_text, bind_prop};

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
}

impl Modifier for ScrollProps {
    fn apply(self, cx: &mut MountCx<'_>, node: NodeId) {
        let mut extra = 0u64;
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
        bind_opt_prop(cx, node, self.maintain_visible_content_position, |tx, n, v| {
            tx.edit::<Scroll>(n).set_maintain_visible_content_position(v);
        });
        bind_prop(cx, node, self.fading_edge_length, |tx, n, v| {
            let safe = if v.is_finite() { v.max(0.0) } else { 0.0 };
            tx.edit::<Scroll>(n).fading_edge_length(safe);
        });
    }
}
