//! Real headless-Chrome `wasm32` integration tests for `WebBackend`:
//! - Lazy grouped `IntersectionObserver` (`LayoutEvent::Visibility`, `threshold`, `root_margin`,
//!   `once` persistence across later commits, element retagging, option reconfiguration, zero
//!   `ResizeObserver` spin-up for visibility-only nodes, and `Drop` teardown without explicit
//!   `detach_dom()`);
//! - Lazy root-delegated `paste` listener (`InteractionEvent::Paste`, `text/plain`, raw &
//!   sanitized `text/html`, zero-extra-copy pasted image bytes via `DataTransfer`, synchronous
//!   `EventCx::prevent_default()` -> `ev.default_prevented()`, and unmount cancellation during
//!   in-flight file read).

#![cfg(target_arch = "wasm32")]

use std::cell::RefCell;
use std::rc::Rc;

use nativeview_abi::{
    EventBatchBuf, EventSet, InteractionEvent, LayoutEvent, NodeId, VisibilityChange,
    VisibilityOptions,
};
use nativeview_backend_web::events::AppAnswer;
use nativeview_backend_web::WebBackend;
use nativeview_engine::{write_visibility_options, StoreBackend};
use nativeview_store::{ChangeSet, Length, NodeStore};
use nativeview_tables::tables::{
    register_core_tables, Accessibility, AriaRole, Interaction, Layout, Overflow, Scroll,
    ScrollAxes, Visibility, Visual,
};
use wasm_bindgen::closure::Closure;
use wasm_bindgen::{JsCast, JsValue};
use wasm_bindgen_futures::JsFuture;
use wasm_bindgen_test::{wasm_bindgen_test, wasm_bindgen_test_configure};

wasm_bindgen_test_configure!(run_in_browser);

fn make_mount_container(id: &str) -> web_sys::Element {
    register_core_tables();
    let doc = web_sys::window().expect("window").document().expect("document");
    if let Some(existing) = doc.get_element_by_id(id) {
        existing.remove();
    }
    let root = doc.create_element("div").expect("create div");
    root.set_id(id);
    doc.body().expect("body").append_child(&root).expect("append root");
    root
}

async fn next_animation_frame() {
    let promise = js_sys::Promise::new(&mut |resolve, _| {
        let win = web_sys::window().expect("window");
        let cb = Closure::once_into_js(move || {
            let _ = resolve.call0(&JsValue::NULL);
        });
        let _ = win.request_animation_frame(cb.unchecked_ref());
    });
    let _ = JsFuture::from(promise).await;
}

/// Polls `cond` once per animation frame up to `max_frames`, returning `true` as soon as satisfied.
async fn wait_until(max_frames: usize, mut cond: impl FnMut() -> bool) -> bool {
    for _ in 0..max_frames {
        if cond() {
            return true;
        }
        next_animation_frame().await;
    }
    cond()
}

fn drain_visibility(backend: &mut WebBackend, out: &mut Vec<(NodeId, VisibilityChange)>) {
    let mut batch = EventBatchBuf::new();
    backend.drain_events(&mut batch);
    for e in batch.as_validated().iter() {
        if let Some(vc) = e.visibility_change() {
            out.push((e.node(), vc));
        }
    }
}

#[wasm_bindgen_test]
async fn web_visibility_enter_exit_once_retag_reconfigure_and_drop() {
    // Subclass window.IntersectionObserver preserving prototype/instanceof for dyn_into, and
    // restore the original global on cleanup.
    let _ = js_sys::Function::new_no_args(
        "if (!window.__nvOrigIO) { window.__nvOrigIO = window.IntersectionObserver; } \
         window.__nvIoActive = 0; window.__nvIoDisconnects = 0; \
         const Orig = window.__nvOrigIO; \
         window.IntersectionObserver = class extends Orig { \
           constructor(cb, opts) { super(cb, opts); this.__nvClosed = false; window.__nvIoActive++; } \
           disconnect() { if (!this.__nvClosed) { this.__nvClosed = true; window.__nvIoActive--; window.__nvIoDisconnects++; } return super.disconnect(); } \
         };"
    ).call0(&JsValue::NULL);

    let container = make_mount_container("nv-wasm-vis-test");
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let mut backend = WebBackend::mount_into(container.clone());

    let (scroller, card, once_card) = {
        let mut tx = store.tx();
        let sc = tx.create();
        let spacer = tx.create();
        let card = tx.create();
        let once_card = tx.create();
        tx.edit::<Layout>(sc)
            .width(Length::points(300.0))
            .height(Length::points(200.0));
        tx.edit::<Visual>(sc).overflow_y(Overflow::Scroll);
        tx.edit::<Scroll>(sc).axes(ScrollAxes::Vertical);
        tx.edit::<Layout>(spacer)
            .width(Length::points(300.0))
            .height(Length::points(400.0))
            .flex_shrink(0.0);
        tx.edit::<Layout>(card)
            .width(Length::points(300.0))
            .height(Length::points(100.0))
            .flex_shrink(0.0)
            .listeners(EventSet::one(LayoutEvent::Visibility));
        write_visibility_options(&mut tx, card, VisibilityOptions::new().threshold(0.5));
        tx.edit::<Layout>(once_card)
            .width(Length::points(300.0))
            .height(Length::points(100.0))
            .flex_shrink(0.0)
            .listeners(EventSet::one(LayoutEvent::Visibility));
        write_visibility_options(&mut tx, once_card, VisibilityOptions::new().once(true));
        tx.set_children(sc, &[spacer, card, once_card]);
        tx.set_children(NodeId::ROOT, &[sc]);
        tx.commit_into(&mut changes);
        (sc, card, once_card)
    };

    backend.commit(&store, &changes).expect("commit");
    assert!(
        !backend.has_layout_observer(),
        "Visibility-only nodes must NOT spin up ResizeObserver"
    );

    let mut events = Vec::new();
    assert!(
        wait_until(60, || {
            drain_visibility(&mut backend, &mut events);
            events.iter().any(|(n, vc)| *n == card && !vc.visible && vc.initial)
        })
        .await,
        "expected initial visible=false for off-screen card, got {events:?}"
    );
    assert!(
        !events.iter().any(|(n, _)| *n == once_card),
        "once: true must stay silent while off-screen"
    );

    // Scroll into view -> both card and once_card enter.
    let sc_el = backend.live_elements().get(&scroller).cloned().expect("scroller el");
    sc_el.set_scroll_top(380);
    events.clear();
    assert!(
        wait_until(60, || {
            drain_visibility(&mut backend, &mut events);
            events.iter().any(|(n, vc)| *n == card && vc.visible && vc.ratio >= 0.5)
                && events.iter().any(|(n, vc)| *n == once_card && vc.visible)
        })
        .await,
        "expected both card and once_card enter, got {events:?}"
    );

    // Subsequent layout commit on `once_card` must NOT re-arm or re-fire `once_card`.
    {
        let mut tx = store.tx();
        tx.edit::<Layout>(once_card).height(Length::points(110.0));
        tx.commit_into(&mut changes);
    }
    backend.commit(&store, &changes).expect("post-once commit");
    // Retag `card` (div -> button via AriaRole::Button) and reconfigure threshold to 0.25.
    {
        let mut tx = store.tx();
        tx.edit::<Accessibility>(card).role(Some(AriaRole::Button));
        write_visibility_options(&mut tx, card, VisibilityOptions::new().threshold(0.25));
        tx.commit_into(&mut changes);
    }
    backend.commit(&store, &changes).expect("retag + reconfigure commit");

    events.clear();
    assert!(
        wait_until(60, || {
            drain_visibility(&mut backend, &mut events);
            events.iter().any(|(n, vc)| *n == card && vc.visible)
        })
        .await,
        "retagged + reconfigured card must report visible, got {events:?}"
    );
    assert!(
        !events.iter().any(|(n, _)| *n == once_card),
        "post-once commit must never re-fire once_card"
    );

    // Style visibility:hidden and opacity:0 parity with native LaidOutScene.
    {
        let mut tx = store.tx();
        tx.edit::<Visual>(card).visibility(Visibility::Hidden);
        tx.commit_into(&mut changes);
    }
    backend.commit(&store, &changes).expect("visibility hidden commit");
    events.clear();
    drain_visibility(&mut backend, &mut events);
    assert!(
        events.iter().any(|(n, vc)| *n == card && !vc.visible),
        "visibility:hidden must immediately report visible=false on Web, got {events:?}"
    );

    {
        let mut tx = store.tx();
        tx.edit::<Visual>(card).visibility(Visibility::Visible).opacity(0.0);
        tx.commit_into(&mut changes);
    }
    backend.commit(&store, &changes).expect("opacity 0 commit");
    events.clear();
    drain_visibility(&mut backend, &mut events);
    assert!(events.is_empty(), "opacity:0 keeps card hidden without spurious enter");

    {
        let mut tx = store.tx();
        tx.edit::<Visual>(card).opacity(1.0);
        tx.commit_into(&mut changes);
    }
    backend.commit(&store, &changes).expect("opacity 1 commit");
    events.clear();
    drain_visibility(&mut backend, &mut events);
    assert!(
        events.iter().any(|(n, vc)| *n == card && vc.visible),
        "restoring opacity:1 must report visible=true on Web, got {events:?}"
    );

    // `@media` viewport, dark-mode, and live DOM `:hover` visibility transitions with ZERO store mutations!
    {
        use nativeview_store::RowPatch;
        use nativeview_tables::interaction::InteractionState;
        use nativeview_tables::media::MediaQuery;
        use nativeview_tables::rules::{RulePredicate, StyleRule, StyleRules};
        use nativeview_tables::tables::Responsive;
        use nativeview_tables::StylePatchExt;
        let mut tx = store.tx();
        tx.edit::<Responsive>(card).style_rules(Some(&StyleRules::new(vec![
            StyleRule::new(
                RulePredicate::media(MediaQuery::max_width(500)),
                RowPatch::new().visibility(Visibility::Hidden),
            ),
            StyleRule::new(
                RulePredicate::media(MediaQuery::dark()),
                RowPatch::new().visibility(Visibility::Hidden),
            ),
            StyleRule::new(
                RulePredicate::state(InteractionState::HOVER),
                RowPatch::new().visibility(Visibility::Hidden),
            ),
            StyleRule::new(
                RulePredicate::state(InteractionState::ACTIVE),
                RowPatch::new().visibility(Visibility::Hidden),
            ),
        ])));
        tx.commit_into(&mut changes);
    }
    backend.set_viewport(
        nativeview_abi::SurfaceId::ROOT,
        nativeview_engine::Viewport { width: 900.0, height: 600.0, scale_factor: 1.0 },
    );
    backend.commit(&store, &changes).expect("attach media rules");
    events.clear();
    drain_visibility(&mut backend, &mut events);

    // Shrink viewport across max-width:500px with an EMPTY ChangeSet (zero store mutations).
    backend.set_viewport(
        nativeview_abi::SurfaceId::ROOT,
        nativeview_engine::Viewport { width: 400.0, height: 600.0, scale_factor: 1.0 },
    );
    backend.commit(&store, &ChangeSet::default()).expect("empty commit on viewport resize");
    events.clear();
    drain_visibility(&mut backend, &mut events);
    assert!(
        events.iter().any(|(n, vc)| *n == card && !vc.visible),
        "@media max-width resize on empty commit must emit visible=false, got {events:?}"
    );

    // Restore viewport via direct `refresh_visibility(&store)` (zero store mutations, zero commit).
    backend.set_viewport(
        nativeview_abi::SurfaceId::ROOT,
        nativeview_engine::Viewport { width: 900.0, height: 600.0, scale_factor: 1.0 },
    );
    backend.refresh_visibility(&store);
    events.clear();
    drain_visibility(&mut backend, &mut events);
    assert!(
        events.iter().any(|(n, vc)| *n == card && vc.visible),
        "restoring viewport via refresh_visibility must emit visible=true, got {events:?}"
    );

    // Toggle `dark_mode` in `MediaEnv` with zero store mutations.
    backend.media_env_mut().dark_mode = true;
    backend.refresh_visibility(&store);
    events.clear();
    drain_visibility(&mut backend, &mut events);
    assert!(
        events.iter().any(|(n, vc)| *n == card && !vc.visible),
        "@media dark_mode flip must emit visible=false, got {events:?}"
    );
    backend.media_env_mut().dark_mode = false;
    backend.refresh_visibility(&store);
    events.clear();
    drain_visibility(&mut backend, &mut events);
    assert!(
        events.iter().any(|(n, vc)| *n == card && vc.visible),
        "clearing dark_mode must emit visible=true, got {events:?}"
    );

    // Live delegated DOM pointerover/pointerout + touch-no-hover + window chorded pointerup `:active`
    // exercising the real `on_event` -> `notify_event` callback path (verifying zero RefCell panic).
    let card_el = backend.live_elements().get(&card).cloned().expect("card el");
    let make_ptr = |kind: &str, ptype: &str, button: f64| -> web_sys::Event {
        let init = js_sys::Object::new();
        let _ = js_sys::Reflect::set(&init, &JsValue::from_str("bubbles"), &JsValue::TRUE);
        let _ = js_sys::Reflect::set(&init, &JsValue::from_str("pointerId"), &JsValue::from_f64(1.0));
        let _ = js_sys::Reflect::set(&init, &JsValue::from_str("pointerType"), &JsValue::from_str(ptype));
        let _ = js_sys::Reflect::set(&init, &JsValue::from_str("isPrimary"), &JsValue::TRUE);
        let _ = js_sys::Reflect::set(&init, &JsValue::from_str("button"), &JsValue::from_f64(button));
        let ctor: js_sys::Function = js_sys::Reflect::get(&js_sys::global(), &JsValue::from_str("PointerEvent"))
            .expect("PointerEvent").unchecked_into();
        js_sys::Reflect::construct(&ctor, &js_sys::Array::of2(&JsValue::from_str(kind), init.as_ref()))
            .expect("construct PointerEvent").unchecked_into()
    };
    let notify_hits = Rc::new(std::cell::Cell::new(0u32));
    let nh = Rc::clone(&notify_hits);
    backend.set_on_event(move || nh.set(nh.get() + 1));

    // Touch pointerover MUST NOT set `:hover` (matching CSS `@media (hover: hover)`).
    let _ = card_el.dispatch_event(&make_ptr("pointerover", "touch", -1.0));
    backend.refresh_visibility(&store);
    events.clear();
    drain_visibility(&mut backend, &mut events);
    assert!(events.is_empty(), "touch pointerover must NOT trigger :hover visibility hide, got {events:?}");

    // Primary mouse pointerover sets `:hover` and wakes `on_event`; pointerout restores visible.
    let before_hits = notify_hits.get();
    let _ = card_el.dispatch_event(&make_ptr("pointerover", "mouse", -1.0));
    assert!(notify_hits.get() > before_hits, "visibility-only hover must fire on_event refresh");
    backend.refresh_visibility(&store);
    events.clear();
    drain_visibility(&mut backend, &mut events);
    assert!(events.iter().any(|(n, vc)| *n == card && !vc.visible), "mouse pointerover `:hover` must emit visible=false, got {events:?}");
    let _ = card_el.dispatch_event(&make_ptr("pointerout", "mouse", -1.0));
    backend.refresh_visibility(&store);
    events.clear();
    drain_visibility(&mut backend, &mut events);
    assert!(events.iter().any(|(n, vc)| *n == card && vc.visible), "mouse pointerout unhover must emit visible=true, got {events:?}");

    // Primary pointerdown sets `:active`; window-level chorded pointerup (button=2) clears `:active`.
    let _ = card_el.dispatch_event(&make_ptr("pointerdown", "touch", 0.0));
    backend.refresh_visibility(&store);
    events.clear();
    drain_visibility(&mut backend, &mut events);
    assert!(events.iter().any(|(n, vc)| *n == card && !vc.visible), "primary pointerdown `:active` must emit visible=false, got {events:?}");
    let win = web_sys::window().expect("win");
    let _ = win.dispatch_event(&make_ptr("pointerup", "touch", 2.0));
    backend.refresh_visibility(&store);
    events.clear();
    drain_visibility(&mut backend, &mut events);
    assert!(events.iter().any(|(n, vc)| *n == card && vc.visible), "window-level chorded pointerup must clear `:active`, got {events:?}");

    // Scroller is 200px tall, spacer is 400px, card is 100px at [400, 500] with threshold 0.25.
    // At scrollTop = 220, visible viewport is [220, 420] -> 20px overlap (ratio ~0.20 < 0.25):
    // exits below threshold while preserving non-zero geometric ratio & visible_height!
    sc_el.set_scroll_top(220);
    events.clear();
    assert!(
        wait_until(60, || {
            drain_visibility(&mut backend, &mut events);
            events.iter().any(|(n, vc)| {
                *n == card
                    && !vc.visible
                    && (vc.ratio - 0.20).abs() < 0.08
                    && vc.visible_height >= 15.0
                    && vc.visible_height <= 25.0
            })
        })
        .await,
        "below-threshold exit at scrollTop=220 must preserve ~0.20 ratio and ~20px height, got {events:?}"
    );
    assert!(!events.iter().any(|(n, _)| *n == once_card));

    // Scroll back to top: card stays hidden, once_card never fires again.
    sc_el.set_scroll_top(0);
    events.clear();
    let _ = wait_until(10, || {
        drain_visibility(&mut backend, &mut events);
        false
    })
    .await;
    assert!(!events.iter().any(|(n, _)| *n == once_card));

    // Drop backend directly WITHOUT calling detach_dom() and assert observer disconnect count!
    drop(backend);
    let active = js_sys::Reflect::get(&js_sys::global(), &JsValue::from_str("__nvIoActive"))
        .ok().and_then(|v| v.as_f64()).unwrap_or(-1.0);
    let disconnects = js_sys::Reflect::get(&js_sys::global(), &JsValue::from_str("__nvIoDisconnects"))
        .ok().and_then(|v| v.as_f64()).unwrap_or(0.0);
    let _ = js_sys::Function::new_no_args(
        "if (window.__nvOrigIO) { window.IntersectionObserver = window.__nvOrigIO; delete window.__nvOrigIO; }"
    ).call0(&JsValue::NULL);
    assert_eq!(active, 0.0, "Drop must disconnect every active IntersectionObserver");
    assert!(disconnects >= 1.0, "expected real disconnect() invocation, got {disconnects}");
    container.remove();

    // First-commit autofocus `:focus` visibility: drained directly after commit without calling
    // `refresh_visibility()` manually.
    let af_container = make_mount_container("nv-wasm-autofocus-vis");
    let mut af_store = NodeStore::new();
    let mut af_changes = ChangeSet::default();
    let mut af_backend = WebBackend::mount_into(af_container.clone());
    let af_node = {
        use nativeview_store::RowPatch;
        use nativeview_tables::interaction::InteractionState;
        use nativeview_tables::rules::{RulePredicate, StyleRule, StyleRules};
        use nativeview_tables::tables::Responsive;
        use nativeview_tables::StylePatchExt;
        let mut tx = af_store.tx();
        let n = tx.create();
        tx.edit::<Layout>(n)
            .width(Length::points(120.0))
            .height(Length::points(40.0))
            .listeners(EventSet::one(LayoutEvent::Visibility));
        tx.edit::<Interaction>(n).focusable(true).autofocus(true);
        tx.edit::<Responsive>(n).style_rules(Some(&StyleRules::new(vec![StyleRule::new(
            RulePredicate::state(InteractionState::FOCUS),
            RowPatch::new().visibility(Visibility::Hidden),
        )])));
        tx.set_children(NodeId::ROOT, &[n]);
        tx.commit_into(&mut af_changes);
        n
    };
    af_backend.commit(&af_store, &af_changes).expect("autofocus commit");
    let mut af_events = Vec::new();
    assert!(
        wait_until(60, || {
            drain_visibility(&mut af_backend, &mut af_events);
            af_events.iter().any(|(n, vc)| *n == af_node && !vc.visible)
        })
        .await,
        "first-commit autofocus `:focus` rule must emit visible=false without manual refresh, got {af_events:?}"
    );
    drop(af_backend);
    af_container.remove();
}

#[wasm_bindgen_test]
async fn web_paste_sync_cancel_image_bytes_and_unmount_guard() {
    let container = make_mount_container("nv-wasm-paste-test");
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let backend = WebBackend::mount_into(container.clone());
    let backend_rc = Rc::new(RefCell::new(backend));

    let target = {
        let mut tx = store.tx();
        let n = tx.create();
        tx.edit::<Layout>(n)
            .width(Length::points(200.0))
            .height(Length::points(40.0));
        tx.edit::<Interaction>(n).listeners(EventSet::one(InteractionEvent::Paste));
        tx.set_children(NodeId::ROOT, &[n]);
        tx.commit_into(&mut changes);
        n
    };
    backend_rc.borrow_mut().commit(&store, &changes).expect("commit");

    let seen = Rc::new(RefCell::new(Vec::<(Option<String>, Option<String>, Vec<u8>)>::new()));
    let should_prevent = Rc::new(std::cell::Cell::new(true));
    {
        let weak_b = Rc::downgrade(&backend_rc);
        let s = Rc::clone(&seen);
        let sp = Rc::clone(&should_prevent);
        backend_rc.borrow_mut().set_on_event(move || {
            let Some(b) = weak_b.upgrade() else {
                return;
            };
            let mut batch = EventBatchBuf::new();
            let mut guard = b.borrow_mut();
            guard.drain_events(&mut batch);
            let mut prevent = false;
            for ev in batch.as_validated().iter() {
                if let Some(p) = ev.paste_payload() {
                    let img_bytes = p.images().next().map_or_else(Vec::new, |f| f.bytes.to_vec());
                    s.borrow_mut().push((
                        p.text().map(str::to_owned),
                        p.html_sanitized().map(|h| h.into_owned()),
                        img_bytes,
                    ));
                    prevent = sp.get();
                }
            }
            guard.report_answer(AppAnswer { default_prevented: prevent, ..AppAnswer::default() });
        });
    }

    let target_el = backend_rc
        .borrow()
        .live_elements()
        .get(&target)
        .cloned()
        .expect("target el");

    // 1. Synchronous text + HTML paste with `prevent_default()`.
    let dt = web_sys::DataTransfer::new().expect("DataTransfer");
    let _ = dt.set_data("text/plain", "hello web");
    let _ = dt.set_data("text/html", "<p><b>hi</b><script>xss()</script></p>");
    let ev = make_paste_event(&dt);
    let _ = target_el.dispatch_event(&ev);
    assert!(ev.default_prevented(), "synchronous paste prevent_default() must cancel DOM event");

    // 2. Binary image file paste via DataTransfer.items.add(File) (zero-extra-copy arena write).
    let dt2 = web_sys::DataTransfer::new().expect("DataTransfer 2");
    let png = js_sys::Uint8Array::from(&[0x89u8, b'P', b'N', b'G', 9, 8][..]);
    let file = make_js_file(&png, "shot.png", "image/png");
    let _ = dt2.items().add_with_file(&file);
    let ev2 = make_paste_event(&dt2);
    let _ = target_el.dispatch_event(&ev2);
    assert!(ev2.default_prevented(), "file-bearing paste must synchronously cancel browser default");
    assert!(
        wait_until(60, || seen.borrow().len() >= 2).await,
        "expected async image paste delivery, got {:?}",
        seen.borrow()
    );

    // 3. Mixed text + file paste on a focused editable child: when NOT prevented, replaces active
    //    selection once and dispatches a bubbling "input" event for controlled-value sync; readOnly
    //    inputs must reject insertion cleanly with 0 "input" events.
    let doc = web_sys::window().expect("win").document().expect("doc");
    let input_el: web_sys::HtmlInputElement = doc.create_element("input").expect("input").unchecked_into();
    input_el.set_value("AX");
    target_el.append_child(&input_el).expect("append input");
    let bubbled_inputs = Rc::new(std::cell::Cell::new(0u32));
    let bi = Rc::clone(&bubbled_inputs);
    let input_cb = wasm_bindgen::closure::Closure::<dyn Fn(web_sys::Event)>::new(move |_ev: web_sys::Event| {
        bi.set(bi.get() + 1);
    });
    target_el.add_event_listener_with_callback("input", input_cb.as_ref().unchecked_ref()).expect("listen input");
    let _ = input_el.focus();
    let _ = input_el.set_selection_range(0, 1);
    should_prevent.set(false);
    let dt_mixed = web_sys::DataTransfer::new().expect("DT mixed");
    let _ = dt_mixed.set_data("text/plain", "BC");
    let _ = dt_mixed.items().add_with_file(&make_js_file(&png, "mix.png", "image/png"));
    let ev_mixed = make_paste_event(&dt_mixed);
    let _ = input_el.dispatch_event(&ev_mixed);
    assert!(
        wait_until(60, || seen.borrow().len() >= 3).await,
        "expected mixed paste delivery"
    );
    assert_eq!(input_el.value(), "BCX", "unprevented mixed paste must replace selection [0,1) once");
    assert_eq!(bubbled_inputs.get(), 1, "permitted mixed paste must dispatch exactly 1 bubbling input event");

    // ReadOnly guard: no value mutation and 0 input events.
    input_el.set_read_only(true);
    let _ = input_el.set_selection_range(0, 3);
    let dt_ro = web_sys::DataTransfer::new().expect("DT ro");
    let _ = dt_ro.set_data("text/plain", "NOPE");
    let _ = dt_ro.items().add_with_file(&make_js_file(&png, "ro.png", "image/png"));
    let ev_ro = make_paste_event(&dt_ro);
    let _ = input_el.dispatch_event(&ev_ro);
    assert!(
        wait_until(60, || seen.borrow().len() >= 4).await,
        "expected readOnly paste delivery"
    );
    assert_eq!(input_el.value(), "BCX", "readOnly input must reject default text insertion");
    assert_eq!(bubbled_inputs.get(), 1, "readOnly input must not dispatch input event");
    let _ = target_el.remove_event_listener_with_callback("input", input_cb.as_ref().unchecked_ref());

    // 4. Unmounting target while deferred File.arrayBuffer() read is deterministically pending.
    let settle_deferred = js_sys::Function::new_no_args(
        "let res; \
         window.__nvDeferredP = new Promise(r => { res = r; }); \
         window.__nvResolveDeferred = (buf) => res(buf); \
         return window.__nvDeferredP;"
    );
    let _ = settle_deferred.call0(&JsValue::NULL);
    let file3 = make_js_file(&png, "late.png", "image/png");
    let defer_fn = js_sys::Function::new_no_args("return window.__nvDeferredP;");
    let _ = js_sys::Reflect::set(file3.as_ref(), &JsValue::from_str("arrayBuffer"), defer_fn.as_ref());
    let dt3 = web_sys::DataTransfer::new().expect("DataTransfer 3");
    let _ = dt3.items().add_with_file(&file3);
    let ev3 = make_paste_event(&dt3);
    let _ = target_el.dispatch_event(&ev3);
    {
        let mut tx = store.tx();
        tx.remove(target);
        tx.set_children(NodeId::ROOT, &[]);
        tx.commit_into(&mut changes);
    }
    backend_rc.borrow_mut().commit(&store, &changes).expect("unmount commit");
    let resolve_fn: js_sys::Function =
        js_sys::Reflect::get(&js_sys::global(), &JsValue::from_str("__nvResolveDeferred"))
            .expect("resolve fn")
            .unchecked_into();
    let _ = resolve_fn.call1(&JsValue::NULL, &png.buffer());
    let settled = js_sys::Promise::resolve(&JsValue::NULL);
    let _ = JsFuture::from(settled).await;
    let _ = JsFuture::from(js_sys::Promise::resolve(&JsValue::NULL)).await;

    let rows = seen.borrow();
    assert_eq!(rows.len(), 4, "unmounted target must drop in-flight paste, got {rows:?}");
    assert_eq!(rows[0].0.as_deref(), Some("hello web"));
    assert_eq!(rows[0].1.as_deref(), Some("<p><b>hi</b></p>"));
    assert_eq!(rows[1].2, vec![0x89u8, b'P', b'N', b'G', 9, 8]);
    assert_eq!(rows[2].0.as_deref(), Some("BC"));
    assert_eq!(rows[3].0.as_deref(), Some("NOPE"));

    backend_rc.borrow_mut().detach_dom();
    container.remove();
}

fn make_js_file(bytes: &js_sys::Uint8Array, name: &str, mime: &str) -> web_sys::File {
    let parts = js_sys::Array::of1(bytes.as_ref());
    let bag = js_sys::Object::new();
    let _ = js_sys::Reflect::set(&bag, &JsValue::from_str("type"), &JsValue::from_str(mime));
    let file_ctor = js_sys::Reflect::get(&js_sys::global(), &JsValue::from_str("File"))
        .expect("File ctor")
        .dyn_into::<js_sys::Function>()
        .expect("File fn");
    let file_args = js_sys::Array::of3(parts.as_ref(), &JsValue::from_str(name), bag.as_ref());
    js_sys::Reflect::construct(&file_ctor, &file_args)
        .expect("construct File")
        .dyn_into()
        .expect("File")
}

fn make_paste_event(dt: &web_sys::DataTransfer) -> web_sys::Event {
    let init = js_sys::Object::new();
    let _ = js_sys::Reflect::set(&init, &JsValue::from_str("bubbles"), &JsValue::TRUE);
    let _ = js_sys::Reflect::set(&init, &JsValue::from_str("cancelable"), &JsValue::TRUE);
    let _ = js_sys::Reflect::set(&init, &JsValue::from_str("clipboardData"), dt.as_ref());
    let ctor = js_sys::Reflect::get(&js_sys::global(), &JsValue::from_str("ClipboardEvent"))
        .expect("ClipboardEvent")
        .dyn_into::<js_sys::Function>()
        .expect("ctor");
    let args = js_sys::Array::of2(&JsValue::from_str("paste"), init.as_ref());
    js_sys::Reflect::construct(&ctor, &args)
        .expect("construct ClipboardEvent")
        .dyn_into::<web_sys::Event>()
        .expect("Event")
}
