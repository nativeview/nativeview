//! Deep integration tests for Wave S1:
//! - Native HTML5 `<dialog closedby>`, `command`/`commandfor`, `popover`/`popovertarget`,
//!   `<details>`/`<summary>` (`Disclosure` & `Accordion` + `DisclosureSpring`), and `<Form>`
//!   emitting exact semantic tags/attrs in `WebBackend::render_ssr`, `render_html`, and hydrating
//!   with `mismatches = 0`.
//! - `<Form>` validation, dirty/touched tracking, PRG `303 See Other` zero-JS submission roundtrip,
//!   `FormDraftStore` auto-save & restore across crash-atomic `StateFile`
//!   reopen AND `MemorySnapshotStorage`, and automatic clear on verified submit.

use crate::common;

use std::collections::BTreeMap;
use std::time::{SystemTime, UNIX_EPOCH};

use common::UiHarness;
use nativeview_abi::{FrameId, SurfaceId};
use nativeview_backend_web::{MemorySnapshotStorage, SnapshotStorage, WebBackend};
use nativeview_engine::StoreBackend;
use nativeview_motion::MotionPreference;
use nativeview_reactive::LocalSignal;
use nativeview_ui::prelude::*;
use nativeview_ui::{
    decode_form_draft, encode_form_draft, FormDraftError, FormDraftStore,
    NativeFileFormDraftStorage, StringKeyValueDraftBackend, StringKeyValueFormDraftStorage,
};
use nativeview_view::{view, ReactiveSurface, Text, View};
use nativeview_web_html_web::register_web_html_systems;

struct SnapshotStorageBridge(MemorySnapshotStorage);

impl StringKeyValueDraftBackend for SnapshotStorageBridge {
    fn get_string(&self, key: &str) -> Option<String> {
        self.0.get(key)
    }

    fn set_string(&mut self, key: &str, value: &str) -> Result<(), FormDraftError> {
        self.0
            .set(key, value)
            .map_err(|_| FormDraftError::StorageQuotaExceeded)
    }

    fn remove_string(&mut self, key: &str) {
        self.0.remove(key);
    }
}

fn native_web_primitives_showcase() -> impl View {
    let items = vec![
        MenuItem::new("copy", "Copy"),
        MenuItem::new("delete", "Delete").destructive(true),
    ];
    let faq = vec![
        AccordionItem::new("q1", "Does it work without JS?", "Yes — native HTML5 details."),
        AccordionItem::new("q2", "How are overlays styled?", "Via NV base reset & top layer."),
    ];

    view! {
        ThemeProvider(theme: Theme::LIGHT) {
            Col(padding: 16.0, gap: 12.0) {
                Dialog(
                    id: "confirm-modal",
                    test_id: "confirm-modal",
                    open: false,
                    trigger_label: "Open Confirm",
                    close_label: "Dismiss",
                    title: "Confirm Deploy",
                    description: "Ship Wave S1 to production?",
                ) {
                    Text("Zero-JS native dialog body.")
                }
                Popover(
                    test_id: "info-popover",
                    open: false,
                    keep_mounted: true,
                    trigger_label: "More Info",
                    anchor_rect: Rect::new(40.0, 80.0, 120.0, 36.0),
                    viewport: Viewport::new(800.0, 600.0),
                ) {
                    Text("Native Popover API content")
                }
                DropdownMenu(
                    test_id: "row-menu",
                    open: false,
                    keep_mounted: true,
                    trigger_label: "Row Actions",
                    items: items,
                    anchor_rect: Rect::new(40.0, 140.0, 120.0, 36.0),
                    viewport: Viewport::new(800.0, 600.0),
                )
                Disclosure(
                    id: "adv-opts",
                    test_id: "adv-opts",
                    summary: "Advanced Options",
                    default_open: true,
                ) {
                    Text("Zero-JS disclosure panel")
                }
                Accordion(
                    test_id: "faq-acc",
                    exclusive: true,
                    default_open_id: "q1",
                    items: faq,
                )
                Form(
                    id: "signup-form",
                    test_id: "signup-form",
                    method: FormSubmitMethod::Post,
                    action: "/api/signup",
                    novalidate: true,
                ) {
                    FormField(
                        name: "email",
                        label: "Email",
                        input_type: "email",
                        required: true,
                        placeholder: "ada@nv.dev",
                    )
                    FormSubmitButton(
                        test_id: "signup-submit",
                        name: "intent",
                        value: "create",
                    ) {
                        Text("Create Account")
                    }
                }
            }
        }
    }
}

#[test]
fn native_overlays_disclosure_accordion_and_form_emit_exact_html5_and_hydrate_zero_mismatches() {
    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, native_web_primitives_showcase);

    let mut web = WebBackend::new();
    register_web_html_systems(web.table_registry_mut());
    nativeview_button_web::register(web.table_registry_mut());
    web.table_registry_mut()
        .register(nativeview_text_input_web::TextInputWebSystem::new());
    surface.commit_to(FrameId(1), &mut web).unwrap();

    let ssr = web.render_ssr(surface.store());
    let mirror = web.render_html(surface.store());

    for html in [&ssr.html, &mirror] {
        // Native <dialog> + Invoker Commands (`show-modal` & `close`).
        assert!(html.contains("<dialog "), "expected native <dialog> in {html}");
        assert!(html.contains("id=\"confirm-modal\""), "{html}");
        assert!(html.contains("closedby=\"any\""), "{html}");
        assert!(html.contains("command=\"show-modal\""), "{html}");
        assert!(html.contains("commandfor=\"confirm-modal\""), "{html}");
        assert!(html.contains("command=\"close\""), "{html}");

        // Native Popover API + DropdownMenu preserving positioning.rs geometry.
        assert!(html.contains("popover=\"auto\""), "{html}");
        assert!(
            html.contains("popovertarget=\"info-popover-content\""),
            "{html}"
        );
        assert!(html.contains("popovertargetaction=\"toggle\""), "{html}");
        assert!(html.contains("command=\"toggle-popover\""), "{html}");
        assert!(html.contains("popovertarget=\"row-menu-menu\""), "{html}");
        assert!(html.contains("data-placement="), "{html}");
        assert!(html.contains("data-x="), "{html}");

        // Native <details> / <summary> + exclusive Accordion `<details name="...">`.
        assert!(html.contains("<details "), "{html}");
        assert!(html.contains("<summary "), "{html}");
        assert!(html.contains("name=\"faq-acc-group\""), "{html}");

        // Native <form> + <input name="email" required> + <button type="submit">.
        assert!(html.contains("<form "), "{html}");
        assert!(html.contains("method=\"post\""), "{html}");
        assert!(html.contains("action=\"/api/signup\""), "{html}");
        assert!(html.contains(" novalidate"), "{html}");
        assert!(html.contains("name=\"email\""), "{html}");
        assert!(html.contains("type=\"email\""), "{html}");
        assert!(html.contains(" required"), "{html}");
        assert!(html.contains("type=\"submit\""), "{html}");
        assert!(html.contains("name=\"intent\""), "{html}");
        assert!(html.contains("value=\"create\""), "{html}");
    }

    assert!(ssr.style_css.contains("details.nv[open]::details-content{block-size:auto}"));
    assert!(ssr.style_css.contains("@media (prefers-reduced-motion:no-preference)"));
    assert_eq!(ssr.style_css.matches("details.nv[open]::details-content").count(), 1);

    // Zero-flicker hydration must adopt every node with 0 mismatches.
    #[cfg(not(target_arch = "wasm32"))]
    {
        let mut hydrated = WebBackend::hydrate_from_ssr(&ssr);
        register_web_html_systems(hydrated.table_registry_mut());
        nativeview_button_web::register(hydrated.table_registry_mut());
        hydrated
            .table_registry_mut()
            .register(nativeview_text_input_web::TextInputWebSystem::new());
        hydrated
            .commit(surface.store(), surface.last_changes())
            .unwrap();
        let report = hydrated.hydration_report();
        assert!(
            report.mismatches.is_empty(),
            "expected 0 hydration mismatches, got {:?}",
            report.mismatches
        );
        assert_eq!(report.replaced_nodes, 0);
        assert!(report.adopted_nodes >= 20);
    }
}

#[test]
fn disclosure_spring_animates_smoothly_and_respects_reduced_motion() {
    let mut spring = DisclosureSpring::new(false);
    assert_eq!(spring.progress(), 0.0);
    spring.set_open(true);
    let mid = spring.step(1.0 / 60.0);
    assert!(
        mid > 0.0 && mid < 1.0,
        "expected animated progress, got {mid}"
    );
    for _ in 0..120 {
        spring.step(1.0 / 60.0);
    }
    assert!((spring.progress() - 1.0).abs() < 0.02);

    let mut reduced =
        DisclosureSpring::new(false).with_motion_preference(MotionPreference::Reduce);
    reduced.set_open(true);
    assert_eq!(reduced.progress(), 1.0);
    assert!(reduced.is_settled());
}

fn interactive_disclosure_and_form_app() -> impl View {
    let submitted_log = LocalSignal::new(String::from("none"));
    let ctrl = LocalSignal::new({
        let mut c = FormController::with_persistence("profile-form", MemoryFormDraftStorage::new());
        c.register_text_field("email", "");
        c.register_text_field("bio", "");
        c.add_text_validator("email", |v| {
            if v.contains('@') {
                Ok(())
            } else {
                Err("Must contain @".into())
            }
        });
        c
    });

    let faq = vec![
        AccordionItem::new("a", "Section A", "Body A"),
        AccordionItem::new("b", "Section B", "Body B"),
    ];

    let log_text = Text(move || submitted_log.get()).test_id("submitted-log");

    view! {
        ThemeProvider(theme: Theme::LIGHT) {
            Col(padding: 12.0, gap: 10.0) {
                Accordion(
                    test_id: "faq",
                    exclusive: true,
                    default_open_id: "a",
                    items: faq,
                )
                Form(
                    test_id: "profile-form",
                    method: FormSubmitMethod::Post,
                    action: "/profile",
                    controller: ctrl,
                    on_submit: move |payload: FormSubmitPayload| {
                        let email = payload.values.get("email").cloned().unwrap_or_default();
                        let bio = payload.values.get("bio").cloned().unwrap_or_default();
                        submitted_log.set(format!("{email}|{bio}"));
                    },
                ) {
                    FormField(
                        name: "email",
                        test_id: "email-field",
                        label: "Email",
                    )
                    FormField(
                        name: "bio",
                        test_id: "bio-field",
                        label: "Bio",
                    )
                    FormSubmitButton(test_id: "save-btn") {
                        Text("Save")
                    }
                }
                {log_text}
            }
        }
    }
}

#[test]
fn interactive_accordion_and_form_validation_dirty_tracking_and_submit() {
    let mut h = UiHarness::new(interactive_disclosure_and_form_app);

    // Exclusive accordion: A starts open, pressing B closes A and opens B.
    assert_eq!(h.raw_bool(h.find("faq-item-a"), "open"), Some(true));
    assert_eq!(h.raw_bool(h.find("faq-item-b"), "open"), Some(false));
    h.press("faq-item-b-summary");
    assert_eq!(h.raw_bool(h.find("faq-item-a"), "open"), Some(false));
    assert_eq!(h.raw_bool(h.find("faq-item-b"), "open"), Some(true));

    // Form starts clean (`data-nv-dirty="false"`).
    assert_eq!(
        h.raw_str(h.find("profile-form"), "data-nv-dirty"),
        Some("false")
    );

    // Typing invalid email marks form dirty, blur reveals validation error, submit blocks.
    h.text_change("email-field", "invalid-email");
    assert_eq!(
        h.raw_str(h.find("profile-form"), "data-nv-dirty"),
        Some("true")
    );
    h.blur("email-field");
    assert_eq!(h.raw_str(h.find("email-field"), "ariaInvalid"), Some("true"));
    h.press("save-btn");
    assert_eq!(h.text_of("submitted-log"), "none");

    // Fix email + fill bio -> verified submit succeeds & commits clean baseline!
    h.text_change("email-field", "ada@nv.dev");
    h.text_change("bio-field", "Systems engineer");
    h.press("save-btn");
    assert_eq!(h.text_of("submitted-log"), "ada@nv.dev|Systems engineer");
    assert_eq!(
        h.raw_str(h.find("profile-form"), "data-nv-dirty"),
        Some("false")
    );
}

#[test]
fn form_draft_store_persists_across_state_file_crash_reopen_and_clears_on_submit() {
    let unique = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let state_path = std::env::temp_dir().join(format!("nv_form_draft_test_{unique}.nv"));

    // Session 1: user types dirty fields -> crash before submit!
    {
        let storage = NativeFileFormDraftStorage::open(&state_path).unwrap();
        let mut ctrl = FormController::with_persistence("checkout", storage);
        ctrl.register_text_field("email", "");
        ctrl.register_text_field("city", "");
        ctrl.add_text_validator("email", |v| {
            if v.contains('@') {
                Ok(())
            } else {
                Err("Invalid".into())
            }
        });

        ctrl.set_text("email", "grace@nv.dev");
        ctrl.set_text("city", "Zurich");
        assert!(ctrl.is_dirty());
        assert!(!ctrl.can_pop());

        // Failed server submit MUST preserve the persisted draft!
        let err = ctrl.submit_with(|_| Err("network timeout".into()));
        assert_eq!(err, Err(Some("network timeout".into())));
    }

    // Session 2: process restarts and reopens the exact same StateFile.
    {
        let storage = NativeFileFormDraftStorage::open(&state_path).unwrap();
        let mut ctrl = FormController::with_persistence("checkout", storage);
        ctrl.register_text_field("email", "");
        ctrl.register_text_field("city", "");
        assert!(ctrl.restore_draft());
        assert!(ctrl.has_restored_draft());
        assert!(ctrl.is_dirty());
        assert_eq!(ctrl.text_value("email"), "grace@nv.dev");
        assert_eq!(ctrl.text_value("city"), "Zurich");

        // Verified successful submit commits baseline AND clears draft automatically!
        let submitted = ctrl.submit_with(|vals| {
            assert_eq!(vals.get("email").map(String::as_str), Some("grace@nv.dev"));
            Ok(())
        });
        assert!(submitted.is_ok());
        assert!(!ctrl.is_dirty());
        assert!(!ctrl.has_restored_draft());
    }

    // Session 3: reopen proves draft was atomically removed on verified submit.
    {
        let storage = NativeFileFormDraftStorage::open(&state_path).unwrap();
        let mut ctrl = FormController::with_persistence("checkout", storage);
        ctrl.register_text_field("email", "");
        assert!(!ctrl.restore_draft());
        assert!(!ctrl.has_restored_draft());
        assert_eq!(ctrl.text_value("email"), "");
    }

    let _ = std::fs::remove_file(&state_path);
}

#[test]
fn form_draft_store_works_with_memory_snapshot_storage_and_rejects_corruption_plus_prg_roundtrip() {
    // 1. Verify binary NV_FORM_DRAFT_V02 roundtrip & tamper detection.
    let mut fields = BTreeMap::new();
    fields.insert("title".into(), "Launch Notes".into());
    fields.insert("body".into(), "Binary draft".into());
    let mut blob = encode_form_draft(&fields).unwrap();
    assert!(blob.starts_with(b"NV_FORM_DRAFT_V02"));
    assert_eq!(decode_form_draft(&blob), Some(fields.clone()));
    // Flip one bit -> XXH64 checksum MUST reject.
    blob[20] ^= 0x01;
    assert_eq!(decode_form_draft(&blob), None);

    // 2. Persist through MemorySnapshotStorage via StringKeyValueFormDraftStorage.
    let adapter =
        StringKeyValueFormDraftStorage::new(SnapshotStorageBridge(MemorySnapshotStorage::new()));
    let mut store = FormDraftStore::new(adapter);
    let written = store.save_fields("article-new", &fields).unwrap();
    assert!(written > 0);
    // Stored string value uses self-documenting NV_FORM_DRAFT_V2 prefix (never JSON!).
    let raw_stored = store
        .storage()
        .inner()
        .0
        .get("nv:form-draft:article-new")
        .unwrap();
    assert!(raw_stored.starts_with("NV_FORM_DRAFT_V2|"));
    assert!(!raw_stored.contains('{'));
    assert_eq!(store.load_fields("article-new"), Some(fields));

    store.clear("article-new");
    assert_eq!(store.load_fields("article-new"), None);

    // 3. PRG 303 zero-JS form submission roundtrip decoding URL-encoded form body.
    let encoded_post = "email=ada%40nv.dev&bio=Hello+from+zero-JS+PRG&intent=create";
    let decoded = nativeview_rpc::FormPairs::from_urlencoded_limited(encoded_post, 16).unwrap();
    assert_eq!(decoded.get("email"), Some("ada@nv.dev"));
    assert_eq!(decoded.get("bio"), Some("Hello from zero-JS PRG"));
    assert_eq!(decoded.get("intent"), Some("create"));
}

#[test]
fn form_does_not_attach_text_input_hydrates_children_and_dispatches_html_form_submit_replay() {
    use std::sync::Mutex;

    use nativeview_backend_web::CapturedPreHydrationEvent;
    use nativeview_store::NvTable;
    use nativeview_tables::TestIdExt;
    use nativeview_text_input::TextInput as TextInputTable;
    use nativeview_web_html::{HtmlForm, HtmlFormEvent};

    static SUBMITTED: Mutex<Vec<BTreeMap<String, String>>> = Mutex::new(Vec::new());
    SUBMITTED.lock().unwrap().clear();

    fn replay_form_app() -> impl View {
        let ctrl = LocalSignal::new({
            let mut c = FormController::new();
            c.register_text_field("email", "ada@nv.dev");
            c
        });
        view! {
            ThemeProvider(theme: Theme::LIGHT) {
                Form(
                    id: "replay-form",
                    test_id: "replay-form",
                    method: FormSubmitMethod::Post,
                    action: "/api/login",
                    controller: ctrl,
                    on_submit: move |payload: FormSubmitPayload| {
                        SUBMITTED.lock().unwrap().push(payload.values);
                    },
                ) {
                    FormField(
                        name: "email",
                        label: "Email",
                        test_id: "replay-email",
                    )
                    FormSubmitButton(test_id: "replay-submit") {
                        Text("Sign In")
                    }
                }
            }
        }
    }

    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, replay_form_app);
    let mut server = WebBackend::new();
    register_web_html_systems(server.table_registry_mut());
    nativeview_button_web::register(server.table_registry_mut());
    server.register_table_system(nativeview_text_input_web::TextInputWebSystem::new());
    surface.commit_to(FrameId(1), &mut server).unwrap();

    let form_id = surface
        .store()
        .find_by_test_id("replay-form")
        .expect("replay-form node");
    let input_id = surface
        .store()
        .find_by_test_id("replay-email")
        .expect("replay-email node");
    let submit_id = surface
        .store()
        .find_by_test_id("replay-submit")
        .expect("replay-submit node");

    // Root-cause invariant: `<Form>` MUST NOT attach `nv.text_input` or be treated as owning children.
    assert!(
        !surface.store().has::<TextInputTable>(form_id),
        "<Form> must never attach nv.text_input"
    );
    assert!(
        !server.table_registry().owns_children(surface.store(), form_id),
        "<Form> must not suppress child DOM reconciliation or hydration"
    );
    assert!(
        !server
            .table_registry()
            .has_value_control_on(surface.store(), form_id),
        "<Form> must not register as a VALUE_CONTROL"
    );
    assert!(surface.store().has::<HtmlForm>(form_id));
    assert_ne!(
        surface.store().node_events_mask(HtmlForm::slot(), form_id) & HtmlFormEvent::Submit.bit(),
        0,
        "<Form> must listen to HtmlFormEvent::Submit"
    );
    assert!(surface.store().has::<TextInputTable>(input_id));

    let ssr = server.render_ssr(surface.store());
    assert!(ssr.html.contains("<form "), "{}", ssr.html);
    assert!(ssr.html.contains("name=\"email\""), "{}", ssr.html);
    assert!(ssr.html.contains("type=\"submit\""), "{}", ssr.html);

    // Hydrate with a pre-hydration Submit on `<form>` and verify all children adopt + Submit fires.
    let mut client = WebBackend::hydrate_from_ssr(&ssr);
    register_web_html_systems(client.table_registry_mut());
    nativeview_button_web::register(client.table_registry_mut());
    client.register_table_system(nativeview_text_input_web::TextInputWebSystem::new());
    client.queue_pre_hydration_events(vec![CapturedPreHydrationEvent::Submit {
        node_id: form_id,
        value: String::new(),
        age_ms: 12,
    }]);
    client
        .commit(surface.store(), surface.last_changes())
        .unwrap();

    let report = client.hydration_report();
    assert!(
        report.mismatches.is_empty(),
        "expected 0 hydration mismatches for <Form> and its children, got {:?}",
        report.mismatches
    );
    assert_eq!(report.replaced_nodes, 0);
    assert!(client.native_dom_instance_id(form_id).is_some());
    assert!(client.native_dom_instance_id(input_id).is_some());
    assert!(client.native_dom_instance_id(submit_id).is_some());
    assert_eq!(report.replayed_events, 1);

    let mut batch = nativeview_abi::EventBatchBuf::new();
    client.drain_events(&mut batch);
    surface.dispatch_events(batch.as_validated());
    let seen = SUBMITTED.lock().unwrap().clone();
    assert_eq!(
        seen.len(),
        1,
        "replayed HtmlFormEvent::Submit must trigger Form on_submit once"
    );
    assert_eq!(seen[0].get("email").map(String::as_str), Some("ada@nv.dev"));
}

#[test]
fn disclosure_measures_unclipped_content_and_reverses_the_height_spring() {
    use nativeview_abi::{EventBatchBuf, TimestampUs};
    use nativeview_tables::tables::Layout;
    let mut h = UiHarness::new(interactive_disclosure_and_form_app);
    let content = h.find("faq-item-b-content");
    let viewport = h.surface.store().parent(content).unwrap();
    let height = |h: &UiHarness| h.surface.store().try_row::<Layout>(viewport).unwrap().height().value();
    assert_eq!(height(&h), 0.0, "a closed panel must not flash before its first measurement");
    let mut batch = EventBatchBuf::new();
    batch.push_resize(SurfaceId::ROOT, content, TimestampUs(1), 240.0, 100.0);
    h.surface.dispatch_events(batch.as_validated());
    h.render();
    assert_eq!(height(&h), 0.0);
    h.press("faq-item-b-summary");
    for ms in [10, 42, 74] {
        h.surface.tick(ms);
        h.render();
    }
    let partial = height(&h);
    assert!(partial > 0.0 && partial < 100.0, "height {partial}");
    h.press("faq-item-b-summary");
    assert_eq!(height(&h), partial);
    for ms in (90..1600).step_by(16) {
        h.surface.tick(ms);
        h.render();
    }
    assert_eq!(height(&h), 0.0);
}
