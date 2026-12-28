//! Per-surface scroll metrics cache, smooth-scroll animation queue, and reactive node
//! subscription bookkeeping for [`super::use_scroll_into_view`].

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use nativeview_abi::{InteractionEvent, Key64, LayoutEvent, ScrollEvent};
use nativeview_engine::ext::frame::work_clock_us;
use nativeview_engine::ext::input::{InputKinds, InputPriority};
use nativeview_engine::{InteractionTracker, LayoutRect};
use nativeview_reactive::{
    ScopeId, Trigger, current_scope_id, in_scope, is_scope_alive, on_cleanup,
    on_node_cleanup_in_scope, parent_scope_of,
};
use nativeview_store::{MAX_TREE_DEPTH, NodeId, NodeSlotTable};
use nativeview_tables::interaction::{InteractionState, style_rules_of};
use nativeview_tables::media::MediaEnv;
use nativeview_tables::tables::{Interaction, Layout, Scroll};
use nativeview_view::{
    FrameJobHandle, Modifier, MountCx, TypedEventModifier, register_frame_job,
};

use super::observer::{LiveInteractionObserver, SmoothScrollJob};
use super::reveal::{axes_from_allow, effective_scroll_axes, read_media_env, write_scroll_request};
use super::types::ScrollIntoViewStep;

const PROG_ACK_EPS: f32 = 0.25;
const RECENT_WRITES_CAP: usize = 4;
pub(super) const SCROLL_METRICS_STATE_KEY: u64 = Key64::of("nv.primitives.into_view.metrics").0;
const SCROLL_INTERACTION_HOOK_KEY: u64 = Key64::of("nv.primitives.into_view.interaction").0;

#[derive(Debug, Clone, Copy, Default)]
pub(super) struct NodeMetrics {
    pub(super) rect: Option<LayoutRect>,
    pub(super) scroll_x: f32,
    pub(super) scroll_y: f32,
    pub(super) last_host_x: f32,
    pub(super) last_host_y: f32,
    pub(super) content_w: f32,
    pub(super) content_h: f32,
    pub(super) scroll_seen: bool,
    pub(super) resize_metric_pending: bool,
    pub(super) layout_sub: bool,
    pub(super) scroll_sub: bool,
    pub(super) state_sub: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum AckResult {
    Matched { has_newer_pending: bool },
    Unmatched,
}

#[derive(Debug, Clone, Copy)]
struct ActiveSmoothScroll {
    node: NodeId,
    owner_scope: ScopeId,
    from_x: f32,
    from_y: f32,
    to_x: f32,
    to_y: f32,
    recent_writes: [(f32, f32); RECENT_WRITES_CAP],
    recent_len: u8,
    allow_x: bool,
    allow_y: bool,
    elapsed_ms: f32,
    duration_ms: f32,
}

impl ActiveSmoothScroll {
    fn record_write(&mut self, x: f32, y: f32) {
        let len = self.recent_len as usize;
        if len < RECENT_WRITES_CAP {
            self.recent_writes[len] = (x, y);
            self.recent_len = (len + 1) as u8;
        } else {
            self.recent_writes.copy_within(1..RECENT_WRITES_CAP, 0);
            self.recent_writes[RECENT_WRITES_CAP - 1] = (x, y);
        }
    }

    fn consume_ack(&mut self, x: f32, y: f32) -> AckResult {
        let len = self.recent_len as usize;
        for i in 0..len {
            let (wx, wy) = self.recent_writes[i];
            if (x - wx).abs() <= PROG_ACK_EPS && (y - wy).abs() <= PROG_ACK_EPS {
                let rem = len - (i + 1);
                self.recent_writes.copy_within(i + 1..len, 0);
                self.recent_len = rem as u8;
                return AckResult::Matched {
                    has_newer_pending: rem > 0,
                };
            }
        }
        AckResult::Unmatched
    }
}

#[derive(Default)]
pub(super) struct SurfaceScrollState {
    nodes: RefCell<NodeSlotTable<NodeMetrics>>,
    smooth: RefCell<Vec<ActiveSmoothScroll>>,
    pub(super) plan_scratch: RefCell<Vec<(ScrollIntoViewStep, (bool, bool))>>,
    smooth_job: RefCell<Option<FrameJobHandle>>,
    pub(super) interaction: RefCell<InteractionTracker>,
    last_tick_us: Cell<u64>,
    waiters: RefCell<Vec<Trigger>>,
    #[cfg(feature = "overlays")]
    pub(super) range_cache: RefCell<crate::widgets::selection_area::range_reveal::RangeRevealCache>,
}

#[inline]
fn surface_root_scope(mut scope: ScopeId) -> ScopeId {
    for _ in 0..MAX_TREE_DEPTH {
        let Some(p) = parent_scope_of(scope) else {
            break;
        };
        if p == scope || !is_scope_alive(p) {
            break;
        }
        scope = p;
    }
    scope
}

impl SurfaceScrollState {
    pub(super) fn add_waiter(&self, trigger: Trigger) {
        let mut w = self.waiters.borrow_mut();
        if !w.contains(&trigger) {
            w.push(trigger);
        }
    }

    fn notify_waiters(&self) {
        for trigger in self.waiters.borrow_mut().drain(..) {
            trigger.notify();
        }
    }

    fn set_rect(&self, node: NodeId, rect: LayoutRect) {
        {
            let mut tbl = self.nodes.borrow_mut();
            if let Some(m) = tbl.get_mut(node) {
                m.rect = Some(rect);
            } else {
                tbl.insert(
                    node,
                    NodeMetrics {
                        rect: Some(rect),
                        ..NodeMetrics::default()
                    },
                );
            }
        }
        self.notify_waiters();
    }

    fn set_size(&self, node: NodeId, width: f32, height: f32) {
        {
            let mut tbl = self.nodes.borrow_mut();
            if let Some(m) = tbl.get_mut(node) {
                m.resize_metric_pending = true;
                if let Some(r) = m.rect.as_mut() {
                    r.width = width;
                    r.height = height;
                } else {
                    m.rect = Some(LayoutRect {
                        x: 0.0,
                        y: 0.0,
                        width,
                        height,
                    });
                }
            } else {
                tbl.insert(
                    node,
                    NodeMetrics {
                        rect: Some(LayoutRect {
                            x: 0.0,
                            y: 0.0,
                            width,
                            height,
                        }),
                        resize_metric_pending: true,
                        ..NodeMetrics::default()
                    },
                );
            }
        }
        self.notify_waiters();
    }

    pub(super) fn set_scroll(
        &self,
        node: NodeId,
        x: f32,
        y: f32,
        cw: f32,
        ch: f32,
        from_host: bool,
    ) {
        let is_pure_resize_metric = if from_host {
            self.nodes.borrow_mut().get_mut(node).is_some_and(|m| {
                let p = m.resize_metric_pending;
                m.resize_metric_pending = false;
                p && m.scroll_seen
                    && (x - m.last_host_x).abs() <= 1e-4
                    && (y - m.last_host_y).abs() <= 1e-4
            })
        } else {
            false
        };
        let mut keep_newer_planned = false;
        if from_host && !is_pure_resize_metric {
            let mut list = self.smooth.borrow_mut();
            let mut cancel_idx = None;
            for (i, it) in list.iter_mut().enumerate() {
                if it.node != node {
                    continue;
                }
                match it.consume_ack(x, y) {
                    AckResult::Matched { has_newer_pending } => {
                        keep_newer_planned = has_newer_pending;
                    }
                    AckResult::Unmatched => {
                        cancel_idx = Some(i);
                    }
                }
                break;
            }
            if let Some(i) = cancel_idx {
                list.swap_remove(i);
            }
        }
        {
            let mut tbl = self.nodes.borrow_mut();
            if let Some(m) = tbl.get_mut(node) {
                if !from_host {
                    m.resize_metric_pending = false;
                }
                if !is_pure_resize_metric && !keep_newer_planned {
                    m.scroll_x = x;
                    m.scroll_y = y;
                }
                if from_host {
                    m.last_host_x = x;
                    m.last_host_y = y;
                }
                m.scroll_seen = true;
                if cw.is_finite() && cw > 0.0 {
                    m.content_w = cw;
                }
                if ch.is_finite() && ch > 0.0 {
                    m.content_h = ch;
                }
            } else {
                tbl.insert(
                    node,
                    NodeMetrics {
                        scroll_x: x,
                        scroll_y: y,
                        last_host_x: if from_host { x } else { 0.0 },
                        last_host_y: if from_host { y } else { 0.0 },
                        scroll_seen: true,
                        content_w: if cw.is_finite() { cw.max(0.0) } else { 0.0 },
                        content_h: if ch.is_finite() { ch.max(0.0) } else { 0.0 },
                        ..NodeMetrics::default()
                    },
                );
            }
        }
        if from_host {
            self.notify_waiters();
        }
    }

    pub(super) fn cancel_smooth(&self, node: NodeId) {
        self.smooth.borrow_mut().retain(|s| s.node != node);
    }

    pub(super) fn ensure_smooth_job(state: &Rc<Self>, cx: &MountCx<'_>) -> bool {
        if state.smooth_job.borrow().is_some() {
            return true;
        }
        let root_scope = cx
            .node_scope(NodeId::ROOT)
            .unwrap_or_else(|| surface_root_scope(current_scope_id()));
        let handle = in_scope(root_scope, || {
            let h = register_frame_job(SmoothScrollJob {
                state: Rc::clone(state),
            });
            if h.is_some() {
                let s = Rc::clone(state);
                on_cleanup(move || {
                    let _ = s.smooth_job.borrow_mut().take();
                });
            }
            h
        });
        if let Some(h) = handle {
            *state.smooth_job.borrow_mut() = Some(h);
            true
        } else {
            false
        }
    }

    pub(super) fn request_smooth_frame(&self) {
        if let Some(h) = self.smooth_job.borrow().as_ref() {
            h.request_next_frame();
        }
    }

    pub(super) fn enqueue_smooth(
        &self,
        step: ScrollIntoViewStep,
        allow: (bool, bool),
        duration_ms: f32,
        owner_scope: ScopeId,
    ) {
        let mut list = self.smooth.borrow_mut();
        let next = ActiveSmoothScroll {
            node: step.node,
            owner_scope,
            from_x: step.from_x,
            from_y: step.from_y,
            to_x: step.target_x,
            to_y: step.target_y,
            recent_writes: [(0.0, 0.0); RECENT_WRITES_CAP],
            recent_len: 0,
            allow_x: allow.0,
            allow_y: allow.1,
            elapsed_ms: 0.0,
            duration_ms: duration_ms.max(1.0),
        };
        if list.is_empty() {
            self.last_tick_us.set(work_clock_us().unwrap_or(0));
        }
        if let Some(slot) = list.iter_mut().find(|s| s.node == step.node) {
            *slot = next;
        } else {
            list.push(next);
        }
    }

    pub(super) fn step_smooth(&self, cx: &mut MountCx<'_>) -> bool {
        let mut list = self.smooth.borrow_mut();
        if list.is_empty() {
            return false;
        }
        let dt_ms = work_clock_us().map_or(16.0, |now| {
            let prev = self.last_tick_us.replace(now);
            if prev > 0 && now > prev {
                ((now - prev) as f32 / 1_000.0).clamp(1.0, 100.0)
            } else {
                16.0
            }
        });
        let (mut write, len) = (0usize, list.len());
        for read in 0..len {
            let mut it = list[read];
            if !cx.store().is_live(it.node) || !is_scope_alive(it.owner_scope) {
                continue;
            }
            let media = in_scope(it.owner_scope, || read_media_env(self));
            let live_allow = effective_scroll_axes(cx.store(), it.node, Some(&media), self);
            it.allow_x &= live_allow.0;
            it.allow_y &= live_allow.1;
            if !it.allow_x && !it.allow_y {
                continue;
            }
            let t = if media.reduced_motion {
                1.0
            } else {
                it.elapsed_ms += dt_ms;
                (it.elapsed_ms / it.duration_ms).clamp(0.0, 1.0)
            };
            let ease = 1.0 - (1.0 - t).powi(3);
            let (x, y) = (
                it.from_x + (it.to_x - it.from_x) * ease,
                it.from_y + (it.to_y - it.from_y) * ease,
            );
            it.record_write(x, y);
            write_scroll_request(
                &mut cx.tx,
                it.node,
                it.allow_x.then_some(x),
                it.allow_y.then_some(y),
            );
            self.set_scroll(it.node, x, y, f32::NAN, f32::NAN, false);
            if t < 1.0 {
                list[write] = it;
                write += 1;
            }
        }
        list.truncate(write);
        write > 0
    }

    pub(super) fn get(&self, node: NodeId) -> NodeMetrics {
        self.nodes.borrow().get(node).copied().unwrap_or_default()
    }

    fn clear_node(&self, node: NodeId) {
        if let Some(m) = self.nodes.borrow_mut().get_mut(node) {
            *m = NodeMetrics::default();
        }
        self.cancel_smooth(node);
    }

    pub(super) fn ensure_subscribed(
        state: &Rc<Self>,
        cx: &mut MountCx<'_>,
        node: NodeId,
        media: Option<&MediaEnv>,
    ) {
        if node != NodeId::ROOT
            && cx.store().is_live(NodeId::ROOT)
            && !state.get(NodeId::ROOT).layout_sub
        {
            Self::ensure_subscribed(state, cx, NodeId::ROOT, None);
        }
        let node_scope = cx.node_scope(node).unwrap_or_else(current_scope_id);
        let allow = effective_scroll_axes(cx.store(), node, media, state);
        let can_scroll = allow.0 || allow.1;
        if !can_scroll {
            state.cancel_smooth(node);
        }
        let wants_live_state = style_rules_of(cx.store(), node).is_some_and(|r| {
            r.referenced_self_states()
                .intersects(InteractionState::LIVE_MASK)
        });
        let (need_layout, need_scroll, need_state) = {
            let mut tbl = state.nodes.borrow_mut();
            if let Some(m) = tbl.get_mut(node) {
                let nl = !m.layout_sub;
                if nl {
                    m.layout_sub = true;
                }
                let ns = !m.scroll_sub && can_scroll;
                if ns {
                    m.scroll_sub = true;
                }
                let nst = !m.state_sub && wants_live_state;
                if nst {
                    m.state_sub = true;
                }
                (nl, ns, nst)
            } else {
                tbl.insert(
                    node,
                    NodeMetrics {
                        layout_sub: true,
                        scroll_sub: can_scroll,
                        state_sub: wants_live_state,
                        ..NodeMetrics::default()
                    },
                );
                (true, can_scroll, wants_live_state)
            }
        };
        let bind_scope = if is_scope_alive(node_scope) {
            node_scope
        } else {
            current_scope_id()
        };
        if need_layout {
            let (st_drop, st_l) = (Rc::clone(state), Rc::clone(state));
            on_node_cleanup_in_scope(bind_scope, bind_scope, move |_, _| {
                st_drop.clear_node(node);
            });
            in_scope(bind_scope, || {
                TypedEventModifier::<Layout> {
                    event: LayoutEvent::Layout,
                    listener: Rc::new(move |ev_cx| {
                        let ev = ev_cx.event();
                        st_l.set_rect(
                            node,
                            LayoutRect {
                                x: ev.x(),
                                y: ev.y(),
                                width: ev.width(),
                                height: ev.height(),
                            },
                        );
                    }),
                }
                .apply(cx, node);
            });
        }
        if need_scroll {
            if !cx.store().has::<Scroll>(node) {
                cx.tx.edit::<Scroll>(node).axes(axes_from_allow(allow));
            }
            let (st_r, st_s) = (Rc::clone(state), Rc::clone(state));
            in_scope(bind_scope, || {
                TypedEventModifier::<Layout> {
                    event: LayoutEvent::Resize,
                    listener: Rc::new(move |ev_cx| {
                        let ev = ev_cx.event();
                        st_r.set_size(node, ev.width(), ev.height());
                    }),
                }
                .apply(cx, node);
                TypedEventModifier::<Scroll> {
                    event: ScrollEvent::Scroll,
                    listener: Rc::new(move |ev_cx| {
                        let ev = ev_cx.event();
                        st_s.set_scroll(node, ev.x(), ev.y(), ev.width(), ev.height(), true);
                    }),
                }
                .apply(cx, node);
            });
        }
        if need_state {
            cx.tx
                .edit::<Interaction>(node)
                .listen(InteractionEvent::Focus)
                .listen(InteractionEvent::Blur)
                .listen(InteractionEvent::PointerMove)
                .listen(InteractionEvent::PointerEnter)
                .listen(InteractionEvent::PointerLeave)
                .listen(InteractionEvent::PointerDown)
                .listen(InteractionEvent::PointerUp)
                .listen(InteractionEvent::PointerCancel);
            if cx.store().is_live(NodeId::ROOT) {
                cx.tx
                    .edit::<Interaction>(NodeId::ROOT)
                    .listen(InteractionEvent::PointerLeave);
            }
            let st_ic = Rc::clone(state);
            let kinds = InputKinds::EMPTY
                .with(InteractionEvent::Focus)
                .with(InteractionEvent::Blur)
                .with(InteractionEvent::PointerMove)
                .with(InteractionEvent::PointerEnter)
                .with(InteractionEvent::PointerLeave)
                .with(InteractionEvent::PointerDown)
                .with(InteractionEvent::PointerUp)
                .with(InteractionEvent::PointerCancel);
            cx.ensure_input_interceptor(
                SCROLL_INTERACTION_HOOK_KEY,
                kinds,
                InputPriority::HIGH,
                move || Box::new(LiveInteractionObserver { state: st_ic }),
            );
        }
    }
}
