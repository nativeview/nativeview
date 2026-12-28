//! Integration hardening regressions for Batch 5E Phase 2 Pass 1 findings:
//! - `FormField(secure: true)` / `input_type: "password"` never persists plaintext drafts
//! - Disabled `Slider` / `RangeSlider` / `Select` omitted from submit & validity
//! - `Input` IME blur commit, disabled fallback error gating, and `FormField` single error ownership
//! - `NativeTextInput` `aria-required` propagation
//! - First-invalid focus + `current_focused_id()` using `node_focus_identifier` on Checkbox/Switch/Select
//! - `Form` `on_submit` draft clearing relative to synchronous handler errors
//! - Inline field errors emitting `AriaRole::Status` + `AriaLive::Polite`

use std::borrow::Cow;
use std::cell::{Cell, RefCell};
use std::rc::Rc;

use crate::common::UiHarness;
use nativeview_abi::{EventBatchBuf, FrameId, SurfaceId, TimestampUs};
use nativeview_backend_headless::HeadlessBackend;
use nativeview_primitives::focus::FocusScope;
use nativeview_reactive::{provide_context, LocalSignal, Signal};
use nativeview_tables::tables::{Accessibility, AriaLive, AriaRole, FocusRequestToken, Interaction};
use nativeview_tables::TestIdExt;
use nativeview_text_input::TextInputEventBufExt;
use nativeview_ui::prelude::*;
use nativeview_ui::{
    decode_typed_form_draft, FormDraftStorage, MemoryFormDraftStorage, NativeCheckbox,
    NativeSwitch, TextInputEvent,
};
use nativeview_view::{view, AnyView, OptTextProp, ReactiveSurface};

#[test]
fn pass1_secure_and_password_form_fields_never_persist_plaintext_drafts() {
    let storage = Rc::new(RefCell::new(MemoryFormDraftStorage::new()));
    let st_in = Rc::clone(&storage);
    let ctrl_slot: Rc<Cell<Option<LocalSignal<FormController>>>> = Rc::new(Cell::new(None));
    let sec_slot: Rc<Cell<Option<LocalSignal<bool>>>> = Rc::new(Cell::new(None));
    let (ctrl_cap, sec_cap) = (Rc::clone(&ctrl_slot), Rc::clone(&sec_slot));

    let mut h = UiHarness::new(move || {
        let dyn_secure = LocalSignal::new(false);
        let ctrl = LocalSignal::new(FormController::with_persistence("auth-draft", Rc::clone(&st_in)));
        ctrl_cap.set(Some(ctrl));
        sec_cap.set(Some(dyn_secure));
        view! {
            ThemeProvider(theme: Theme::LIGHT) {
                Form(test_id: "sec-form", controller: ctrl) {
                    FormField(test_id: "f-user", name: "entry_user", label: "User", required: true)
                    FormField(test_id: "f-sec", name: "entry_a", label: "Entry A", secure: true)
                    FormField(test_id: "f-pwd", name: "entry_b", label: "Entry B", input_type: "password")
                    FormField(test_id: "f-dyn", name: "entry_c", label: "Entry C", secure: move || dyn_secure.get())
                }
            }
        }
    });
    h.render();
    let (ctrl, dyn_secure) = (ctrl_slot.get().expect("ctrl"), sec_slot.get().expect("sec"));

    // Verify P1 #14: required: true propagates Accessibility::required() on NativeTextInput!
    let user_a11y = h.surface.store().try_row::<Accessibility>(h.find("f-user")).expect("a11y");
    assert!(user_a11y.required(), "FormField(required: true) must set aria-required");

    h.text_change("f-user", "ada");
    h.text_change("f-sec", "top-secret-1");
    h.text_change("f-pwd", "top-secret-2");
    h.text_change("f-dyn", "soon-secret-3");

    let blob = storage.borrow().load_draft("auth-draft").expect("draft saved");
    let decoded = decode_typed_form_draft(&blob).expect("decode draft");
    assert_eq!(decoded.fields.get("entry_user"), Some(&DraftValue::from("ada")));
    assert!(!decoded.fields.contains_key("entry_a"), "secure: true field must never persist");
    assert!(!decoded.fields.contains_key("entry_b"), "input_type: password field must never persist");
    assert_eq!(decoded.fields.get("entry_c"), Some(&DraftValue::from("soon-secret-3")));

    // Flipping secure: false -> true purges previously saved plaintext from storage immediately!
    h.surface.run_in_runtime(|| dyn_secure.set(true));
    h.render();
    let blob2 = storage.borrow().load_draft("auth-draft").expect("draft re-saved");
    let decoded2 = decode_typed_form_draft(&blob2).expect("decode re-saved");
    assert!(!decoded2.fields.contains_key("entry_c"), "flipping secure=true must purge persisted plaintext");
    h.surface.run_in_runtime(|| ctrl.with(|c| assert_eq!(c.text_value("entry_c"), "soon-secret-3")));
}

#[test]
fn pass1_disabled_slider_range_select_and_focus_targets_with_real_node_ids() {
    let ctrl_slot: Rc<Cell<Option<LocalSignal<FormController>>>> = Rc::new(Cell::new(None));
    let ctrl_cap = Rc::clone(&ctrl_slot);
    let scope_slot: Rc<Cell<Option<LocalSignal<FocusScope>>>> = Rc::new(Cell::new(None));
    let scope_cap = Rc::clone(&scope_slot);

    let mut h = UiHarness::new(move || {
        let focus_scope = LocalSignal::new(FocusScope::new());
        provide_context(focus_scope);
        scope_cap.set(Some(focus_scope));
        let vol = LocalSignal::new(50.0_f64);
        let bounds = LocalSignal::new((10.0_f64, 90.0_f64));
        let plan = LocalSignal::new(None::<String>);
        let tos = LocalSignal::new(CheckboxState::Unchecked);
        let opt = LocalSignal::new(false);
        let ctrl = LocalSignal::new({
            let schema = FormSchema::new()
                .field(FieldSchema::number("vol").min(80.0))
                .field(FieldSchema::number("lo").min(50.0))
                .field(FieldSchema::enum_of("plan", ["free", "pro"]).required())
                .field(FieldSchema::boolean("tos").must_be_true())
                .field(FieldSchema::boolean("opt_sw").must_be_true());
            FormController::new().with_schema(schema)
        });
        ctrl_cap.set(Some(ctrl));
        let opts = vec![ListOption::new("free", "Free"), ListOption::new("pro", "Pro")];
        view! {
            ThemeProvider(theme: Theme::LIGHT) {
                Form(test_id: "ctrl-focus-form", controller: ctrl) {
                    Slider(
                        test_id: "sl-vol",
                        name: "vol",
                        value: move || vol.get(),
                        min: 0.0,
                        max: 100.0,
                        disabled: true,
                        on_change: move |v: f64| vol.set(v),
                    )
                    RangeSlider(
                        test_id: "rs-bounds",
                        low_name: "lo",
                        high_name: "hi",
                        low: move || bounds.get().0,
                        high: move || bounds.get().1,
                        disabled: true,
                        on_change: move |p: (f64, f64)| bounds.set(p),
                    )
                    Select(
                        test_id: "sel-plan",
                        name: "plan",
                        options: opts,
                        disabled: true,
                        value: OptTextProp::Derived(Box::new(move || plan.get().map(Cow::Owned))),
                        on_change: move |v: String| plan.set(Some(v)),
                    )
                    Checkbox(
                        test_id: "cb-tos",
                        name: "tos",
                        checked: tos,
                        label: "TOS",
                        on_change: move |v: bool| tos.set(v.into()),
                    )
                    NativeSwitch(
                        test_id: "nsw-opt",
                        name: "opt_sw",
                        checked: opt,
                        label: "Opt",
                        on_change: move |v: bool| opt.set(v),
                    )
                    FormSubmitButton(test_id: "submit-btn") { "Submit" }
                }
            }
        }
    });
    h.render();
    let ctrl = ctrl_slot.get().expect("ctrl");

    // Disabled Slider/RangeSlider/Select are skipped in first_error_field & omitted from submission;
    // pressing Submit focuses the first enabled invalid control (`cb-tos`) and reports real node ID!
    h.press("submit-btn");
    h.surface.run_in_runtime(|| {
        ctrl.with(|c| {
            assert_eq!(c.first_error_field().as_deref(), Some("tos"));
            let vals = c.field_values();
            assert!(!vals.contains_key("vol") && !vals.contains_key("lo") && !vals.contains_key("hi") && !vals.contains_key("plan"));
        });
    });
    let cb_node = h.find("cb-tos");
    assert_eq!(
        h.surface.store().try_row::<Interaction>(cb_node).unwrap().focus_request(),
        FocusRequestToken::A,
        "Checkbox must receive first-invalid focus on rejected submit"
    );
    let focus_scope = scope_slot.get().expect("focus scope");
    let focused = h.surface.run_in_runtime(|| focus_scope.with(|s| s.active().map(str::to_owned))).unwrap_or_default();
    assert!(!focused.starts_with("s:"), "notify_focus_scope must receive real node_focus_identifier, got {focused:?}");
    assert_eq!(focused, "cb-tos");
}

#[test]
fn pass1_input_ime_blur_commits_guard_inline_error_is_polite_status_and_submit_draft_order() {
    let val_slot: Rc<Cell<Option<Signal<String>>>> = Rc::new(Cell::new(None));
    let val_cap = Rc::clone(&val_slot);

    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
        let text = Signal::new(String::from("ok"));
        val_cap.set(Some(text));
        ThemeProvider::builder()
            .theme(Theme::LIGHT)
            .children(AnyView::new((
                Input::builder()
                    .test_id("ime-blur-in")
                    .label("Bio")
                    .value(text)
                    .max_length(Some(3))
                    .overflow_tolerant_max_length(true)
                    .build(),
                Input::builder()
                    .test_id("dis-overflow-in")
                    .label("Disabled")
                    .value("too-long-text")
                    .max_length(Some(3))
                    .overflow_tolerant_max_length(true)
                    .disabled(true)
                    .build(),
            )))
            .build()
    });
    let mut headless = HeadlessBackend::new();
    surface.commit_to(FrameId(1), &mut headless).unwrap();

    // Disabled Input suppresses overflow fallback error.
    let dis_node = surface.store().get_by_test_id("dis-overflow-in").unwrap();
    assert!(!surface.store().try_row::<Accessibility>(dis_node).unwrap().invalid());

    // Blur interrupts stuck IME composition (without CompositionEnd) and surfaces polite status error!
    let ime_node = surface.store().get_by_test_id("ime-blur-in").unwrap();
    let text = val_slot.get().unwrap();
    let mut batch = EventBatchBuf::new();
    batch.push_composition(SurfaceId::ROOT, ime_node, TimestampUs(1), TextInputEvent::CompositionStart, "abcdef");
    surface.dispatch_events(batch.as_validated());
    surface.run_in_runtime(|| text.set("abcdef".into()));
    surface.commit_to(FrameId(2), &mut headless).unwrap();
    assert!(!surface.store().try_row::<Accessibility>(ime_node).unwrap().invalid());

    batch.clear();
    batch.push_blur(SurfaceId::ROOT, ime_node, TimestampUs(2));
    surface.dispatch_events(batch.as_validated());
    surface.commit_to(FrameId(3), &mut headless).unwrap();
    assert!(surface.store().try_row::<Accessibility>(ime_node).unwrap().invalid());

    let err_node = surface.store().get_by_test_id("ime-blur-in-error").unwrap();
    let err_a11y = surface.store().try_row::<Accessibility>(err_node).unwrap();
    assert_eq!(err_a11y.role(), Some(AriaRole::Status));
    assert_eq!(err_a11y.live(), Some(AriaLive::Polite));

    // P2 #16: synchronous on_submit rejection preserves draft & server error; valid submit clears draft!
    let storage = Rc::new(RefCell::new(MemoryFormDraftStorage::new()));
    let st_in = Rc::clone(&storage);
    let reject_next = Rc::new(Cell::new(true));
    let rej_in = Rc::clone(&reject_next);
    let ctrl_slot: Rc<Cell<Option<LocalSignal<FormController>>>> = Rc::new(Cell::new(None));
    let ctrl_cap = Rc::clone(&ctrl_slot);
    let mut h = UiHarness::new(move || {
        let ctrl = LocalSignal::new(FormController::with_persistence("sub-order", Rc::clone(&st_in)));
        ctrl_cap.set(Some(ctrl));
        let rej = Rc::clone(&rej_in);
        view! {
            ThemeProvider(theme: Theme::LIGHT) {
                Form(
                    test_id: "sub-order-form",
                    controller: ctrl,
                    on_submit: move |_payload: FormSubmitPayload| {
                        if rej.get() {
                            ctrl.with_mut(|c| c.set_form_error(Some("Rejected by server".into())));
                        }
                    },
                ) {
                    FormField(test_id: "f-title", name: "title", label: "Title")
                    NativeCheckbox(test_id: "ncb-ok", name: "ok", checked: CheckboxState::Checked, label: "OK")
                    FormSubmitButton(test_id: "btn-go") { "Go" }
                }
            }
        }
    });
    h.render();
    let ctrl = ctrl_slot.get().expect("ctrl");
    h.text_change("f-title", "Draft stays on reject");
    h.press("btn-go");
    h.surface.run_in_runtime(|| {
        ctrl.with(|c| {
            assert_eq!(c.form_error(), Some("Rejected by server"));
            assert!(c.is_dirty(), "rejected on_submit must not commit baseline");
        });
    });
    assert!(
        decode_typed_form_draft(&storage.borrow().load_draft("sub-order").unwrap()).is_some(),
        "rejected on_submit must preserve draft"
    );

    // Now allow on_submit to succeed -> clears draft cleanly!
    reject_next.set(false);
    h.press("btn-go");
    h.surface.run_in_runtime(|| ctrl.with(|c| assert!(!c.is_dirty())));
    assert!(decode_typed_form_draft(&storage.borrow().load_draft("sub-order").unwrap()).is_none());
}
