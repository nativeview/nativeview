//! Host tests of the Web projection planner: the measured before/after rectangles a browser
//! would report feed [`WebProjection`], and the planned `element.animate(...)` keyframes are
//! checked against the shared engine's analytic flights (frame-0 inversion, top-layer flag,
//! `ClipMorph` clip paths, child counter-scale, cross-fade alpha, `currentTime` interruption,
//! reduced motion).

use std::cell::RefCell;
use std::collections::HashMap;

use nativeview_abi::{Key64, NodeId};
use nativeview_engine::LayoutRect;
use nativeview_motion::projection::{ProjectionCommand, ReducedMotionSharedMode, SharedLayer};
use nativeview_motion::{
    write_layout_projection, LayoutAnimMode, LayoutProjection, SharedContentMode,
    SharedElementConfig, SharedTransitionMode,
};
use nativeview_physics::{alpha_compensated_crossfade, sample_spring_waapi_stops, SpringSpec, SpringState, WaapiStop};
use nativeview_store::{ChangeSet, NodeStore, Transaction};
use nativeview_tables::tables::register_core_tables;

use crate::projection::{ProjectionAnimation, WebProjection};

fn rect(x: f32, y: f32, w: f32, h: f32) -> LayoutRect {
    LayoutRect { x, y, width: w, height: h }
}

/// A fake browser: committed store plus the rectangles `getBoundingClientRect()` returns.
struct Page {
    store: NodeStore,
    web: WebProjection,
    rects: RefCell<HashMap<NodeId, LayoutRect>>,
    now_ms: f64,
}

impl Page {
    fn new() -> Self {
        register_core_tables();
        Self { store: NodeStore::new(), web: WebProjection::default(), rects: RefCell::default(), now_ms: 0.0 }
    }

    fn set(&self, id: NodeId, r: LayoutRect) {
        self.rects.borrow_mut().insert(id, r);
    }

    /// One live commit: `before` sees the old rects, `layout` moves boxes, `after` plans.
    fn commit<R>(
        &mut self,
        animation_s: Option<f32>,
        f: impl FnOnce(&mut Transaction<'_>) -> R,
        layout: impl FnOnce(&Self, &R),
    ) -> (R, Vec<ProjectionAnimation>) {
        let mut changes = ChangeSet::default();
        let mut tx = self.store.tx();
        let out = f(&mut tx);
        tx.commit_into(&mut changes);
        let rects = self.rects.borrow().clone();
        self.web.before_commit(&self.store, &changes, self.now_ms, animation_s, &|id| rects.get(&id).copied());
        layout(self, &out);
        let rects = self.rects.borrow().clone();
        let plan = self.web.after_commit(&self.store, &|id| rects.get(&id).copied());
        (out, plan)
    }
}

fn child(tx: &mut Transaction<'_>, spec: Option<LayoutProjection>) -> NodeId {
    let n = tx.create();
    let mut kids = tx.store().children(NodeId::ROOT).to_vec();
    kids.push(n);
    tx.set_children(NodeId::ROOT, &kids);
    write_layout_projection(tx, n, spec);
    n
}

fn shared(cfg: SharedElementConfig) -> Option<LayoutProjection> {
    Some(LayoutProjection { layout_id: Key64::of("photo"), shared: cfg, ..LayoutProjection::new(LayoutAnimMode::None) })
}

fn anim(plan: &[ProjectionAnimation], id: NodeId) -> &ProjectionAnimation {
    plan.iter().find(|a| a.node == id).expect("animated")
}

/// `(tx, ty, sx, sy)` parsed back from a planned `transform`.
fn parse(t: &str) -> [f32; 4] {
    let nums: Vec<f32> = t
        .split(|c: char| !(c.is_ascii_digit() || c == '.' || c == '-' || c == 'e'))
        .filter_map(|s| s.parse().ok())
        .collect();
    [nums[0], nums[1], nums[2], nums[3]]
}

#[test]
fn layout_move_plans_an_inverted_first_keyframe_that_lands_on_identity() {
    let mut p = Page::new();
    let (a, _) = p.commit(None, |tx| child(tx, Some(LayoutProjection::new(LayoutAnimMode::Bounds))), |p, &a| {
        p.set(a, rect(0.0, 0.0, 100.0, 50.0));
    });
    let (_, plan) = p.commit(None, |tx| tx.set_children(NodeId::ROOT, &[a]), |p, _| p.set(a, rect(200.0, 100.0, 100.0, 50.0)));
    let an = anim(&plan, a);
    assert!(!an.promote && !an.hold && !an.ghost && an.duration_ms > 100.0);
    assert_eq!(an.frames[0].offset, 0.0);
    let first = parse(&an.frames[0].transform);
    assert!((first[0] + 200.0).abs() < 1e-3 && (first[1] + 100.0).abs() < 1e-3, "{first:?}");
    let last = an.frames.last().unwrap();
    assert_eq!(last.offset, 1.0);
    assert_eq!(parse(&last.transform), [0.0, 0.0, 1.0, 1.0]);
    assert!(an.frames.windows(2).all(|w| w[0].offset < w[1].offset), "offsets strictly increase (no duplicate stops)");
    assert!(an.frames.len() >= 8, "springs are sampled, not two-keyframe tweens");
}

fn swap(p: &mut Page, cfg: SharedElementConfig) -> (NodeId, Vec<ProjectionAnimation>) {
    let (thumb, _) = p.commit(None, |tx| child(tx, shared(cfg)), |p, &t| p.set(t, rect(16.0, 40.0, 80.0, 80.0)));
    p.commit(
        None,
        |tx| {
            tx.set_children(NodeId::ROOT, &[]);
            tx.remove(thumb);
            child(tx, shared(cfg))
        },
        |p, &hero| p.set(hero, rect(0.0, 0.0, 390.0, 260.0)),
    )
}

#[test]
fn shared_swap_is_lifted_and_starts_on_the_thumbnail() {
    let mut p = Page::new();
    let (hero, plan) = swap(&mut p, SharedElementConfig::new());
    let an = anim(&plan, hero);
    assert!(an.promote, "top-layer flight");
    let [tx, ty, sx, sy] = parse(&an.frames[0].transform);
    // Hero box (0, 0, 390, 260), center (195, 130) -> thumbnail center (56, 80), size 80x80.
    assert!((tx + 139.0).abs() < 1e-2 && (ty + 50.0).abs() < 1e-2, "{tx} {ty}");
    assert!((sx - 80.0 / 390.0).abs() < 1e-4 && (sy - 80.0 / 260.0).abs() < 1e-4);

    // `SharedLayer::InPlace` flies the same path without lifting the element.
    let (hero, plan) = swap(&mut Page::new(), SharedElementConfig::new().layer(SharedLayer::InPlace));
    let in_place = anim(&plan, hero);
    assert!(!in_place.promote, "in-place flight");
    assert_eq!(in_place.frames[0].transform, an.frames[0].transform);
}

#[test]
fn clip_morph_plans_uniform_scale_and_an_inset_clip_path() {
    let mut p = Page::new();
    let (hero, plan) = swap(&mut p, SharedElementConfig::new().content(SharedContentMode::ClipMorph));
    let an = anim(&plan, hero);
    let [_, _, sx, sy] = parse(&an.frames[0].transform);
    assert!((sx - sy).abs() < 1e-6, "uniform");
    let clip = an.frames[0].clip_path.as_deref().expect("clip-path");
    assert!(clip.starts_with("inset(") && clip.contains(" round "), "{clip}");
    assert_eq!(an.frames.last().unwrap().clip_path.as_deref(), Some("inset(0px 0px 0px 0px round 0px)"));
}

#[test]
fn preserve_aspect_children_get_counter_scale_keyframes() {
    let mut p = Page::new();
    let ((card, dot), _) = p.commit(
        None,
        |tx| {
            let card = child(tx, Some(LayoutProjection::new(LayoutAnimMode::Bounds)));
            let dot = tx.create();
            tx.set_children(card, &[dot]);
            write_layout_projection(tx, dot, Some(LayoutProjection::new(LayoutAnimMode::PreserveAspect)));
            (card, dot)
        },
        |p, &(c, d)| {
            p.set(c, rect(0.0, 0.0, 100.0, 100.0));
            p.set(d, rect(40.0, 40.0, 20.0, 20.0));
        },
    );
    let (_, plan) = p.commit(None, |tx| tx.set_children(NodeId::ROOT, &[card]), |p, _| {
        p.set(card, rect(0.0, 0.0, 400.0, 50.0));
        p.set(dot, rect(190.0, 15.0, 20.0, 20.0));
    });
    let (c, d) = (anim(&plan, card), anim(&plan, dot));
    assert_eq!(c.frames.len(), d.frames.len(), "one shared time grid");
    for (fc, fd) in c.frames.iter().zip(&d.frames) {
        let ([.., csx, csy], [.., dsx, dsy]) = (parse(&fc.transform), parse(&fd.transform));
        assert!((csx * dsx - 1.0).abs() < 1e-3 && (csy * dsy - 1.0).abs() < 1e-3, "net scale 1 at {}", fc.offset);
    }
}

#[test]
fn cross_fade_animates_both_elements_with_compensated_alpha_and_marks_the_ghost() {
    let mut p = Page::new();
    let cfg = SharedElementConfig::new().transition(SharedTransitionMode::CrossFade);
    let (thumb, _) = p.commit(None, |tx| child(tx, shared(cfg)), |p, &t| p.set(t, rect(16.0, 40.0, 80.0, 80.0)));
    let (hero, plan) = p.commit(None, |tx| child(tx, shared(cfg)), |p, &h| p.set(h, rect(0.0, 0.0, 390.0, 260.0)));
    let (src, dst) = (anim(&plan, thumb), anim(&plan, hero));
    assert!(src.ghost && !dst.ghost && src.promote && dst.promote);
    for (a, b) in src.frames.iter().zip(&dst.frames) {
        let (oa, ob) = (a.opacity.unwrap(), b.opacity.unwrap());
        assert!((1.0 - (1.0 - oa) * (1.0 - ob) - 1.0).abs() < 1e-5, "coverage stays 1 at {}", a.offset);
    }
    let (s0, d0) = alpha_compensated_crossfade(0.0);
    assert_eq!((src.frames[0].opacity, dst.frames[0].opacity), (Some(s0), Some(d0)));
    assert!(src.hold && src.frames.last().unwrap().opacity == Some(0.0), "the covered source stays hidden");
}

#[test]
fn current_time_interruption_resumes_exactly_where_the_running_animation_was() {
    let mut p = Page::new();
    let (a, _) = p.commit(None, |tx| child(tx, Some(LayoutProjection::new(LayoutAnimMode::Bounds))), |p, &a| {
        p.set(a, rect(0.0, 0.0, 100.0, 100.0));
    });
    let (_, plan) = p.commit(None, |tx| tx.set_children(NodeId::ROOT, &[a]), |p, _| p.set(a, rect(300.0, 0.0, 100.0, 100.0)));
    let first = anim(&plan, a).clone();
    // 100 ms later the page commits again; the element's box moves once more.
    let elapsed = 0.1;
    let (_, plan) = p.commit(Some(elapsed), |tx| tx.set_children(NodeId::ROOT, &[a]), |p, _| {
        p.set(a, rect(0.0, 200.0, 100.0, 100.0));
    });
    let second = anim(&plan, a);
    // Where the first animation was at 100 ms (linear between its stops), in viewport space.
    let off = elapsed * 1000.0 / first.duration_ms as f32;
    let i = first.frames.iter().position(|f| f.offset >= off).unwrap();
    let (f0, f1) = (&first.frames[i - 1], &first.frames[i]);
    let k = (off - f0.offset) / (f1.offset - f0.offset);
    let (x0, x1) = (parse(&f0.transform)[0], parse(&f1.transform)[0]);
    let visual_x_first = 300.0 + x0 + (x1 - x0) * k;
    let visual_x_second = 0.0 + parse(&second.frames[0].transform)[0];
    assert!((visual_x_first - visual_x_second).abs() < 0.5, "{visual_x_first} vs {visual_x_second}");
    let unknown = ProjectionCommand::Release { layout_id: Key64::of("none"), velocity: (0.0, 0.0), commit: true };
    assert!(!p.web.advance_and_apply(0.0, None, unknown), "no flight, nothing to release");
}

#[test]
fn reduced_motion_cross_fade_plans_opacity_only() {
    let mut p = Page::new();
    p.web.set_reduced_motion(true);
    let cfg = SharedElementConfig::new().reduced_motion(ReducedMotionSharedMode::CrossFade);
    let (thumb, _) = p.commit(None, |tx| child(tx, shared(cfg)), |p, &t| p.set(t, rect(16.0, 40.0, 80.0, 80.0)));
    let (hero, plan) = p.commit(None, |tx| child(tx, shared(cfg)), |p, &h| p.set(h, rect(0.0, 0.0, 390.0, 260.0)));
    for id in [thumb, hero] {
        let an = anim(&plan, id);
        assert!(!an.promote);
        assert!(an.frames.iter().all(|f| parse(&f.transform) == [0.0, 0.0, 1.0, 1.0]), "no movement");
        assert!((an.duration_ms - 120.0).abs() < 1e-3);
    }
    assert_eq!(anim(&plan, hero).frames[0].opacity, Some(0.0));
}

#[test]
fn a_covered_owner_at_rest_is_held_by_one_end_keyframe() {
    let mut p = Page::new();
    let (hero, _) = swap(&mut p, SharedElementConfig::new());
    // A second owner mounts on top and flies; once it settles the first stays covered.
    let (top, _) = p.commit(None, |tx| child(tx, shared(SharedElementConfig::new())), |p, &t| p.set(t, rect(0.0, 300.0, 390.0, 260.0)));
    let plan = settle(&mut p);
    let held = anim(&plan, hero);
    assert!(held.hold && held.ghost && !held.promote && held.duration_ms == 0.0, "{held:?}");
    assert_eq!(held.frames.len(), 1, "a single end keyframe (no synthesized end from the underlying style)");
    assert_eq!(held.frames[0].opacity, Some(0.0));
    assert!(plan.iter().all(|a| a.node != top), "the settled lead has no pose");
}

/// Commits nothing until every flight settled (wall time through `advance_and_apply`); returns
/// the plan of the settled state.
fn settle(p: &mut Page) -> Vec<ProjectionAnimation> {
    p.now_ms += 1.0;
    let noop = ProjectionCommand::Drop { layout_id: Key64::of("none") };
    let _ = p.web.advance_and_apply(p.now_ms, None, noop);
    p.now_ms += 5000.0;
    let _ = p.web.advance_and_apply(p.now_ms, None, noop);
    p.web.plan()
}

#[test]
fn a_reparented_shared_node_flies_although_before_commit_saw_the_new_parents() {
    let mut p = Page::new();
    let ((left, right, card), _) = p.commit(
        None,
        |tx| {
            let (left, right) = (child(tx, None), child(tx, None));
            let card = tx.create();
            tx.set_children(left, &[card]);
            write_layout_projection(tx, card, shared(SharedElementConfig::new()));
            (left, right, card)
        },
        |p, &(l, r, c)| {
            p.set(l, rect(0.0, 0.0, 200.0, 400.0));
            p.set(r, rect(200.0, 0.0, 200.0, 400.0));
            p.set(c, rect(16.0, 40.0, 80.0, 80.0));
        },
    );
    let (_, plan) = p.commit(
        None,
        |tx| {
            tx.set_children(left, &[]);
            tx.set_children(right, &[card]);
        },
        |p, _| p.set(card, rect(260.0, 120.0, 80.0, 80.0)),
    );
    let an = anim(&plan, card);
    assert!(an.promote && an.duration_ms > 100.0, "LiveTransfer flight in the top layer");
    let [tx, ty, ..] = parse(&an.frames[0].transform);
    assert!((tx + 244.0).abs() < 1e-2 && (ty + 80.0).abs() < 1e-2, "starts on the old box: {tx} {ty}");
    assert_eq!(an.layout, Some(rect(260.0, 120.0, 80.0, 80.0)), "lifted onto its new layout box");
}

#[test]
fn stops_follow_the_spring_of_the_running_flight() {
    let slow = SpringSpec { stiffness: 30.0, damping: 4.0, ..SpringSpec::snappy() };
    let spec = Some(LayoutProjection { spring: Some(slow), ..LayoutProjection::new(LayoutAnimMode::Bounds) });
    let mut p = Page::new();
    let (a, _) = p.commit(None, |tx| child(tx, spec), |p, &a| p.set(a, rect(0.0, 0.0, 100.0, 100.0)));
    let (_, plan) = p.commit(None, |tx| tx.set_children(NodeId::ROOT, &[a]), |p, _| p.set(a, rect(300.0, 0.0, 100.0, 100.0)));
    let an = anim(&plan, a);
    let mut stops = [WaapiStop::default(); 64];
    let (n, unit_s) = sample_spring_waapi_stops(&SpringState::new(0.0, 1.0), &slow, &mut stops);
    let duration_s = an.duration_ms as f32 / 1000.0;
    let expected: Vec<f32> = stops[..n].iter().map(|s| s.offset * unit_s).filter(|&t| t > 0.0 && t < duration_s).collect();
    assert!(expected.len() >= 4);
    for (f, t) in an.frames[1..].iter().zip(&expected) {
        assert!((f.offset * duration_s - t).abs() < 1e-3, "stop at {t}s, planned {}", f.offset * duration_s);
    }
}

#[test]
fn a_very_soft_spring_capped_at_its_settle_limit_still_ends_settled_and_unlifted() {
    let soft = SpringSpec { stiffness: 1.0, damping: 0.02, ..SpringSpec::snappy() };
    let spec = Some(LayoutProjection { layout_id: Key64::of("photo"), spring: Some(soft), ..LayoutProjection::new(LayoutAnimMode::None) });
    let mut p = Page::new();
    let (thumb, _) = p.commit(None, |tx| child(tx, spec), |p, &t| p.set(t, rect(16.0, 40.0, 80.0, 80.0)));
    let (hero, plan) = p.commit(
        None,
        |tx| {
            tx.set_children(NodeId::ROOT, &[]);
            tx.remove(thumb);
            child(tx, spec)
        },
        |p, &h| p.set(h, rect(0.0, 0.0, 390.0, 260.0)),
    );
    let an = anim(&plan, hero);
    assert!((an.duration_ms - 10_000.0).abs() < 1.0, "capped at the settle limit: {}", an.duration_ms);
    assert!(an.promote && !an.hold_promote && !an.hold, "ends on its box, so the finish listener unlifts it");
    let last = an.frames.last().unwrap();
    assert_eq!(last.offset, 1.0);
    assert_eq!(parse(&last.transform), [0.0, 0.0, 1.0, 1.0]);
}

/// An edge swipe's activating event navigates and scrubs at once: the scrub reaches the page
/// before the commit that starts the flight, waits for it, and holds the flight at its progress.
/// A command older than the TTL is dropped instead of freezing a later flight.
#[test]
fn a_scrub_sent_before_the_navigation_commit_applies_to_the_flight_it_starts() {
    for (wait_ms, scrubbed) in [(16.0, true), (super::PENDING_COMMAND_TTL_MS + 50.0, false)] {
        let mut p = Page::new();
        let cfg = SharedElementConfig::new();
        let (thumb, _) = p.commit(None, |tx| child(tx, shared(cfg)), |p, &t| p.set(t, rect(16.0, 40.0, 80.0, 80.0)));
        let scrub = ProjectionCommand::Scrub { layout_id: Key64::of("photo"), progress: 0.5, drag_offset: (0.0, 0.0) };
        assert!(!p.web.advance_and_apply(p.now_ms, None, scrub), "no flight yet");
        p.now_ms += wait_ms;
        let (hero, plan) = p.commit(
            None,
            |tx| {
                tx.set_children(NodeId::ROOT, &[]);
                tx.remove(thumb);
                child(tx, shared(cfg))
            },
            |p, &hero| p.set(hero, rect(0.0, 0.0, 390.0, 260.0)),
        );
        let an = anim(&plan, hero);
        assert_eq!(an.hold && an.duration_ms == 0.0, scrubbed, "waited {wait_ms} ms: {an:?}");
        if scrubbed {
            // Halfway between the thumbnail (center (56, 80), 80x80) and the hero (center
            // (195, 130), 390x260).
            let [tx, ty, sx, _] = parse(&an.frames[0].transform);
            assert!((tx + 69.5).abs() < 0.5 && (ty + 25.0).abs() < 0.5, "{tx} {ty}");
            assert!((sx - 235.0 / 390.0).abs() < 1e-2, "{sx}");
        }
    }
}

/// The deferred queue keeps one gesture per element: a cancelled swipe (a `Drop` or a release
/// back to the source sent before the flight existed) leaves nothing to freeze the next flight,
/// a lone release is ignored, and repeated scrubs keep only the latest.
#[test]
fn deferred_commands_keep_only_the_live_gesture_of_each_element() {
    let key = Key64::of("photo");
    let scrub = |progress| ProjectionCommand::Scrub { layout_id: key, progress, drag_offset: (0.0, 0.0) };
    let release = |commit| ProjectionCommand::Release { layout_id: key, velocity: (0.0, 0.0), commit };
    let navigate = |p: &mut Page, before: &[ProjectionCommand]| {
        let cfg = SharedElementConfig::new();
        let (thumb, _) = p.commit(None, |tx| child(tx, shared(cfg)), |p, &t| p.set(t, rect(16.0, 40.0, 80.0, 80.0)));
        for &cmd in before {
            assert!(!p.web.advance_and_apply(p.now_ms, None, cmd), "no flight yet");
            p.now_ms += 4.0;
        }
        let (hero, plan) = p.commit(
            None,
            |tx| {
                tx.set_children(NodeId::ROOT, &[]);
                tx.remove(thumb);
                child(tx, shared(cfg))
            },
            |p, &hero| p.set(hero, rect(0.0, 0.0, 390.0, 260.0)),
        );
        anim(&plan, hero).clone()
    };
    let held = |an: &ProjectionAnimation| an.hold && an.duration_ms == 0.0;
    let progress_of = |an: &ProjectionAnimation| parse(&an.frames[0].transform)[2];

    // Cancelled before the flight: the new flight plays normally.
    for cancel in [ProjectionCommand::Drop { layout_id: key }, release(false)] {
        let an = navigate(&mut Page::new(), &[scrub(0.5), cancel]);
        assert!(!held(&an) && an.duration_ms > 100.0, "{cancel:?}: {an:?}");
    }
    // A release with no pending scrub is ignored; a committing release after one plays it out.
    assert!(!held(&navigate(&mut Page::new(), &[release(true)])));
    let released = navigate(&mut Page::new(), &[scrub(0.5), release(true)]);
    assert!(!released.hold && released.duration_ms > 0.0, "{released:?}");
    // The latest scrub wins.
    let latest = navigate(&mut Page::new(), &[scrub(0.9), scrub(0.5)]);
    let once = navigate(&mut Page::new(), &[scrub(0.5)]);
    assert!(held(&latest) && (progress_of(&latest) - progress_of(&once)).abs() < 1e-4);
    // Queue bookkeeping on `defer` (the DOM path's entry).
    let p = Page::new();
    p.web.defer(scrub(0.5), 0.0);
    assert_eq!(p.web.state().pending.len(), 1);
    p.web.defer(release(false), 10.0);
    assert!(p.web.state().pending.is_empty(), "a cancel drops the pending scrub");
    p.web.defer(release(true), 20.0);
    p.web.defer(ProjectionCommand::Drop { layout_id: key }, 30.0);
    assert!(p.web.state().pending.is_empty(), "lone releases are never queued");
    p.web.defer(scrub(0.5), 0.0);
    p.web.defer(scrub(0.6), super::PENDING_COMMAND_TTL_MS + 1.0);
    assert_eq!(p.web.state().pending.len(), 1, "expired entries are pruned on push");
}

/// A re-grab supersedes the earlier gesture's committing release, and duplicate releases keep
/// one: the queue never replays a stale release after the scrub that follows it.
#[test]
fn a_regrab_drops_the_previous_release_and_duplicate_releases_keep_one() {
    let key = Key64::of("photo");
    let scrub = |progress| ProjectionCommand::Scrub { layout_id: key, progress, drag_offset: (0.0, 0.0) };
    let release = ProjectionCommand::Release { layout_id: key, velocity: (0.0, 0.0), commit: true };
    let kinds = |p: &Page| {
        p.web.state().pending.iter().map(|(c, _)| matches!(c, ProjectionCommand::Scrub { .. })).collect::<Vec<_>>()
    };
    let p = Page::new();
    p.web.defer(scrub(0.4), 0.0);
    p.web.defer(release, 4.0);
    p.web.defer(scrub(0.2), 8.0);
    assert_eq!(kinds(&p), [true], "the re-grab drops the earlier release");
    p.web.defer(release, 12.0);
    p.web.defer(release, 16.0);
    assert_eq!(kinds(&p), [true, false], "one scrub, one release");
    let other = ProjectionCommand::Scrub { layout_id: Key64::of("other"), progress: 0.5, drag_offset: (0.0, 0.0) };
    p.web.defer(other, 20.0);
    p.web.defer(scrub(0.3), 24.0);
    assert_eq!(p.web.state().pending.len(), 2, "other elements keep their gestures");
}

#[test]
fn fixed_scroll_container_mutations_skip_unrelated_projection_measurement() {
    use std::cell::Cell;
    use nativeview_store::Length;
    use nativeview_tables::tables::{Layout, Scroll, ScrollAxes, TextContent};

    let mut p = Page::new();
    let ((tracked, scroller, row), _) = p.commit(
        None,
        |tx| {
            let tracked = child(tx, Some(LayoutProjection::new(LayoutAnimMode::Bounds)));
            let scroller = tx.create();
            tx.edit::<Scroll>(scroller).axes(ScrollAxes::Vertical);
            tx.edit::<Layout>(scroller)
                .width(Length::percent(100.0))
                .height(Length::points(240.0));
            let row = tx.create();
            tx.edit::<TextContent>(row).text("row 0");
            tx.set_children(scroller, &[row]);
            let mut kids = tx.store().children(NodeId::ROOT).to_vec();
            kids.push(scroller);
            tx.set_children(NodeId::ROOT, &kids);
            (tracked, scroller, row)
        },
        |p, &(tracked, _, _)| p.set(tracked, rect(0.0, 0.0, 100.0, 40.0)),
    );

    // Mutate inside the fixed-size scroll container (like VirtualList scrolling): must skip measure!
    let mut changes = ChangeSet::default();
    {
        let mut tx = p.store.tx();
        tx.edit::<TextContent>(row).text("row 42");
        let extra = tx.create();
        tx.edit::<Layout>(extra).height(Length::points(34.0));
        tx.set_children(scroller, &[row, extra]);
        tx.commit_into(&mut changes);
    }
    let measure_calls = Cell::new(0usize);
    let measure = |id: NodeId| {
        measure_calls.set(measure_calls.get() + 1);
        p.rects.borrow().get(&id).copied()
    };
    p.web.before_commit(&p.store, &changes, 16.0, None, &measure);
    let plan = p.web.after_commit(&p.store, &measure);
    assert!(plan.is_empty());
    assert_eq!(
        measure_calls.get(),
        0,
        "scroll-container-confined mutations must not force getBoundingClientRect() on unrelated tracked nodes"
    );

    // Mutating layout outside the scroll container must still measure and animate `tracked`.
    let (_, plan) = p.commit(
        None,
        |tx| { tx.edit::<Layout>(tracked).width(Length::points(200.0)); },
        |p, _| p.set(tracked, rect(0.0, 0.0, 200.0, 40.0)),
    );
    assert!(!plan.is_empty(), "layout change on tracked node must still measure and plan");
}

#[test]
fn downstream_text_badge_after_pinned_navbar_skips_projection_measurement() {
    use std::cell::Cell;
    use nativeview_store::Length;
    use nativeview_tables::tables::{Layout, Scroll, ScrollAxes, TextContent};

    let mut p = Page::new();
    let ((navbar, tracked, scroller, row, badge), _) = p.commit(
        None,
        |tx| {
            let navbar = tx.create();
            tx.edit::<Layout>(navbar).height(Length::points(56.0)).flex_shrink(0.0);
            let tracked = tx.create();
            write_layout_projection(tx, tracked, Some(LayoutProjection::new(LayoutAnimMode::Bounds)));
            tx.set_children(navbar, &[tracked]);

            let body = tx.create();
            let badge = tx.create();
            tx.edit::<TextContent>(badge).text("Mounted: 16");
            let scroller = tx.create();
            tx.edit::<Scroll>(scroller).axes(ScrollAxes::Vertical);
            tx.edit::<Layout>(scroller).width(Length::percent(100.0)).height(Length::points(204.0));
            let row = tx.create();
            tx.edit::<TextContent>(row).text("row 0");
            tx.set_children(scroller, &[row]);
            tx.set_children(body, &[badge, scroller]);
            tx.set_children(NodeId::ROOT, &[navbar, body]);
            (navbar, tracked, scroller, row, badge)
        },
        |p, &(_, tracked, _, _, _)| p.set(tracked, rect(16.0, 10.0, 80.0, 32.0)),
    );
    let _ = navbar;

    // Scroll inside `scroller` + update external `badge` text below `navbar`: 0 measure calls!
    let mut changes = ChangeSet::default();
    {
        let mut tx = p.store.tx();
        tx.edit::<TextContent>(badge).text("Mounted: 81 (29..110)");
        tx.edit::<TextContent>(row).text("row 29");
        let extra = tx.create();
        tx.edit::<Layout>(extra).height(Length::points(34.0));
        tx.set_children(scroller, &[row, extra]);
        tx.commit_into(&mut changes);
    }
    let measure_calls = Cell::new(0usize);
    let measure = |id: NodeId| {
        measure_calls.set(measure_calls.get() + 1);
        p.rects.borrow().get(&id).copied()
    };
    p.web.before_commit(&p.store, &changes, 16.0, None, &measure);
    let plan = p.web.after_commit(&p.store, &measure);
    assert!(plan.is_empty());
    assert_eq!(
        measure_calls.get(),
        0,
        "downstream TextContent badge + fixed-scroll mutations must not force getBoundingClientRect() on upstream navbar"
    );
    let _ = tracked;
}

#[test]
fn shared_element_only_indicators_skip_measurement_on_unrelated_commits_and_still_fly_on_swap() {
    use std::cell::Cell;
    use nativeview_tables::tables::TextContent;

    let mut p = Page::new();
    let ((tab1, badge), _) = p.commit(
        None,
        |tx| {
            let tab1 = child(tx, shared(SharedElementConfig::default()));
            let badge = tx.create();
            tx.edit::<TextContent>(badge).text("Mounted: 16");
            let mut kids = tx.store().children(NodeId::ROOT).to_vec();
            kids.push(badge);
            tx.set_children(NodeId::ROOT, &kids);
            (tab1, badge)
        },
        |p, &(tab1, _)| p.set(tab1, rect(16.0, 10.0, 80.0, 32.0)),
    );

    // Unrelated TextContent commit: shared-element-only (`LayoutAnimMode::None`) indicator must skip measure!
    let mut changes = ChangeSet::default();
    {
        let mut tx = p.store.tx();
        tx.edit::<TextContent>(badge).text("Mounted: 81");
        tx.commit_into(&mut changes);
    }
    let measure_calls = Cell::new(0usize);
    let measure = |id: NodeId| {
        measure_calls.set(measure_calls.get() + 1);
        p.rects.borrow().get(&id).copied()
    };
    p.web.before_commit(&p.store, &changes, 16.0, None, &measure);
    let plan = p.web.after_commit(&p.store, &measure);
    assert!(plan.is_empty());
    assert_eq!(
        measure_calls.get(),
        0,
        "LayoutAnimMode::None shared-element indicator must not force getBoundingClientRect() on unrelated commits"
    );

    // When the shared element actually swaps on a later commit, before_commit refreshes rects and flies!
    let (tab2, plan) = p.commit(
        None,
        |tx| {
            tx.set_children(NodeId::ROOT, &[badge]);
            tx.remove(tab1);
            child(tx, shared(SharedElementConfig::default()))
        },
        |p, &tab2| p.set(tab2, rect(120.0, 10.0, 80.0, 32.0)),
    );
    assert!(plan.iter().any(|a| a.node == tab2), "shared-element handoff must still fly on swap");
}

#[test]
fn zero_current_time_commits_advance_by_wall_time_and_settle() {
    let mut p = Page::new();
    let (a, _) = p.commit(
        None,
        |tx| child(tx, Some(LayoutProjection::new(LayoutAnimMode::Position))),
        |p, &a| p.set(a, rect(0.0, 0.0, 40.0, 20.0)),
    );
    p.now_ms = 16.0;
    let (_, plan0) = p.commit(
        None,
        |tx| tx.set_children(NodeId::ROOT, &[a]),
        |p, _| p.set(a, rect(160.0, 0.0, 40.0, 20.0)),
    );
    let tx0 = parse(&anim(&plan0, a).frames[0].transform)[0];
    assert!((tx0 + 160.0).abs() < 1e-2, "expected initial inversion -160px, got {tx0}");

    // Simulate 60fps sibling commits where newly launched WAAPI animations report `currentTime == 0.0`.
    let mut last_plan = plan0;
    for _ in 0..80 {
        p.now_ms += 16.666;
        let (_, plan) = p.commit(
            Some(0.0),
            |tx| tx.set_children(NodeId::ROOT, &[a]),
            |_, _| {},
        );
        last_plan = plan;
    }
    assert!(
        last_plan.is_empty(),
        "repeated 60fps commits with currentTime == 0.0 must advance by wall time and settle, got {last_plan:?}"
    );
}

#[test]
fn wall_time_fallback_respects_time_scale_and_ignores_non_finite_clocks() {
    let mut p = Page::new();
    p.web.set_time_scale(0.25);
    let (a, _) = p.commit(
        None,
        |tx| child(tx, Some(LayoutProjection::new(LayoutAnimMode::Position))),
        |p, &a| p.set(a, rect(0.0, 0.0, 40.0, 20.0)),
    );
    p.now_ms = 100.0;
    let (_, plan0) = p.commit(
        None,
        |tx| tx.set_children(NodeId::ROOT, &[a]),
        |p, _| p.set(a, rect(160.0, 0.0, 40.0, 20.0)),
    );
    let tx0 = parse(&anim(&plan0, a).frames[0].transform)[0];

    // A non-finite timestamp must not poison `clock_ms` or stall subsequent commits.
    p.now_ms = f64::NAN;
    let (_, plan_nan) = p.commit(Some(0.0), |tx| tx.set_children(NodeId::ROOT, &[a]), |_, _| {});
    let tx_nan = parse(&anim(&plan_nan, a).frames[0].transform)[0];
    assert!((tx_nan - tx0).abs() < 1e-2, "NaN clock should advance by 0 without corrupting pose");

    // 400ms of wall time at 0.25x = 100ms of flight time: must advance partway, not settle yet.
    p.now_ms = 500.0;
    let (_, plan_slow) = p.commit(Some(0.0), |tx| tx.set_children(NodeId::ROOT, &[a]), |_, _| {});
    let tx_slow = parse(&anim(&plan_slow, a).frames[0].transform)[0];
    assert!(
        tx_slow > tx0 + 10.0 && tx_slow < -5.0,
        "0.25x wall-time fallback should advance partway (tx0={tx0}, tx_slow={tx_slow})"
    );
}
