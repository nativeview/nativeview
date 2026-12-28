//! Cascade media/scroll-padding queries and core scroll-into-view planning/execution loop.

use nativeview_abi::EdgeInsets;
use nativeview_engine::LayoutRect;
use nativeview_interop::traits::{
    CanHover, ColorScheme, ContainerSize, HighContrast, Printing, ReducedMotion, use_trait,
};
#[cfg(feature = "overlays")]
use nativeview_layout::{MeasuredResponsiveEnv, StyleCascade};
use nativeview_reactive::{ScopeId, Trigger, current_scope_id, untrack};
use nativeview_store::{MAX_TREE_DEPTH, NodeId, NodeStore, Transaction};
use nativeview_tables::interaction::style_rules_of;
use nativeview_tables::media::{MediaContrastPref, MediaEnv};
use nativeview_tables::rules::RuleSummaryMask;
use nativeview_tables::tables::{ContainerType, Layout, Overlay, OverlayFlags, Scroll, ScrollAxes};
#[cfg(not(feature = "overlays"))]
use nativeview_tables::tables::{Overflow, Visual, is_node_rtl};
use nativeview_view::MountCx;

use super::state::{SCROLL_METRICS_STATE_KEY, SurfaceScrollState};
use super::types::{
    ScrollAncestorMetric, ScrollIntoViewBehavior, ScrollIntoViewOptions, compute_single_step,
};

pub(super) fn read_media_env(state: &SurfaceScrollState) -> MediaEnv {
    let (w, h) = if let Some(r) = state.get(NodeId::ROOT).rect
        && r.width > 0.0
        && r.height > 0.0
    {
        (r.width, r.height)
    } else {
        let cs = untrack(use_trait::<ContainerSize>);
        (cs.width.max(0.0), cs.height.max(0.0))
    };
    MediaEnv {
        width_pt: w,
        height_pt: h,
        dark_mode: untrack(use_trait::<ColorScheme>) == ColorScheme::Dark,
        reduced_motion: untrack(use_trait::<ReducedMotion>),
        coarse_pointer: !untrack(use_trait::<CanHover>),
        is_print: untrack(use_trait::<Printing>),
        contrast: if untrack(use_trait::<HighContrast>) {
            MediaContrastPref::More
        } else {
            MediaContrastPref::NoPreference
        },
        ..MediaEnv::default()
    }
}

#[inline]
pub(super) fn effective_scroll_axes(
    store: &NodeStore,
    id: NodeId,
    media: Option<&MediaEnv>,
    state: &SurfaceScrollState,
) -> (bool, bool) {
    #[cfg(feature = "overlays")]
    {
        let trk = state.interaction.borrow();
        let env = MeasuredResponsiveEnv {
            media,
            measure: |nid| state.get(nid).rect.map(|r| (r.width, r.height)),
        };
        StyleCascade {
            responsive: &env,
            interaction: Some(&*trk),
            inert: None,
        }
        .scroll_axes_allow(store, id)
    }
    #[cfg(not(feature = "overlays"))]
    {
        let _ = (media, state);
        if let Some(sc) = store.try_row::<Scroll>(id) {
            return sc.axes().allow();
        }
        store.try_row::<Visual>(id).map_or((false, false), |v| {
            (
                matches!(v.overflow_x(), Overflow::Auto | Overflow::Scroll),
                matches!(v.overflow_y(), Overflow::Auto | Overflow::Scroll),
            )
        })
    }
}

#[inline]
fn effective_scroll_facts(
    store: &NodeStore,
    id: NodeId,
    media: Option<&MediaEnv>,
    state: &SurfaceScrollState,
) -> ((bool, bool), EdgeInsets, bool) {
    #[cfg(feature = "overlays")]
    {
        let trk = state.interaction.borrow();
        let env = MeasuredResponsiveEnv {
            media,
            measure: |nid| state.get(nid).rect.map(|r| (r.width, r.height)),
        };
        let cascade = StyleCascade {
            responsive: &env,
            interaction: Some(&*trk),
            inert: None,
        };
        let [top, right, bottom, left] = cascade.scroll_padding(store, id);
        (
            cascade.scroll_axes_allow(store, id),
            EdgeInsets {
                top,
                right,
                bottom,
                left,
            },
            cascade.is_rtl(store, id),
        )
    }
    #[cfg(not(feature = "overlays"))]
    {
        let pad = store
            .try_row::<Scroll>(id)
            .map_or(EdgeInsets::all(0.0), |s| EdgeInsets {
                top: f32::from(s.scroll_padding_top()),
                right: f32::from(s.scroll_padding_right()),
                bottom: f32::from(s.scroll_padding_bottom()),
                left: f32::from(s.scroll_padding_left()),
            });
        (
            effective_scroll_axes(store, id, media, state),
            pad,
            is_node_rtl(store, id),
        )
    }
}

#[inline]
pub(super) const fn axes_from_allow(allow: (bool, bool)) -> ScrollAxes {
    match allow {
        (true, true) => ScrollAxes::Both,
        (true, false) => ScrollAxes::Horizontal,
        (false, true) => ScrollAxes::Vertical,
        (false, false) => ScrollAxes::None,
    }
}

#[inline]
pub(super) fn write_scroll_request(
    tx: &mut Transaction<'_>,
    node: NodeId,
    x: Option<f32>,
    y: Option<f32>,
) {
    let seq = tx
        .store()
        .try_row::<Scroll>(node)
        .map_or(1, |sc| sc.requested_scroll_seq().wrapping_add(1).max(1));
    tx.edit::<Scroll>(node)
        .requested_scroll_x(x)
        .requested_scroll_y(y)
        .requested_scroll_seq(seq);
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum RevealOutcome {
    PendingMetrics,
    AlreadyVisible,
    Applied(usize),
}

#[derive(Clone, Copy, PartialEq)]
pub(super) enum SubReveal {
    Rect(LayoutRect),
    ByteRange(usize, usize),
}

#[derive(Clone, Copy)]
pub(super) struct RevealRequest {
    pub(super) target: NodeId,
    pub(super) sub: Option<SubReveal>,
    pub(super) options: ScrollIntoViewOptions,
    pub(super) reduced_motion: bool,
    pub(super) is_headless: bool,
    pub(super) waiter: Option<Trigger>,
    pub(super) owner_scope: ScopeId,
    pub(super) allow_smooth_job: bool,
}

pub(super) fn run_scroll_into_view(cx: &mut MountCx<'_>, req: RevealRequest) -> RevealOutcome {
    let RevealRequest {
        target,
        sub,
        options,
        reduced_motion,
        is_headless,
        waiter,
        owner_scope,
        allow_smooth_job,
    } = req;
    if target.is_null() || !cx.store().is_live(target) {
        return RevealOutcome::AlreadyVisible;
    }
    let Some(state) = cx.surface_state(SCROLL_METRICS_STATE_KEY, SurfaceScrollState::default)
    else {
        return RevealOutcome::AlreadyVisible;
    };
    if cx.store().is_live(NodeId::ROOT) {
        SurfaceScrollState::ensure_subscribed(&state, cx, NodeId::ROOT, None);
    }
    let media = read_media_env(&state);
    SurfaceScrollState::ensure_subscribed(&state, cx, target, Some(&media));
    let Some(tr) = state.get(target).rect else {
        if let Some(w) = waiter {
            state.add_waiter(w);
        }
        return RevealOutcome::PendingMetrics;
    };
    if !(tr.x.is_finite() && tr.y.is_finite() && tr.width.is_finite() && tr.height.is_finite()) {
        return RevealOutcome::AlreadyVisible;
    }

    let (mut qcur, mut qhops) = (cx.store().parent(target), 0usize);
    while let Some(qid) = qcur {
        if qhops >= MAX_TREE_DEPTH {
            break;
        }
        qhops += 1;
        if media.width_pt <= 0.0
            && style_rules_of(cx.store(), qid)
                .is_some_and(|r| r.has_any(RuleSummaryMask::HAS_MEDIA))
        {
            if let Some(w) = waiter {
                state.add_waiter(w);
            }
            return RevealOutcome::PendingMetrics;
        }
        if cx
            .store()
            .try_row::<Layout>(qid)
            .is_some_and(|l| l.container_type() != ContainerType::Normal)
        {
            SurfaceScrollState::ensure_subscribed(&state, cx, qid, Some(&media));
            if state.get(qid).rect.is_none() {
                if let Some(w) = waiter {
                    state.add_waiter(w);
                }
                return RevealOutcome::PendingMetrics;
            }
        }
        qcur = cx.store().parent(qid).filter(|&p| p != qid);
    }

    let resolved_sub = match sub {
        Some(SubReveal::Rect(sr)) => Some(sr),
        #[cfg(feature = "overlays")]
        Some(SubReveal::ByteRange(s, e)) if s < e => {
            let host_m = nativeview_reactive::try_use_context::<
                Option<nativeview_engine::HostTextMeasurer>,
            >()
            .flatten();
            let direct_m = if host_m.is_none() {
                nativeview_reactive::try_use_context::<
                    std::sync::Arc<dyn nativeview_layout::TextMeasurer>,
                >()
            } else {
                None
            };
            let meas = host_m
                .as_ref()
                .and_then(|h| {
                    h.downcast_ref::<std::sync::Arc<dyn nativeview_layout::TextMeasurer>>()
                })
                .map(|a| &**a)
                .or(direct_m.as_deref());
            state.range_cache.borrow_mut().resolve_text_range_rect(
                cx.store(),
                target,
                tr.width,
                s,
                e,
                meas,
            )
        }
        Some(SubReveal::ByteRange(_, _)) | None => None,
    };
    let mut cur_box = match resolved_sub {
        Some(sr)
            if sr.x.is_finite()
                && sr.y.is_finite()
                && sr.width.is_finite()
                && sr.height.is_finite() =>
        {
            (
                tr.x + sr.x,
                tr.y + sr.y,
                tr.x + sr.x + sr.width.max(0.0),
                tr.y + sr.y + sr.height.max(0.0),
            )
        }
        _ => (
            tr.x,
            tr.y,
            tr.x + tr.width.max(0.0),
            tr.y + tr.height.max(0.0),
        ),
    };
    let (mut cur, mut hops, mut pending) = (cx.store().parent(target), 0usize, false);
    {
        let mut plan = state.plan_scratch.borrow_mut();
        plan.clear();
        while let Some(pid) = cur {
            if hops >= MAX_TREE_DEPTH {
                break;
            }
            hops += 1;
            let (allow, scroll_padding, is_rtl) =
                effective_scroll_facts(cx.store(), pid, Some(&media), &state);
            if allow.0 || allow.1 {
                SurfaceScrollState::ensure_subscribed(&state, cx, pid, Some(&media));
                let m = state.get(pid);
                let sc = cx.store().try_row::<Scroll>(pid);
                let has_virtual = sc.is_some_and(|s| {
                    s.virtual_total_width().is_some() || s.virtual_total_height().is_some()
                });
                if m.rect.is_none() || (!m.scroll_seen && !has_virtual) {
                    pending = true;
                    break;
                }
                let vp = m.rect.unwrap_or_default();
                let cw = if m.content_w > 0.0 {
                    m.content_w
                } else {
                    sc.and_then(|s| s.virtual_total_width()).unwrap_or(vp.width)
                };
                let ch = if m.content_h > 0.0 {
                    m.content_h
                } else {
                    sc.and_then(|s| s.virtual_total_height())
                        .unwrap_or(vp.height)
                };
                let spacer = sc
                    .and_then(|s| s.virtual_top_spacer())
                    .filter(|v| v.is_finite() && *v > 0.0)
                    .unwrap_or(0.0);
                let anc = ScrollAncestorMetric {
                    node: pid,
                    viewport: vp,
                    scroll_offset: (m.scroll_x, m.scroll_y),
                    max_offset: ((cw - vp.width).max(0.0), (ch - vp.height).max(0.0)),
                    allow_axes: allow,
                    scroll_padding,
                    is_rtl,
                    virtual_top_spacer: spacer,
                };
                if let Some(step) = compute_single_step(&mut cur_box, &anc, options) {
                    plan.push((step, allow));
                }
                if !options.nested {
                    break;
                }
            } else {
                state.cancel_smooth(pid);
            }
            if cx
                .store()
                .try_row::<Overlay>(pid)
                .is_some_and(|o| o.options().contains(OverlayFlags::OPEN))
            {
                break;
            }
            cur = cx.store().parent(pid).filter(|&p| p != pid);
        }
        if pending {
            plan.clear();
            if let Some(w) = waiter {
                state.add_waiter(w);
            }
            return RevealOutcome::PendingMetrics;
        }
    }

    let dur_ms = if options.duration_ms.is_finite() && options.duration_ms > 0.0 {
        options.duration_ms
    } else {
        0.0
    };
    let can_smooth = allow_smooth_job && SurfaceScrollState::ensure_smooth_job(&state, cx);
    let instant = reduced_motion
        || is_headless
        || !can_smooth
        || options.behavior == ScrollIntoViewBehavior::Instant
        || dur_ms <= 0.0;
    let (mut moved, mut any_smooth) = (0usize, false);
    for &(step, allow) in state.plan_scratch.borrow().iter() {
        if !step.changed {
            state.cancel_smooth(step.node);
            continue;
        }
        moved += 1;
        if instant {
            state.cancel_smooth(step.node);
            write_scroll_request(
                &mut cx.tx,
                step.node,
                allow.0.then_some(step.target_x),
                allow.1.then_some(step.target_y),
            );
            state.set_scroll(
                step.node,
                step.target_x,
                step.target_y,
                f32::NAN,
                f32::NAN,
                false,
            );
        } else {
            state.enqueue_smooth(step, allow, dur_ms, owner_scope);
            any_smooth = true;
        }
    }
    if any_smooth {
        state.request_smooth_frame();
    }
    if moved > 0 {
        RevealOutcome::Applied(moved)
    } else {
        RevealOutcome::AlreadyVisible
    }
}

/// Immediately computes and applies scroll-into-view requests inside `cx` (0 allocs steady state).
pub fn scroll_into_view_in_cx(
    cx: &mut MountCx<'_>,
    target: NodeId,
    options: ScrollIntoViewOptions,
    reduced_motion: bool,
    is_headless: bool,
) -> usize {
    match run_scroll_into_view(
        cx,
        RevealRequest {
            target,
            sub: None,
            options,
            reduced_motion,
            is_headless,
            waiter: None,
            owner_scope: current_scope_id(),
            allow_smooth_job: false,
        },
    ) {
        RevealOutcome::Applied(n) => n,
        _ => 0,
    }
}

/// Immediately computes and applies a text byte-range scroll-into-view inside `cx` (0 allocs warm).
pub fn scroll_into_view_range_in_cx(
    cx: &mut MountCx<'_>,
    target: NodeId,
    start_byte: usize,
    end_byte: usize,
    options: ScrollIntoViewOptions,
    reduced_motion: bool,
    is_headless: bool,
) -> usize {
    match run_scroll_into_view(
        cx,
        RevealRequest {
            target,
            sub: Some(SubReveal::ByteRange(start_byte, end_byte)),
            options,
            reduced_motion,
            is_headless,
            waiter: None,
            owner_scope: current_scope_id(),
            allow_smooth_job: false,
        },
    ) {
        RevealOutcome::Applied(n) => n,
        _ => 0,
    }
}
