//! Ancestor transform/scroll tracking, surface-to-local hit mapping, and registry entries for
//! [`super::ScrollArea`].

use std::cell::RefCell;
use std::rc::Rc;

use nativeview_abi::{LayoutEvent, NodeId, ScrollEvent};
use nativeview_engine::LayoutRect;
use nativeview_reactive::{
    LocalSignal, ReadSignal, StoredValue, current_scope_id, in_scope, is_scope_alive,
    on_node_cleanup_in_scope, untrack,
};
use nativeview_store::{MAX_TREE_DEPTH, NodeSlotTable, NodeStore};
use nativeview_tables::tables::{Layout, Scroll, ScrollAxes, Transform};
use nativeview_tables::transform::Transform2D;
use nativeview_view::{FrameJobHandle, Modifier, MountCx, NodeRef, TypedEventModifier};

use super::state::{DEFAULT_SCROLLBAR_IDLE_MS, ScrollAreaState, THIN_TRACK_HIT_PX};

#[doc(hidden)]
#[derive(Clone, Copy, Default)]
pub struct ThumbDragMeta {
    pub active: bool,
    pub vertical: bool,
    pub pointer_id: u32,
    pub start_axis_px: f32,
    pub start_scroll: f32,
    pub suppress_next_press: bool,
    pub suppressed_press_target: Option<NodeId>,
    pub awaiting_post_up_capture_loss: bool,
}

#[derive(Clone, Copy, Default)]
pub(super) struct AncMetric {
    pub(super) rect: Option<LayoutRect>,
    pub(super) scroll_x: f32,
    pub(super) scroll_y: f32,
    pub(super) last_req_seq: u32,
    pub(super) layout_sub: bool,
    pub(super) scroll_sub: bool,
}

pub(super) struct ScrollAreaEntry {
    pub(super) root: NodeId,
    pub(super) vp_ref: NodeRef,
    pub(super) vp_rect: ReadSignal<Option<LayoutRect>>,
    pub(super) state: LocalSignal<ScrollAreaState>,
    pub(super) drag: StoredValue<ThumbDragMeta>,
    pub(super) can_hover: LocalSignal<bool>,
    pub(super) seek: Rc<dyn Fn(bool, f32)>,
    pub(super) idle_job: Option<FrameJobHandle>,
}

#[derive(Default)]
pub(super) struct ScrollAreaRegistry {
    pub(super) entries: RefCell<Vec<ScrollAreaEntry>>,
    pub(super) anc_metrics: RefCell<NodeSlotTable<AncMetric>>,
}

impl ScrollAreaRegistry {
    pub(super) fn subscribe_ancestors(reg: &Rc<Self>, cx: &mut MountCx<'_>, start: NodeId) {
        let mut cur = cx.store().parent(start).filter(|&p| p != start);
        for _ in 0..MAX_TREE_DEPTH {
            let Some(pid) = cur else {
                break;
            };
            let has_tf = cx.store().try_row::<Transform>(pid).is_some();
            let has_sc = cx
                .store()
                .try_row::<Scroll>(pid)
                .is_some_and(|s| s.axes() != ScrollAxes::None);
            if has_tf || has_sc {
                let seeded = if has_sc {
                    cx.last_scroll_offset(pid)
                } else {
                    None
                };
                let cur_req_seq = if has_sc {
                    cx.store()
                        .try_row::<Scroll>(pid)
                        .map_or(0, |s| s.requested_scroll_seq())
                } else {
                    0
                };
                let (inserted, need_l, need_s) = {
                    let mut tbl = reg.anc_metrics.borrow_mut();
                    if let Some(m) = tbl.get_mut(pid) {
                        let nl = has_tf && !m.layout_sub;
                        if nl {
                            m.layout_sub = true;
                        }
                        let ns = has_sc && !m.scroll_sub;
                        if ns {
                            m.scroll_sub = true;
                            m.last_req_seq = cur_req_seq;
                            if let Some((sx, sy)) = seeded {
                                m.scroll_x = sx;
                                m.scroll_y = sy;
                            }
                        }
                        (false, nl, ns)
                    } else {
                        let (sx, sy) = seeded.unwrap_or((0.0, 0.0));
                        tbl.insert(
                            pid,
                            AncMetric {
                                scroll_x: sx,
                                scroll_y: sy,
                                last_req_seq: cur_req_seq,
                                layout_sub: has_tf,
                                scroll_sub: has_sc,
                                ..AncMetric::default()
                            },
                        );
                        (true, has_tf, has_sc)
                    }
                };
                let scope = cx
                    .node_scope(pid)
                    .filter(|&s| is_scope_alive(s))
                    .unwrap_or_else(current_scope_id);
                if inserted {
                    let r_drop = Rc::clone(reg);
                    on_node_cleanup_in_scope(scope, scope, move |_, _| {
                        let _ = r_drop.anc_metrics.borrow_mut().remove(pid);
                    });
                }
                if need_l {
                    let r_l = Rc::clone(reg);
                    in_scope(scope, || {
                        TypedEventModifier::<Layout> {
                            event: LayoutEvent::Layout,
                            listener: Rc::new(move |ev_cx| {
                                let ev = ev_cx.event();
                                let rect = Some(LayoutRect {
                                    x: ev.x(),
                                    y: ev.y(),
                                    width: ev.width(),
                                    height: ev.height(),
                                });
                                let mut tbl = r_l.anc_metrics.borrow_mut();
                                if let Some(m) = tbl.get_mut(pid) {
                                    m.rect = rect;
                                } else {
                                    tbl.insert(
                                        pid,
                                        AncMetric {
                                            rect,
                                            ..AncMetric::default()
                                        },
                                    );
                                }
                            }),
                        }
                        .apply(cx, pid);
                    });
                }
                if need_s {
                    let r_s = Rc::clone(reg);
                    in_scope(scope, || {
                        TypedEventModifier::<Layout> {
                            event: LayoutEvent::Resize,
                            listener: Rc::new(|_| {}),
                        }
                        .apply(cx, pid);
                        TypedEventModifier::<Scroll> {
                            event: ScrollEvent::Scroll,
                            listener: Rc::new(move |ev_cx| {
                                let (ev, req_seq) = (
                                    ev_cx.event(),
                                    ev_cx
                                        .store()
                                        .try_row::<Scroll>(pid)
                                        .map_or(0, |s| s.requested_scroll_seq()),
                                );
                                let mut tbl = r_s.anc_metrics.borrow_mut();
                                if let Some(m) = tbl.get_mut(pid) {
                                    m.scroll_x = ev.x();
                                    m.scroll_y = ev.y();
                                    m.last_req_seq = req_seq;
                                } else {
                                    tbl.insert(
                                        pid,
                                        AncMetric {
                                            scroll_x: ev.x(),
                                            scroll_y: ev.y(),
                                            last_req_seq: req_seq,
                                            ..AncMetric::default()
                                        },
                                    );
                                }
                            }),
                        }
                        .apply(cx, pid);
                    });
                }
            }
            cur = cx.store().parent(pid).filter(|&p| p != pid);
        }
    }
}

/// Converts a surface-space pointer `(sx, sy)` into local coordinates `(lx, ly)` inside `vp_node`
/// matching `LaidOutScene::surface_point_to_local_box`: walks ancestors from root to `vp_node`
/// applying inverse `Transform2D` around each ancestor's measured rect (handling non-origin
/// scaling, rotation, and translation) and adding each scroll ancestor's live scroll offset
/// (for both `ScrollArea` and plain `Scroll` ancestors).
pub(super) fn surface_to_local_box(
    store: &NodeStore,
    vp_node: NodeId,
    vp_rect: LayoutRect,
    sx: f32,
    sy: f32,
    entries: &[ScrollAreaEntry],
    anc_metrics: &NodeSlotTable<AncMetric>,
) -> Option<(f32, f32)> {
    let mut chain = [NodeId::NULL; MAX_TREE_DEPTH];
    let mut depth = 0usize;
    let mut cur = store.parent(vp_node).filter(|&p| p != vp_node);
    while let Some(pid) = cur {
        if depth >= MAX_TREE_DEPTH {
            break;
        }
        chain[depth] = pid;
        depth += 1;
        cur = store.parent(pid).filter(|&p| p != pid);
    }
    let (mut px, mut py) = (sx, sy);
    for i in (0..depth).rev() {
        let pid = chain[i];
        if let Some(tf_row) = store.try_row::<Transform>(pid) {
            let tf = Transform2D::from_ref(tf_row);
            if !tf.is_identity() {
                let rect = anc_metrics
                    .get(pid)
                    .and_then(|m| m.rect)
                    .or_else(|| {
                        entries
                            .iter()
                            .find(|e| e.root == pid || e.vp_ref.get() == Some(pid))
                            .and_then(|e| untrack(|| e.vp_rect.get()))
                    })
                    .unwrap_or(vp_rect);
                (px, py) =
                    tf.inverse_map_surface_point(px, py, rect.x, rect.y, rect.width, rect.height)?;
            }
        }
        if let Some(anc_sa) = entries.iter().find(|e| e.vp_ref.get() == Some(pid)) {
            let (asx, asy) = anc_sa.state.with_untracked(|s| (s.scroll_x, s.scroll_y));
            px += asx;
            py += asy;
        } else if let Some(m) = anc_metrics.get(pid) {
            let (mut asx, mut asy) = (m.scroll_x, m.scroll_y);
            if let Some(sc) = store.try_row::<Scroll>(pid)
                && sc.requested_scroll_seq() != 0
                && sc.requested_scroll_seq() != m.last_req_seq
            {
                if let Some(rx) = sc.requested_scroll_x().filter(|v| v.is_finite()) {
                    asx = rx;
                }
                if let Some(ry) = sc.requested_scroll_y().filter(|v| v.is_finite()) {
                    asy = ry;
                }
            }
            px += asx;
            py += asy;
        }
    }
    if let Some(tf_row) = store.try_row::<Transform>(vp_node) {
        let tf = Transform2D::from_ref(tf_row);
        if !tf.is_identity() {
            (px, py) = tf.inverse_map_surface_point(
                px,
                py,
                vp_rect.x,
                vp_rect.y,
                vp_rect.width,
                vp_rect.height,
            )?;
        }
    }
    Some((px - vp_rect.x, py - vp_rect.y))
}

#[inline]
pub(super) fn is_descendant_or_self(store: &NodeStore, mut node: NodeId, ancestor: NodeId) -> bool {
    for _ in 0..MAX_TREE_DEPTH {
        if node == ancestor {
            return true;
        }
        match store.parent(node) {
            Some(p) if p != node => node = p,
            _ => break,
        }
    }
    false
}

#[inline]
pub(super) fn hit_vertical_strip(lx: f32, ly: f32, vp_w: f32, vp_h: f32, on_left: bool) -> bool {
    if !(lx.is_finite() && ly.is_finite() && vp_w > 0.0 && vp_h > 0.0) {
        return false;
    }
    let in_x = if on_left {
        (0.0..=THIN_TRACK_HIT_PX).contains(&lx)
    } else {
        lx >= (vp_w - THIN_TRACK_HIT_PX).max(0.0) && lx <= vp_w
    };
    in_x && ly >= 0.0 && ly <= vp_h
}

#[inline]
pub(super) fn hit_horizontal_strip(lx: f32, ly: f32, vp_w: f32, vp_h: f32) -> bool {
    if !(lx.is_finite() && ly.is_finite() && vp_w > 0.0 && vp_h > 0.0) {
        return false;
    }
    lx >= 0.0 && lx <= vp_w && ly >= (vp_h - THIN_TRACK_HIT_PX).max(0.0) && ly <= vp_h
}

impl ScrollAreaEntry {
    pub(super) fn clear_press_suppression(&self) {
        let mut cur = self.drag.get();
        if cur.suppress_next_press
            || cur.suppressed_press_target.is_some()
            || cur.awaiting_post_up_capture_loss
        {
            cur.suppress_next_press = false;
            cur.suppressed_press_target = None;
            cur.awaiting_post_up_capture_loss = false;
            self.drag.set(cur);
        }
    }

    pub(super) fn end_drag(&self, clear_press: bool) {
        let mut cur = self.drag.get();
        if !cur.active && (!clear_press || !cur.suppress_next_press) {
            return;
        }
        let vertical = cur.vertical;
        cur.active = false;
        if clear_press {
            cur.suppress_next_press = false;
            cur.suppressed_press_target = None;
            cur.awaiting_post_up_capture_loss = false;
        } else {
            cur.awaiting_post_up_capture_loss = true;
        }
        self.drag.set(cur);
        self.state.with_mut(|s| {
            if vertical {
                s.v_dragging = false;
            } else {
                s.h_dragging = false;
            }
        });
        if self.state.with_untracked(|s| s.mode.uses_thin_overlay())
            && let Some(h) = self.idle_job.as_ref()
        {
            h.request_after(DEFAULT_SCROLLBAR_IDLE_MS as u32);
        }
    }
}
