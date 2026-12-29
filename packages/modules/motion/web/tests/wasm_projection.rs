//! Live headless-Chrome check of the Web projection frame hooks: a reorder of `layout` boxes
//! paints the previous positions on the first frame and glides to the new ones; a shared
//! element mounted inside an `overflow: hidden` box flies from the unmounted thumbnail in the
//! top layer (`:popover-open`) and is restored when its animation finishes; interrupted flights,
//! cross-fades, scrubbing, `LiveTransfer` reparenting through `WebBackend`, authored
//! transforms, and per-surface state behave; and no `requestAnimationFrame` is ever requested.
//!
//! `CARGO_TARGET_WASM32_UNKNOWN_UNKNOWN_RUNNER="node scripts/wasm-browser-test-runner.mjs"
//!   cargo test -p nativeview-motion-web --target wasm32-unknown-unknown --test wasm_projection`

#![cfg(target_arch = "wasm32")]

use nativeview_abi::hash::HashMap;
use nativeview_abi::{Key64, NodeId};
use nativeview_backend_web::{WebBackend, WebTableSystem};
use nativeview_engine::StoreBackend;
use nativeview_motion::projection::ProjectionCommand;
use nativeview_motion::{write_layout_projection, LayoutAnimMode, LayoutProjection, SharedElementConfig, SharedTransitionMode};
use nativeview_motion_web::MotionWebSystem;
use nativeview_store::{ChangeSet, Length, NodeStore, Transaction};
use nativeview_tables::tables::{register_core_tables, Layout, Transform};
use wasm_bindgen::JsCast;
use wasm_bindgen_futures::JsFuture;
use wasm_bindgen_test::{wasm_bindgen_test, wasm_bindgen_test_configure};

wasm_bindgen_test_configure!(run_in_browser);

async fn sleep_ms(ms: i32) {
    let promise = js_sys::Promise::new(&mut |resolve, _| {
        let _ = web_sys::window().expect("window").set_timeout_with_callback_and_timeout_and_arguments_0(&resolve, ms);
    });
    let _ = JsFuture::from(promise).await;
}

fn eval(js: &str) -> wasm_bindgen::JsValue {
    js_sys::eval(js).expect("eval")
}

fn doc() -> web_sys::Document {
    web_sys::window().expect("window").document().expect("document")
}

fn div(style: &str) -> web_sys::Element {
    div_in(&doc(), style)
}

fn div_in(d: &web_sys::Document, style: &str) -> web_sys::Element {
    let el = d.create_element("div").expect("div");
    el.set_attribute("style", style).expect("style");
    el
}

fn rect(el: &web_sys::Element) -> [f32; 4] {
    let r = el.get_bounding_client_rect();
    [r.left() as f32, r.top() as f32, r.width() as f32, r.height() as f32]
}

#[track_caller]
fn near(a: [f32; 4], b: [f32; 4], eps: f32) {
    assert!(a.iter().zip(b).all(|(x, y)| (x - y).abs() <= eps), "expected {b:?}, got {a:?}");
}

fn projection_animations(el: &web_sys::Element) -> u32 {
    let f: js_sys::Function = js_sys::Reflect::get(el, &"getAnimations".into()).expect("getAnimations").unchecked_into();
    let all: js_sys::Array = f.call0(el).expect("call").unchecked_into();
    all.iter().filter(|a| js_sys::Reflect::get(a, &"id".into()).ok().and_then(|v| v.as_string()).as_deref() == Some("nv-projection")).count() as u32
}

fn commit<R>(store: &mut NodeStore, f: impl FnOnce(&mut Transaction<'_>) -> R) -> (R, ChangeSet) {
    let mut changes = ChangeSet::default();
    let mut tx = store.tx();
    let out = f(&mut tx);
    tx.commit_into(&mut changes);
    (out, changes)
}

fn install_raf_counter() {
    eval(
        "window.__nvRaf = 0; const raf = window.requestAnimationFrame.bind(window);\
         window.requestAnimationFrame = (cb) => { window.__nvRaf++; return raf(cb); };",
    );
}

#[wasm_bindgen_test]
async fn reorder_paints_old_positions_on_frame_zero_and_glides() {
    register_core_tables();
    install_raf_counter();
    let sys = MotionWebSystem::new();
    let row = div("position:absolute;left:0;top:0;display:flex;width:400px;height:100px");
    let a_el = div("width:120px;height:80px;flex:none;background:red");
    let b_el = div("width:60px;height:40px;flex:none;background:green");
    row.append_child(&a_el).expect("dom");
    row.append_child(&b_el).expect("dom");
    doc().body().expect("body").append_child(&row).expect("dom");

    let mut store = NodeStore::new();
    let ((a, b), c1) = commit(&mut store, |tx| {
        let (a, b) = (tx.create(), tx.create());
        tx.set_children(NodeId::ROOT, &[a, b]);
        for n in [a, b] {
            write_layout_projection(tx, n, Some(LayoutProjection::new(LayoutAnimMode::Bounds)));
        }
        (a, b)
    });
    let mut live: HashMap<NodeId, web_sys::Element> = HashMap::default();
    live.insert(a, a_el.clone());
    live.insert(b, b_el.clone());
    sys.before_live_commit(&store, &c1, &live);
    sys.after_live_commit(&store, &live);
    let (old_a, old_b) = (rect(&a_el), rect(&b_el));

    let ((), c2) = commit(&mut store, |tx| tx.set_children(NodeId::ROOT, &[b, a]));
    sys.before_live_commit(&store, &c2, &live);
    row.insert_before(&b_el, Some(&a_el)).expect("dom reorder");
    sys.after_live_commit(&store, &live);
    assert_eq!(projection_animations(&a_el), 1);
    near(rect(&a_el), old_a, 0.6);
    near(rect(&b_el), old_b, 0.6);
    sleep_ms(120).await;
    let mid = rect(&a_el);
    assert!(mid[0] > old_a[0] + 1.0 && mid[0] < 60.0 - 1.0, "gliding: {mid:?}");
    sleep_ms(1200).await;
    near(rect(&a_el), [60.0, old_a[1], 120.0, 80.0], 0.5);
    assert_eq!(projection_animations(&a_el), 0, "finished animations are gone");
    assert_eq!(eval("window.__nvRaf").as_f64(), Some(0.0), "[INV:motion-web-zero-raf]");
    row.remove();
}

#[wasm_bindgen_test]
async fn shared_element_flies_in_the_top_layer_and_is_restored() {
    register_core_tables();
    install_raf_counter();
    let sys = MotionWebSystem::new();
    let thumb_el = div("position:absolute;left:20px;top:20px;width:60px;height:60px;background:red");
    let clip_el = div("position:absolute;left:300px;top:200px;width:100px;height:100px;overflow:hidden");
    let body = doc().body().expect("body");
    body.append_child(&thumb_el).expect("dom");
    body.append_child(&clip_el).expect("dom");
    let spec = Some(LayoutProjection { layout_id: Key64::of("photo"), ..LayoutProjection::new(LayoutAnimMode::None) });

    let mut store = NodeStore::new();
    let (thumb, c1) = commit(&mut store, |tx| {
        let t = tx.create();
        tx.set_children(NodeId::ROOT, &[t]);
        write_layout_projection(tx, t, spec);
        t
    });
    let mut live: HashMap<NodeId, web_sys::Element> = HashMap::default();
    live.insert(thumb, thumb_el.clone());
    sys.before_live_commit(&store, &c1, &live);
    sys.after_live_commit(&store, &live);
    let from = rect(&thumb_el);

    let (hero, c2) = commit(&mut store, |tx| {
        tx.set_children(NodeId::ROOT, &[]);
        tx.remove(thumb);
        let h = tx.create();
        tx.set_children(NodeId::ROOT, &[h]);
        write_layout_projection(tx, h, spec);
        h
    });
    sys.before_live_commit(&store, &c2, &live);
    thumb_el.remove();
    live.remove(&thumb);
    let hero_el = div("width:160px;height:90px;background:red");
    clip_el.append_child(&hero_el).expect("dom");
    live.insert(hero, hero_el.clone());
    sys.after_live_commit(&store, &live);

    assert_eq!(projection_animations(&hero_el), 1);
    assert!(hero_el.matches(":popover-open").unwrap_or(false), "lifted into the top layer");
    near(rect(&hero_el), from, 0.6);
    assert_eq!(clip_el.child_element_count(), 2, "an in-flow placeholder keeps the hero's slot");
    sleep_ms(1500).await;
    assert!(!hero_el.matches(":popover-open").unwrap_or(true), "restored on finish");
    assert_eq!(hero_el.get_attribute("style").as_deref(), Some("width:160px;height:90px;background:red"));
    assert_eq!(clip_el.child_element_count(), 1, "placeholder removed");
    near(rect(&hero_el), [300.0, 200.0, 160.0, 90.0], 0.5);
    assert_eq!(eval("window.__nvRaf").as_f64(), Some(0.0), "[INV:motion-web-zero-raf]");
    clip_el.remove();
}

/// A shared flight: thumbnail `thumb_el` at (20, 20) unmounts (or stays, for `CrossFade`) and
/// `hero_el` mounts inside an `overflow: hidden` box at (300, 200).
struct Flight {
    sys: MotionWebSystem,
    store: NodeStore,
    live: HashMap<NodeId, web_sys::Element>,
    thumb_el: web_sys::Element,
    hero_el: web_sys::Element,
    clip_el: web_sys::Element,
    from: [f32; 4],
}

impl Flight {
    fn start(cfg: SharedElementConfig, keep_thumb: bool) -> Self {
        Self::start_in(&doc(), cfg, keep_thumb)
    }

    /// [`Self::start`] on elements of document `d`.
    fn start_in(d: &web_sys::Document, cfg: SharedElementConfig, keep_thumb: bool) -> Self {
        register_core_tables();
        install_raf_counter();
        let sys = MotionWebSystem::new();
        let thumb_el = div_in(d, "position:absolute;left:20px;top:20px;width:60px;height:60px;background:red");
        let clip_el = div_in(d, "position:absolute;left:300px;top:200px;width:100px;height:100px;overflow:hidden");
        let body = d.body().expect("body");
        body.append_child(&thumb_el).expect("dom");
        body.append_child(&clip_el).expect("dom");
        let spec = Some(LayoutProjection { layout_id: Key64::of("photo"), shared: cfg, ..LayoutProjection::new(LayoutAnimMode::None) });
        let mut store = NodeStore::new();
        let (thumb, c1) = commit(&mut store, |tx| {
            let t = tx.create();
            tx.set_children(NodeId::ROOT, &[t]);
            write_layout_projection(tx, t, spec);
            t
        });
        let mut live: HashMap<NodeId, web_sys::Element> = HashMap::default();
        live.insert(thumb, thumb_el.clone());
        sys.before_live_commit(&store, &c1, &live);
        sys.after_live_commit(&store, &live);
        let from = rect(&thumb_el);
        let (hero, c2) = commit(&mut store, |tx| {
            if !keep_thumb {
                tx.set_children(NodeId::ROOT, &[]);
                tx.remove(thumb);
            }
            let h = tx.create();
            let mut kids = tx.store().children(NodeId::ROOT).to_vec();
            kids.push(h);
            tx.set_children(NodeId::ROOT, &kids);
            write_layout_projection(tx, h, spec);
            h
        });
        sys.before_live_commit(&store, &c2, &live);
        if !keep_thumb {
            thumb_el.remove();
            live.remove(&thumb);
        }
        let hero_el = div_in(d, "width:160px;height:90px;background:blue");
        clip_el.append_child(&hero_el).expect("dom");
        live.insert(hero, hero_el.clone());
        sys.after_live_commit(&store, &live);
        Self { sys, store, live, thumb_el, hero_el, clip_el, from }
    }

    /// A commit that changes nothing structural (cancels, re-measures, relaunches).
    fn recommit(&mut self) {
        let ((), c) = commit(&mut self.store, |_| ());
        self.sys.before_live_commit(&self.store, &c, &self.live);
        self.sys.after_live_commit(&self.store, &self.live);
    }

    fn placeholders(&self) -> u32 {
        doc().query_selector_all("[data-nv-proj-ph]").expect("query").length()
    }
}

impl Drop for Flight {
    fn drop(&mut self) {
        self.sys.reset();
        self.thumb_el.remove();
        self.clip_el.remove();
    }
}

fn lifted(el: &web_sys::Element) -> bool {
    el.matches(":popover-open").unwrap_or(false)
}

fn opacity(el: &web_sys::Element) -> f64 {
    let cs = web_sys::window().expect("window").get_computed_style(el).expect("cs").expect("cs");
    cs.get_property_value("opacity").expect("opacity").parse().expect("number")
}

#[wasm_bindgen_test]
async fn an_interrupted_promoted_flight_stays_lifted_past_the_cancellation() {
    let mut f = Flight::start(SharedElementConfig::new(), false);
    sleep_ms(80).await;
    let mid = rect(&f.hero_el);
    f.recommit();
    assert!(lifted(&f.hero_el), "relifted by the replacement flight");
    near(rect(&f.hero_el), mid, 3.0);
    // The cancelled animation's settlement (microtasks) must not restore the new flight.
    sleep_ms(30).await;
    assert!(lifted(&f.hero_el), "still in the top layer after the cancelled animation settled");
    assert_eq!(f.placeholders(), 1, "exactly one placeholder");
    assert_eq!(projection_animations(&f.hero_el), 1);
    sleep_ms(1500).await;
    assert!(!lifted(&f.hero_el) && f.placeholders() == 0, "restored once the replacement finished");
    assert!(f.hero_el.get_attribute("data-nv-proj-lift").is_none());
    near(rect(&f.hero_el), [300.0, 200.0, 160.0, 90.0], 0.5);
    assert_eq!(eval("window.__nvRaf").as_f64(), Some(0.0), "[INV:motion-web-zero-raf]");
}

#[wasm_bindgen_test]
async fn a_cross_faded_source_stays_hidden_and_leaves_the_top_layer_after_settling() {
    let mut f = Flight::start(SharedElementConfig::new().transition(SharedTransitionMode::CrossFade), true);
    assert!(lifted(&f.thumb_el) && lifted(&f.hero_el), "both fly in the top layer");
    assert!(f.thumb_el.has_attribute("inert"), "the source is a ghost");
    assert_eq!(f.placeholders(), 2);
    sleep_ms(1500).await;
    assert!(!lifted(&f.thumb_el) && !lifted(&f.hero_el), "both left the top layer");
    assert_eq!(f.placeholders(), 0, "placeholders removed");
    assert_eq!(opacity(&f.thumb_el), 0.0, "the covered source stays hidden");
    assert!(f.thumb_el.has_attribute("inert"));
    near(rect(&f.thumb_el), f.from, 0.5);
    // At rest a commit holds the covered owner with a zero-duration pose that must outlive 1 ms.
    f.recommit();
    sleep_ms(50).await;
    assert_eq!(opacity(&f.thumb_el), 0.0, "held, not snapped back to the underlying opacity");
    assert!(f.thumb_el.has_attribute("inert") && !lifted(&f.thumb_el));
    assert_eq!(opacity(&f.hero_el), 1.0);
    assert_eq!(f.thumb_el.get_attribute("style").as_deref(), Some("position:absolute;left:20px;top:20px;width:60px;height:60px;background:red"));
    assert_eq!(eval("window.__nvRaf").as_f64(), Some(0.0), "[INV:motion-web-zero-raf]");
}

#[wasm_bindgen_test]
async fn scrub_release_and_drop_keep_one_lift_and_hold_their_pose() {
    let f = Flight::start(SharedElementConfig::new(), false);
    let key = Key64::of("photo");
    let ph = doc().query_selector("[data-nv-proj-ph]").expect("query").expect("placeholder");
    let other = ProjectionCommand::Scrub { layout_id: Key64::of("none"), progress: 0.5, drag_offset: (0.0, 0.0) };
    assert!(!f.sys.apply_projection_command(other), "no flight under that key");
    assert_eq!(projection_animations(&f.hero_el), 1, "a no-op command cancels nothing");
    for progress in [0.25, 0.5] {
        assert!(f.sys.apply_projection_command(ProjectionCommand::Scrub { layout_id: key, progress, drag_offset: (0.0, 0.0) }));
        assert!(lifted(&f.hero_el));
        let same = doc().query_selector("[data-nv-proj-ph]").expect("query").expect("placeholder");
        assert!(same.is_same_node(Some(&ph)), "the lift survives scrubbing (no popover thrash)");
    }
    let scrubbed = rect(&f.hero_el);
    assert!(scrubbed[0] > f.from[0] + 10.0 && scrubbed[0] < 300.0 - 10.0, "half way: {scrubbed:?}");
    sleep_ms(50).await;
    near(rect(&f.hero_el), scrubbed, 0.5);
    assert!(f.sys.apply_projection_command(ProjectionCommand::Release { layout_id: key, velocity: (0.0, 0.0), commit: false }));
    sleep_ms(1500).await;
    near(rect(&f.hero_el), f.from, 0.6);
    assert!(lifted(&f.hero_el), "held at the source in the top layer");
    assert!(f.sys.apply_projection_command(ProjectionCommand::Drop { layout_id: key }));
    assert!(!lifted(&f.hero_el) && f.placeholders() == 0);
    near(rect(&f.hero_el), [300.0, 200.0, 160.0, 90.0], 0.5);
    assert_eq!(projection_animations(&f.hero_el), 0);
    assert_eq!(eval("window.__nvRaf").as_f64(), Some(0.0), "[INV:motion-web-zero-raf]");
}

/// `WebBackend` mounted into a fresh container with [`MotionWebSystem`].
struct Stage {
    container: web_sys::Element,
    backend: WebBackend,
    store: NodeStore,
}

impl Stage {
    fn new() -> Self {
        register_core_tables();
        install_raf_counter();
        let container = div("position:absolute;left:0;top:0;width:400px;height:400px;display:flex;flex-direction:column");
        doc().body().expect("body").append_child(&container).expect("dom");
        let mut backend = WebBackend::mount_into(container.clone());
        backend.register_table_system(MotionWebSystem::new());
        Self { container, backend, store: NodeStore::new() }
    }

    fn commit<R>(&mut self, f: impl FnOnce(&mut Transaction<'_>) -> R) -> R {
        let (out, changes) = commit(&mut self.store, f);
        self.backend.commit(&self.store, &changes).expect("commit");
        out
    }

    fn el(&self, id: NodeId) -> web_sys::Element {
        self.container.query_selector(&format!("[data-nv-id=\"{}\"]", id.raw())).expect("query").expect("element")
    }
}

impl Drop for Stage {
    fn drop(&mut self) {
        self.container.remove();
    }
}

fn sized(tx: &mut Transaction<'_>, n: NodeId, w: f32, h: f32) {
    tx.edit::<Layout>(n).width(Length::points(w)).height(Length::points(h));
}

#[wasm_bindgen_test]
async fn live_transfer_reparenting_flies_through_the_web_backend() {
    let mut s = Stage::new();
    let spec = Some(LayoutProjection { layout_id: Key64::of("card"), ..LayoutProjection::new(LayoutAnimMode::None) });
    let (top, bottom, card) = s.commit(|tx| {
        let (top, bottom, card) = (tx.create(), tx.create(), tx.create());
        tx.set_children(NodeId::ROOT, &[top, bottom]);
        sized(tx, top, 400.0, 150.0);
        sized(tx, bottom, 400.0, 150.0);
        sized(tx, card, 80.0, 60.0);
        tx.set_children(top, &[card]);
        write_layout_projection(tx, card, spec);
        (top, bottom, card)
    });
    let card_el = s.el(card);
    let from = rect(&card_el);
    s.commit(|tx| {
        tx.set_children(top, &[]);
        tx.set_children(bottom, &[card]);
    });
    assert_eq!(projection_animations(&card_el), 1, "the reparented node flies");
    assert!(lifted(&card_el), "LiveTransfer flies in the top layer");
    near(rect(&card_el), from, 0.6);
    sleep_ms(1500).await;
    assert!(!lifted(&card_el));
    near(rect(&card_el), [from[0], from[1] + 150.0, 80.0, 60.0], 0.5);
    assert_eq!(eval("window.__nvRaf").as_f64(), Some(0.0), "[INV:motion-web-zero-raf]");
}

#[wasm_bindgen_test]
async fn an_authored_transform_is_applied_once_while_projecting() {
    let mut s = Stage::new();
    let a = s.commit(|tx| {
        let a = tx.create();
        tx.set_children(NodeId::ROOT, &[a]);
        sized(tx, a, 100.0, 50.0);
        tx.edit::<Transform>(a).translate_x(20.0).scale_x(2.0);
        write_layout_projection(tx, a, Some(LayoutProjection::new(LayoutAnimMode::Bounds)));
        a
    });
    let el = s.el(a);
    let before = rect(&el);
    assert!((before[2] - 200.0).abs() < 0.5, "scaled by the authored transform: {before:?}");
    s.commit(|tx| {
        tx.edit::<Layout>(a).margin_top(Length::points(100.0));
    });
    assert_eq!(projection_animations(&el), 1);
    near(rect(&el), before, 0.6);
    sleep_ms(1500).await;
    near(rect(&el), [before[0], before[1] + 100.0, before[2], before[3]], 0.5);
}

#[wasm_bindgen_test]
async fn surfaces_keep_their_own_flights_and_reset_cancels_without_frames() {
    let (mut s1, mut s2) = (Stage::new(), Stage::new());
    let bounds = Some(LayoutProjection::new(LayoutAnimMode::Bounds));
    let mount = |s: &mut Stage| {
        s.commit(|tx| {
            let a = tx.create();
            tx.set_children(NodeId::ROOT, &[a]);
            sized(tx, a, 100.0, 50.0);
            write_layout_projection(tx, a, bounds);
            a
        })
    };
    let (a1, a2) = (mount(&mut s1), mount(&mut s2));
    let (e1, e2) = (s1.el(a1), s2.el(a2));
    s1.commit(|tx| {
        tx.edit::<Layout>(a1).margin_top(Length::points(120.0));
    });
    assert_eq!(projection_animations(&e1), 1);
    // Another surface's commit never cancels this one's flight.
    s2.commit(|tx| {
        tx.edit::<Layout>(a2).margin_top(Length::points(60.0));
    });
    assert_eq!((projection_animations(&e1), projection_animations(&e2)), (1, 1));
    s1.backend.reset();
    assert_eq!(projection_animations(&e1), 0, "reset cancels the surface's animations");
    assert_eq!(projection_animations(&e2), 1, "and only its own");
    sleep_ms(1500).await;
    assert_eq!(projection_animations(&e2), 0);
    assert_eq!(eval("window.__nvRaf").as_f64(), Some(0.0), "[INV:motion-web-zero-raf]");
}

#[wasm_bindgen_test]
async fn a_prevented_beforetoggle_falls_back_to_a_fixed_lift() {
    eval("window.__nvDeny = (e) => e.preventDefault(); document.addEventListener('beforetoggle', window.__nvDeny, true);");
    let f = Flight::start(SharedElementConfig::new(), false);
    eval("document.removeEventListener('beforetoggle', window.__nvDeny, true);");
    assert!(!lifted(&f.hero_el), "the popover was refused");
    assert!(!f.hero_el.has_attribute("popover"), "and its attribute removed again");
    assert!(f.hero_el.has_attribute("data-nv-proj-lift") && f.placeholders() == 1, "still lifted (fixed + z-index)");
    near(rect(&f.hero_el), f.from, 0.6);
    sleep_ms(1500).await;
    assert!(!f.hero_el.has_attribute("data-nv-proj-lift") && f.placeholders() == 0);
    near(rect(&f.hero_el), [300.0, 200.0, 160.0, 90.0], 0.5);
}

#[wasm_bindgen_test]
async fn projection_stylesheets_carry_the_page_csp_nonce() {
    // A fresh document (the nonce is read once per document).
    let iframe = doc().create_element("iframe").expect("iframe");
    iframe.set_attribute("style", "position:absolute;left:0;top:0;width:800px;height:600px;border:0").expect("style");
    doc().body().expect("body").append_child(&iframe).expect("dom");
    let d: web_sys::Document = js_sys::Reflect::get(&iframe, &"contentDocument".into()).expect("contentDocument").unchecked_into();
    let base = d.create_element("style").expect("style");
    base.set_attribute("data-nv-base", "").expect("attr");
    base.set_attribute("nonce", "n0nce").expect("nonce");
    d.head().expect("head").append_child(&base).expect("dom");
    let f = Flight::start_in(&d, SharedElementConfig::new(), false);
    let nonce = |el: Option<web_sys::Element>| {
        js_sys::Reflect::get(&el.expect("style element"), &"nonce".into()).ok().and_then(|v| v.as_string())
    };
    assert!(f.hero_el.matches(":popover-open").unwrap_or(false), "lifted in the frame's top layer");
    assert_eq!(nonce(d.get_element_by_id("nv-projection")).as_deref(), Some("n0nce"), "module sheet");
    assert_eq!(nonce(d.query_selector("[data-nv-proj-ph] style").expect("query")).as_deref(), Some("n0nce"), "placeholder rule");
    drop(f);
    iframe.remove();
}

#[wasm_bindgen_test]
async fn scrolling_a_nested_container_mid_flight_carries_the_lifted_shared_element_without_snap() {
    register_core_tables();
    install_raf_counter();
    let d = doc();
    let body = d.body().expect("body");
    let scroller = div_in(&d, "position:fixed;left:40px;top:40px;width:400px;height:300px;overflow-y:auto");
    let spacer = div_in(&d, "position:relative;width:360px;height:1400px");
    // Pure horizontal flight (y=240 -> y=240) so vertical position isolates scroll tracking to < 1.5px.
    let thumb_el = div_in(&d, "position:absolute;left:20px;top:240px;width:60px;height:60px;background:red");
    spacer.append_child(&thumb_el).expect("dom");
    scroller.append_child(&spacer).expect("dom");
    body.append_child(&scroller).expect("dom");

    let sys = MotionWebSystem::new();
    let spec = Some(LayoutProjection {
        layout_id: Key64::of("scroll-card"),
        shared: SharedElementConfig::new(),
        ..LayoutProjection::new(LayoutAnimMode::None)
    });
    let mut store = NodeStore::new();
    let (thumb, c1) = commit(&mut store, |tx| {
        let t = tx.create();
        tx.set_children(NodeId::ROOT, &[t]);
        write_layout_projection(tx, t, spec);
        t
    });
    let mut live: HashMap<NodeId, web_sys::Element> = HashMap::default();
    live.insert(thumb, thumb_el.clone());
    sys.before_live_commit(&store, &c1, &live);
    sys.after_live_commit(&store, &live);

    let (hero, c2) = commit(&mut store, |tx| {
        tx.set_children(NodeId::ROOT, &[]);
        tx.remove(thumb);
        let h = tx.create();
        tx.set_children(NodeId::ROOT, &[h]);
        write_layout_projection(tx, h, spec);
        h
    });
    sys.before_live_commit(&store, &c2, &live);
    thumb_el.remove();
    live.remove(&thumb);
    let hero_el = div_in(&d, "position:absolute;left:160px;top:240px;width:160px;height:60px;background:blue");
    spacer.append_child(&hero_el).expect("dom");
    live.insert(hero, hero_el.clone());
    sys.after_live_commit(&store, &live);
    assert!(lifted(&hero_el), "hero is lifted into top layer");

    // Scroll the nested container while the spring flight is in progress.
    sleep_ms(60).await;
    let before_scroll = rect(&hero_el);
    scroller.set_scroll_top(140);
    // Allow the browser's async scroll event to fire; shared flights smoothly retarget their
    // viewport landing point toward `before_scroll[1] - 140` without snapping the live center.
    sleep_ms(50).await;
    let after_scroll = rect(&hero_el);
    let target_y = before_scroll[1] - 140.0;
    assert!(
        after_scroll[1] < before_scroll[1] - 10.0 && after_scroll[1] >= target_y - 1.5,
        "lifted element must smoothly retarget toward scrolled y={target_y}: before={before_scroll:?}, after={after_scroll:?}"
    );

    // An unrelated commit mid-scroll (like docs scroll-spy updating TOC) must continue smoothly.
    let (_sibling, c3) = commit(&mut store, |tx| {
        let s = tx.create();
        tx.set_children(NodeId::ROOT, &[hero, s]);
        s
    });
    let before_recommit = rect(&hero_el);
    sys.before_live_commit(&store, &c3, &live);
    sys.after_live_commit(&store, &live);
    let after_recommit = rect(&hero_el);
    assert!(
        (after_recommit[1] - before_recommit[1]).abs() < 1.5,
        "mid-scroll commit must not snap the flying element: before={before_recommit:?}, after={after_recommit:?}"
    );

    // Once settled, hero is unlifted at the exact scrolled viewport position: left=40+160=200, top=40+240-140=140.
    sleep_ms(1500).await;
    assert!(!lifted(&hero_el), "unlifted on settle");
    near(rect(&hero_el), [200.0, 140.0, 160.0, 60.0], 1.0);
    assert_eq!(eval("window.__nvRaf").as_f64(), Some(0.0), "[INV:motion-web-zero-raf]");
    scroller.remove();
}

#[wasm_bindgen_test]
async fn scrolling_the_window_mid_flight_carries_the_lifted_shared_element_without_snap() {
    register_core_tables();
    install_raf_counter();
    // Isolate window scrolling in an iframe so the test never perturbs sibling tests' viewport.
    let iframe = doc().create_element("iframe").expect("iframe");
    iframe
        .set_attribute("style", "position:fixed;left:0;top:0;width:600px;height:400px;border:0")
        .expect("style");
    doc().body().expect("body").append_child(&iframe).expect("dom");
    let d: web_sys::Document = js_sys::Reflect::get(&iframe, &"contentDocument".into())
        .expect("contentDocument")
        .unchecked_into();
    let win: web_sys::Window = js_sys::Reflect::get(&iframe, &"contentWindow".into())
        .expect("contentWindow")
        .unchecked_into();
    let body = d.body().expect("body");
    let tall = div_in(&d, "position:relative;width:100%;height:2000px");
    // Pure horizontal flight (y=300 -> y=300) so vertical position isolates window scroll tracking.
    let thumb_el = div_in(&d, "position:absolute;left:20px;top:300px;width:60px;height:60px;background:red");
    tall.append_child(&thumb_el).expect("dom");
    body.append_child(&tall).expect("dom");
    win.scroll_to_with_x_and_y(0.0, 0.0);

    let sys = MotionWebSystem::new();
    let spec = Some(LayoutProjection {
        layout_id: Key64::of("window-scroll-card"),
        shared: SharedElementConfig::new(),
        ..LayoutProjection::new(LayoutAnimMode::None)
    });
    let mut store = NodeStore::new();
    let (thumb, c1) = commit(&mut store, |tx| {
        let t = tx.create();
        tx.set_children(NodeId::ROOT, &[t]);
        write_layout_projection(tx, t, spec);
        t
    });
    let mut live: HashMap<NodeId, web_sys::Element> = HashMap::default();
    live.insert(thumb, thumb_el.clone());
    sys.before_live_commit(&store, &c1, &live);
    sys.after_live_commit(&store, &live);

    let (hero, c2) = commit(&mut store, |tx| {
        tx.set_children(NodeId::ROOT, &[]);
        tx.remove(thumb);
        let h = tx.create();
        tx.set_children(NodeId::ROOT, &[h]);
        write_layout_projection(tx, h, spec);
        h
    });
    sys.before_live_commit(&store, &c2, &live);
    thumb_el.remove();
    live.remove(&thumb);
    let hero_el = div_in(&d, "position:absolute;left:220px;top:300px;width:180px;height:60px;background:blue");
    tall.append_child(&hero_el).expect("dom");
    live.insert(hero, hero_el.clone());
    sys.after_live_commit(&store, &live);
    assert!(hero_el.matches(":popover-open").unwrap_or(false), "hero is lifted into iframe top layer");

    sleep_ms(60).await;
    let before_scroll = rect(&hero_el);
    win.scroll_to_with_x_and_y(0.0, 180.0);
    sleep_ms(50).await;
    let after_scroll = rect(&hero_el);
    let target_y = before_scroll[1] - 180.0;
    assert!(
        after_scroll[1] < before_scroll[1] - 10.0 && after_scroll[1] >= target_y - 1.5,
        "lifted element must smoothly retarget toward scrolled y={target_y}: before={before_scroll:?}, after={after_scroll:?}"
    );

    sleep_ms(1500).await;
    assert!(!hero_el.matches(":popover-open").unwrap_or(false), "unlifted on settle");
    let expected_top = 300.0 + rect(&tall)[1];
    let settled = rect(&hero_el);
    assert!(
        (settled[1] - expected_top).abs() < 1.5,
        "settled at scrolled viewport position: settled={settled:?}, expected_top={expected_top}"
    );
    assert_eq!(eval("window.__nvRaf").as_f64(), Some(0.0), "[INV:motion-web-zero-raf]");
    drop(sys);
    iframe.remove();
}

#[wasm_bindgen_test]
async fn lifted_percent_sized_padded_element_and_responsive_placeholder_keep_exact_geometry() {
    use nativeview_tables::rules::{AttrMatch, NodeSelectors, RulePredicate, StyleRule, StyleRules};
    use nativeview_tables::tables::Responsive;
    use nativeview_tables::{RowPatch, StylePatchExt};
    register_core_tables();
    let container = div("position:absolute;left:40px;top:40px;width:200px;height:200px");
    let thumb_el = div("position:absolute;left:10px;top:10px;width:40px;height:40px;background:red");
    let body = doc().body().expect("body");
    body.append_child(&container).expect("dom");
    body.append_child(&thumb_el).expect("dom");

    let spec = Some(LayoutProjection {
        layout_id: Key64::of("pct-hero"),
        shared: SharedElementConfig::new(),
        ..LayoutProjection::new(LayoutAnimMode::None)
    });
    let mut store = NodeStore::new();
    let (thumb, c1) = commit(&mut store, |tx| {
        let t = tx.create();
        tx.set_children(NodeId::ROOT, &[t]);
        write_layout_projection(tx, t, spec);
        t
    });
    let sys = MotionWebSystem::new();
    let mut live: HashMap<NodeId, web_sys::Element> = HashMap::default();
    live.insert(thumb, thumb_el.clone());
    sys.before_live_commit(&store, &c1, &live);
    sys.after_live_commit(&store, &live);

    let (hero, c2) = commit(&mut store, |tx| {
        tx.set_children(NodeId::ROOT, &[]);
        tx.remove(thumb);
        let h = tx.create();
        tx.set_children(NodeId::ROOT, &[h]);
        tx.edit::<Layout>(h)
            .width(Length::percent(50.0))
            .height(Length::points(80.0))
            .padding_top(Length::percent(10.0))
            .padding_right(Length::points(8.0))
            .padding_bottom(Length::points(6.0))
            .padding_left(Length::percent(10.0));
        let rules = StyleRules::new(vec![StyleRule::new(
            RulePredicate::default().with_attr(AttrMatch::equals("state", "expanded")),
            RowPatch::new().width_px(140.0),
        )]);
        let sels = NodeSelectors::default().with_data_attr("state", "expanded");
        tx.edit::<Responsive>(h).style_rules(Some(&rules)).selector_meta(Some(&sels));
        write_layout_projection(tx, h, spec);
        h
    });
    sys.before_live_commit(&store, &c2, &live);
    thumb_el.remove();
    live.remove(&thumb);
    let hero_el = div("width:50%;height:80px;padding:10% 8px 6px 10%;box-sizing:border-box;background:blue");
    container.append_child(&hero_el).expect("dom");
    live.insert(hero, hero_el.clone());
    sys.after_live_commit(&store, &live);

    assert!(hero_el.matches(":popover-open").unwrap_or(false), "hero is lifted");
    let win = web_sys::window().expect("win");
    let cs = win.get_computed_style(&hero_el).expect("style").expect("decl");
    // Pinned pixel width (100px = 50% of 200px) & `%` padding (20px = 10% of 200px), while
    // non-relative `px` sides remain untouched (8px / 6px, never clobbered to 0px!).
    assert_eq!(cs.get_property_value("width").expect("w").trim(), "100px");
    assert_eq!(cs.get_property_value("padding-top").expect("pt").trim(), "20px");
    assert_eq!(cs.get_property_value("padding-left").expect("pl").trim(), "20px");
    assert_eq!(cs.get_property_value("padding-right").expect("pr").trim(), "8px");
    assert_eq!(cs.get_property_value("padding-bottom").expect("pb").trim(), "6px");

    let ph = container.query_selector("[data-nv-proj-ph]").expect("q").expect("placeholder");
    assert_eq!(ph.get_attribute("data-state").as_deref(), Some("expanded"));
    let ph_cs = win.get_computed_style(&ph).expect("ph style").expect("ph decl");
    // State rule `[data-state="expanded"] { width: 140px }` applies cleanly on placeholder!
    assert_eq!(ph_cs.get_property_value("width").expect("ph w").trim(), "140px");
    drop(sys);
    container.remove();
}

#[wasm_bindgen_test]
async fn reparented_lifted_element_cleans_up_without_stranding_when_placeholder_detaches() {
    register_core_tables();
    // Force non-popover fallback so the transformed ancestor triggers reparenting to `document.body`.
    eval("window.__nvDeny2 = (e) => e.preventDefault(); document.addEventListener('beforetoggle', window.__nvDeny2, true);");
    let body = doc().body().expect("body");
    let host = div("position:fixed;left:40px;top:40px;width:240px;height:160px;transform:translateX(10px)");
    let thumb_el = div("position:absolute;left:10px;top:10px;width:40px;height:40px;background:red");
    host.append_child(&thumb_el).expect("dom");
    body.append_child(&host).expect("dom");

    let spec = Some(LayoutProjection {
        layout_id: Key64::of("orphan-check"),
        shared: SharedElementConfig::new(),
        ..LayoutProjection::new(LayoutAnimMode::None)
    });
    let mut store = NodeStore::new();
    let ((anc, thumb), c1) = commit(&mut store, |tx| {
        let a = tx.create();
        let t = tx.create();
        tx.set_children(NodeId::ROOT, &[a]);
        tx.set_children(a, &[t]);
        tx.edit::<Transform>(a).translate_x(10.0);
        write_layout_projection(tx, t, spec);
        (a, t)
    });
    let sys = MotionWebSystem::new();
    let mut live: HashMap<NodeId, web_sys::Element> = HashMap::default();
    live.insert(anc, host.clone());
    live.insert(thumb, thumb_el.clone());
    sys.before_live_commit(&store, &c1, &live);
    sys.after_live_commit(&store, &live);

    let (hero, c2) = commit(&mut store, |tx| {
        let h = tx.create();
        tx.set_children(anc, &[h]);
        tx.remove(thumb);
        write_layout_projection(tx, h, spec);
        h
    });
    sys.before_live_commit(&store, &c2, &live);
    thumb_el.remove();
    live.remove(&thumb);
    let hero_el = div("position:absolute;left:100px;top:60px;width:80px;height:50px;background:blue");
    host.append_child(&hero_el).expect("dom");
    live.insert(hero, hero_el.clone());
    sys.after_live_commit(&store, &live);
    eval("document.removeEventListener('beforetoggle', window.__nvDeny2, true);");

    assert!(hero_el.has_attribute("data-nv-proj-lift"), "hero is lifted via reparent fallback");
    assert!(hero_el.parent_element().is_some_and(|p| p.is_same_node(Some(&body))), "reparented into body");

    // Detach the entire host (both origin and placeholder) mid-flight, then reset/unlift.
    host.remove();
    sys.reset();
    assert!(
        !hero_el.is_connected(),
        "unlifted element whose origin and placeholder were detached must not remain stranded in document.body"
    );
}
