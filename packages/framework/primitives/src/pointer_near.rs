//! [`PointerNear`]: whether the pointer is over or beside some boxes, told by distance.
//!
//! Nothing is laid over what surrounds the boxes, so the page beside them keeps its hover and its
//! clicks.

use nativeview_abi::{InteractionEvent, NV_POINTER_TYPE_TOUCH};
use nativeview_engine::LayoutRect;
use nativeview_reactive::{Signal, StoredValue, create_effect, on_cleanup};
use nativeview_view::{NodeRef, use_node_rect, use_node_ref, use_root_pointer};

/// Whether a pointer event of `pointer_type` counts as hover (touch contacts never do: a tap
/// fires enter/leave around the press, which must neither open nor close hover content).
#[inline]
pub const fn is_hover_pointer(pointer_type: u8) -> bool {
    pointer_type != NV_POINTER_TYPE_TOUCH
}

/// Says whether a pointer that can hover is within some distance of any watched box
/// (see [`use_pointer_near`]).
#[derive(Clone, Copy)]
pub struct PointerNear {
    reach_px: f32,
    at: StoredValue<Option<(f32, f32)>>,
    boxes: StoredValue<Vec<(NodeRef, Option<LayoutRect>)>>,
    watches: Signal<bool>,
    near: Signal<bool>,
}

/// Follows the pointer on the whole surface while at least one box is watched
/// ([`PointerNear::watch`]), and tells when it comes within `reach_px` logical pixels of one.
pub fn use_pointer_near(reach_px: f32) -> PointerNear {
    let near = PointerNear {
        reach_px,
        at: StoredValue::new(None),
        boxes: StoredValue::new(Vec::new()),
        watches: Signal::new(false),
        near: Signal::new(false),
    };
    let active = move || near.watches.get();
    use_root_pointer(InteractionEvent::PointerMove, active, move |cx| {
        let ev = cx.event();
        if is_hover_pointer(ev.pointer_type()) {
            near.pointer_at(Some((ev.x(), ev.y())));
        }
    });
    use_root_pointer(InteractionEvent::PointerLeave, active, move |cx| {
        if is_hover_pointer(cx.event().pointer_type()) {
            near.pointer_at(None);
        }
    });
    near
}

impl PointerNear {
    /// Whether the pointer is near one of the boxes (subscribing).
    #[inline]
    pub fn is_near(self) -> bool {
        self.near.get()
    }

    /// Watches the node that the returned ref is bound to, until the calling scope goes away.
    ///
    /// The box is the one of the layout: a transform that moves the node does not move it.
    pub fn watch(self) -> NodeRef {
        let node = use_node_ref();
        let rect = use_node_rect(node);
        let _ = self.boxes.try_write(|boxes| boxes.push((node, None)));
        let _ = self.watches.try_set(true);
        create_effect(move || {
            let rect = rect.get();
            let _ = self.boxes.try_write(|boxes| {
                if let Some(entry) = boxes.iter_mut().find(|(other, _)| *other == node) {
                    entry.1 = rect;
                }
            });
            self.update();
        });
        on_cleanup(move || {
            let left = self.boxes.try_write(|boxes| {
                boxes.retain(|(other, _)| *other != node);
                boxes.len()
            });
            if left == Ok(0) {
                // Nobody follows the pointer from here on.
                let _ = self.at.try_set(None);
                let _ = self.watches.try_set(false);
            }
            self.update();
        });
        node
    }

    fn pointer_at(self, at: Option<(f32, f32)>) {
        let _ = self.at.try_set(at);
        self.update();
    }

    fn update(self) {
        let at = self.at.try_with(|at| *at).ok().flatten();
        let near = at.is_some_and(|at| {
            self.boxes
                .try_with(|boxes| {
                    boxes.iter().any(|(_, rect)| {
                        rect.is_some_and(|rect| is_within(rect, at, self.reach_px))
                    })
                })
                .unwrap_or(false)
        });
        if self.near.try_peek().is_ok_and(|was| was != near) {
            let _ = self.near.try_set(near);
        }
    }
}

/// Whether `(x, y)` is in `rect` or at most `reach_px` away from it.
fn is_within(rect: LayoutRect, (x, y): (f32, f32), reach_px: f32) -> bool {
    let dx = (rect.x - x).max(x - rect.x - rect.width).max(0.0);
    let dy = (rect.y - y).max(y - rect.y - rect.height).max(0.0);
    dx.hypot(dy) <= reach_px
}
