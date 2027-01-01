//! [`PointerNear`]: whether the pointer is over or beside some boxes, told by distance.
//!
//! Nothing is laid over what surrounds the boxes, so the page beside them keeps its hover and its
//! clicks.

use nativeview_abi::InteractionEvent;
use nativeview_layout::overlay::{Point, Rect};
use nativeview_reactive::{Signal, StoredValue, create_effect, on_cleanup};
use nativeview_view::{NodeRef, use_node_rect, use_node_ref, use_root_pointer};

use super::is_hover_pointer;
use crate::hover_corridor::layout_to_rect;

/// Says whether a pointer that can hover is within some distance of any watched box
/// (see [`use_pointer_near`]).
#[derive(Clone, Copy)]
pub struct PointerNear {
    reach_px: f32,
    at: StoredValue<Option<Point>>,
    boxes: StoredValue<Vec<(NodeRef, Option<Rect>)>>,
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
            near.pointer_at(Some(Point::new(ev.x(), ev.y())));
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
            let rect = rect.get().map(layout_to_rect);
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

    fn pointer_at(self, at: Option<Point>) {
        let _ = self.at.try_set(at);
        self.update();
    }

    fn update(self) {
        let at = self.at.try_with(|at| *at).ok().flatten();
        let near = at.is_some_and(|at| {
            self.boxes
                .try_with(|boxes| {
                    boxes.iter().any(|(_, rect)| {
                        rect.is_some_and(|rect| rect.distance_to_point(at) <= self.reach_px)
                    })
                })
                .unwrap_or(false)
        });
        if self.near.try_peek().is_ok_and(|was| was != near) {
            let _ = self.near.try_set(near);
        }
    }
}
