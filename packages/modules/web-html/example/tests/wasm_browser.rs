//! Live headless-Chrome tests verifying `nativeview-web-html-web` semantic tags, reactive
//! `<dialog>`/`<details>` `open`, `data-*` attributes, `RawHtml` updates, `StreamBoundary`
//! markers, and native `<form>` `HtmlFormEvent::Submit` delegation.

#![cfg(all(target_arch = "wasm32", feature = "web"))]

use nativeview_web_html_showcase::web::start_web_html_showcase;
use wasm_bindgen::JsCast;
use wasm_bindgen_test::{wasm_bindgen_test, wasm_bindgen_test_configure};
use web_sys::{HtmlDetailsElement, HtmlDialogElement, HtmlElement, HtmlFormElement};

wasm_bindgen_test_configure!(run_in_browser);

#[wasm_bindgen_test]
fn web_html_live_dom_semantics_form_submit_raw_html_and_streaming() {
    let window = web_sys::window().expect("window");
    let doc = window.document().expect("document");
    let body = doc.body().expect("body");
    let mount = doc.create_element("div").expect("create mount div");
    mount.set_id("web-html-browser-test");
    body.append_child(&mount).expect("append mount div");

    let handle = start_web_html_showcase("web-html-browser-test").expect("mount web-html showcase");
    handle.flush();

    let by_tid = |tid: &str| {
        doc.query_selector(&format!("[data-testid='{tid}']"))
            .expect("querySelector")
            .unwrap_or_else(|| panic!("missing [data-testid='{tid}']"))
    };

    // 1. Semantic HTML5 tags and table/stream attributes realized directly in live DOM.
    assert_eq!(by_tid("semantic-nav").tag_name(), "NAV");
    assert_eq!(by_tid("semantic-summary").tag_name(), "SUMMARY");
    assert_eq!(by_tid("th-capability").tag_name(), "TH");
    assert_eq!(by_tid("th-capability").get_attribute("scope").as_deref(), Some("col"));
    assert_eq!(by_tid("td-summary-span").get_attribute("colspan").as_deref(), Some("2"));
    assert_eq!(by_tid("stream-boundary").get_attribute("data-nv-suspense").as_deref(), Some("details"));
    assert_eq!(by_tid("stream-slot-feed").get_attribute("data-nv-stream-slot").as_deref(), Some("feed"));

    let table = by_tid("semantic-table");
    assert_eq!(table.tag_name(), "TABLE");
    assert_eq!(table.get_attribute("data-tier").as_deref(), Some("starter"));
    assert_eq!(table.get_attribute("data-module").as_deref(), Some("web-html"));

    // 2. Reactive <dialog> open toggle + <details> open toggle.
    let dialog: HtmlDialogElement = by_tid("semantic-dialog").dyn_into().expect("HtmlDialogElement");
    let details: HtmlDetailsElement = by_tid("semantic-details").dyn_into().expect("HtmlDetailsElement");
    assert!(!dialog.open());
    assert!(details.open());

    by_tid("btn-toggle-dialog").dyn_into::<HtmlElement>().unwrap().click();
    by_tid("btn-toggle-details").dyn_into::<HtmlElement>().unwrap().click();
    handle.flush();
    assert!(dialog.open(), "clicking Toggle Dialog must open native <dialog>");
    assert!(!details.open(), "clicking Toggle Details must close native <details>");

    // 3. Reactive data-* attribute update via HtmlDataAttrs.
    by_tid("btn-cycle-tier").dyn_into::<HtmlElement>().unwrap().click();
    handle.flush();
    assert_eq!(table.get_attribute("data-tier").as_deref(), Some("pro"));

    // 4. Trusted RawHtml <article> switches innerHTML cleanly.
    let article = by_tid("raw-html-article");
    assert_eq!(article.tag_name(), "ARTICLE");
    assert!(article.inner_html().contains("Trusted Fragment A:"));
    by_tid("btn-switch-html").dyn_into::<HtmlElement>().unwrap().click();
    handle.flush();
    assert!(article.inner_html().contains("Trusted Fragment B:"));

    // 5. Native <form> submit delegation fires HtmlFormEvent::Submit without navigating.
    let form: HtmlFormElement = by_tid("semantic-form").dyn_into().expect("HtmlFormElement");
    assert_eq!(form.get_attribute("method").as_deref(), Some("post"));
    assert_eq!(form.get_attribute("action").as_deref(), Some("/api/subscribe"));
    let submit_btn: HtmlElement = by_tid("btn-form-submit").dyn_into().expect("HtmlElement");
    assert_eq!(submit_btn.tag_name(), "BUTTON");
    assert_eq!(submit_btn.get_attribute("type").as_deref(), Some("submit"));

    form.request_submit_with_submitter(Some(&submit_btn)).expect("requestSubmit");
    handle.flush();

    let telemetry = by_tid("telemetry-counts").text_content().unwrap_or_default();
    assert!(
        telemetry.contains("Dialog: OPEN")
            && telemetry.contains("Details: CLOSED")
            && telemetry.contains("Tier: pro")
            && telemetry.contains("Fragment: B")
            && telemetry.contains("Submits: 1"),
        "unexpected telemetry after live interactions: {telemetry}"
    );

    drop(handle);
    let _ = body.remove_child(&mount);
}

#[wasm_bindgen::prelude::wasm_bindgen(inline_js = "
export function nv_test_pointer_down_center(el) {
  const r = el.getBoundingClientRect();
  const x = r.left + Math.max(1, r.width / 2);
  const y = r.top + Math.max(1, r.height / 2);
  el.dispatchEvent(new PointerEvent('pointerdown', {
    bubbles: true, cancelable: true, composed: true, clientX: x, clientY: y,
    button: 0, buttons: 1, isPrimary: true, pointerType: 'mouse',
  }));
}
export function nv_test_pointer_down(el, x, y) {
  el.dispatchEvent(new PointerEvent('pointerdown', {
    bubbles: true, cancelable: true, composed: true, clientX: x, clientY: y,
    button: 0, buttons: 1, isPrimary: true, pointerType: 'mouse',
  }));
}
export function nv_test_hide_close_watcher() {
  const desc = Object.getOwnPropertyDescriptor(window, 'CloseWatcher');
  window.__nvSavedCloseWatcher = desc || null;
  try { delete window.CloseWatcher; } catch (_) {}
  if ('CloseWatcher' in window) {
    Object.defineProperty(window, 'CloseWatcher', { value: undefined, configurable: true, writable: true });
  }
}
export function nv_test_restore_close_watcher() {
  const desc = window.__nvSavedCloseWatcher;
  delete window.__nvSavedCloseWatcher;
  if (desc) {
    Object.defineProperty(window, 'CloseWatcher', desc);
  }
}
export function nv_test_history_guard_token() {
  const s = window.history.state;
  return (s && typeof s === 'object' && typeof s.__nvCloseGuard === 'number') ? (s.__nvCloseGuard >>> 0) : 0;
}
export function nv_test_simulate_android_back() {
  window.history.replaceState({ __nvBefore: true }, '');
  window.dispatchEvent(new PopStateEvent('popstate', { state: window.history.state }));
}
export function nv_test_location_href() {
  return window.location.href;
}
export function nv_test_set_user_agent(ua) {
  if (!('__nvSavedUaDesc' in window)) {
    window.__nvSavedUaDesc = Object.getOwnPropertyDescriptor(Navigator.prototype, 'userAgent') || null;
  }
  Object.defineProperty(window.navigator, 'userAgent', { value: ua, configurable: true });
}
export function nv_test_restore_user_agent() {
  try { delete window.navigator.userAgent; } catch (_) {}
  delete window.__nvSavedUaDesc;
}
export function nv_test_seed_history_state() {
  window.history.replaceState({ appRoute: '/inbox' }, '');
}
export function nv_test_history_app_route() {
  const s = window.history.state;
  return (s && typeof s === 'object' && typeof s.appRoute === 'string') ? s.appRoute : '';
}
let documentReads;
export function nv_test_count_document_reads() {
  let reads = 0;
  const has = Element.prototype.hasAttribute;
  const state = Object.getOwnPropertyDescriptor(History.prototype, 'state');
  Element.prototype.hasAttribute = function (name) {
    if (this === document.documentElement) reads++;
    return has.call(this, name);
  };
  Object.defineProperty(window.history, 'state', { configurable: true, get() { reads++; return state.get.call(window.history); } });
  documentReads = () => {
    Element.prototype.hasAttribute = has;
    delete window.history.state;
    return reads;
  };
}
export function nv_test_document_reads() {
  return documentReads();
}
export function nv_test_count(root, selector) {
  return root.querySelectorAll(selector).length;
}
")]
extern "C" {
    fn nv_test_pointer_down_center(el: &web_sys::Element);
    fn nv_test_pointer_down(el: &web_sys::Element, x: f64, y: f64);
    fn nv_test_hide_close_watcher();
    fn nv_test_restore_close_watcher();
    fn nv_test_history_guard_token() -> u32;
    fn nv_test_simulate_android_back();
    fn nv_test_location_href() -> String;
    fn nv_test_set_user_agent(ua: &str);
    fn nv_test_restore_user_agent();
    fn nv_test_seed_history_state();
    fn nv_test_history_app_route() -> String;
    /// Counts how often the document element and the state of the history are read, until [`nv_test_document_reads`].
    fn nv_test_count_document_reads();
    fn nv_test_document_reads() -> u32;
    fn nv_test_count(root: &web_sys::Element, selector: &str) -> u32;
}

struct CloseWatcherRestoreGuard;

impl Drop for CloseWatcherRestoreGuard {
    fn drop(&mut self) {
        nv_test_restore_user_agent();
        nv_test_restore_close_watcher();
        nativeview_backend_web::reset_web_caps_cache();
    }
}

#[wasm_bindgen_test]
fn web_html_plain_overlay_top_layer_light_dismiss_and_close_watcher_fallback() {
    use nativeview_abi::SurfaceId;
    use nativeview_app::ReactiveRuntimeApp;
    use nativeview_backend_web::WebBackend;
    use nativeview_backend_web_runtime::WebAppSession;
    use nativeview_engine::Viewport;
    use nativeview_reactive::LocalSignal;
    use nativeview_tables::tables::{Overlay, OverlayFlags, OverlayLayer};
    use nativeview_view::{AnyModifier, ModifierList, Node, Prop, Text, table_effect};
    use nativeview_web_html_web::{emulated_light_dismiss_count, register_web_html_systems};

    let window = web_sys::window().expect("window");
    let doc = window.document().expect("document");
    let body = doc.body().expect("body");

    // Part 1: Plain `Overlay` row gets top-layer promotion (`popover="manual"`) + light dismiss.
    let host1 = doc.create_element("div").expect("host1");
    body.append_child(&host1).expect("append host1");
    let close_hits = std::rc::Rc::new(std::cell::Cell::new(0u32));
    let is_open_flag = std::rc::Rc::new(std::cell::Cell::new(true));
    let close_hits_cb = std::rc::Rc::clone(&close_hits);
    let is_open_cb = std::rc::Rc::clone(&is_open_flag);
    let make_plain_app = move || -> Node {
        let open_sig = LocalSignal::new(true);
        let close_hits_inner = std::rc::Rc::clone(&close_hits_cb);
        let is_open_inner = std::rc::Rc::clone(&is_open_cb);
        let mut mods = ModifierList::new();
        let open_prop = Prop::Derived(Box::new(move || open_sig.get()));
        mods.push(AnyModifier::new(table_effect(open_prop, |tx, node, &is_open| {
            let mut flags = OverlayFlags::CLOSE_ON_ESCAPE | OverlayFlags::LIGHT_DISMISS;
            if is_open {
                flags |= OverlayFlags::OPEN;
            }
            tx.edit::<Overlay>(node)
                .layer(OverlayLayer::Popover)
                .anchor_id("plain-anchor")
                .options(flags);
        })));
        Node::new()
            .child(Node::new().test_id("outside-spot").child(Text("Outside")))
            .child(
                Node::new()
                    .debug_id("plain-anchor")
                    .test_id("plain-anchor-btn")
                    .child(Text("Anchor")),
            )
            .child(
                Node::new()
                    .test_id("plain-overlay")
                    .with(mods)
                    .on_custom("close", move |_| {
                        close_hits_inner.set(close_hits_inner.get() + 1);
                        is_open_inner.set(false);
                        open_sig.set(false);
                    })
                    .child(Text("Plain overlay content")),
            )
    };
    let mut session1 = WebAppSession::new_reactive(
        SurfaceId::ROOT,
        ReactiveRuntimeApp::from_view(SurfaceId::ROOT, make_plain_app),
        register_web_html_systems,
        WebBackend::mount_into(host1.clone()),
        Viewport { width: 1024.0, height: 768.0, scale_factor: 1.0 },
    );
    session1.render_initial().expect("render plain overlay");

    let overlay_el = host1
        .query_selector("[data-testid='plain-overlay']")
        .expect("qs")
        .expect("plain-overlay element");
    assert_eq!(overlay_el.get_attribute("data-nv-overlay").as_deref(), Some("open"));
    assert_eq!(
        overlay_el.get_attribute("data-nv-overlay-close").as_deref(),
        Some("closerequest")
    );
    assert_eq!(overlay_el.get_attribute("popover").as_deref(), Some("manual"));
    assert_eq!(overlay_el.get_attribute("data-nv-plain-popover").as_deref(), Some("true"));
    assert_eq!(
        overlay_el.get_attribute("data-nv-light-dismiss").as_deref(),
        Some("plain-anchor")
    );
    assert!(
        overlay_el.matches(":popover-open").unwrap_or(false),
        "plain Overlay must enter browser top layer (:popover-open)"
    );

    let before = emulated_light_dismiss_count();
    // Press inside overlay -> stays open.
    nv_test_pointer_down_center(&overlay_el);
    assert_eq!(emulated_light_dismiss_count(), before);
    assert!(overlay_el.matches(":popover-open").unwrap_or(false));

    // Press on anchor -> stays open (anchor handles toggle).
    let anchor_el = host1
        .query_selector("[data-testid='plain-anchor-btn']")
        .expect("qs")
        .expect("anchor");
    nv_test_pointer_down(&anchor_el, 2.0, 2.0);
    assert_eq!(emulated_light_dismiss_count(), before);
    assert!(overlay_el.matches(":popover-open").unwrap_or(false));

    // Press outside -> emulated light-dismiss closes top-layer popover and bridges `"close"`.
    let outside_el = host1
        .query_selector("[data-testid='outside-spot']")
        .expect("qs")
        .expect("outside");
    nv_test_pointer_down(&outside_el, 900.0, 700.0);
    assert_eq!(emulated_light_dismiss_count(), before + 1);
    assert!(!overlay_el.matches(":popover-open").unwrap_or(false));
    session1.pump_events().expect("pump");
    assert_eq!(close_hits.get(), 1, "light-dismiss must report one close to app");
    assert!(!is_open_flag.get(), "app open signal must become false");
    assert!(
        !overlay_el.has_attribute("popover") && !overlay_el.has_attribute("data-nv-plain-popover"),
        "closed plain overlay must demote its temporary popover attributes"
    );
    drop(session1);
    host1.remove();

    // Part 2a: Desktop browser without CloseWatcher MUST NOT push history sentinel (preserves forward stack).
    let _restore = CloseWatcherRestoreGuard;
    nv_test_hide_close_watcher();
    nativeview_backend_web::reset_web_caps_cache();
    assert!(
        !nativeview_backend_web::web_caps().has(nativeview_backend_web::WebCap::CloseWatcher),
        "CloseWatcher must appear absent for fallback probe"
    );
    nv_test_seed_history_state();
    nv_test_set_user_agent("Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) Safari/605.1.15");
    let host_desk = doc.create_element("div").expect("host_desk");
    body.append_child(&host_desk).expect("append host_desk");
    let mut session_desk = WebAppSession::new_reactive(
        SurfaceId::ROOT,
        ReactiveRuntimeApp::from_view(SurfaceId::ROOT, || -> Node {
            let mut mods = ModifierList::new();
            mods.push(AnyModifier::new(table_effect(Prop::Static(true), |tx, node, _: &bool| {
                tx.edit::<Overlay>(node)
                    .layer(OverlayLayer::Modal)
                    .options(OverlayFlags::OPEN | OverlayFlags::CLOSE_ON_ESCAPE);
            })));
            Node::new().child(Node::new().with(mods).child(Text("Desktop modal")))
        }),
        register_web_html_systems,
        WebBackend::mount_into(host_desk.clone()),
        Viewport { width: 1024.0, height: 768.0, scale_factor: 1.0 },
    );
    session_desk.render_initial().expect("render desktop modal");
    assert_eq!(
        nv_test_history_guard_token(),
        0,
        "desktop browser without CloseWatcher must not push history sentinel"
    );
    // Unmount with modal still open: `host_desk.remove()` + `detach_dom()` must clear scroll-lock!
    host_desk.remove();
    session_desk.backend_mut().detach_dom();
    drop(session_desk);
    assert!(
        !doc.document_element().expect("docEl").has_attribute("data-nv-scroll-locked"),
        "surface unmount must prune disconnected modal and release scroll-lock"
    );

    // Part 2b: Android Chrome 120–125 without CloseWatcher pushes sentinel, preserves plain history.state,
    // and dismisses open overlay on Android Back without leaving the page.
    nv_test_set_user_agent("Mozilla/5.0 (Linux; Android 14; Pixel 8) Chrome/124.0.0.0 Mobile Safari/537.36");
    let href_before = nv_test_location_href();
    let host2 = doc.create_element("div").expect("host2");
    body.append_child(&host2).expect("append host2");
    let modal_closes = std::rc::Rc::new(std::cell::Cell::new(0u32));
    let modal_is_open = std::rc::Rc::new(std::cell::Cell::new(true));
    let modal_closes_cb = std::rc::Rc::clone(&modal_closes);
    let modal_open_cb = std::rc::Rc::clone(&modal_is_open);
    let make_fallback_app = move || -> Node {
        let modal_open = LocalSignal::new(true);
        let modal_closes_inner = std::rc::Rc::clone(&modal_closes_cb);
        let modal_open_inner = std::rc::Rc::clone(&modal_open_cb);
        let mut mods = ModifierList::new();
        let open_prop = Prop::Derived(Box::new(move || modal_open.get()));
        mods.push(AnyModifier::new(table_effect(open_prop, |tx, node, &is_open| {
            let mut flags = OverlayFlags::CLOSE_ON_ESCAPE;
            if is_open {
                flags |= OverlayFlags::OPEN;
            }
            tx.edit::<Overlay>(node)
                .layer(OverlayLayer::Modal)
                .options(flags);
        })));
        Node::new().child(
            Node::new()
                .test_id("fallback-plain-modal")
                .with(mods)
                .on_custom("close", move |_| {
                    modal_closes_inner.set(modal_closes_inner.get() + 1);
                    modal_open_inner.set(false);
                    modal_open.set(false);
                })
                .child(Text("Fallback modal")),
        )
    };
    let mut session2 = WebAppSession::new_reactive(
        SurfaceId::ROOT,
        ReactiveRuntimeApp::from_view(SurfaceId::ROOT, make_fallback_app),
        register_web_html_systems,
        WebBackend::mount_into(host2.clone()),
        Viewport { width: 1024.0, height: 768.0, scale_factor: 1.0 },
    );
    session2.render_initial().expect("render fallback modal");

    assert!(
        nv_test_history_guard_token() > 0,
        "Android Chrome 120-125 without CloseWatcher must push a sentinel history guard"
    );
    assert_eq!(
        nv_test_history_app_route(),
        "/inbox",
        "sentinel push must preserve plain-object window.history.state fields"
    );
    assert_eq!(nv_test_location_href(), href_before, "sentinel push must not change URL");

    // Simulated Android Back (`popstate`) dismisses the open overlay without leaving the page.
    nv_test_simulate_android_back();
    session2.pump_events().expect("pump after back");
    assert_eq!(modal_closes.get(), 1, "Android Back fallback must dismiss open overlay");
    assert!(!modal_is_open.get(), "overlay state must close on Android Back");
    assert_eq!(nv_test_location_href(), href_before, "URL must remain intact after Back");
    assert_eq!(
        nv_test_history_guard_token(),
        0,
        "sentinel token must be cleared after Back dismissal"
    );

    drop(session2);
    host2.remove();
}

#[wasm_bindgen_test]
fn web_html_portaled_toast_survives_reconciliation_and_modal_unmount() {
    use nativeview_abi::SurfaceId;
    use nativeview_app::ReactiveRuntimeApp;
    use nativeview_backend_web::WebBackend;
    use nativeview_backend_web::document_host::PORTALED_TOAST_ATTR;
    use nativeview_backend_web_runtime::WebAppSession;
    use nativeview_engine::Viewport;
    use nativeview_reactive::LocalSignal;
    use nativeview_tables::tables::{Overlay, OverlayFlags, OverlayLayer};
    use nativeview_view::{AnyModifier, ModifierList, Node, Prop, Show, Text, table_fn};
    use nativeview_web_html::{HtmlSemantics, PopoverMode, SemanticElement};
    use nativeview_web_html_web::register_web_html_systems;

    let window = web_sys::window().expect("window");
    let doc = window.document().expect("document");
    let body = doc.body().expect("body");
    let host = doc.create_element("div").expect("host");
    body.append_child(&host).expect("append host");

    let toast_clicks = std::rc::Rc::new(std::cell::Cell::new(0u32));
    let toast_clicks_cb = std::rc::Rc::clone(&toast_clicks);

    let make_app = move || -> Node {
        let show_modal = LocalSignal::new(true);
        let extra_children = LocalSignal::new(false);
        let toast_clicks_inner = std::rc::Rc::clone(&toast_clicks_cb);

        let mut toast_mods = ModifierList::new();
        toast_mods.push(AnyModifier::new(table_fn(|tx, node| {
            tx.edit::<Overlay>(node)
                .layer(OverlayLayer::Toast)
                .options(OverlayFlags::OPEN | OverlayFlags::MANUAL);
            tx.edit::<HtmlSemantics>(node)
                .popover(Some(PopoverMode::Manual))
                .open(true);
        })));

        Node::new()
            .test_id("portal-root")
            .child(Node::new().test_id("portal-page").child(Text("Page")))
            .child(
                Node::new()
                    .test_id("portal-toast")
                    .with(toast_mods)
                    .child(
                        Node::new()
                            .test_id("portal-toast-btn")
                            .on_press(move |_| toast_clicks_inner.set(toast_clicks_inner.get() + 1))
                            .child(Text("Undo")),
                    ),
            )
            .child(Show::new(
                Prop::Derived(Box::new(move || extra_children.get())),
                move || Node::new().test_id("portal-root-extra").child(Text("Extra root")),
            ))
            .child(Show::new(
                Prop::Derived(Box::new(move || show_modal.get())),
                move || {
                    let mut modal_mods = ModifierList::new();
                    modal_mods.push(AnyModifier::new(table_fn(|tx, node| {
                        tx.edit::<Overlay>(node)
                            .layer(OverlayLayer::Modal)
                            .options(OverlayFlags::OPEN | OverlayFlags::CLOSE_ON_ESCAPE);
                        tx.edit::<HtmlSemantics>(node)
                            .element(Some(SemanticElement::Dialog))
                            .open(true);
                    })));
                    Node::new().test_id("portal-modal-shell").child(
                        Node::new()
                            .test_id("portal-modal")
                            .with(modal_mods)
                            .child(
                                Node::new()
                                    .test_id("portal-mutate-btn")
                                    .on_press(move |_| extra_children.set(!extra_children.get()))
                                    .child(Text("Mutate")),
                            )
                            .child(
                                Node::new()
                                    .test_id("portal-unmount-modal-btn")
                                    .on_press(move |_| show_modal.set(false))
                                    .child(Text("Unmount Modal")),
                            )
                            .child(Show::new(
                                Prop::Derived(Box::new(move || extra_children.get())),
                                move || {
                                    Node::new()
                                        .test_id("portal-modal-extra")
                                        .child(Text("Extra modal"))
                                },
                            )),
                    )
                },
            ))
    };

    let mut session = WebAppSession::new_reactive(
        SurfaceId::ROOT,
        ReactiveRuntimeApp::from_view(SurfaceId::ROOT, make_app),
        register_web_html_systems,
        WebBackend::mount_into(host.clone()),
        Viewport { width: 1024.0, height: 768.0, scale_factor: 1.0 },
    );
    session.render_initial().expect("render initial");

    let root_el = host.query_selector("[data-testid='portal-root']").expect("qs").expect("root");
    let modal_el = host.query_selector("[data-testid='portal-modal']").expect("qs").expect("modal");
    let toast_el = host.query_selector("[data-testid='portal-toast']").expect("qs").expect("toast");

    assert!(modal_el.matches(":modal").unwrap_or(false), "modal dialog must be :modal");
    assert!(
        toast_el.parent_element().as_ref().is_some_and(|p| p.is_same_node(Some(&modal_el))),
        "toast viewport must portal inside active :modal dialog"
    );
    assert!(toast_el.has_attribute(PORTALED_TOAST_ATTR), "portaled toast must carry sentinel attr");
    assert!(toast_el.matches(":popover-open").unwrap_or(false), "portaled toast must be :popover-open");

    // Mutate BOTH original root children and modal children -> WebBackend Step 5 must preserve toast.
    host.query_selector("[data-testid='portal-mutate-btn']")
        .expect("qs")
        .expect("mutate btn")
        .dyn_into::<HtmlElement>()
        .unwrap()
        .click();
    session.pump_events().expect("pump after mutate");
    assert!(
        host.query_selector("[data-testid='portal-root-extra']").expect("qs").is_some()
            && host.query_selector("[data-testid='portal-modal-extra']").expect("qs").is_some(),
        "reconciliation must insert both extra children"
    );
    assert!(
        toast_el.is_connected()
            && toast_el.has_attribute(PORTALED_TOAST_ATTR)
            && toast_el.parent_element().as_ref().is_some_and(|p| p.is_same_node(Some(&modal_el)))
            && toast_el.matches(":popover-open").unwrap_or(false),
        "WebBackend reconciliation must keep portaled toast inside live :modal dialog"
    );

    // Toast action stays interactive while modal is open.
    host.query_selector("[data-testid='portal-toast-btn']")
        .expect("qs")
        .expect("toast btn")
        .dyn_into::<HtmlElement>()
        .unwrap()
        .click();
    session.pump_events().expect("pump after toast click");
    assert_eq!(toast_clicks.get(), 1, "portaled toast button must remain clickable above modal");

    // Unmount modal wrapper -> toast restores to original parent, drops sentinel, stays :popover-open.
    host.query_selector("[data-testid='portal-unmount-modal-btn']")
        .expect("qs")
        .expect("unmount btn")
        .dyn_into::<HtmlElement>()
        .unwrap()
        .click();
    session.pump_events().expect("pump after modal unmount");
    assert!(host.query_selector("[data-testid='portal-modal']").expect("qs").is_none());
    assert!(toast_el.is_connected(), "toast must remain connected after modal unmount");
    assert!(
        toast_el.parent_element().as_ref().is_some_and(|p| p.is_same_node(Some(&root_el))),
        "toast must restore into original root parent"
    );
    assert!(!toast_el.has_attribute(PORTALED_TOAST_ATTR), "restored toast must clear sentinel attr");
    assert!(
        toast_el.matches(":popover-open").unwrap_or(false),
        "restored toast must remain :popover-open in top layer"
    );

    drop(session);
    host.remove();
}

/// A list that gets shorter drops hundreds of ordinary nodes in one commit. None of them can change what is open, so none
/// may make the runtime look at the document or at the history again. An overlay that goes with them still does.
#[wasm_bindgen_test]
fn web_html_removed_nodes_touch_the_top_layer_only_where_an_overlay_goes() {
    use nativeview_abi::SurfaceId;
    use nativeview_app::ReactiveRuntimeApp;
    use nativeview_backend_web::WebBackend;
    use nativeview_backend_web_runtime::WebAppSession;
    use nativeview_engine::Viewport;
    use nativeview_reactive::LocalSignal;
    use nativeview_tables::tables::{Overlay, OverlayFlags, OverlayLayer};
    use nativeview_view::{For, Node, Prop, Show, Text, table_fn};
    use nativeview_web_html::{HtmlSemantics, SemanticElement};
    use nativeview_web_html_web::register_web_html_systems;

    const ROWS: u32 = 200;
    let doc = web_sys::window().expect("window").document().expect("document");
    let host = doc.create_element("div").expect("host");
    doc.body().expect("body").append_child(&host).expect("append host");

    let make_app = move || -> Node {
        let rows = LocalSignal::new(ROWS);
        let dialog = LocalSignal::new(false);
        let paragraph = |i: u32| {
            Node::new()
                .test_id("row")
                .with(table_fn(|tx, node| {
                    tx.edit::<HtmlSemantics>(node).element(Some(SemanticElement::Paragraph));
                }))
                .child(Text(format!("Row {i}")))
        };
        Node::new()
            .child(Node::new().test_id("fewer").on_press(move |_| rows.set(1)).child(Text("Fewer")))
            .child(Node::new().test_id("more").on_press(move |_| rows.set(ROWS)).child(Text("More")))
            .child(Node::new().test_id("toggle").on_press(move |_| dialog.set(!dialog.get())).child(Text("Dialog")))
            .child(For::new(move || (0..rows.get()).collect::<Vec<_>>(), |&i| i, move |i| paragraph(i.peek())))
            .child(Show::new(Prop::Derived(Box::new(move || dialog.get())), move || {
                Node::new().test_id("shell").child(paragraph(0)).child(
                    Node::new()
                        .test_id("dialog")
                        .with(table_fn(|tx, node| {
                            tx.edit::<Overlay>(node).layer(OverlayLayer::Modal).options(OverlayFlags::OPEN | OverlayFlags::CLOSE_ON_ESCAPE);
                            tx.edit::<HtmlSemantics>(node).element(Some(SemanticElement::Dialog)).open(true);
                        }))
                        .child(Text("Open")),
                )
            }))
    };
    let mut session = WebAppSession::new_reactive(
        SurfaceId::ROOT,
        ReactiveRuntimeApp::from_view(SurfaceId::ROOT, make_app),
        register_web_html_systems,
        WebBackend::mount_into(host.clone()),
        Viewport { width: 1024.0, height: 768.0, scale_factor: 1.0 },
    );
    session.render_initial().expect("render initial");

    let find = |id: &str| host.query_selector(&format!("[data-testid='{id}']")).expect("qs");
    let rows = || nv_test_count(&host, "[data-testid='row']");
    let mut press = |id: &str| {
        nv_test_count_document_reads();
        find(id).expect(id).dyn_into::<HtmlElement>().expect("HtmlElement").click();
        session.pump_events().expect("pump");
        nv_test_document_reads()
    };
    let locked = || doc.document_element().expect("html").has_attribute("data-nv-scroll-locked");

    assert_eq!(rows(), ROWS);
    let nothing_happens = press("more");
    assert_eq!(press("fewer"), nothing_happens, "with nothing open, no removed node asks about the top layer");
    assert_eq!(rows(), 1);

    press("more");
    press("toggle");
    let dialog = find("dialog").expect("dialog");
    assert!(dialog.matches(":modal").unwrap_or(false) && locked());
    assert_eq!(rows(), ROWS + 1);
    assert_eq!(press("fewer"), nothing_happens, "with a dialog open, neither");
    assert_eq!(rows(), 2);
    assert!(dialog.matches(":modal").unwrap_or(false) && locked(), "the dialog stays as it was");
    assert!(dialog.has_attribute("data-nv-overlay-order"));

    assert!(press("toggle") > nothing_happens, "the overlay that goes is taken off");
    assert!(find("dialog").is_none() && !locked());
    assert!(!dialog.has_attribute("data-nv-overlay-order"));

    drop(session);
    host.remove();
}
