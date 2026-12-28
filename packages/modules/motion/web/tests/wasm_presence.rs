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
