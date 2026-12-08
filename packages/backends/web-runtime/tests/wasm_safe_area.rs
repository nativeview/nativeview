//! Live headless-Chrome `wasm32` integration tests for `SafeAreaInsetGuard`:
//! - installs before `run_boot_pump` so Frame 1 renders with live browser safe-area insets
//!   (no Frame-1 `ZERO` -> Frame-2 reflow, and `frame_id == FrameId(1)`)
//! - propagates inset updates on `orientationchange` and `resize`
//! - removes the hidden DOM probe element cleanly on drop (`remove_active_shell`)
//!
//! Run in headless Google Chrome via:
//! `CARGO_TARGET_WASM32_UNKNOWN_UNKNOWN_RUNNER="node scripts/wasm-browser-test-runner.mjs" cargo test -p nativeview-backend-web-runtime --target wasm32-unknown-unknown --test wasm_safe_area`

#![cfg(target_arch = "wasm32")]

use std::cell::Cell;
use std::rc::Rc;

use nativeview_abi::{FrameId, SurfaceId};
use nativeview_app::ReactiveRuntimeApp;
use nativeview_backend_web_runtime::{
    remove_active_shell, start_surface_app_with_mode, MountMode, SurfaceRuntimeHooks,
    WebAppSession,
};
use nativeview_style::TypedStyle;
use nativeview_tables::tables::register_core_tables;
use nativeview_view::{use_safe_area_insets, SafeArea, Text};
use wasm_bindgen_test::{wasm_bindgen_test, wasm_bindgen_test_configure};

wasm_bindgen_test_configure!(run_in_browser);

fn setup_dom_fixture(mount_id: &str, style_id: &str, css: &str) -> (web_sys::Window, web_sys::Element, web_sys::Element) {
    register_core_tables();
    let window = web_sys::window().expect("window");
    let doc = window.document().expect("document");
    let body = doc.body().expect("body");
    for id in [mount_id, style_id] {
        if let Some(el) = doc.get_element_by_id(id) {
            el.remove();
        }
    }
    let style = doc.create_element("style").expect("create style");
    style.set_id(style_id);
    style.set_text_content(Some(css));
    body.append_child(&style).expect("append style");

    let root = doc.create_element("div").expect("create root");
    root.set_id(mount_id);
    body.append_child(&root).expect("append root");
    (window, root, style)
}

fn probe_css(top: f32, right: f32, bottom: f32, left: f32) -> String {
    format!(
        "[data-nv-safe-area-probe=\"1\"] {{\
            padding-top: {top}px !important;\
            padding-right: {right}px !important;\
            padding-bottom: {bottom}px !important;\
            padding-left: {left}px !important;\
        }}"
    )
}

#[wasm_bindgen_test]
fn safe_area_guard_seeds_frame_1_propagates_updates_and_cleans_up_on_drop() {
    let mount_id = "nv-wasm-safe-area-root";
    let style_id = "nv-wasm-safe-area-style";
    let (window, root, style) =
        setup_dom_fixture(mount_id, style_id, &probe_css(59.0, 12.0, 34.0, 8.0));
    let doc = window.document().expect("document");

    let boot_checked = Rc::new(Cell::new(false));
    let boot_checked_hook = Rc::clone(&boot_checked);
    let root_for_hook = root.clone();

    let sid = SurfaceId::from_raw_or_null(9101);
    let hooks = SurfaceRuntimeHooks {
        on_boot_ready: Some(Box::new(move |session, win, _hydrate| {
            // Frame 1 MUST already reflect probed insets without an extra pre-boot frame.
            assert_eq!(
                session.frame_id(),
                FrameId(1),
                "SafeAreaInsetGuard pre-boot seeding must not trigger an extra frame before Frame 1"
            );
            let readout = root_for_hook
                .query_selector("[data-testid=\"sa-readout\"]")
                .expect("query readout")
                .expect("readout mounted on Frame 1");
            assert_eq!(
                readout.text_content().as_deref(),
                Some("59:12:34:8"),
                "Frame 1 must render with live probed SafeAreaInsets, not ZERO"
            );
            let sa_el = root_for_hook
                .query_selector("[data-testid=\"sa-box\"]")
                .expect("query sa-box")
                .expect("SafeArea mounted on Frame 1");
            let sa_computed = win
                .get_computed_style(&sa_el)
                .expect("computed style")
                .expect("style decl");
            assert_eq!(
                sa_computed.get_property_value("padding-top").as_deref(),
                Ok("71px"),
                "SafeArea Frame 1 top padding must combine safe 59px + caller 12px"
            );
            assert_eq!(
                sa_computed.get_property_value("padding-bottom").as_deref(),
                Ok("46px"),
                "SafeArea Frame 1 bottom padding must combine safe 34px + caller 12px"
            );
            boot_checked_hook.set(true);
            Ok(())
        })),
        ..SurfaceRuntimeHooks::default()
    };

    let _ctrl = start_surface_app_with_mode(
        "safe-area-test",
        sid,
        mount_id,
        None,
        false,
        MountMode::Embedded {
            snapshot_key: None,
            reset: true,
        },
        move |surface_id, backend, vp| {
            WebAppSession::new_reactive(
                surface_id,
                ReactiveRuntimeApp::from_view(surface_id, || {
                    (
                        Text(|| {
                            let s = use_safe_area_insets();
                            format!("{}:{}:{}:{}", s.top, s.right, s.bottom, s.left)
                        })
                        .test_id("sa-readout"),
                        SafeArea::new()
                            .test_id("sa-box")
                            .nv_style(TypedStyle::new().padding(12.0))
                            .child(Text("content")),
                    )
                }),
                |_| {},
                backend,
                vp,
            )
        },
        hooks,
    )
    .expect("start_surface_app_with_mode");

    assert!(boot_checked.get(), "on_boot_ready hook must execute");

    let probe = doc
        .query_selector("[data-nv-safe-area-probe=\"1\"]")
        .expect("query probe")
        .expect("SafeAreaInsetGuard probe element must be mounted");
    assert_eq!(probe.get_attribute("aria-hidden").as_deref(), Some("true"));

    // Simulate landscape rotation via `orientationchange`.
    style.set_text_content(Some(&probe_css(0.0, 59.0, 21.0, 59.0)));
    let orient_ev = web_sys::Event::new("orientationchange").expect("orientationchange event");
    let win = web_sys::window().expect("window");
    win.dispatch_event(&orient_ev)
        .expect("dispatch orientationchange");
    let readout = root
        .query_selector("[data-testid=\"sa-readout\"]")
        .expect("query readout")
        .expect("readout");
    assert_eq!(readout.text_content().as_deref(), Some("0:59:21:59"));

    // Simulate portrait inset change via `resize`.
    style.set_text_content(Some(&probe_css(47.0, 0.0, 34.0, 0.0)));
    let resize_ev = web_sys::Event::new("resize").expect("resize event");
    win.dispatch_event(&resize_ev).expect("dispatch resize");
    assert_eq!(readout.text_content().as_deref(), Some("47:0:34:0"));

    // Simulate collapsing back to desktop/zero insets via `resize`.
    style.set_text_content(Some(&probe_css(0.0, 0.0, 0.0, 0.0)));
    let resize_zero = web_sys::Event::new("resize").expect("resize event");
    win.dispatch_event(&resize_zero).expect("dispatch resize");
    assert_eq!(readout.text_content().as_deref(), Some("0:0:0:0"));

    // Dropping the active shell must remove the probe element and detach listeners cleanly.
    remove_active_shell(sid);
    assert!(
        doc.query_selector("[data-nv-safe-area-probe=\"1\"]")
            .expect("query probe after drop")
            .is_none(),
        "SafeAreaInsetGuard must remove its DOM probe element on drop"
    );

    // Subsequent resize event after teardown must be a harmless no-op.
    style.set_text_content(Some(&probe_css(59.0, 0.0, 34.0, 0.0)));
    let resize_after = web_sys::Event::new("resize").expect("resize event");
    win.dispatch_event(&resize_after)
        .expect("dispatch resize after teardown");

    style.remove();
    root.remove();
}

#[wasm_bindgen_test]
fn safe_area_guard_hydrates_ssr_zero_cleanly_to_live_probed_insets() {
    use nativeview_backend_web::WebBackend;
    use nativeview_engine::Viewport;

    let mount_id = "nv-wasm-safe-area-hydrate-root";
    let style_id = "nv-wasm-safe-area-hydrate-style";
    let ssr_style_id = "nv-wasm-safe-area-ssr-css";
    let (window, root, style) =
        setup_dom_fixture(mount_id, style_id, &probe_css(59.0, 12.0, 34.0, 8.0));
    let doc = window.document().expect("document");
    if let Some(old) = doc.get_element_by_id(ssr_style_id) {
        old.remove();
    }

    let make_view = || {
        (
            Text(|| {
                let s = use_safe_area_insets();
                format!("{}:{}:{}:{}", s.top, s.right, s.bottom, s.left)
            })
            .test_id("hy-readout"),
            SafeArea::new()
                .test_id("hy-box")
                .nv_style(TypedStyle::new().padding(12.0))
                .child(Text("hydrated-content")),
        )
    };

    // 1. Produce SSR HTML + CSS under `SafeAreaInsets::ZERO` (server has no notch info).
    let ssr_sid = SurfaceId::from_raw_or_null(9102);
    let mut ssr_session = WebAppSession::new_reactive(
        ssr_sid,
        ReactiveRuntimeApp::from_view(ssr_sid, make_view),
        |_| {},
        WebBackend::new(),
        Viewport { width: 390.0, height: 844.0, scale_factor: 1.0 },
    );
    let _ = ssr_session.render_initial().expect("ssr frame");
    let ssr = ssr_session.render_ssr();
    assert!(ssr.html.contains("0:0:0:0"), "SSR HTML should start with ZERO insets: {}", ssr.html);

    // Mount SSR `<style data-nv-ssr>` + HTML into the live DOM container.
    let ssr_style = doc.create_element("style").expect("ssr style");
    ssr_style.set_id(ssr_style_id);
    ssr_style.set_attribute("data-nv-ssr", "").expect("attr");
    ssr_style
        .set_attribute("data-nv-hashes", &ssr.rule_hashes.join(","))
        .expect("hashes");
    ssr_style.set_text_content(Some(&ssr.style_css));
    doc.body().expect("body").append_child(&ssr_style).expect("append ssr style");
    root.set_inner_html(&ssr.html);

    let ssr_box_el = root
        .query_selector("[data-testid=\"hy-box\"]")
        .expect("query ssr box")
        .expect("ssr box element");

    // 2. Hydrate with `hydrate = true` while the live browser probe reports (59, 12, 34, 8).
    let sid = SurfaceId::from_raw_or_null(9103);
    let ctrl = start_surface_app_with_mode(
        "safe-area-hydrate-test",
        sid,
        mount_id,
        None,
        true,
        MountMode::Embedded {
            snapshot_key: None,
            reset: true,
        },
        move |surface_id, backend, vp| {
            WebAppSession::new_reactive(
                surface_id,
                ReactiveRuntimeApp::from_view(surface_id, make_view),
                |_| {},
                backend,
                vp,
            )
        },
        SurfaceRuntimeHooks::default(),
    )
    .expect("hydrate start_surface_app_with_mode");

    assert!(ctrl.is_hydrated(), "surface must report hydrated == true");
    assert_eq!(
        ctrl.hydration_mismatch_count(),
        0,
        "SSR ZERO -> live probed insets must not produce hydration mismatches: {}",
        ctrl.hydration_mismatch_details()
    );
    assert_eq!(ctrl.hydration_replaced_count(), 0, "must adopt SSR nodes without replacing");
    assert!(ctrl.hydration_adopted_count() > 0, "must adopt SSR DOM nodes");
    assert_eq!(ctrl.session().borrow().frame_id(), FrameId(1));

    // Adopted element identity is preserved AND Frame 1 patched both readout and computed padding.
    let live_box_el = root
        .query_selector("[data-testid=\"hy-box\"]")
        .expect("query live box")
        .expect("live box");
    assert!(
        live_box_el.is_same_node(Some(&ssr_box_el)),
        "hydration must adopt the existing SSR SafeArea DOM element"
    );
    let readout = root
        .query_selector("[data-testid=\"hy-readout\"]")
        .expect("query readout")
        .expect("readout");
    assert_eq!(readout.text_content().as_deref(), Some("59:12:34:8"));

    let computed = window
        .get_computed_style(&live_box_el)
        .expect("computed")
        .expect("decl");
    assert_eq!(computed.get_property_value("padding-top").as_deref(), Ok("71px"));
    assert_eq!(computed.get_property_value("padding-right").as_deref(), Ok("24px"));
    assert_eq!(computed.get_property_value("padding-bottom").as_deref(), Ok("46px"));
    assert_eq!(computed.get_property_value("padding-left").as_deref(), Ok("20px"));

    ctrl.unmount();
    ssr_style.remove();
    style.remove();
    root.remove();
}

#[wasm_bindgen_test]
fn safe_area_guard_reprobes_on_resume_and_handles_inherited_rtl_asymmetric_notch() {
    use nativeview_view::Node;

    let mount_id = "nv-wasm-safe-area-resume-root";
    let style_id = "nv-wasm-safe-area-resume-style";
    let (window, root, style) =
        setup_dom_fixture(mount_id, style_id, &probe_css(0.0, 0.0, 0.0, 59.0));

    let sid = SurfaceId::from_raw_or_null(9104);
    let ctrl = start_surface_app_with_mode(
        "safe-area-resume-rtl-test",
        sid,
        mount_id,
        None,
        false,
        MountMode::Embedded {
            snapshot_key: None,
            reset: true,
        },
        move |surface_id, backend, vp| {
            WebAppSession::new_reactive(
                surface_id,
                ReactiveRuntimeApp::from_view(surface_id, || {
                    Node::new().style(TypedStyle::new().rtl()).children((
                        Text(|| {
                            let s = use_safe_area_insets();
                            format!("{}:{}:{}:{}", s.top, s.right, s.bottom, s.left)
                        })
                        .test_id("res-readout"),
                        SafeArea::new()
                            .test_id("rtl-inh-box")
                            .nv_style(TypedStyle::new().padding_inline_start(16.0))
                            .child(Text("rtl-notch")),
                    ))
                }),
                |_| {},
                backend,
                vp,
            )
        },
        SurfaceRuntimeHooks::default(),
    )
    .expect("start_surface_app_with_mode");

    let readout = root
        .query_selector("[data-testid=\"res-readout\"]")
        .expect("query readout")
        .expect("readout");
    let rtl_box = root
        .query_selector("[data-testid=\"rtl-inh-box\"]")
        .expect("query rtl-inh-box")
        .expect("rtl-inh-box");

    // Inherited RTL + padding_inline_start(16) + left notch (59, 0):
    // physical left = 59px (notch), physical right = 16px (inline-start in RTL).
    assert_eq!(readout.text_content().as_deref(), Some("0:0:0:59"));
    let comp_l = window.get_computed_style(&rtl_box).expect("cs").expect("decl");
    assert_eq!(comp_l.get_property_value("padding-left").as_deref(), Ok("59px"));
    assert_eq!(comp_l.get_property_value("padding-right").as_deref(), Ok("16px"));

    // Suspend surface, then rotate to right notch (0, 44) while suspended:
    // resize/orientation events must be ignored while suspended.
    ctrl.set_suspended(true);
    style.set_text_content(Some(&probe_css(0.0, 44.0, 0.0, 0.0)));
    let orient_ev = web_sys::Event::new("orientationchange").expect("orientationchange");
    window.dispatch_event(&orient_ev).expect("dispatch while suspended");
    assert_eq!(
        readout.text_content().as_deref(),
        Some("0:0:0:59"),
        "suspended surface must not apply orientation updates until resumed"
    );

    // Resume surface: SafeAreaInsetGuard must re-probe immediately without waiting for another event.
    ctrl.set_suspended(false);
    assert_eq!(
        readout.text_content().as_deref(),
        Some("0:44:0:0"),
        "resuming a suspended surface must immediately re-probe safe-area insets"
    );
    // Inherited RTL + padding_inline_start(16) + right notch (0, 44):
    // physical left = 0px, physical right = 16 + 44 = 60px.
    let comp_r = window.get_computed_style(&rtl_box).expect("cs").expect("decl");
    assert_eq!(comp_r.get_property_value("padding-left").as_deref(), Ok("0px"));
    assert_eq!(comp_r.get_property_value("padding-right").as_deref(), Ok("60px"));

    ctrl.unmount();
    style.remove();
    root.remove();
}

async fn yield_microtask() {
    use std::cell::RefCell;
    use std::task::{Poll, Waker};
    use wasm_bindgen::closure::Closure;
    use wasm_bindgen::JsValue;

    let done = Rc::new(Cell::new(false));
    let waker_slot: Rc<RefCell<Option<Waker>>> = Rc::new(RefCell::new(None));
    let done_cb = Rc::clone(&done);
    let waker_cb = Rc::clone(&waker_slot);
    let cb = Closure::<dyn FnMut(JsValue)>::new(move |_: JsValue| {
        done_cb.set(true);
        if let Some(w) = waker_cb.borrow_mut().take() {
            w.wake();
        }
    });
    let _ = js_sys::Promise::resolve(&JsValue::UNDEFINED).then(&cb);
    std::future::poll_fn(|cx| {
        if done.get() {
            Poll::Ready(())
        } else {
            *waker_slot.borrow_mut() = Some(cx.waker().clone());
            Poll::Pending
        }
    })
    .await;
    drop(cb);
}

#[wasm_bindgen_test]
async fn safe_area_guard_defers_updates_under_borrow_contention_and_flushes_on_microtask() {
    let mount_id = "nv-wasm-safe-area-borrow-root";
    let style_id = "nv-wasm-safe-area-borrow-style";
    let (window, root, style) =
        setup_dom_fixture(mount_id, style_id, &probe_css(59.0, 0.0, 34.0, 0.0));

    let sid = SurfaceId::from_raw_or_null(9105);
    let ctrl = start_surface_app_with_mode(
        "safe-area-borrow-contention-test",
        sid,
        mount_id,
        None,
        false,
        MountMode::Embedded {
            snapshot_key: None,
            reset: true,
        },
        move |surface_id, backend, vp| {
            WebAppSession::new_reactive(
                surface_id,
                ReactiveRuntimeApp::from_view(surface_id, || {
                    (
                        Text(|| {
                            let s = use_safe_area_insets();
                            format!("{}:{}:{}:{}", s.top, s.right, s.bottom, s.left)
                        })
                        .test_id("bc-readout"),
                        SafeArea::new()
                            .test_id("bc-box")
                            .nv_style(TypedStyle::new().padding(10.0))
                            .child(Text("borrow-contention")),
                    )
                }),
                |_| {},
                backend,
                vp,
            )
        },
        SurfaceRuntimeHooks::default(),
    )
    .expect("start_surface_app_with_mode");

    let readout = root
        .query_selector("[data-testid=\"bc-readout\"]")
        .expect("query readout")
        .expect("readout");
    let box_el = root
        .query_selector("[data-testid=\"bc-box\"]")
        .expect("query box")
        .expect("box");
    assert_eq!(readout.text_content().as_deref(), Some("59:0:34:0"));

    // 1. Hold an active mutable borrow on `session` while `orientationchange` fires.
    {
        let _held = ctrl.session().borrow_mut();
        style.set_text_content(Some(&probe_css(0.0, 59.0, 21.0, 59.0)));
        let orient_ev = web_sys::Event::new("orientationchange").expect("orientationchange");
        window
            .dispatch_event(&orient_ev)
            .expect("dispatch orientationchange under borrow");
        assert_eq!(
            readout.text_content().as_deref(),
            Some("59:0:34:0"),
            "update must be deferred while session is borrowed"
        );
    }

    // Flush scheduled microtask pump once borrow is released.
    yield_microtask().await;
    yield_microtask().await;
    assert_eq!(
        readout.text_content().as_deref(),
        Some("0:59:21:59"),
        "deferred orientationchange update must flush on next microtask"
    );
    let comp_orient = window.get_computed_style(&box_el).expect("cs").expect("decl");
    assert_eq!(comp_orient.get_property_value("padding-left").as_deref(), Ok("69px"));
    assert_eq!(comp_orient.get_property_value("padding-right").as_deref(), Ok("69px"));

    // 2. Hold an active mutable borrow on `session` while `resize` fires.
    {
        let _held = ctrl.session().borrow_mut();
        style.set_text_content(Some(&probe_css(47.0, 12.0, 34.0, 8.0)));
        let resize_ev = web_sys::Event::new("resize").expect("resize");
        window
            .dispatch_event(&resize_ev)
            .expect("dispatch resize under borrow");
        assert_eq!(readout.text_content().as_deref(), Some("0:59:21:59"));
    }

    yield_microtask().await;
    yield_microtask().await;
    assert_eq!(
        readout.text_content().as_deref(),
        Some("47:12:34:8"),
        "deferred resize update must flush on next microtask"
    );
    let comp_resize = window.get_computed_style(&box_el).expect("cs").expect("decl");
    assert_eq!(comp_resize.get_property_value("padding-top").as_deref(), Ok("57px"));
    assert_eq!(comp_resize.get_property_value("padding-left").as_deref(), Ok("18px"));

    // 3. Teardown while a deferred reprobe is queued must complete without panicking.
    {
        let _held = ctrl.session().borrow_mut();
        style.set_text_content(Some(&probe_css(10.0, 0.0, 10.0, 0.0)));
        let resize_ev = web_sys::Event::new("resize").expect("resize");
        window.dispatch_event(&resize_ev).expect("dispatch before unmount");
    }
    ctrl.unmount();
    yield_microtask().await;
    yield_microtask().await;

    style.remove();
    root.remove();
}

#[wasm_bindgen_test]
fn directional_padding_percent_calc_and_patch_nv_rtl_compute_in_live_chrome() {
    use nativeview_backend_web::css::patch::write_row_patch_view_decls;
    use nativeview_backend_web::{write_store_node_css, NV_BASE_RESET_CSS};
    use nativeview_store::{ChangeSet, FlatResource, Length, NodeId, NodeStore, RowPatch, RowPatchView};
    use nativeview_tables::tables::{Direction, Layout};

    register_core_tables();
    let window = web_sys::window().expect("window");
    let doc = window.document().expect("document");
    let body = doc.body().expect("body");

    let mut store = NodeStore::new();
    let (phys_pct, inh_pct) = {
        let mut tx = store.tx();
        let a = tx.create();
        tx.edit::<Layout>(a)
            .padding_left(Length::percent(10.0))
            .padding_phys_left(59.0);
        let b = tx.create();
        tx.edit::<Layout>(b)
            .padding_left(Length::percent(10.0))
            .padding_right(Length::points(4.0))
            .padding_inline_logical(true)
            .padding_phys_left(59.0);
        tx.set_children(NodeId::ROOT, &[a, b]);
        tx.commit_into(&mut ChangeSet::default());
        (a, b)
    };

    let (mut css_a, mut css_b) = (String::new(), String::new());
    write_store_node_css(&store, phys_pct, false, &mut css_a);
    write_store_node_css(&store, inh_pct, false, &mut css_b);

    let mut words = Vec::new();
    RowPatch::new().set(Layout::DIRECTION, Direction::Rtl).write_words(&mut words);
    let mut patch_rtl = String::new();
    write_row_patch_view_decls(RowPatchView::from_words(&words).expect("patch"), None, &mut patch_rtl);

    let style = doc.create_element("style").expect("style");
    style.set_text_content(Some(&format!(
        "{NV_BASE_RESET_CSS}\
         @layer nv-s {{ .t-a{{{css_a}}} .t-b{{{css_b}}} }}\
         @layer nv-m {{ .t-rtl{{{patch_rtl}}} }}"
    )));
    body.append_child(&style).expect("append style");

    let host = doc.create_element("div").expect("host");
    host.set_attribute("style", "width:200px;").expect("width");
    let el_a = doc.create_element("div").expect("a");
    el_a.set_class_name("nv t-a");
    let el_b = doc.create_element("div").expect("b");
    el_b.set_class_name("nv t-b");
    host.append_child(&el_a).expect("append a");
    host.append_child(&el_b).expect("append b");
    body.append_child(&host).expect("append host");

    // 10% of 200px = 20px; 20px + 59px = 79px.
    let ca = window.get_computed_style(&el_a).expect("cs").expect("decl");
    assert_eq!(ca.get_property_value("padding-left").as_deref(), Ok("79px"));

    // Inherited LTR: left = 10%(20) + 59 = 79px, right = 4px.
    let cb_ltr = window.get_computed_style(&el_b).expect("cs").expect("decl");
    assert_eq!(cb_ltr.get_property_value("padding-left").as_deref(), Ok("79px"));
    assert_eq!(cb_ltr.get_property_value("padding-right").as_deref(), Ok("4px"));

    // CSS-only patch (`direction:rtl;--nv-rtl:1;`) without HTML `dir` attr flips calc to RTL:
    // left = 4px + 59px = 63px, right = 10%(20px) = 20px.
    el_b.set_class_name("nv t-b t-rtl");
    let cb_rtl = window.get_computed_style(&el_b).expect("cs").expect("decl");
    assert_eq!(cb_rtl.get_property_value("padding-left").as_deref(), Ok("63px"));
    assert_eq!(cb_rtl.get_property_value("padding-right").as_deref(), Ok("20px"));

    host.remove();
    style.remove();
}
