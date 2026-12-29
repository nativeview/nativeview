//! Live headless-Chrome check of WAAPI presence exits on `WebBackend` + `MotionWebSystem`: a pose
//! exit settles from `animation.finished` and clears its safety timer, a stalled one settles from
//! the timer (which drops its own entry), a removed node clears it too, and keyframe exits with
//! nothing to wait for (`display: none`, a detached element) settle in the commit instead of
//! after the safety timeout.
//!
//! `CARGO_TARGET_WASM32_UNKNOWN_UNKNOWN_RUNNER="node scripts/wasm-browser-test-runner.mjs"
//!   cargo test -p nativeview-motion-web --target wasm32-unknown-unknown --test wasm_presence`

#![cfg(target_arch = "wasm32")]

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

use nativeview_backend_web::WebBackend;
use nativeview_engine::StoreBackend;
use nativeview_motion::{
    on_exit_settled, update_presence_motion, AnimationSpec, Animations, EasingCurve, ExitToken,
    KeyframeStep, Motion, MotionPose, TransitionSpec,
};
use nativeview_motion_web::{MotionWebSystem, WebPresence};
use nativeview_store::{ChangeSet, Length, NodeId, NodeStore};
use nativeview_tables::tables::{Display, Layout, Visual};
use wasm_bindgen::JsCast;
use wasm_bindgen_futures::JsFuture;
use wasm_bindgen_test::{wasm_bindgen_test, wasm_bindgen_test_configure};

wasm_bindgen_test_configure!(run_in_browser);

async fn sleep_ms(ms: i32) {
    let promise = js_sys::Promise::new(&mut |resolve, _| {
        let _ = web_sys::window()
            .expect("window")
            .set_timeout_with_callback_and_timeout_and_arguments_0(&resolve, ms);
    });
    let _ = JsFuture::from(promise).await;
}

struct Stage {
    container: web_sys::Element,
    backend: WebBackend,
    store: NodeStore,
    node: NodeId,
}

impl Stage {
    fn new(id: &str, edit: impl FnOnce(&mut nativeview_store::Transaction<'_>, NodeId)) -> Self {
        let document = web_sys::window().expect("window").document().expect("document");
        let container = document.create_element("div").expect("div");
        container.set_id(id);
        document.body().expect("body").append_child(&container).expect("append");
        let mut backend = WebBackend::mount_into(container.clone());
        backend.register_table_system(MotionWebSystem::new());
        let mut store = NodeStore::new();
        let mut changes = ChangeSet::default();
        let mut tx = store.tx();
        let node = tx.create();
        tx.set_children(NodeId::ROOT, &[node]);
        tx.edit::<Layout>(node).width(Length::points(80.0)).height(Length::points(40.0));
        tx.edit::<Visual>(node).opacity(1.0);
        edit(&mut tx, node);
        tx.commit_into(&mut changes);
        backend.commit(&store, &changes).expect("mount");
        Self { container, backend, store, node }
    }

    fn commit(&mut self, edit: impl FnOnce(&mut nativeview_store::Transaction<'_>, NodeId)) {
        let mut changes = ChangeSet::default();
        let mut tx = self.store.tx();
        edit(&mut tx, self.node);
        tx.commit_into(&mut changes);
        self.backend.commit(&self.store, &changes).expect("commit");
    }

    fn exit(&mut self) -> Arc<AtomicBool> {
        let token = ExitToken::next();
        let done = Arc::new(AtomicBool::new(false));
        let flag = Arc::clone(&done);
        on_exit_settled(token, move || flag.store(true, Ordering::SeqCst));
        self.commit(|tx, n| update_presence_motion(tx, n, |p| p.exiting = Some(token)));
        done
    }

    fn element(&self) -> web_sys::Element {
        self.container
            .query_selector(&format!("[data-nv-id=\"{}\"]", self.node.raw()))
            .expect("query")
            .expect("element")
    }
}

impl Drop for Stage {
    fn drop(&mut self) {
        self.container.remove();
    }
}

fn fade_out(tx: &mut nativeview_store::Transaction<'_>, n: NodeId) {
    let spec = TransitionSpec::all(100).easing(EasingCurve::Linear);
    update_presence_motion(tx, n, |p| p.exit = Some((MotionPose::new().opacity(0.0), spec)));
}

fn keyframe_exit(tx: &mut nativeview_store::Transaction<'_>, n: NodeId) {
    let anims = Animations::new([AnimationSpec::new("presence-browser-out", 2000, [KeyframeStep::at(1.0).opacity(0.0)])]);
    tx.edit::<Motion>(n).animations_ephemeral(&anims);
}

#[wasm_bindgen_test]
async fn pose_exit_settles_from_finished_and_clears_its_safety_timer() {
    let mut stage = Stage::new("nv-presence-pose", fade_out);
    let before = WebPresence::pending_safety_timers();
    let done = stage.exit();
    let el = stage.element();
    let get = js_sys::Reflect::get(&el, &"getAnimations".into()).expect("getAnimations");
    let anims: js_sys::Array = get.unchecked_into::<js_sys::Function>().call0(&el).expect("call").unchecked_into();
    let running = anims.iter().any(|a| {
        js_sys::Reflect::get(&a, &"id".into()).ok().and_then(|v| v.as_string()).as_deref() == Some("nv-presence")
    });
    assert!(running, "the exit plays as a WAAPI animation");
    assert_eq!(WebPresence::pending_safety_timers(), before + 1);
    assert!(!done.load(Ordering::SeqCst));
    sleep_ms(140).await;
    assert!(done.load(Ordering::SeqCst), "settled from animation.finished");
    assert_eq!(WebPresence::pending_safety_timers(), before, "safety timer cleared on settle");
}

#[wasm_bindgen_test]
async fn a_fired_safety_timer_settles_and_drops_its_own_entry() {
    let mut stage = Stage::new("nv-presence-stalled", fade_out);
    let before = WebPresence::pending_safety_timers();
    let done = stage.exit();
    let el = stage.element();
    // A paused animation never finishes: only the safety timer can end the exit.
    let get = js_sys::Reflect::get(&el, &"getAnimations".into()).expect("getAnimations");
    let anims: js_sys::Array = get.unchecked_into::<js_sys::Function>().call0(&el).expect("call").unchecked_into();
    for a in anims.iter() {
        a.unchecked_into::<web_sys::Animation>().pause().expect("pause");
    }
    assert_eq!(WebPresence::pending_safety_timers(), before + 1);
    sleep_ms(400).await;
    assert!(done.load(Ordering::SeqCst), "settled by the safety timer");
    assert_eq!(WebPresence::pending_safety_timers(), before, "the fired timer dropped its entry");
}

#[wasm_bindgen_test]
async fn removing_an_exiting_node_clears_its_safety_timer() {
    let mut stage = Stage::new("nv-presence-remove", fade_out);
    let before = WebPresence::pending_safety_timers();
    let _done = stage.exit();
    assert_eq!(WebPresence::pending_safety_timers(), before + 1);
    stage.commit(|tx, n| {
        tx.set_children(NodeId::ROOT, &[]);
        tx.remove(n);
    });
    assert_eq!(WebPresence::pending_safety_timers(), before, "timer cleared with the node");
}

#[wasm_bindgen_test]
fn keyframe_exit_of_a_hidden_element_settles_in_the_commit() {
    let mut stage = Stage::new("nv-presence-hidden", |tx, n| {
        keyframe_exit(tx, n);
        tx.edit::<Layout>(n).display(Display::None);
    });
    let done = stage.exit();
    assert!(done.load(Ordering::SeqCst), "nothing animates under display: none");
}

#[wasm_bindgen_test]
fn keyframe_exit_of_a_detached_element_settles_in_the_commit() {
    let mut stage = Stage::new("nv-presence-detached", keyframe_exit);
    stage.element().remove();
    let done = stage.exit();
    assert!(done.load(Ordering::SeqCst), "a detached element never gets a connected sync");
}

#[wasm_bindgen_test]
async fn keyframe_exit_waits_for_its_css_animation() {
    let mut stage = Stage::new("nv-presence-keyframes", |tx, n| {
        let anims = Animations::new([AnimationSpec::new("presence-browser-short", 120, [KeyframeStep::at(1.0).opacity(0.0)])]);
        tx.edit::<Motion>(n).animations_ephemeral(&anims);
    });
    let done = stage.exit();
    assert!(!done.load(Ordering::SeqCst), "the CSS animation is still running");
    sleep_ms(220).await;
    assert!(done.load(Ordering::SeqCst), "settled once the CSS animation finished");
}

#[wasm_bindgen_test]
async fn returning_keyframes_are_owned_by_the_exit_and_do_not_survive_reexit() {
    let mut stage = Stage::new("nv-presence-return-test", |tx, n| {
        let anims = Animations::new([
            AnimationSpec::new("presence-return", 2000, [KeyframeStep::at(1.0).opacity(0.0)]),
            AnimationSpec::spin(),
        ]);
        tx.edit::<Motion>(n).animations_ephemeral(&anims);
    });
    let _ = stage.exit();
    let el = stage.element();
    let animations = || {
        js_sys::Reflect::get(&el, &"getAnimations".into()).unwrap()
            .unchecked_into::<js_sys::Function>().call0(&el).unwrap().unchecked_into::<js_sys::Array>()
    };
    let returned = || animations().iter().filter(|a| {
        js_sys::Reflect::get(a, &"id".into()).unwrap().as_string().as_deref() == Some("nv-presence-return")
    }).count();
    // A perpetual CSS animation on the same element must not join the return.
    assert_eq!(animations().length(), 2);
    sleep_ms(90).await;
    stage.commit(|tx, n| {
        tx.edit::<Motion>(n).animations_ephemeral(&Animations::new([AnimationSpec::spin()]));
        update_presence_motion(tx, n, |p| p.exiting = None);
    });
    assert_eq!(returned(), 1);
    stage.commit(keyframe_exit);
    let _ = stage.exit();
    assert_eq!(returned(), 0);
}

#[wasm_bindgen_test]
async fn channel_layering_preserves_running_entry_on_disjoint_exit() {
    use nativeview_motion::{write_starting_pose, FadeOut, SlideInUp};
    let enter_preset = nativeview_motion::EnterExitPreset::from(SlideInUp::by(40.0).duration_ms(400));
    let exit_preset = nativeview_motion::EnterExitPreset::from(FadeOut::new().duration_ms(220));
    let mut stage = Stage::new("nv-presence-layer", |tx, n| {
        write_starting_pose(tx, n, enter_preset.as_pose());
        update_presence_motion(tx, n, |p| {
            p.enter = Some(enter_preset.spec);
            p.exit = exit_preset.as_pose().map(|pose| (pose, exit_preset.spec));
        });
    });
    sleep_ms(50).await;
    let done = stage.exit();
    let el = stage.element();
    let ids: Vec<String> = {
        let get = js_sys::Reflect::get(&el, &"getAnimations".into()).expect("getAnimations");
        let anims: js_sys::Array = get.unchecked_into::<js_sys::Function>().call0(&el).expect("call").unchecked_into();
        anims
            .iter()
            .filter_map(|a| js_sys::Reflect::get(&a, &"id".into()).ok().and_then(|v| v.as_string()))
            .collect()
    };
    assert!(ids.iter().any(|id| id == "nv-presence"), "primary exit track running: {ids:?}");
    assert!(ids.iter().any(|id| id == "nv-presence-carry"), "in-flight entry carry track preserved: {ids:?}");
    sleep_ms(320).await;
    assert!(done.load(Ordering::SeqCst), "exit settled cleanly");
}

#[wasm_bindgen_test]
async fn pop_layout_pins_transform_free_with_percent_margins_and_static_parent() {
    use nativeview_motion::{write_starting_pose, FadeOut, SlideInUp};
    let document = web_sys::window().expect("window").document().expect("document");
    let container = document.create_element("div").expect("div");
    container.set_id("nv-presence-pop-pin");
    container.set_attribute("style", "width:300px;position:static").expect("style");
    document.body().expect("body").append_child(&container).expect("append");

    let mut backend = WebBackend::mount_into(container.clone());
    backend.register_table_system(MotionWebSystem::new());
    let mut store = NodeStore::new();
    let enter_preset = nativeview_motion::EnterExitPreset::from(SlideInUp::by(60.0).duration_ms(400));
    let exit_preset = nativeview_motion::EnterExitPreset::from(FadeOut::new().duration_ms(300));
    let (a, b) = {
        let mut changes = ChangeSet::default();
        let mut tx = store.tx();
        let a = tx.create();
        let b = tx.create();
        tx.set_children(NodeId::ROOT, &[a, b]);
        tx.edit::<Layout>(a)
            .width(Length::points(120.0))
            .height(Length::points(50.0))
            .margin_top(Length::percent(5.0))
            .margin_left(Length::percent(10.0));
        tx.edit::<Layout>(b).width(Length::points(120.0)).height(Length::points(40.0));
        write_starting_pose(&mut tx, a, enter_preset.as_pose());
        update_presence_motion(&mut tx, a, |p| {
            p.enter = Some(enter_preset.spec);
            p.exit = exit_preset.as_pose().map(|pose| (pose, exit_preset.spec));
        });
        tx.commit_into(&mut changes);
        backend.commit(&store, &changes).expect("mount");
        (a, b)
    };
    let a_el = container.query_selector(&format!("[data-nv-id=\"{}\"]", a.raw())).unwrap().unwrap();
    let b_el = container.query_selector(&format!("[data-nv-id=\"{}\"]", b.raw())).unwrap().unwrap();
    let a_html = a_el.dyn_ref::<web_sys::HtmlElement>().expect("html");
    let expected_top = a_html.offset_top() as f32;
    let expected_left = a_html.offset_left() as f32;
    let b_top_before = b_el.get_bounding_client_rect().top();

    // Trigger PopLayout exit while SlideInUp transform is actively mid-flight!
    let token = ExitToken::next();
    let mut changes = ChangeSet::default();
    let mut tx = store.tx();
    update_presence_motion(&mut tx, a, |p| {
        p.exiting = Some(token);
        p.pop_pinned = true;
    });
    tx.commit_into(&mut changes);
    backend.commit(&store, &changes).expect("pop exit");

    let cs = web_sys::window().unwrap().get_computed_style(&a_el).unwrap().unwrap();
    assert_eq!(cs.get_property_value("position").unwrap().trim(), "absolute");
    let pin_top: f32 = cs.get_property_value("top").unwrap().trim_end_matches("px").parse().unwrap();
    let pin_left: f32 = cs.get_property_value("left").unwrap().trim_end_matches("px").parse().unwrap();
    assert!((pin_top - expected_top).abs() < 1.5, "transform-free top pin: {pin_top} vs {expected_top}");
    assert!((pin_left - expected_left).abs() < 1.5, "transform-free left pin: {pin_left} vs {expected_left}");
    assert_eq!(cs.get_property_value("margin-top").unwrap().trim(), "0px");
    assert_eq!(cs.get_property_value("margin-left").unwrap().trim(), "0px");
    assert!(b_el.get_bounding_client_rect().top() < b_top_before - 20.0, "sibling collapsed into exiting slot");
    backend.reset();
    container.remove();
}

#[wasm_bindgen_test]
async fn backdrop_filter_survives_ancestor_presence_fade() {
    use nativeview_motion::FadeOut;
    use nativeview_tables::filter::{Filter, FilterList, FilterListRes};
    let document = web_sys::window().expect("window").document().expect("document");
    let container = document.create_element("div").expect("div");
    container.set_id("nv-presence-backdrop");
    document.body().expect("body").append_child(&container).expect("append");

    let mut backend = WebBackend::mount_into(container.clone());
    backend.register_table_system(MotionWebSystem::new());
    let mut store = NodeStore::new();
    let exit_preset = nativeview_motion::EnterExitPreset::from(FadeOut::new().duration_ms(300).easing(EasingCurve::Linear));
    let (wrapper, glass) = {
        let mut changes = ChangeSet::default();
        let mut tx = store.tx();
        let w = tx.create();
        let g = tx.create();
        tx.set_children(NodeId::ROOT, &[w]);
        tx.set_children(w, &[g]);
        tx.edit::<Layout>(w).width(Length::points(120.0)).height(Length::points(80.0));
        tx.edit::<Layout>(g).width(Length::points(120.0)).height(Length::points(80.0));
        let fl = FilterListRes(FilterList::from_slice(&[Filter::Blur(12.0)]));
        tx.edit::<Visual>(g).backdrop_filter(Some(&fl));
        update_presence_motion(&mut tx, w, |p| {
            p.exit = exit_preset.as_pose().map(|pose| (pose, exit_preset.spec));
        });
        tx.commit_into(&mut changes);
        backend.commit(&store, &changes).expect("mount");
        (w, g)
    };
    let token = ExitToken::next();
    let mut changes = ChangeSet::default();
    let mut tx = store.tx();
    update_presence_motion(&mut tx, wrapper, |p| p.exiting = Some(token));
    tx.commit_into(&mut changes);
    backend.commit(&store, &changes).expect("exit");

    sleep_ms(120).await;
    let w_el = container.query_selector(&format!("[data-nv-id=\"{}\"]", wrapper.raw())).unwrap().unwrap();
    let g_el = container.query_selector(&format!("[data-nv-id=\"{}\"]", glass.raw())).unwrap().unwrap();
    let win = web_sys::window().unwrap();
    let w_op: f32 = win.get_computed_style(&w_el).unwrap().unwrap().get_property_value("opacity").unwrap().parse().unwrap();
    let g_cs = win.get_computed_style(&g_el).unwrap().unwrap();
    let g_op: f32 = g_cs.get_property_value("opacity").unwrap().parse().unwrap();
    let g_bf = g_cs.get_property_value("backdrop-filter").unwrap();
    assert!((w_op - 1.0).abs() < 1e-3, "ancestor must stay at opacity: 1 so backdrop-filter survives: {w_op}");
    assert!(g_op > 0.05 && g_op < 0.95, "routed opacity animates directly on glass leaf: {g_op}");
    assert!(g_bf.contains("blur(12px)"), "backdrop-filter remains active: {g_bf}");
    backend.reset();
    container.remove();
}

#[wasm_bindgen_test]
async fn ssr_hydration_skips_presence_entry_while_client_addition_animates() {
    use nativeview_motion::{write_starting_pose, FadeIn};
    let document = web_sys::window().expect("window").document().expect("document");
    let container = document.create_element("div").expect("div");
    container.set_id("nv-presence-ssr-hydrate");
    document.body().expect("body").append_child(&container).expect("append");

    let enter_preset = nativeview_motion::EnterExitPreset::from(FadeIn::new().duration_ms(400));
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let ssr_node = {
        let mut tx = store.tx();
        let n = tx.create();
        tx.set_children(NodeId::ROOT, &[n]);
        tx.edit::<Layout>(n).width(Length::points(60.0)).height(Length::points(30.0));
        tx.edit::<Visual>(n).opacity(1.0);
        write_starting_pose(&mut tx, n, enter_preset.as_pose());
        update_presence_motion(&mut tx, n, |p| p.enter = Some(enter_preset.spec));
        tx.commit_into(&mut changes);
        n
    };
    let mut server = WebBackend::new();
    server.register_table_system(MotionWebSystem::new());
    server.commit(&store, &changes).expect("server commit");
    let ssr = server.render_ssr(&store);
    container.set_inner_html(&ssr.html);

    let mut client = WebBackend::hydrate_into(container.clone());
    client.register_table_system(MotionWebSystem::new());
    client.commit(&store, &changes).expect("hydrate commit");
    let ssr_el = container.query_selector(&format!("[data-nv-id=\"{}\"]", ssr_node.raw())).unwrap().unwrap();
    let count_presence = |el: &web_sys::Element| -> usize {
        let get = js_sys::Reflect::get(el, &"getAnimations".into()).expect("getAnimations");
        let anims: js_sys::Array = get.unchecked_into::<js_sys::Function>().call0(el).expect("call").unchecked_into();
        anims
            .iter()
            .filter(|a| {
                js_sys::Reflect::get(a, &"id".into()).ok().and_then(|v| v.as_string()).as_deref()
                    == Some("nv-presence")
            })
            .count()
    };
    assert_eq!(count_presence(&ssr_el), 0, "SSR-hydrated node must not replay .entering(...) animation");

    // Next commit runs post-hydration: client-mounted additions animate normally.
    let mut c2 = ChangeSet::default();
    let client_node = {
        let mut tx = store.tx();
        let n = tx.create();
        tx.set_children(NodeId::ROOT, &[ssr_node, n]);
        tx.edit::<Layout>(n).width(Length::points(60.0)).height(Length::points(30.0));
        tx.edit::<Visual>(n).opacity(1.0);
        write_starting_pose(&mut tx, n, enter_preset.as_pose());
        update_presence_motion(&mut tx, n, |p| p.enter = Some(enter_preset.spec));
        tx.commit_into(&mut c2);
        n
    };
    client.commit(&store, &c2).expect("client add");
    let client_el = container.query_selector(&format!("[data-nv-id=\"{}\"]", client_node.raw())).unwrap().unwrap();
    assert_eq!(count_presence(&client_el), 1, "client-mounted node after hydration must animate entry");
    container.remove();
}

#[wasm_bindgen_test]
async fn nested_ancestor_fades_multiply_cleanly_and_declarative_fade_in_releases_hold() {
    use nativeview_backend_web::WebBackend;
    use nativeview_engine::StoreBackend;
    use nativeview_motion::{Motion, TransitionProperty, TransitionSpec, Transitions};
    use nativeview_store::{ChangeSet, Length, NodeId, NodeStore, Rgba};
    use nativeview_tables::filter::{Filter, FilterList, FilterListRes};
    use nativeview_tables::tables::{Layout, Visual};

    let win = web_sys::window().expect("window");
    let doc = win.document().expect("doc");
    let container = doc.create_element("div").expect("div");
    doc.body().expect("body").append_child(&container).expect("append");

    let mut backend = WebBackend::mount_into(container.clone());
    backend.register_table_system(MotionWebSystem::new());
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let blur = FilterListRes(FilterList::from_slice(&[Filter::Blur(12.0)]));
    let trans = Transitions::new(vec![TransitionSpec::new(TransitionProperty::Opacity, 50).easing(EasingCurve::Linear)]);

    let (outer, inner, glass) = {
        let mut tx = store.tx();
        let o = tx.create();
        let i = tx.create();
        let g = tx.create();
        tx.set_children(NodeId::ROOT, &[o]);
        tx.set_children(o, &[i]);
        tx.set_children(i, &[g]);
        tx.edit::<Layout>(o).width(Length::points(120.0)).height(Length::points(80.0));
        tx.edit::<Visual>(o).opacity(0.5).background(Rgba::new(20, 30, 40, 200));
        tx.edit::<Motion>(o).transitions(Some(&trans));
        tx.edit::<Visual>(i).opacity(0.5);
        tx.edit::<Visual>(g).backdrop_filter(Some(&blur)).opacity(1.0);
        tx.commit_into(&mut changes);
        (o, i, g)
    };
    backend.commit(&store, &changes).expect("commit nested fades");

    let outer_el = container.query_selector(&format!("[data-nv-id=\"{}\"]", outer.raw())).unwrap().unwrap();
    let inner_el = container.query_selector(&format!("[data-nv-id=\"{}\"]", inner.raw())).unwrap().unwrap();
    let glass_el = container.query_selector(&format!("[data-nv-id=\"{}\"]", glass.raw())).unwrap().unwrap();
    sleep_ms(100).await;

    let op = |el: &web_sys::Element| -> f32 {
        win.get_computed_style(el).unwrap().unwrap().get_property_value("opacity").unwrap().trim().parse().unwrap()
    };
    // Both outer and inner stay at opacity: 1 so backdrop-filter survives, while glass gets 0.5 * 0.5 = 0.25!
    assert!((op(&outer_el) - 1.0).abs() < 0.02, "outer stays at 1.0: {}", op(&outer_el));
    assert!((op(&inner_el) - 1.0).abs() < 0.02, "inner stays at 1.0: {}", op(&inner_el));
    assert!((op(&glass_el) - 0.25).abs() < 0.03, "nested 0.5 * 0.5 must yield 0.25, got {}", op(&glass_el));

    // Fade outer to 0.0 -> product becomes 0.0 * 0.5 = 0.0 (not overwritten to 0.5!).
    let mut c2 = ChangeSet::default();
    {
        let mut tx = store.tx();
        tx.edit::<Visual>(outer).opacity(0.0);
        tx.commit_into(&mut c2);
    }
    backend.commit(&store, &c2).expect("outer to 0");
    sleep_ms(100).await;
    assert!(op(&glass_el) < 0.03, "nested 0.0 * 0.5 must yield 0.0, got {}", op(&glass_el));

    // Fade both back to 1.0: fade-in uses `fill: backwards` and cleans up `ancestor_hold` onfinish!
    let mut c3 = ChangeSet::default();
    {
        let mut tx = store.tx();
        tx.edit::<Visual>(outer).opacity(1.0);
        tx.edit::<Visual>(inner).opacity(1.0);
        tx.commit_into(&mut c3);
    }
    backend.commit(&store, &c3).expect("fade back to 1");
    sleep_ms(130).await;
    assert!((op(&glass_el) - 1.0).abs() < 0.02);
    let get = js_sys::Reflect::get(&outer_el, &"getAnimations".into()).unwrap();
    let anims: js_sys::Array = get.unchecked_into::<js_sys::Function>().call0(&outer_el).unwrap().unchecked_into();
    assert_eq!(anims.length(), 0, "fade-in back to 1.0 must release ancestor_hold after onfinish");
    container.remove();
}

#[wasm_bindgen_test]
async fn pop_layout_scrolled_icb_and_multi_island_isolation() {
    use nativeview_backend_web::WebBackend;
    use nativeview_engine::StoreBackend;
    use nativeview_motion::{update_presence_motion, ExitToken, TransitionProperty};
    use nativeview_store::{ChangeSet, Length, NodeId, NodeStore};
    use nativeview_tables::tables::Layout;

    // 1. Scrolled ICB (static parent inside scrolled iframe): pinning must NOT subtract window.scrollY.
    let doc = web_sys::window().unwrap().document().unwrap();
    let iframe = doc.create_element("iframe").unwrap();
    iframe.set_attribute("style", "position:fixed;left:0;top:0;width:400px;height:300px;border:0").unwrap();
    doc.body().unwrap().append_child(&iframe).unwrap();
    let idoc: web_sys::Document = js_sys::Reflect::get(&iframe, &"contentDocument".into()).unwrap().unchecked_into();
    let iwin: web_sys::Window = js_sys::Reflect::get(&iframe, &"contentWindow".into()).unwrap().unchecked_into();
    let mount = idoc.create_element("div").unwrap();
    mount.set_attribute("style", "padding-top:320px;height:1200px").unwrap();
    idoc.body().unwrap().append_child(&mount).unwrap();

    let mut backend = WebBackend::mount_into(mount.clone());
    backend.register_table_system(MotionWebSystem::new());
    let mut store = NodeStore::new();
    let mut c1 = ChangeSet::default();
    let item = {
        let mut tx = store.tx();
        let n = tx.create();
        tx.set_children(NodeId::ROOT, &[n]);
        tx.edit::<Layout>(n).width(Length::points(100.0)).height(Length::points(40.0));
        tx.commit_into(&mut c1);
        n
    };
    backend.commit(&store, &c1).unwrap();
    iwin.scroll_to_with_x_and_y(0.0, 200.0);
    let el = mount.query_selector(&format!("[data-nv-id=\"{}\"]", item.raw())).unwrap().unwrap();
    let before_top = el.get_bounding_client_rect().top();

    let mut c2 = ChangeSet::default();
    {
        let mut tx = store.tx();
        let exit = TransitionSpec::new(TransitionProperty::Opacity, 120).easing(EasingCurve::Linear);
        update_presence_motion(&mut tx, item, |p| {
            p.pop_pinned = true;
            p.exit = Some((MotionPose::new().opacity(0.0), exit));
            p.exiting = ExitToken::from_raw(71);
        });
        tx.commit_into(&mut c2);
    }
    backend.commit(&store, &c2).unwrap();
    let after_top = el.get_bounding_client_rect().top();
    assert!(
        (after_top - before_top).abs() < 1.5,
        "scrolled ICB PopLayout must keep exact viewport top (before={before_top}, after={after_top})"
    );
    iframe.remove();

    // 2. Multi-island WebPresence isolation: resetting island A must not cancel island B's pin!
    let c_a = doc.create_element("div").unwrap();
    let c_b = doc.create_element("div").unwrap();
    c_a.set_attribute("style", "position:relative;width:200px;height:100px").unwrap();
    c_b.set_attribute("style", "position:relative;width:200px;height:100px").unwrap();
    doc.body().unwrap().append_child(&c_a).unwrap();
    doc.body().unwrap().append_child(&c_b).unwrap();

    let mut b_a = WebBackend::mount_into(c_a.clone());
    let mut b_b = WebBackend::mount_into(c_b.clone());
    b_a.register_table_system(MotionWebSystem::new());
    b_b.register_table_system(MotionWebSystem::new());
    let mut s_a = NodeStore::new();
    let mut s_b = NodeStore::new();
    let make = |s: &mut NodeStore, tok: u64| {
        let mut c = ChangeSet::default();
        let n = {
            let mut tx = s.tx();
            let n = tx.create();
            tx.set_children(NodeId::ROOT, &[n]);
            tx.edit::<Layout>(n).width(Length::points(80.0)).height(Length::points(30.0));
            let exit = TransitionSpec::new(TransitionProperty::Opacity, 300).easing(EasingCurve::Linear);
            update_presence_motion(&mut tx, n, |p| {
                p.pop_pinned = true;
                p.exit = Some((MotionPose::new().opacity(0.0), exit));
                p.exiting = ExitToken::from_raw(tok);
            });
            tx.commit_into(&mut c);
            n
        };
        (n, c)
    };
    let (n_a, ca) = make(&mut s_a, 81);
    let (n_b, cb) = make(&mut s_b, 82);
    assert_eq!(n_a, n_b, "both islands share the exact same NodeId");
    b_a.commit(&s_a, &ca).unwrap();
    b_b.commit(&s_b, &cb).unwrap();
    let el_b = c_b.query_selector(&format!("[data-nv-id=\"{}\"]", n_b.raw())).unwrap().unwrap();
    b_a.reset();
    let pos_b = web_sys::window().unwrap().get_computed_style(&el_b).unwrap().unwrap().get_property_value("position").unwrap();
    assert_eq!(pos_b.trim(), "absolute", "resetting island A must not unpin island B's identical NodeId");
    b_b.reset();
    c_a.remove();
    c_b.remove();
}

#[wasm_bindgen_test]
async fn declarative_fade_in_survives_unrelated_commit_and_nested_scrims_multiply() {
    use nativeview_backend_web::WebBackend;
    use nativeview_engine::StoreBackend;
    use nativeview_motion::{
        update_presence_motion, ExitToken, Motion, TransitionProperty, TransitionSpec, Transitions,
    };
    use nativeview_store::{ChangeSet, Length, NodeId, NodeStore, Rgba};
    use nativeview_tables::filter::{Filter, FilterList, FilterListRes};
    use nativeview_tables::tables::{Layout, Visual};
    use nativeview_tables::transform::Transform2D;

    let win = web_sys::window().expect("window");
    let doc = win.document().expect("doc");
    let container = doc.create_element("div").expect("div");
    doc.body().expect("body").append_child(&container).expect("append");

    let mut backend = WebBackend::mount_into(container.clone());
    backend.register_table_system(MotionWebSystem::new());
    let mut store = NodeStore::new();
    let blur = FilterListRes(FilterList::from_slice(&[Filter::Blur(10.0)]));
    let trans = Transitions::new(vec![
        TransitionSpec::new(TransitionProperty::Opacity, 240).easing(EasingCurve::Linear),
    ]);

    let mut c1 = ChangeSet::default();
    let (outer, inner, glass, sibling) = {
        let mut tx = store.tx();
        let o = tx.create();
        let i = tx.create();
        let g = tx.create();
        let s = tx.create();
        tx.set_children(NodeId::ROOT, &[o, s]);
        tx.set_children(o, &[i]);
        tx.set_children(i, &[g]);
        tx.edit::<Layout>(o).width(Length::points(120.0)).height(Length::points(80.0));
        tx.edit::<Layout>(s).width(Length::points(40.0)).height(Length::points(40.0));
        tx.edit::<Visual>(o).opacity(0.5);
        tx.edit::<Motion>(o).transitions(Some(&trans));
        // Solid scrim on `inner` (alpha 200/255 ≈ 0.784) + `Visual::opacity(0.5)`.
        tx.edit::<Visual>(i).opacity(0.5).background(Rgba::new(0, 0, 0, 200));
        tx.edit::<Visual>(g).backdrop_filter(Some(&blur)).opacity(1.0);
        tx.commit_into(&mut c1);
        (o, i, g, s)
    };
    backend.commit(&store, &c1).expect("c1");
    let outer_el = container.query_selector(&format!("[data-nv-id=\"{}\"]", outer.raw())).expect("q").expect("o");
    let inner_el = container.query_selector(&format!("[data-nv-id=\"{}\"]", inner.raw())).expect("q").expect("i");
    let glass_el = container.query_selector(&format!("[data-nv-id=\"{}\"]", glass.raw())).expect("q").expect("g");
    sleep_ms(300).await;

    let op = |el: &web_sys::Element| -> f32 {
        win.get_computed_style(el)
            .expect("cs")
            .expect("decl")
            .get_property_value("opacity")
            .expect("op")
            .trim()
            .parse()
            .expect("f32")
    };
    // P2 #1: nested scrim alpha on `inner` must multiply `0.5 * 0.5 * (200/255) ≈ 0.196` (not 0.39).
    let bg = win
        .get_computed_style(&inner_el)
        .expect("cs")
        .expect("decl")
        .get_property_value("background-color")
        .expect("bg");
    let alpha: f32 = bg
        .rsplit(',')
        .next()
        .and_then(|s| s.trim().trim_end_matches(')').parse().ok())
        .expect("rgba alpha");
    assert!((alpha - 0.196).abs() < 0.04, "nested scrim alpha must multiply (expected ~0.196, got {alpha} in {bg})");

    // P1 #4: attach a non-opacity Transform exit on `inner` while `outer` fades to 0 -> 1;
    // `outer` must NOT leave a leaked passive seed for `inner` after `outer` & `inner` settle to 1!
    let mut c2 = ChangeSet::default();
    {
        let mut tx = store.tx();
        let tf_exit = TransitionSpec::new(TransitionProperty::Transform, 300).easing(EasingCurve::Linear);
        update_presence_motion(&mut tx, inner, |p| {
            p.exit = Some((MotionPose::new().transform(Transform2D::translate(0.0, 16.0)), tf_exit));
            p.exiting = ExitToken::from_raw(901);
        });
        tx.edit::<Visual>(outer).opacity(0.0);
        tx.commit_into(&mut c2);
    }
    backend.commit(&store, &c2).expect("c2");
    sleep_ms(300).await;
    assert!(op(&glass_el) < 0.03);

    // P1 #1: fade `outer` and `inner` back to 1.0 (240ms fade-in on `outer`), then commit an
    // unrelated sibling update at 50ms -> fade-in MUST remain in flight (not abort & snap to 1.0)!
    let mut c3 = ChangeSet::default();
    {
        let mut tx = store.tx();
        tx.edit::<Visual>(outer).opacity(1.0);
        tx.edit::<Visual>(inner).opacity(1.0);
        tx.commit_into(&mut c3);
    }
    backend.commit(&store, &c3).expect("c3");
    sleep_ms(50).await;
    let mut c4 = ChangeSet::default();
    {
        let mut tx = store.tx();
        tx.edit::<Layout>(sibling).width(Length::points(72.0));
        tx.commit_into(&mut c4);
    }
    backend.commit(&store, &c4).expect("unrelated sibling commit");
    let mid_op = op(&glass_el);
    assert!(
        mid_op > 0.02 && mid_op < 0.85,
        "in-flight 0->1 declarative fade-in must survive unrelated commit (got mid_op={mid_op})"
    );

    sleep_ms(280).await;
    assert!((op(&glass_el) - 1.0).abs() < 0.02, "no passive seed leak after settle (got {})", op(&glass_el));
    let get = js_sys::Reflect::get(&outer_el, &"getAnimations".into()).expect("getAnimations");
    let anims: js_sys::Array = get.unchecked_into::<js_sys::Function>().call0(&outer_el).expect("call").unchecked_into();
    assert_eq!(anims.length(), 0, "sentinel & wrapper_holds cleaned up after fade-in finishes");
    backend.reset();
    container.remove();
}

#[wasm_bindgen_test]
async fn multi_track_infinite_motion_value_preserves_intro_over_backdrop_surface() {
    use nativeview_backend_web::WebBackend;
    use nativeview_engine::StoreBackend;
    use nativeview_motion::value::{with_repeat, with_sequence, with_timing, MotionChannel, Repeat};
    use nativeview_motion::MotionValues;
    use nativeview_motion_web::waapi_value::install_motion_value_driver;
    use nativeview_store::{ChangeSet, Length, NodeId, NodeStore};
    use nativeview_tables::filter::{Filter, FilterList, FilterListRes};
    use nativeview_tables::tables::{Layout, Visual};

    let win = web_sys::window().expect("window");
    let doc = win.document().expect("doc");
    let container = doc.create_element("div").expect("div");
    doc.body().expect("body").append_child(&container).expect("append");

    let mut backend = WebBackend::mount_into(container.clone());
    backend.register_table_system(MotionWebSystem::new());
    let values = MotionValues::new();
    install_motion_value_driver(values, Some(container.clone()));

    let mut store = NodeStore::new();
    let blur = FilterListRes(FilterList::from_slice(&[Filter::Blur(10.0)]));
    let mut c1 = ChangeSet::default();
    let (outer, glass) = {
        let mut tx = store.tx();
        let o = tx.create();
        let g = tx.create();
        tx.set_children(NodeId::ROOT, &[o]);
        tx.set_children(o, &[g]);
        tx.edit::<Layout>(o).width(Length::points(100.0)).height(Length::points(60.0));
        tx.edit::<Visual>(g).backdrop_filter(Some(&blur)).opacity(1.0);
        tx.commit_into(&mut c1);
        (o, g)
    };
    let op_val = values.create(1.0);
    values.bind(outer, MotionChannel::Opacity, op_val);
    backend.commit(&store, &c1).expect("c1");

    // Intro fades 1.0 -> 0.2 over 220ms, THEN infinite pulse runs 0.2 <-> 0.9 starting at delay 220ms.
    // If intro were dropped or loop used `fill: "both"`, glass would jump to 0.2 immediately!
    op_val.animate(with_sequence([
        with_timing(0.2, 220, EasingCurve::Linear),
        with_repeat(with_timing(0.9, 200, EasingCurve::Linear), Repeat::Infinite, true),
    ]));
    let outer_el = container.query_selector(&format!("[data-nv-id=\"{}\"]", outer.raw())).expect("q").expect("o");
    let glass_el = container.query_selector(&format!("[data-nv-id=\"{}\"]", glass.raw())).expect("q").expect("g");
    sleep_ms(70).await;

    let read_op = |el: &web_sys::Element| -> f32 {
        win.get_computed_style(el)
            .expect("cs")
            .expect("decl")
            .get_property_value("opacity")
            .expect("op")
            .trim()
            .parse()
            .expect("f32")
    };
    assert!((read_op(&outer_el) - 1.0).abs() < 0.02, "ancestor stays at opacity: 1 for live backdrop-filter");
    let intro_op = read_op(&glass_el);
    assert!(
        intro_op > 0.35 && intro_op < 0.95,
        "multi-track infinite MotionValue must play intro (expected ~0.75 at 70ms, got {intro_op})"
    );
    values.close();
    backend.reset();
    container.remove();
}
