//! Deep cross-backend (`HeadlessBackend` + `WebBackend`) integration tests for the three Tier 1
//! UI foundations:
//! 1. Subtree `ErrorBoundary` (structured `throw_ui_error`, real panics, sibling isolation,
//!    telemetry deduplication, and `reset()` recovery).
//! 2. Cross-platform `AutofillHint` / `InputMode` (`TextInput`, `nativeview_ui::Input`,
//!    SSR + live DOM attribute emission, and zero-keydown programmatic autofill sync).
//! 3. Cross-platform `KeyboardInsets` trait + `KeyboardAvoidingView` + Web `visualViewport`
//!    avoidance geometry (zero double-padding & `max(safe_area, keyboard)`).

use crate::common;

use std::cell::{Cell, RefCell};

use nativeview_abi::{EventBatchBuf, FrameId, NodeId, SurfaceId, TimestampUs};
use nativeview_backend_headless::HeadlessBackend;
use nativeview_backend_web::WebBackend;
use nativeview_engine::{StoreBackend, Viewport};
use nativeview_interop::traits::reactive::ReactiveTraitStore;
use nativeview_interop::traits::{SafeAreaInsets, TraitStore};
use nativeview_reactive::{LocalSignal, Signal};
use nativeview_tables::keyboard::{keyboard_insets_from_layout_resize, keyboard_insets_from_visual_viewport};
use nativeview_tables::tables::TextContent;
use nativeview_tables::TestIdExt;
use nativeview_text_input::{TextInput as TextInputTable, TextInputEventBufExt};
use nativeview_text_input_web::{InputSyncTracker, TextInputWebSystem};
use nativeview_ui::prelude::*;
use nativeview_view::{
    component, view, AnyView, ChildrenFn, Node, ReactiveSurface, Text, TraitProvider, View,
};

use common::UiHarness;

/// Dual-backend harness feeding every frame's `ChangeSet` into BOTH `HeadlessBackend` and
/// `WebBackend` simultaneously to prove cross-backend parity.
struct DualHarness {
    surface: ReactiveSurface,
    headless: HeadlessBackend,
    web: WebBackend,
    frame_id: FrameId,
    timestamp_us: u64,
}

impl DualHarness {
    fn new<V: View + 'static>(root: impl FnOnce() -> V + 'static) -> Self {
        let vp = Viewport {
            width: 390.0,
            height: 844.0,
            scale_factor: 3.0,
        };
        let mut headless = HeadlessBackend::new();
        headless.set_viewport(SurfaceId::ROOT, vp);
        let mut web = WebBackend::new();
        web.register_table_system(TextInputWebSystem::new());
        web.set_viewport(SurfaceId::ROOT, vp);
        let mut h = Self {
            surface: ReactiveSurface::new(SurfaceId::ROOT, root),
            headless,
            web,
            frame_id: FrameId::ZERO,
            timestamp_us: 0,
        };
        h.render();
        h
    }

    fn render(&mut self) {
        self.frame_id = self.frame_id.next();
        self.surface.reconcile(self.frame_id);
        let store = self.surface.store();
        let changes = self.surface.last_changes();
        self.headless
            .commit(store, changes)
            .expect("headless commit succeeded");
        self.web
            .commit(store, changes)
            .expect("web commit succeeded");
    }

    fn maybe_find(&self, tid: &str) -> Option<NodeId> {
        self.surface.store().find_by_test_id(tid)
    }

    fn find(&self, tid: &str) -> NodeId {
        let found = self.maybe_find(tid);
        assert!(found.is_some(), "expected node with testID='{tid}'");
        found.expect("checked above")
    }

    fn collect_text(&self, id: NodeId) -> String {
        let store = self.surface.store();
        let mut out = String::new();
        if let Some(tc) = store.try_row::<TextContent>(id) {
            out.push_str(tc.text());
        }
        for &cid in store.children(id) {
            out.push_str(&self.collect_text(cid));
        }
        out
    }

    fn text_of(&self, tid: &str) -> String {
        self.collect_text(self.find(tid))
    }

    fn next_ts(&mut self) -> u64 {
        self.timestamp_us += 16_000;
        self.timestamp_us
    }

    fn press(&mut self, tid: &str) {
        let id = self.find(tid);
        let ts = TimestampUs(self.next_ts());
        let mut batch = EventBatchBuf::new();
        batch.push_press(SurfaceId::ROOT, id, ts, 8.0, 8.0);
        assert!(self.surface.dispatch_events(batch.as_validated()));
        self.render();
    }

    fn text_change(&mut self, tid: &str, value: &str) {
        let id = self.find(tid);
        let ts = TimestampUs(self.next_ts());
        let mut batch = EventBatchBuf::new();
        batch.push_text_change(SurfaceId::ROOT, id, ts, value);
        assert!(self.surface.dispatch_events(batch.as_validated()));
        self.render();
    }
}

thread_local! {
    static TELEMETRY_LOG: RefCell<Vec<UiErrorReport>> = const { RefCell::new(Vec::new()) };
    static RESET_LOG: RefCell<Vec<u32>> = const { RefCell::new(Vec::new()) };
    static UNRELATED_RENDERS: Cell<u32> = const { Cell::new(0) };
    static TEST_TRAIT_STORE: RefCell<Option<ReactiveTraitStore>> = const { RefCell::new(None) };
}

fn clear_logs() {
    TELEMETRY_LOG.with(|l| l.borrow_mut().clear());
    RESET_LOG.with(|l| l.borrow_mut().clear());
}

#[component]
fn ResultFailingChild(should_fail: Signal<bool>) -> impl View {
    if should_fail.peek() {
        throw_ui_error("checkout cart parse failed");
        return AnyView::empty();
    }
    let trigger_err = Node::new()
        .test_id("throw-event-err")
        .on_press(|_| {
            throw_ui_error("async submit rejected");
        })
        .child(Text("Trigger event error"));
    AnyView::new(
        Node::new()
            .test_id("healthy-child")
            .child((Text("Healthy child mounted"), trigger_err)),
    )
}

#[component]
fn ErrorBoundaryResultApp() -> impl View {
    let sibling_count = Signal::new(0u32);
    let should_fail = Signal::new(true);

    let sibling_pane = Node::new().test_id("sibling-pane").child((
        Text(move || sibling_count.get().to_string()).test_id("sibling-count"),
        Node::new()
            .test_id("sibling-btn")
            .on_press(move |_| sibling_count.update(|c| *c += 1))
            .child(Text("Increment sibling")),
    ));

    let boundary = UiErrorBoundary::builder()
        .on_error(|report: UiErrorReport| {
            TELEMETRY_LOG.with(|l| l.borrow_mut().push(report));
        })
        .on_reset(|count: u32| {
            RESET_LOG.with(|l| l.borrow_mut().push(count));
        })
        .fallback(ErrorFallback::new(
            move |report: UiErrorReport, reset: ErrorBoundaryReset| {
                let loc = report.source_location.clone().unwrap_or_default();
                let retry = Node::new()
                    .test_id("fb-retry")
                    .on_press(move |_| {
                        should_fail.set(false);
                        reset.reset();
                    })
                    .child(Text("Retry"));
                AnyView::new(Node::new().test_id("custom-fallback").child((
                    Text(report.message).test_id("fb-msg"),
                    Text(loc).test_id("fb-loc"),
                    Text(report.reset_count.to_string()).test_id("fb-resets"),
                    retry,
                )))
            },
        ))
        .children(ChildrenFn::new(move || {
            ResultFailingChild::builder()
                .should_fail(should_fail)
                .build()
        }))
        .build();

    view! {
        ThemeProvider {
            Col(test_id: "app-root") {
                {sibling_pane}
                {boundary}
            }
        }
    }
}

#[test]
fn error_boundary_isolates_result_and_throw_errors_preserves_sibling_and_resets_on_both_backends() {
    clear_logs();
    let mut h = DualHarness::new(|| ErrorBoundaryResultApp::builder().build());

    // Frame 1 immediately renders fallback on BOTH HeadlessBackend and WebBackend.
    assert!(h.maybe_find("healthy-child").is_none());
    assert_eq!(h.text_of("fb-msg"), "checkout cart parse failed");
    assert!(h.text_of("fb-loc").contains("tier1_foundations.rs:"));
    assert_eq!(h.text_of("fb-resets"), "0");

    let ssr_err = h.web.render_ssr(h.surface.store()).html;
    assert!(ssr_err.contains("checkout cart parse failed"));
    assert!(h
        .web
        .render_html(h.surface.store())
        .contains("checkout cart parse failed"));

    // Telemetry callback fired exactly once with structured report.
    TELEMETRY_LOG.with(|l| {
        let log = l.borrow();
        assert_eq!(log.len(), 1);
        assert_eq!(log[0].message, "checkout cart parse failed");
        assert!(log[0]
            .source_location
            .as_deref()
            .is_some_and(|s| s.contains("tier1_foundations.rs:")));
        assert_eq!(log[0].reset_count, 0);
        assert!(!log[0].is_panic);
    });

    // Sibling subtree remains fully interactive while boundary is tripped; no duplicate telemetry.
    h.press("sibling-btn");
    assert_eq!(h.text_of("sibling-count"), "1");
    assert!(h.maybe_find("custom-fallback").is_some());
    TELEMETRY_LOG.with(|l| assert_eq!(l.borrow().len(), 1));

    // Clicking Retry invokes reset(), cleanly remounting healthy child while keeping sibling state.
    h.press("fb-retry");
    assert!(h.maybe_find("custom-fallback").is_none());
    assert_eq!(
        h.text_of("healthy-child"),
        "Healthy child mountedTrigger event error"
    );
    assert_eq!(h.text_of("sibling-count"), "1");
    RESET_LOG.with(|l| assert_eq!(*l.borrow(), vec![1]));
    let ssr_recovered = h.web.render_ssr(h.surface.store()).html;
    assert!(ssr_recovered.contains("Healthy child mounted"));
    assert!(!ssr_recovered.contains("checkout cart parse failed"));

    // Imperative `throw_ui_error` from an event handler inside the child trips the boundary again
    // with incremented `reset_count == 1`.
    h.press("throw-event-err");
    assert!(h.maybe_find("healthy-child").is_none());
    assert_eq!(h.text_of("fb-msg"), "async submit rejected");
    assert_eq!(h.text_of("fb-resets"), "1");
    TELEMETRY_LOG.with(|l| {
        let log = l.borrow();
        assert_eq!(log.len(), 2);
        assert_eq!(log[1].message, "async submit rejected");
        assert_eq!(log[1].reset_count, 1);
        assert!(!log[1].is_panic);
    });
}

#[component]
fn PanickingChild(should_panic: Signal<bool>) -> impl View {
    if should_panic.peek() {
        #[expect(
            clippy::panic,
            reason = "intentionally panics to verify ErrorBoundary recovery"
        )]
        {
            panic!("simulated subtree panic");
        }
    }
    Text("Recovered from panic").test_id("panic-child-ok")
}

#[component]
fn ErrorBoundaryPanicApp() -> impl View {
    let should_panic = Signal::new(true);
    let sibling_clicks = Signal::new(0u32);

    let sibling_btn = Node::new()
        .test_id("panic-sibling-btn")
        .on_press(move |_| sibling_clicks.update(|c| *c += 1))
        .child(Text(move || sibling_clicks.get().to_string()).test_id("panic-sibling-val"));

    view! {
        ThemeProvider {
            Col {
                {sibling_btn}
                UiErrorBoundary(
                    test_id: "eb-panic",
                    on_error: move |report: UiErrorReport| {
                        TELEMETRY_LOG.with(|l| l.borrow_mut().push(report));
                    },
                    on_reset: move |_: u32| {
                        should_panic.set(false);
                    },
                    children: ChildrenFn::new(move || {
                        PanickingChild::builder().should_panic(should_panic).build()
                    }),
                )
            }
        }
    }
}

#[test]
fn error_boundary_catches_real_subtree_panic_and_recovers_via_default_themed_retry() {
    clear_logs();
    let mut h = DualHarness::new(|| ErrorBoundaryPanicApp::builder().build());

    // Default themed nativeview_ui::ErrorBoundary fallback is mounted; panicking child is isolated.
    assert!(h.maybe_find("panic-child-ok").is_none());
    assert!(h.maybe_find("eb-panic").is_some());
    assert!(h.text_of("eb-panic-message").contains("Encountered panic"));
    assert!(h
        .web
        .render_ssr(h.surface.store())
        .html
        .contains("role=\"alert\""));

    TELEMETRY_LOG.with(|l| {
        let log = l.borrow();
        assert_eq!(log.len(), 1);
        assert!(log[0].is_panic);
        assert_eq!(log[0].reset_count, 0);
    });

    // Sibling still responds while panic fallback is displayed.
    h.press("panic-sibling-btn");
    assert_eq!(h.text_of("panic-sibling-val"), "1");

    // Clicking the built-in Retry button resets the boundary and mounts the healthy child.
    h.press("eb-panic-retry");
    assert!(h.maybe_find("eb-panic").is_none());
    assert_eq!(h.text_of("panic-child-ok"), "Recovered from panic");
    assert_eq!(h.text_of("panic-sibling-val"), "1");
}

#[component]
fn AutofillFormApp() -> impl View {
    let email = LocalSignal::new(String::new());
    let password = LocalSignal::new(String::new());
    let otp = LocalSignal::new(String::new());
    let raw_tel = LocalSignal::new(String::new());

    let summary = Text(move || {
        format!(
            "{}|{}|{}|{}",
            email.get(),
            password.get(),
            otp.get(),
            raw_tel.get()
        )
    })
    .test_id("state-summary");

    view! {
        ThemeProvider {
            Col {
                {summary}
                Input(
                    test_id: "field-email",
                    label: "Email",
                    value: move || email.get(),
                    autocomplete: AutofillHint::Email,
                    input_mode: InputMode::Email,
                    on_change: move |v: String| email.set(v),
                )
                Input(
                    test_id: "field-password",
                    label: "Password",
                    value: move || password.get(),
                    secure: true,
                    autocomplete: AutofillHint::CurrentPassword,
                    on_change: move |v: String| password.set(v),
                )
                Input(
                    test_id: "field-otp",
                    label: "One-Time Code",
                    value: move || otp.get(),
                    autocomplete: AutofillHint::OneTimeCode,
                    input_mode: InputMode::Numeric,
                    on_change: move |v: String| otp.set(v),
                )
                NativeTextInput(
                    test_id: "raw-tel",
                    value: move || raw_tel.get(),
                    autocomplete: AutofillHint::Tel,
                    input_mode: InputMode::Tel,
                    on_change: move |v: String| raw_tel.set(v),
                )
                NativeTextInput(
                    test_id: "raw-cc",
                    autocomplete: AutofillHint::CcNumber,
                    input_mode: InputMode::Numeric,
                )
            }
        }
    }
}

#[test]
fn autofill_and_inputmode_emit_canonical_ssr_and_dom_attrs_and_sync_without_keydown() {
    let mut h = DualHarness::new(|| AutofillFormApp::builder().build());

    // 1. Verify canonical typed TextInput autofill/input_mode across nativeview_ui::Input and TextInput.
    let check_raw = |tid: &str, expected_ac: &str, expected_im: Option<&str>| {
        let id = h.find(tid);
        let ti = h
            .surface
            .store()
            .try_row::<TextInputTable>(id)
            .unwrap_or_else(|| panic!("expected TextInput row on {tid}"));
        let actual_ac = ti.autofill().map(AutofillHint::whatwg_token);
        assert_eq!(
            actual_ac,
            Some(expected_ac),
            "autocomplete mismatch on {tid}"
        );
        let actual_im =
            (ti.input_mode() != InputMode::Text).then(|| ti.input_mode().whatwg_token());
        assert_eq!(actual_im, expected_im, "inputmode mismatch on {tid}");
    };
    check_raw("field-email", "email", Some("email"));
    check_raw("field-password", "current-password", None);
    check_raw("field-otp", "one-time-code", Some("numeric"));
    check_raw("raw-tel", "tel", Some("tel"));
    check_raw("raw-cc", "cc-number", Some("numeric"));

    // 2. Verify WebBackend emits canonical HTML attributes in BOTH render_ssr() and render_html().
    let ssr = h.web.render_ssr(h.surface.store()).html;
    let html = h.web.render_html(h.surface.store());
    for markup in [&ssr, &html] {
        assert!(
            markup.contains("autocomplete=\"email\""),
            "missing email autocomplete in {markup}"
        );
        assert!(
            markup.contains("inputmode=\"email\""),
            "missing email inputmode in {markup}"
        );
        assert!(
            markup.contains("autocomplete=\"current-password\""),
            "missing password autocomplete"
        );
        assert!(markup.contains("type=\"password\""), "missing type=password");
        assert!(
            markup.contains("autocomplete=\"one-time-code\""),
            "missing OTP autocomplete"
        );
        assert!(
            markup.contains("inputmode=\"numeric\""),
            "missing numeric inputmode"
        );
        assert!(
            markup.contains("autocomplete=\"tel\""),
            "missing tel autocomplete"
        );
        assert!(
            markup.contains("inputmode=\"tel\""),
            "missing tel inputmode"
        );
        assert!(
            markup.contains("autocomplete=\"cc-number\""),
            "missing cc-number autocomplete"
        );
    }

    // 3. Simulate programmatic OS/password-manager autofill firing `change` / `input` with ZERO
    // preceding `keydown` events via InputSyncTracker -> TextChange -> NV state!
    let mut sync_tracker = InputSyncTracker::new();
    let email_id = h.find("field-email");
    let pw_id = h.find("field-password");
    let otp_id = h.find("field-otp");
    let tel_id = h.find("raw-tel");

    let email_val = sync_tracker
        .on_change_event(email_id, "sam@nv.dev".into())
        .expect("change-only autofill emits TextChange");
    h.text_change("field-email", &email_val);

    let pw_val = sync_tracker
        .on_input_event(pw_id, "s3cr3t!".into(), false)
        .expect("input autofill emits TextChange");
    assert_eq!(
        sync_tracker.on_change_event(pw_id, "s3cr3t!".into()),
        None,
        "duplicate change event after identical input must be deduplicated"
    );
    h.text_change("field-password", &pw_val);

    let otp_val = sync_tracker
        .on_change_event(otp_id, "492817".into())
        .expect("OTP autofill emits TextChange");
    h.text_change("field-otp", &otp_val);

    let tel_val = sync_tracker
        .on_change_event(tel_id, "+14155550199".into())
        .expect("tel autofill emits TextChange");
    h.text_change("raw-tel", &tel_val);

    assert_eq!(
        h.text_of("state-summary"),
        "sam@nv.dev|s3cr3t!|492817|+14155550199"
    );
}

#[component]
fn UnrelatedSibling() -> impl View {
    UNRELATED_RENDERS.with(|c| c.set(c.get() + 1));
    Text("Static sibling").test_id("unrelated-sibling")
}

#[component]
fn KeyboardAvoidingInner() -> impl View {
    let readout = Text(move || {
        let kb = use_keyboard_insets();
        let eff = use_effective_bottom_inset();
        format!(
            "{}:{}:{}:{}",
            kb.visible(),
            kb.height,
            kb.os_adjusts_resize(),
            eff
        )
    })
    .test_id("kb-readout");

    view! {
        Col {
            {readout}
            UnrelatedSibling()
            KeyboardAvoidingView(test_id: "composer") {
                "Chat Composer (Auto Host Flag)"
            }
        }
    }
}

#[component]
fn KeyboardAvoidingApp() -> impl View {
    let mut raw = TraitStore::new();
    raw.set::<SafeAreaInsets>(SafeAreaInsets::new(47.0, 0.0, 34.0, 0.0));
    let store = ReactiveTraitStore::new_root(raw);
    TEST_TRAIT_STORE.with(|slot| *slot.borrow_mut() = Some(store.clone()));

    TraitProvider::new(store, KeyboardAvoidingInner::builder().build())
}

/// Applies `kb` through the canonical `SERVICE_WINDOW` host-event route every host (the web
/// window-environment source included) uses: encode, then dispatch into the trait store.
fn push_keyboard_insets(h: &mut UiHarness, store: &ReactiveTraitStore, kb: KeyboardInsets) {
    use nativeview_abi::{encode_single_push_into, NV_EVENT_WINDOW_KEYBOARD_INSETS, SERVICE_WINDOW};
    use nativeview_interop::traits::dispatch_window_inset_records;

    let mut buf = [0u8; 64];
    let batch = encode_single_push_into(&mut buf, SERVICE_WINDOW, NV_EVENT_WINDOW_KEYBOARD_INSETS, &kb.to_le_bytes())
        .expect("keyboard batch fits");
    h.surface.in_root_scope(|| {
        let out = dispatch_window_inset_records(batch, store).expect("canonical batch");
        assert!(out.any_trait_changed && !out.has_other_records);
    });
    h.render();
}

#[test]
fn keyboard_insets_and_avoiding_view_handle_visual_viewport_and_zero_double_padding() {
    UNRELATED_RENDERS.with(|c| c.set(0));
    TEST_TRAIT_STORE.with(|s| *s.borrow_mut() = None);

    let mut h = UiHarness::new(|| KeyboardAvoidingApp::builder().build());
    let store = TEST_TRAIT_STORE
        .with(|s| s.borrow().clone())
        .expect("trait store provided");

    // 1. Keyboard closed: respects safe_area.bottom (34.0) with no extra padding.
    assert_eq!(h.text_of("kb-readout"), "false:0:false:34");
    assert_eq!(h.padding(h.find("composer")).bottom, 34.0);
    assert_eq!(UNRELATED_RENDERS.with(Cell::get), 1);

    // 2. Web `visualViewport` shrinks (layout=844, visual=508 -> 336px overlay keyboard).
    let kb_open = keyboard_insets_from_visual_viewport(844.0, 508.0, 0.0, 1.0);
    assert!(kb_open.visible() && !kb_open.os_adjusts_resize() && kb_open.height == 336.0);
    push_keyboard_insets(&mut h, &store, kb_open);

    // iOS/overlay uses max(34, 336) = 336 (NOT 370).
    assert_eq!(h.text_of("kb-readout"), "true:336:false:336");
    assert_eq!(h.padding(h.find("composer")).bottom, 336.0);
    // Unrelated sibling never re-rendered when KeyboardInsets changed.
    assert_eq!(UNRELATED_RENDERS.with(Cell::get), 1);

    // 3. Interactive iOS drag-dismiss partially open below home indicator (height=18, visible=true).
    push_keyboard_insets(
        &mut h,
        &store,
        KeyboardInsets::new(18.0, 0, KeyboardInsetFlags::VISIBLE | KeyboardInsetFlags::INTERACTIVE_DISMISS),
    );
    assert_eq!(h.padding(h.find("composer")).bottom, 34.0);

    // 4. Browser resized the layout viewport (`interactive-widget=resizes-content`) or Android
    //    `adjustResize`: the surface already sits above the keyboard -> 0.0 (zero double-padding).
    push_keyboard_insets(&mut h, &store, keyboard_insets_from_layout_resize(852.0, 552.0));
    assert_eq!(h.text_of("kb-readout"), "true:300:true:0");
    assert_eq!(h.padding(h.find("composer")).bottom, 0.0);

    // 5. Web `visualViewport` restores to full height -> keyboard dismissed -> safe_area.bottom=34.
    push_keyboard_insets(&mut h, &store, keyboard_insets_from_visual_viewport(844.0, 844.0, 0.0, 1.0));
    assert_eq!(h.text_of("kb-readout"), "false:0:false:34");
    assert_eq!(h.padding(h.find("composer")).bottom, 34.0);
    assert_eq!(UNRELATED_RENDERS.with(Cell::get), 1);
}
