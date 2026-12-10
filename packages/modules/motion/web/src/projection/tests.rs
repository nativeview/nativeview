//! Host tests of the Web projection planner: the measured before/after rectangles a browser
//! would report feed [`WebProjection`], and the planned `element.animate(...)` keyframes are
//! checked against the shared engine's analytic flights (frame-0 inversion, top-layer flag,
//! `ClipMorph` clip paths, child counter-scale, cross-fade alpha, `currentTime` interruption,
//! reduced motion).

use std::cell::RefCell;
use std::collections::HashMap;

use nativeview_abi::{Key64, NodeId};
use nativeview_engine::LayoutRect;
use nativeview_motion::projection::{ProjectionCommand, ReducedMotionSharedMode};
use nativeview_motion::{
    write_layout_projection, LayoutAnimMode, LayoutProjection, SharedContentMode,
    SharedElementConfig, SharedTransitionMode,
};
use nativeview_physics::alpha_compensated_crossfade;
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
    assert!(an.frames.windows(2).all(|w| w[0].offset <= w[1].offset), "offsets never decrease");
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
