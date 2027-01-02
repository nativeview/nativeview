//! Live headless-Chrome check of tracks that follow a scroll container by its name: a node outside of the container moves with
//! it on a `ScrollTimeline`, or by a listener in a browser without one, and can change to another container.
//!
//! `CARGO_TARGET_WASM32_UNKNOWN_UNKNOWN_RUNNER="node scripts/wasm-browser-test-runner.mjs"
//!   cargo test -p nativeview-motion-web --target wasm32-unknown-unknown --test wasm_named_scroll`

#![cfg(target_arch = "wasm32")]

use nativeview_abi::{Key64, NodeId};
use nativeview_backend_web::WebBackend;
use nativeview_engine::StoreBackend;
use nativeview_motion::{
    evaluate_scroll_animation_channels, write_scroll_animations, write_scroll_name, EasingCurve, KeyframeStop,
    MotionPreference, ScrollAnimationSpec, ScrollAnimations, ScrollContainerGeometry, ScrollDrivenProperty,
    ScrollSubjectGeometry, ScrollTimelineSource, ViewTimelineRange,
};
use nativeview_motion_web::MotionWebSystem;
use nativeview_store::{ChangeSet, FlatResource, Length, NodeStore, Transaction};
use nativeview_tables::tables::{
    register_core_tables, Direction, Display, FlexDirection, Layout, Scroll, ScrollAxes, Transform, Visual,
};
use nativeview_tables::transform::Transform2D;
use wasm_bindgen_futures::JsFuture;
use wasm_bindgen_test::{wasm_bindgen_test, wasm_bindgen_test_configure};

wasm_bindgen_test_configure!(run_in_browser);

const TEXT: Key64 = Key64::of("text");
const OTHER: Key64 = Key64::of("other");

async fn frames() {
    let promise = js_sys::Promise::new(&mut |resolve, _| {
        let _ = web_sys::window().expect("window").set_timeout_with_callback_and_timeout_and_arguments_0(&resolve, 80);
    });
    let _ = JsFuture::from(promise).await;
}

fn eval(js: &str) -> wasm_bindgen::JsValue {
    js_sys::eval(js).expect("eval")
}

fn follow(name: Key64) -> ScrollAnimationSpec {
    ScrollAnimationSpec::from_to(ScrollDrivenProperty::TranslateY, ScrollTimelineSource::named(name, -100.0..900.0), 100.0, -900.0)
}

/// Two texts, and a node outside of both.
struct Page {
    container: web_sys::Element,
    backend: WebBackend,
    store: NodeStore,
    surface: u64,
    texts: [NodeId; 2],
    follower: NodeId,
    rest: f64,
}

impl Page {
    fn new() -> Self {
        register_core_tables();
        let doc = web_sys::window().expect("window").document().expect("document");
        let container = doc.create_element("div").expect("div");
        container.set_attribute("style", "position:absolute;left:0;top:0;width:400px;height:400px;display:flex").expect("style");
        doc.body().expect("body").append_child(&container).expect("dom");
        let mut backend = WebBackend::mount_into(container.clone());
        let motion = MotionWebSystem::new();
        let surface = motion.named_scroll_surface_id();
        backend.register_table_system(motion);
        let mut page = Self { container, backend, store: NodeStore::new(), surface, texts: [NodeId::ROOT; 2], follower: NodeId::ROOT, rest: 0.0 };
        (page.texts, page.follower) = page.commit(|tx| {
            let follower = tx.create();
            tx.edit::<Layout>(follower).width(Length::points(50.0)).height(Length::points(50.0));
            let texts = [TEXT, OTHER].map(|name| {
                let scroller = tx.create();
                tx.edit::<Layout>(scroller).width(Length::points(100.0)).height(Length::points(200.0));
                tx.edit::<Scroll>(scroller).axes(ScrollAxes::Vertical);
                write_scroll_name(tx, scroller, Some(name));
                let text = tx.create();
                tx.edit::<Layout>(text).width(Length::points(100.0)).height(Length::points(1_000.0)).flex_shrink(0.0);
                tx.set_children(scroller, &[text]);
                scroller
            });
            tx.set_children(NodeId::ROOT, &[follower, texts[0], texts[1]]);
            (texts, follower)
        });
        page.rest = page.element(page.follower).get_bounding_client_rect().top();
        page
    }

    fn commit<R>(&mut self, f: impl FnOnce(&mut Transaction<'_>) -> R) -> R {
        let mut changes = ChangeSet::default();
        let mut tx = self.store.tx();
        let out = f(&mut tx);
        tx.commit_into(&mut changes);
        self.backend.commit(&self.store, &changes).expect("commit");
        out
    }

    fn element(&self, id: NodeId) -> web_sys::Element {
        self.container.query_selector(&format!("[data-nv-id=\"{}\"]", id.raw())).expect("query").expect("element")
    }

    #[track_caller]
    fn assert_shift(&self, want: f64, why: &str) {
        let shift = self.element(self.follower).get_bounding_client_rect().top() - self.rest;
        assert!((shift - want).abs() < 0.6, "{why}: {shift} instead of {want}");
    }
}

impl Drop for Page {
    fn drop(&mut self) {
        self.container.remove();
    }
}

async fn follows_and_changes() {
    let mut page = Page::new();
    let (follower, [text, other]) = (page.follower, page.texts);
    page.element(text).set_scroll_top(60);
    page.element(other).set_scroll_top(200);
    page.commit(|tx| write_scroll_animations(tx, follower, &[follow(TEXT)]));
    frames().await;
    page.assert_shift(-60.0, "the text was already scrolled");
    page.element(text).set_scroll_top(130);
    frames().await;
    page.assert_shift(-130.0, "the text was scrolled");
    page.commit(|tx| write_scroll_animations(tx, follower, &[follow(OTHER)]));
    frames().await;
    page.assert_shift(-200.0, "it follows the other one");
    page.commit(|tx| {
        write_scroll_name(tx, other, None);
        write_scroll_name(tx, text, Some(OTHER));
    });
    frames().await;
    page.assert_shift(-130.0, "the name has moved");
    page.commit(|tx| write_scroll_animations(tx, follower, &[]));
    frames().await;
    page.assert_shift(0.0, "it follows nothing");
    page.element(text).set_scroll_top(20);
    frames().await;
    page.assert_shift(0.0, "nothing is left behind");
}

#[wasm_bindgen_test]
async fn a_node_outside_of_a_container_follows_it_and_changes_to_another_one() {
    in_both(follows_and_changes).await;
}

fn named(range: core::ops::Range<f32>) -> ScrollTimelineSource {
    ScrollTimelineSource::named(TEXT, range)
}

fn named_horizontal(range: core::ops::Range<f32>) -> ScrollTimelineSource {
    ScrollTimelineSource::named(TEXT, range).horizontal()
}

fn from_to(property: ScrollDrivenProperty, source: ScrollTimelineSource, from: f32, to: f32) -> ScrollAnimationSpec {
    ScrollAnimationSpec::from_to(property, source, from, to)
}

impl Page {
    fn css(&self, id: NodeId, name: &str) -> String {
        let style = web_sys::window().expect("window").get_computed_style(&self.element(id)).expect("style").expect("style");
        style.get_property_value(name).expect("property")
    }

    /// Lets the follower play `specs`, with `width` and `height` for what the first text scrolls.
    fn play(&mut self, specs: &[ScrollAnimationSpec], width: f32, height: f32) {
        let (follower, text) = (self.follower, self.texts[0]);
        let content = self.store.children(text)[0];
        self.commit(|tx| {
            tx.edit::<Scroll>(text).axes(ScrollAxes::Both);
            tx.edit::<Layout>(content).width(Length::points(width)).height(Length::points(height));
            write_scroll_animations(tx, follower, specs);
        });
    }
}

/// Runs `check` with scroll timelines, and as in a browser without them.
async fn in_both<F: core::future::Future<Output = ()>>(check: impl Fn() -> F) {
    struct RestoreTimeline;
    impl Drop for RestoreTimeline {
        fn drop(&mut self) {
            eval("if ('__nvTimeline' in window) { window.ScrollTimeline = window.__nvTimeline; delete window.__nvTimeline; }");
        }
    }
    check().await;
    eval("window.__nvTimeline = window.ScrollTimeline; delete window.ScrollTimeline;");
    let _restore = RestoreTimeline;
    check().await;
}

struct MockReducedMotion;
impl MockReducedMotion {
    fn install() -> Self {
        eval("window.nvMatch = window.matchMedia; window.nvReduced = false; window.nvQuery = new EventTarget();
            Object.defineProperty(nvQuery, 'matches', {get: () => window.nvReduced});
            Object.setPrototypeOf(nvQuery, MediaQueryList.prototype);
            for (const name of ['addEventListener', 'removeEventListener', 'dispatchEvent']) nvQuery[name] = EventTarget.prototype[name].bind(nvQuery);
            window.matchMedia = query => query.includes('reduced-motion') ? nvQuery : nvMatch.call(window, query);");
        Self
    }
    fn set(&self, reduced: bool) {
        eval(&format!("nvReduced = {reduced}; nvQuery.dispatchEvent(new Event('change'));"));
    }
}
impl Drop for MockReducedMotion {
    fn drop(&mut self) {
        eval("if (window.nvMatch) { window.matchMedia = window.nvMatch; delete window.nvMatch; }");
    }
}

#[wasm_bindgen_test]
async fn each_axis_gives_its_own_offset() {
    in_both(|| async {
        let mut page = Page::new();
        let across = from_to(ScrollDrivenProperty::TranslateX, named_horizontal(0.0..500.0), 0.0, 500.0);
        let down = from_to(ScrollDrivenProperty::TranslateY, named(0.0..500.0), 0.0, 500.0);
        page.play(&[across, down], 1_000.0, 1_000.0);
        let follower = page.follower;
        page.commit(|tx| { tx.edit::<Transform>(follower).scale_x(2.0); });
        let text = page.element(page.texts[0]);
        text.set_scroll_left(40);
        text.set_scroll_top(200);
        frames().await;
        assert_eq!(page.css(follower, "transform"), "matrix(2, 0, 0, 1, 40, 200)");
    }).await;
}

#[wasm_bindgen_test]
async fn a_container_that_cannot_scroll_or_is_hidden_counts_as_not_scrolled() {
    in_both(|| async {
        let mut page = Page::new();
        let (follower, text) = (page.follower, page.texts[0]);
        page.commit(|tx| { tx.edit::<Visual>(follower).opacity(0.9); });
        page.play(&[from_to(ScrollDrivenProperty::Opacity, named(-100.0..100.0), 0.0, 1.0)], 50.0, 50.0);
        frames().await;
        assert_eq!(page.css(follower, "opacity"), "0.5", "all of it fits");
        page.commit(|tx| { tx.edit::<Layout>(text).display(Display::None); });
        frames().await;
        assert_eq!(page.css(follower, "opacity"), "0.5", "hidden");
        page.commit(|tx| write_scroll_name(tx, text, None));
        frames().await;
        assert_eq!(page.css(follower, "opacity"), "0.5", "nobody has the name");
    }).await;
}

#[wasm_bindgen_test]
async fn a_track_of_the_container_around_the_node_plays_beside_a_named_one() {
    for (property, source) in [
        (ScrollDrivenProperty::Opacity, ScrollTimelineSource::nearest_scroll(false)),
        (ScrollDrivenProperty::ScaleX, ScrollTimelineSource::nearest_scroll(false)),
        (ScrollDrivenProperty::BorderRadius, ScrollTimelineSource::view(false, ViewTimelineRange::Cover)),
    ] {
        let mut page = Page::new();
        let follower = page.follower;
        let around = page.commit(|tx| {
            let around = tx.create();
            tx.edit::<Layout>(around).width(Length::points(100.0)).height(Length::points(200.0)).flex_shrink(0.0).flex_direction(FlexDirection::Column);
            tx.edit::<Scroll>(around).axes(ScrollAxes::Vertical);
            tx.edit::<Layout>(follower).height(Length::points(1_200.0)).flex_shrink(0.0);
            tx.append_child(NodeId::ROOT, around);
            tx.append_child(around, follower);
            around
        });
        let other = from_to(property, source, 0.0, if property == ScrollDrivenProperty::BorderRadius { 40.0 } else { 1.0 });
        // Negative translate keeps `around.scrollHeight` at 1,200 px (a positive shift overflows the bottom).
        page.play(&[from_to(ScrollDrivenProperty::TranslateY, named(0.0..500.0), 0.0, -500.0), other], 100.0, 1_000.0);
        page.element(around).set_scroll_top(500);
        page.element(page.texts[0]).set_scroll_top(70);
        frames().await;
        let (opacity, transform, radius) = (
            page.css(follower, "opacity"),
            page.css(follower, "transform"),
            page.css(follower, "border-top-left-radius"),
        );
        match property {
            ScrollDrivenProperty::Opacity => assert_eq!((opacity.as_str(), transform.as_str()), ("0.5", "matrix(1, 0, 0, 1, 0, -70)")),
            ScrollDrivenProperty::ScaleX => assert_eq!((opacity.as_str(), transform.as_str()), ("1", "matrix(0.5, 0, 0, 1, 0, -70)")),
            ScrollDrivenProperty::BorderRadius => {
                let px: f64 = radius.trim_end_matches("px").parse().expect("px");
                assert!(px > 10.0 && px < 35.0, "view timeline radius={radius}");
                assert_eq!(transform, "matrix(1, 0, 0, 1, 0, -70)");
            }
            _ => unreachable!(),
        }
    }
}

#[wasm_bindgen_test]
async fn an_empty_range_and_two_stops_at_one_offset_are_a_jump() {
    let stops = [(0.0, 0.0), (0.5, 0.0), (0.5, 1.0), (1.0, 1.0)].map(|(at, value)| KeyframeStop::linear(at, value));
    let step = ScrollAnimationSpec::new(ScrollDrivenProperty::Opacity, named(0.0..200.0), stops);
    let empty = from_to(ScrollDrivenProperty::Opacity, named(100.0..100.0), 0.0, 1.0);
    for spec in [step, empty] {
        in_both(|| async {
            let mut page = Page::new();
            page.play(std::slice::from_ref(&spec), 100.0, 1_000.0);
            for (offset, want) in [(60, "0"), (98, "0"), (102, "1"), (150, "1"), (500, "1")] {
                page.element(page.texts[0]).set_scroll_top(offset);
                frames().await;
                assert_eq!(page.css(page.follower, "opacity"), want, "at {offset}");
            }
        }).await;
    }
}

/// Somebody can change the setting while the page is open.
#[wasm_bindgen_test]
async fn reduced_motion_takes_effect_at_once() {
    let mock = MockReducedMotion::install();
    let mut page = Page::new();
    let follower = page.follower;
    page.commit(|tx| write_scroll_animations(tx, follower, &[follow(TEXT)]));
    page.element(page.texts[0]).set_scroll_top(100);
    for (reduced, want) in [(false, -100.0), (true, 0.0), (false, -100.0)] {
        mock.set(reduced);
        frames().await;
        page.assert_shift(want, "reduced motion");
    }
    drop(page);
}

#[wasm_bindgen_test]
fn a_page_from_the_server_shows_what_the_browser_shows_before_anything_is_scrolled() {
    let mut page = Page::new();
    let follower = page.follower;
    page.commit(|tx| {
        tx.edit::<Visual>(follower).opacity(0.9);
        tx.edit::<Transform>(follower).scale_x(2.0);
    });
    let fade = from_to(ScrollDrivenProperty::Opacity, named(-100.0..100.0), 0.0, 1.0);
    page.play(&[fade, from_to(ScrollDrivenProperty::TranslateY, named(-10.0..10.0), 0.0, 8.0)], 100.0, 1_000.0);
    let doc = web_sys::window().expect("window").document().expect("document");
    let served = doc.create_element("div").expect("div");
    doc.body().expect("body").append_child(&served).expect("dom");
    let mut server = WebBackend::new();
    server.register_table_system(MotionWebSystem::new());
    let html = server.render_ssr(&page.store);
    served.set_inner_html(&format!("<style>{}</style>{}", html.style_css, html.html));
    let node = served.query_selector(&format!("[data-nv-id=\"{}\"]", follower.raw())).expect("query").expect("element");
    let style = web_sys::window().expect("window").get_computed_style(&node).expect("style").expect("style");
    let got = ["opacity", "transform"].map(|name| style.get_property_value(name).expect("property"));
    served.remove();
    assert_eq!(got, ["0.5", "matrix(2, 0, 0, 1, 0, 4)"]);
    assert_eq!(got, ["opacity", "transform"].map(|name| page.css(follower, name)));
}

fn parse_matrix(css: &str) -> [f64; 6] {
    if css == "none" {
        return [1.0, 0.0, 0.0, 1.0, 0.0, 0.0];
    }
    let inner = css.strip_prefix("matrix(").and_then(|s| s.strip_suffix(')')).expect("2d matrix");
    let nums: Vec<f64> = inner.split(',').map(|p| p.trim().parse().expect("f64")).collect();
    nums.try_into().expect("6 matrix values")
}

/// Evaluates `specs` through the shared native evaluator and checks computed CSS in Chrome over
/// many offsets, both axes, easing curves, authored transform, and LTR + RTL.
#[wasm_bindgen_test]
async fn browser_matches_shared_evaluator_across_offsets_both_axes_and_rtl() {
    let specs = [
        ScrollAnimationSpec::new(
            ScrollDrivenProperty::TranslateX,
            named_horizontal(0.0..500.0),
            [KeyframeStop::eased(0.0, -20.0, EasingCurve::EaseInOut), KeyframeStop::linear(1.0, 180.0)],
        ),
        ScrollAnimationSpec::new(
            ScrollDrivenProperty::TranslateY,
            named(-50.0..450.0),
            [
                KeyframeStop::eased(0.0, 10.0, EasingCurve::EaseIn),
                KeyframeStop::linear(0.5, 60.0),
                KeyframeStop::linear(1.0, 210.0),
            ],
        ),
        from_to(ScrollDrivenProperty::ScaleX, named_horizontal(100.0..400.0), 0.75, 1.5),
        from_to(ScrollDrivenProperty::RotateDeg, named(0.0..400.0), -15.0, 45.0),
        from_to(ScrollDrivenProperty::Opacity, named(50.0..350.0), 0.2, 1.0),
        from_to(ScrollDrivenProperty::BorderRadius, named_horizontal(0.0..300.0), 4.0, 28.0),
    ];
    let mut words = Vec::new();
    assert!(ScrollAnimations::new(specs.clone()).write_words(&mut words));
    let view = nativeview_motion::ScrollAnimationsView::from_words(&words).expect("words");
    let authored = Transform2D { scale_y: 1.5, ..Transform2D::IDENTITY };

    for dir in [Direction::Ltr, Direction::Rtl] {
        in_both(|| {
            let specs = specs.clone();
            async move {
                let mut page = Page::new();
                let (follower, text) = (page.follower, page.texts[0]);
                page.commit(|tx| {
                    tx.edit::<Layout>(text).direction(dir);
                    tx.edit::<Transform>(follower).scale_y(1.5);
                });
                page.play(&specs, 1_000.0, 1_000.0);
                let el = page.element(text);
                let sign = if dir == Direction::Rtl { -1 } else { 1 };
                let samples = [(0, 0), (35, 40), (120, 150), (260, 275), (410, 420), (550, 620)];
                for (x_mag, y) in samples {
                    let x = x_mag * sign;
                    el.set_scroll_left(x);
                    el.set_scroll_top(y);
                    frames().await;
                    let geom = ScrollContainerGeometry {
                        scroll_x: x as f32,
                        scroll_y: y as f32,
                        is_rtl: dir == Direction::Rtl,
                        ..Default::default()
                    };
                    let want = evaluate_scroll_animation_channels(view, &geom, ScrollSubjectGeometry::default(), MotionPreference::Full);
                    let tf = want.apply_to_transform(authored);
                    let rad = f64::from(tf.rotate_deg).to_radians();
                    let (cos, sin) = (rad.cos(), rad.sin());
                    let (sx, sy) = (f64::from(tf.scale_x), f64::from(tf.scale_y));
                    // CSS `translate(tx, ty) scale(sx, sy) rotate(rot)` column-major 2D matrix:
                    let want_m = [sx * cos, sy * sin, -sx * sin, sy * cos, f64::from(tf.translate_x), f64::from(tf.translate_y)];
                    let got_m = parse_matrix(&page.css(follower, "transform"));
                    for (i, (g, w)) in got_m.iter().zip(&want_m).enumerate() {
                        let tol = if i >= 4 { 1.5 } else { 0.03 };
                        assert!((g - w).abs() < tol, "{dir:?} ({x},{y}) m[{i}]: got {got_m:?} want {want_m:?}");
                    }
                    let got_op: f32 = page.css(follower, "opacity").parse().expect("opacity");
                    assert!((got_op - want.opacity.expect("opacity")).abs() < 0.02, "{dir:?} ({x},{y}) opacity: {got_op} vs {:?}", want.opacity);
                    let got_r: f32 = page.css(follower, "border-top-left-radius").trim_end_matches("px").parse().expect("radius");
                    assert!((got_r - want.border_radius.expect("radius")).abs() < 0.6, "{dir:?} ({x},{y}) radius: {got_r} vs {:?}", want.border_radius);
                }
            }
        }).await;
    }
}

/// A commit rebuilds a plan only when its row, its transform, its container, or the motion preference changed.
#[wasm_bindgen_test]
async fn unrelated_commits_do_not_rebuild_plans_for_1000_followers() {
    let mock = MockReducedMotion::install();
    let mut page = Page::new();
    let stops = [KeyframeStop::eased(0.0, 0.0, EasingCurve::EaseIn), KeyframeStop::linear(1.0, 500.0)];
    let spec = ScrollAnimationSpec::new(ScrollDrivenProperty::TranslateY, named(0.0..500.0), stops);
    let (base_follower, texts) = (page.follower, page.texts);
    let (other, followers) = page.commit(|tx| {
        let other = tx.create();
        let mut followers = Vec::with_capacity(1_000);
        for _ in 0..1_000 {
            let n = tx.create();
            write_scroll_animations(tx, n, std::slice::from_ref(&spec));
            followers.push(n);
        }
        let mut children = vec![base_follower, texts[0], texts[1], other];
        children.extend_from_slice(&followers);
        tx.set_children(NodeId::ROOT, &children);
        (other, followers)
    });
    let after_mount = MotionWebSystem::named_scroll_plan_builds(page.surface);
    assert_eq!(after_mount, 1_000, "initial mount builds once per follower");

    for i in 0..20 {
        page.commit(|tx| {
            tx.edit::<Visual>(other).opacity(0.5 + i as f32 * 0.01);
            tx.edit::<Visual>(followers[0]).opacity(0.5 + i as f32 * 0.01);
        });
    }
    assert_eq!(
        MotionWebSystem::named_scroll_plan_builds(page.surface),
        after_mount,
        "unrelated commits must rebuild 0 plans"
    );

    page.commit(|tx| { tx.edit::<Transform>(followers[0]).scale_x(1.5); });
    assert_eq!(MotionWebSystem::named_scroll_plan_builds(page.surface), after_mount + 1, "transform edit rebuilds only that follower");

    page.commit(|tx| write_scroll_animations(tx, followers[0], &[from_to(ScrollDrivenProperty::TranslateY, named(0.0..500.0), 0.0, 250.0)]));
    assert_eq!(MotionWebSystem::named_scroll_plan_builds(page.surface), after_mount + 2, "row edit rebuilds only that follower");

    mock.set(true);
    frames().await;
    assert_eq!(
        MotionWebSystem::named_scroll_plan_builds(page.surface),
        after_mount + 2 + 1_000,
        "preference toggle rebuilds all followers once"
    );
    drop(page);
}
