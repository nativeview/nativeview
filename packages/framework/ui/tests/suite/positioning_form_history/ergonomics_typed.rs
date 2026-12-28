//! Pass 11 & Pass 12 regressions for typed control coercion (`Bool`/`Int`/`Float`/`Date`/`Enum`),
//! lossless character-by-character decimal/negative editing (`0.05`, `1.05`, `-0.5`),
//! `NativeCheckbox`/`NativeSwitch` typed + opt-out draft restoration + untyped `"0"`/`"no"`/`"off"`,
//! schema-attached baseline conversion, conditional array subfield mount ownership across draft
//! restoration and submit, and `FieldArrayState::is_row_dirty` consistency.

use std::borrow::Cow;
use std::cell::Cell;
use std::collections::BTreeMap;
use std::rc::Rc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use crate::common::UiHarness;
use nativeview_reactive::LocalSignal;
use nativeview_text_input::TextInput;
use nativeview_ui::prelude::*;
use nativeview_ui::{
    encode_typed_form_draft, DraftMetadata, DraftPolicy, FormDraftError, FormDraftStorage,
    MemoryFormDraftStorage, NativeCheckbox, NativeSwitch,
};
use nativeview_view::{view, OptTextProp, Show};

#[derive(Clone, Default)]
struct SharedMemDraftStorage {
    entries: Arc<Mutex<BTreeMap<String, Vec<u8>>>>,
    saves: Arc<AtomicUsize>,
}

impl SharedMemDraftStorage {
    fn save_count(&self) -> usize { self.saves.load(Ordering::SeqCst) }
}

impl FormDraftStorage for SharedMemDraftStorage {
    fn load_draft(&self, key: &str) -> Option<Vec<u8>> {
        self.entries.lock().ok()?.get(key).cloned()
    }
    fn save_draft(&mut self, key: &str, bytes: &[u8]) -> Result<(), FormDraftError> {
        self.saves.fetch_add(1, Ordering::SeqCst);
        self.entries.lock().expect("lock").insert(key.to_owned(), bytes.to_vec());
        Ok(())
    }
    fn clear_draft(&mut self, key: &str) {
        self.entries.lock().expect("lock").remove(key);
    }
    fn compare_and_save_draft(
        &mut self,
        key: &str,
        bytes: &[u8],
        allow: &mut dyn FnMut(Option<&[u8]>) -> bool,
    ) -> Result<bool, FormDraftError> {
        let mut map = self.entries.lock().expect("lock");
        if !allow(map.get(key).map(Vec::as_slice)) {
            return Ok(false);
        }
        self.saves.fetch_add(1, Ordering::SeqCst);
        map.insert(key.to_owned(), bytes.to_vec());
        Ok(true)
    }
}

fn input_displayed_text(h: &UiHarness, test_id: &str) -> String {
    let id = h.find(test_id);
    h.surface
        .store()
        .try_row::<TextInput>(id)
        .map(|row| row.value().to_owned())
        .expect("TextInput row")
}

#[test]
fn mounted_boolean_checkbox_and_switch_stay_pristine_write_bool_and_submit() {
    let ctrl_slot: Rc<Cell<Option<LocalSignal<FormController>>>> = Rc::new(Cell::new(None));
    let ctrl_cap = Rc::clone(&ctrl_slot);

    let mut h = UiHarness::new(move || {
        let tos = LocalSignal::new(CheckboxState::Unchecked);
        let newsletter = LocalSignal::new(false);
        let row_ok = LocalSignal::new(CheckboxState::Unchecked);
        let row_extra = LocalSignal::new(CheckboxState::Unchecked);
        let ctrl = LocalSignal::new({
            let schema = FormSchema::new()
                .field(FieldSchema::boolean("tos").must_be_true())
                .field(FieldSchema::boolean("newsletter"))
                .field(FieldSchema::boolean("items[].ok").must_be_true())
                .field(FieldSchema::boolean("items[].extra").must_be_true());
            let mut c = FormController::new().with_schema(schema);
            let mut r0 = BTreeMap::new();
            r0.insert("sku".into(), DraftValue::Text("A".into()));
            r0.insert("ok".into(), DraftValue::Bool(false));
            c.register_array("items", vec![r0]);
            c
        });
        ctrl_cap.set(Some(ctrl));
        view! {
            ThemeProvider(theme: Theme::LIGHT) {
                Form(test_id: "typed-bool-form", controller: ctrl) {
                    Checkbox(test_id: "cb-tos", name: "tos", value: "accepted", checked: tos, label: "Terms", on_change: move |v: bool| tos.set(v.into()))
                    Switch(test_id: "sw-news", name: "newsletter", checked: newsletter, label: "Newsletter", on_change: move |v: bool| newsletter.set(v))
                    Checkbox(test_id: "cb-row-ok", name: "items[0].ok", checked: row_ok, label: "Row OK", on_change: move |v: bool| row_ok.set(v.into()))
                    Checkbox(test_id: "cb-row-extra", name: "items[0].extra", checked: row_extra, label: "Row Extra", on_change: move |v: bool| row_extra.set(v.into()))
                }
            }
        }
    });
    h.render();
    let ctrl = ctrl_slot.get().expect("ctrl");

    h.surface.run_in_runtime(|| {
        ctrl.with(|c| {
            assert!(!c.is_dirty() && c.can_pop(), "mounting typed Checkbox/Switch must keep form pristine");
            assert_eq!(c.typed_value("tos"), Some(DraftValue::Bool(false)));
            assert_eq!(c.typed_value("newsletter"), Some(DraftValue::Bool(false)));
            assert_eq!(c.typed_value("items[0].ok"), Some(DraftValue::Bool(false)));
            assert_eq!(c.typed_value("items[0].extra"), Some(DraftValue::Bool(false)));
        });
        ctrl.with_mut(|c| {
            assert!(c.validate_for_submit().is_none());
            assert!(c.visible_error("tos").is_some_and(|e| e.contains("must be accepted")));
            assert!(c.visible_error("items[0].ok").is_some_and(|e| e.contains("must be accepted")));
            assert!(c.visible_error("items[0].extra").is_some_and(|e| e.contains("must be accepted")));
        });
    });

    h.press("cb-tos");
    h.press("sw-news");
    h.press("cb-row-ok");
    h.press("cb-row-extra");

    h.surface.run_in_runtime(|| {
        ctrl.with_mut(|c| {
            assert!(c.is_dirty());
            assert_eq!(c.typed_value("tos"), Some(DraftValue::Bool(true)));
            assert_eq!(c.typed_value("newsletter"), Some(DraftValue::Bool(true)));
            assert_eq!(c.typed_value("items[0].ok"), Some(DraftValue::Bool(true)));
            assert_eq!(c.typed_value("items[0].extra"), Some(DraftValue::Bool(true)));
            let submitted = c.validate_for_submit().expect("valid typed boolean submission");
            assert_eq!(submitted.get("tos").map(String::as_str), Some("true"));
            assert_eq!(submitted.get("newsletter").map(String::as_str), Some("true"));
            assert_eq!(submitted.get("items[0].ok").map(String::as_str), Some("true"));
            assert_eq!(submitted.get("items[0].extra").map(String::as_str), Some("true"));
        });
    });
}

#[test]
fn native_checkbox_and_switch_custom_value_opt_out_restore_and_untyped_falsy_value() {
    let ctrl_slot: Rc<Cell<Option<LocalSignal<FormController>>>> = Rc::new(Cell::new(None));
    let cb_slot: Rc<Cell<Option<LocalSignal<CheckboxState>>>> = Rc::new(Cell::new(None));
    let sw_slot: Rc<Cell<Option<LocalSignal<bool>>>> = Rc::new(Cell::new(None));
    let untyped_slot: Rc<Cell<Option<LocalSignal<CheckboxState>>>> = Rc::new(Cell::new(None));
    let (ctrl_cap, cb_cap, sw_cap, untyped_cap) = (
        Rc::clone(&ctrl_slot),
        Rc::clone(&cb_slot),
        Rc::clone(&sw_slot),
        Rc::clone(&untyped_slot),
    );

    let mut h = UiHarness::new(move || {
        // Both typed boolean controls default to `true`, while the restored draft saved `false` (opt-out!).
        let cb_state = LocalSignal::new(CheckboxState::Checked);
        let sw_state = LocalSignal::new(true);
        // Untyped HTML checkbox with custom value `"0"` restored from draft `"0"` must restore CHECKED!
        let untyped_state = LocalSignal::new(CheckboxState::Unchecked);
        let ctrl = LocalSignal::new({
            let mut storage = MemoryFormDraftStorage::new();
            let mut fields = BTreeMap::new();
            fields.insert("tos".into(), DraftValue::Bool(false));
            fields.insert("marketing".into(), DraftValue::Bool(false));
            fields.insert("choice_zero".into(), DraftValue::Text("0".into()));
            let bytes = encode_typed_form_draft(
                &fields,
                DraftMetadata::default(),
                &DraftPolicy::default(),
            )
            .expect("encode");
            storage.save_draft("native-bool-restore", &bytes).expect("save");
            let schema = FormSchema::new()
                .field(FieldSchema::boolean("tos").with_default(DraftValue::Bool(true)))
                .field(FieldSchema::boolean("marketing").with_default(DraftValue::Bool(true)));
            let mut c = FormController::with_persistence("native-bool-restore", storage)
                .with_schema(schema);
            assert!(c.restore_draft());
            c
        });
        ctrl_cap.set(Some(ctrl));
        cb_cap.set(Some(cb_state));
        sw_cap.set(Some(sw_state));
        untyped_cap.set(Some(untyped_state));
        view! {
            ThemeProvider(theme: Theme::LIGHT) {
                Form(test_id: "native-bool-form", controller: ctrl) {
                    NativeCheckbox(test_id: "ncb-tos", name: "tos", value: "accepted", checked: cb_state, label: "TOS", on_change: move |v: bool| cb_state.set(v.into()))
                    NativeSwitch(test_id: "nsw-mkt", name: "marketing", value: "yes_please", checked: sw_state, label: "Marketing", on_change: move |v: bool| sw_state.set(v))
                    Checkbox(test_id: "cb-zero", name: "choice_zero", value: "0", checked: untyped_state, label: "Zero", on_change: move |v: bool| untyped_state.set(v.into()))
                }
            }
        }
    });
    h.render();
    let (ctrl, cb_state, sw_state, untyped_state) = (
        ctrl_slot.get().expect("ctrl"),
        cb_slot.get().expect("cb"),
        sw_slot.get().expect("sw"),
        untyped_slot.get().expect("untyped"),
    );

    h.surface.run_in_runtime(|| {
        assert_eq!(cb_state.get(), CheckboxState::Unchecked, "restored Bool(false) must opt out checked NativeCheckbox");
        assert!(!sw_state.get(), "restored Bool(false) must opt out checked NativeSwitch");
        assert_eq!(untyped_state.get(), CheckboxState::Checked, "untyped checkbox with value='0' must restore checked");
        ctrl.with(|c| {
            assert_eq!(c.typed_value("tos"), Some(DraftValue::Bool(false)));
            assert_eq!(c.typed_value("marketing"), Some(DraftValue::Bool(false)));
        });
        // Re-check both native controls -> custom values still write DraftValue::Bool(true) & submit cleanly!
        cb_state.set(CheckboxState::Checked);
        sw_state.set(true);
    });
    h.render();
    h.surface.run_in_runtime(|| {
        ctrl.with_mut(|c| {
            assert_eq!(c.typed_value("tos"), Some(DraftValue::Bool(true)));
            assert_eq!(c.typed_value("marketing"), Some(DraftValue::Bool(true)));
            assert!(c.validate_for_submit().is_some());
        });
    });
}

#[test]
fn typed_controls_char_by_char_decimal_negative_typing_and_raw_error_preservation() {
    let ctrl_slot: Rc<Cell<Option<LocalSignal<FormController>>>> = Rc::new(Cell::new(None));
    let slider_slot: Rc<Cell<Option<LocalSignal<f64>>>> = Rc::new(Cell::new(None));
    let (ctrl_cap, slider_cap) = (Rc::clone(&ctrl_slot), Rc::clone(&slider_slot));

    let mut h = UiHarness::new(move || {
        let slider_val = LocalSignal::new(2.5_f64);
        let ctrl = LocalSignal::new({
            let schema = FormSchema::new()
                .field(FieldSchema::integer("qty").required().min(1.0))
                .field(FieldSchema::number("rate").with_default(DraftValue::Float(2.5)).min(0.5))
                .field(FieldSchema::number("amount"))
                .field(FieldSchema::date("start_date").required())
                .field(FieldSchema::integer("items[].count").required().min(1.0))
                .field(FieldSchema::number("items[].price").min(-10.0))
                .field(FieldSchema::date("items[].due_date").required());
            let mut c = FormController::new().with_schema(schema);
            let mut r0 = BTreeMap::new();
            r0.insert("sku".into(), DraftValue::Text("A".into()));
            c.register_array("items", vec![r0]);
            c
        });
        ctrl_cap.set(Some(ctrl));
        slider_cap.set(Some(slider_val));
        view! {
            ThemeProvider(theme: Theme::LIGHT) {
                Form(test_id: "typed-fields-form", controller: ctrl) {
                    FormField(test_id: "f-qty", name: "qty", label: "Qty")
                    Slider(
                        test_id: "sl-rate",
                        name: "rate",
                        value: move || slider_val.get(),
                        min: 0.0,
                        max: 10.0,
                        step: 0.5,
                        on_change: move |v: f64| slider_val.set(v),
                    )
                    FormField(test_id: "f-amt", name: "amount", label: "Amount")
                    FormField(test_id: "f-date", name: "start_date", label: "Start Date")
                    FormField(test_id: "f-row-count", name: "items[0].count", label: "Count")
                    FormField(test_id: "f-row-price", name: "items[0].price", label: "Price")
                    FormField(test_id: "f-row-due", name: "items[0].due_date", label: "Due Date")
                }
            }
        }
    });
    h.render();
    let (ctrl, slider_val) = (ctrl_slot.get().expect("ctrl"), slider_slot.get().expect("slider"));

    h.surface.run_in_runtime(|| {
        ctrl.with(|c| {
            assert!(!c.is_dirty() && c.can_pop(), "mounting typed integer/number/date fields must stay pristine");
            assert_eq!(c.typed_value("rate"), Some(DraftValue::Float(2.5)));
            assert_eq!(c.typed_value("items[0].count"), Some(DraftValue::Null));
        });
    });

    // Character-by-character typing: "0" -> "0." -> "0.0" -> "0.05" (appending to rendered display!).
    for ch in ['0', '.', '0', '5'] {
        let next = format!("{}{}", input_displayed_text(&h, "f-amt"), ch);
        h.text_change("f-amt", &next);
    }
    assert_eq!(input_displayed_text(&h, "f-amt"), "0.05");
    h.surface.run_in_runtime(|| ctrl.with(|c| assert_eq!(c.float_value("amount"), Some(0.05))));

    // Character-by-character typing: "-" -> "-0" -> "-0." -> "-0.5" on array row price.
    for ch in ['-', '0', '.', '5'] {
        let next = format!("{}{}", input_displayed_text(&h, "f-row-price"), ch);
        h.text_change("f-row-price", &next);
    }
    assert_eq!(input_displayed_text(&h, "f-row-price"), "-0.5");
    h.surface.run_in_runtime(|| ctrl.with(|c| assert_eq!(c.float_value("items[0].price"), Some(-0.5))));

    // Typing "1.0" preserves raw "1.0" while focused, then formats canonically to "1" on blur.
    h.text_change("f-amt", "1.0");
    assert_eq!(input_displayed_text(&h, "f-amt"), "1.0");
    h.blur("f-amt");
    assert_eq!(input_displayed_text(&h, "f-amt"), "1");

    // Unparseable integer / date text preserves exact raw input & reports format error.
    h.text_change("f-qty", "12x");
    h.text_change("f-date", "2026-02-30");
    h.text_change("f-row-count", "abc");
    h.text_change("f-row-due", "not-a-date");
    h.surface.run_in_runtime(|| {
        ctrl.with_mut(|c| {
            assert_eq!(c.text_value("qty"), "12x");
            assert_eq!(c.text_value("start_date"), "2026-02-30");
            assert!(c.validate_for_submit().is_none());
            assert!(c.visible_error("qty").is_some_and(|e| e.contains("invalid format")));
            assert!(c.visible_error("start_date").is_some_and(|e| e.contains("invalid format")));
            assert!(c.visible_error("items[0].count").is_some_and(|e| e.contains("invalid format")));
            assert!(c.visible_error("items[0].due_date").is_some_and(|e| e.contains("invalid format")));
        });
    });

    // Valid edits coerce into Int / Float / Date and submit cleanly.
    h.text_change("f-qty", "4");
    h.surface.run_in_runtime(|| slider_val.set(7.5));
    h.render();
    h.text_change("f-date", "2026-06-15");
    h.text_change("f-row-count", "3");
    h.text_change("f-row-due", "2026-12-01");
    h.surface.run_in_runtime(|| {
        ctrl.with_mut(|c| {
            assert_eq!(c.int_value("qty"), Some(4));
            assert_eq!(c.float_value("rate"), Some(7.5));
            assert_eq!(c.date_value("start_date"), Some(CivilDate { year: 2026, month: 6, day: 15 }));
            assert_eq!(c.int_value("items[0].count"), Some(3));
            assert_eq!(c.date_value("items[0].due_date"), Some(CivilDate { year: 2026, month: 12, day: 1 }));
            assert!(c.validate_for_submit().is_some());
        });
    });
}

#[test]
fn schema_attachment_converts_baselines_and_select_null_stays_pristine() {
    let ctrl_slot: Rc<Cell<Option<LocalSignal<FormController>>>> = Rc::new(Cell::new(None));
    let ctrl_cap = Rc::clone(&ctrl_slot);

    let mut h = UiHarness::new(move || {
        let plan = LocalSignal::new(Some("pro".to_owned()));
        let empty_choice = LocalSignal::new(None::<String>);
        let ctrl = LocalSignal::new({
            // enum_of with Text default converts to DraftValue::Enum("pro") automatically.
            let schema = FormSchema::new().field(
                FieldSchema::enum_of("plan", ["free", "pro"])
                    .with_default(DraftValue::Text("pro".into())),
            );
            let mut c = FormController::new().with_schema(schema);
            c.register_typed_field("category", DraftValue::Null);
            c
        });
        ctrl_cap.set(Some(ctrl));
        let plan_opts = vec![ListOption::new("free", "Free"), ListOption::new("pro", "Pro")];
        let cat_opts = vec![ListOption::new("a", "A")];
        view! {
            ThemeProvider(theme: Theme::LIGHT) {
                Form(test_id: "schema-conv-form", controller: ctrl) {
                    Select(
                        test_id: "sel-plan",
                        name: "plan",
                        options: plan_opts,
                        value: OptTextProp::Derived(Box::new(move || plan.get().map(Cow::Owned))),
                        on_change: move |v: String| plan.set(Some(v)),
                    )
                    Select(
                        test_id: "sel-cat",
                        name: "category",
                        options: cat_opts,
                        value: OptTextProp::Derived(Box::new(move || empty_choice.get().map(Cow::Owned))),
                        on_change: move |v: String| empty_choice.set(Some(v)),
                    )
                    FormField(test_id: "f-late-int", name: "late_int", label: "Late Int")
                }
            }
        }
    });
    h.render();
    let ctrl = ctrl_slot.get().expect("ctrl");

    h.surface.run_in_runtime(|| {
        ctrl.with_mut(|c| {
            assert!(!c.is_dirty() && c.can_pop(), "Select on enum default and Null cell must stay pristine");
            assert_eq!(c.typed_value("plan"), Some(DraftValue::Enum("pro".into())));
            assert_eq!(c.typed_value("category"), Some(DraftValue::Null));

            // Attaching an optional integer schema AFTER mount converts untouched Text("") -> Null cleanly.
            c.set_schema(Some(
                FormSchema::new()
                    .field(FieldSchema::enum_of("plan", ["free", "pro"]).with_default(DraftValue::Text("pro".into())))
                    .field(FieldSchema::integer("late_int")),
            ));
            assert!(!c.is_dirty(), "post-mount schema attachment must keep untouched form pristine");
            assert_eq!(c.typed_value("late_int"), Some(DraftValue::Null));
            assert!(c.validate_for_submit().is_some(), "untouched optional integer must NOT fail format validation");
        });
    });
}

#[test]
fn conditional_array_subfield_mount_ownership_survives_draft_restore_and_submit() {
    // Part A: edit -> persist -> reopen/restore -> mount -> revert -> reset -> submit -> unmount.
    let storage = SharedMemDraftStorage::default();
    {
        let mut c1 = FormController::with_persistence("cond-draft", storage.clone());
        let mut r0 = BTreeMap::new();
        r0.insert("sku".into(), DraftValue::Text("A".into()));
        c1.register_array("items", vec![r0]);
        c1.ensure_text_field("items[0].note", "init");
        c1.set_text("items[0].note", "saved note");
    }
    assert!(storage.load_draft("cond-draft").is_some(), "draft saved before reopen");

    let reopen_storage = storage.clone();
    let ctrl_slot: Rc<Cell<Option<LocalSignal<FormController>>>> = Rc::new(Cell::new(None));
    let show_slot: Rc<Cell<Option<LocalSignal<bool>>>> = Rc::new(Cell::new(None));
    let (ctrl_cap, show_cap) = (Rc::clone(&ctrl_slot), Rc::clone(&show_slot));

    let mut h = UiHarness::new(move || {
        let show_note = LocalSignal::new(true);
        let ctrl = LocalSignal::new({
            let mut c = FormController::with_persistence("cond-draft", reopen_storage.clone());
            let mut r0 = BTreeMap::new();
            r0.insert("sku".into(), DraftValue::Text("A".into()));
            c.register_array("items", vec![r0]);
            assert!(c.restore_draft());
            c
        });
        ctrl_cap.set(Some(ctrl));
        show_cap.set(Some(show_note));
        view! {
            ThemeProvider(theme: Theme::LIGHT) {
                Form(test_id: "cond-arr-form", controller: ctrl) {
                    {Show::new(show_note, move || {
                        FormField::builder()
                            .test_id("f-note")
                            .name("items[0].note")
                            .initial_value("init")
                            .label("Note")
                            .build()
                    })}
                }
            }
        }
    });
    h.render();
    let (ctrl, show_note) = (ctrl_slot.get().expect("ctrl"), show_slot.get().expect("show"));

    // 1. Restored draft value is preserved on mount, and reverting to "init" makes it clean!
    h.surface.run_in_runtime(|| {
        ctrl.with(|c| {
            assert_eq!(c.text_value("items[0].note"), "saved note");
            assert!(c.is_dirty());
        });
    });
    h.text_change("f-note", "init");
    h.surface.run_in_runtime(|| {
        ctrl.with(|c| assert!(!c.is_dirty() && c.can_pop(), "reverting restored conditional cell to initial must be clean"));
    });

    // 2. Edit -> reset() keeps mounted cell at "init" (does NOT delete it!).
    h.text_change("f-note", "temp edit");
    h.surface.run_in_runtime(|| {
        ctrl.with_mut(|c| {
            c.reset();
            assert!(!c.is_dirty() && c.can_pop());
            assert_eq!(c.typed_value("items[0].note"), Some(DraftValue::Text("init".into())));
        });
    });

    // 3. Edit -> submit succeeded -> conditional unmount stays clean AND writes NO new active draft!
    h.text_change("f-note", "committed note");
    h.surface.run_in_runtime(|| {
        ctrl.with_mut(|c| {
            assert!(c.validate_for_submit().is_some());
            c.mark_submit_succeeded();
            assert!(!c.is_dirty());
        });
    });
    let saves_after_submit = storage.save_count();
    h.surface.run_in_runtime(|| show_note.set(false));
    h.render();
    h.surface.run_in_runtime(|| {
        ctrl.with(|c| {
            assert!(!c.is_dirty() && c.can_pop(), "unmounting conditional array cell after submit must stay pristine");
            assert_eq!(c.typed_value("items[0].note"), None);
            assert!(!c.has_restored_draft());
        });
    });
    // Ensure hiding the conditional field after submit did NOT persist an active draft!
    let mut reopened = FormController::with_persistence("cond-draft", storage.clone());
    assert!(!reopened.restore_draft(), "no active draft may exist after post-submit conditional unmount");
    assert!(storage.save_count() <= saves_after_submit + 1, "no dirty draft write on post-submit unmount");
}

#[test]
fn pass13_validator_carryover_null_baselines_pushed_row_coercion_and_disabled_native_bool() {
    // 1. Existing text validator survives String -> typed promotion (schema attach & set_typed).
    let mut vc = FormController::new();
    vc.register_text_field("plan", "free");
    assert!(vc.add_text_validator("plan", |s| {
        if s == "blocked" { Err("Plan is blocked".into()) } else { Ok(()) }
    }));
    vc.set_schema(Some(
        FormSchema::new().field(FieldSchema::enum_of("plan", ["free", "pro", "blocked"])),
    ));
    vc.set_text("plan", "blocked");
    assert!(vc.validate_for_submit().is_none(), "promoted text validator must still reject invalid submit");
    assert_eq!(vc.visible_error("plan"), Some("Plan is blocked"));

    // 2. Schema change to Text converts Int(5) -> Text("5"), and pushed row live cells coerce too.
    let mut tc = FormController::new().with_schema(
        FormSchema::new()
            .field(FieldSchema::integer("count").with_default(DraftValue::Int(5)))
            .field(FieldSchema::integer("items[].qty")),
    );
    tc.register_array("items", vec![]);
    let mut pushed = BTreeMap::new();
    pushed.insert("qty".into(), DraftValue::Text("7".into()));
    tc.push_array_row("items", pushed);
    assert_eq!(tc.typed_value("items[0].qty"), Some(DraftValue::Int(7)));
    tc.set_schema(Some(FormSchema::new().field(FieldSchema::text("count"))));
    assert_eq!(tc.typed_value("count"), Some(DraftValue::Text("5".into())));

    // 3. Clearing an untyped text field with DraftValue::Null baseline restores Null & clean state.
    let mut nc = FormController::new();
    nc.register_typed_field("note", DraftValue::Null);
    nc.set_text("note", "hello");
    assert!(nc.is_dirty());
    nc.set_text("note", "");
    assert_eq!(nc.typed_value("note"), Some(DraftValue::Null));
    assert!(!nc.is_dirty() && nc.can_pop());

    // 4. Null-baseline Checkbox check -> uncheck returns to Null/clean; disable -> submit omits
    //    disabled NativeCheckbox/NativeSwitch/FormField -> re-enable stays pristine & submits!
    let ctrl_slot: Rc<Cell<Option<LocalSignal<FormController>>>> = Rc::new(Cell::new(None));
    let dis_slot: Rc<Cell<Option<LocalSignal<bool>>>> = Rc::new(Cell::new(None));
    let (ctrl_cap, dis_cap) = (Rc::clone(&ctrl_slot), Rc::clone(&dis_slot));
    let mut h = UiHarness::new(move || {
        let ok_state = LocalSignal::new(CheckboxState::Unchecked);
        let is_dis = LocalSignal::new(true);
        let ctrl = LocalSignal::new({
            let schema = FormSchema::new()
                .field(FieldSchema::boolean("locked").with_default(DraftValue::Bool(true)))
                .field(FieldSchema::boolean("sw_locked").with_default(DraftValue::Bool(true)))
                .field(FieldSchema::boolean("items[].ok"));
            let mut c = FormController::new().with_schema(schema);
            c.register_text_field("readonly_code", "X1");
            let mut r0 = BTreeMap::new();
            r0.insert("ok".into(), DraftValue::Null);
            c.register_array("items", vec![r0]);
            c
        });
        ctrl_cap.set(Some(ctrl));
        dis_cap.set(Some(is_dis));
        view! {
            ThemeProvider(theme: Theme::LIGHT) {
                Form(test_id: "null-disabled-form", controller: ctrl) {
                    Checkbox(test_id: "cb-null-ok", name: "items[0].ok", checked: ok_state, label: "OK", on_change: move |v: bool| ok_state.set(v.into()))
                    NativeCheckbox(test_id: "ncb-locked", name: "locked", checked: CheckboxState::Checked, disabled: move || is_dis.get(), label: "Locked")
                    NativeSwitch(test_id: "nsw-locked", name: "sw_locked", checked: true, disabled: move || is_dis.get(), label: "SwLocked")
                    FormField(test_id: "f-code", name: "readonly_code", disabled: move || is_dis.get(), label: "Code")
                }
            }
        }
    });
    h.render();
    let (ctrl, is_dis) = (ctrl_slot.get().expect("ctrl"), dis_slot.get().expect("dis"));
    h.surface.run_in_runtime(|| {
        ctrl.with_mut(|c| {
            assert!(!c.is_dirty() && c.can_pop(), "unchecked Null checkbox & disabled controls stay pristine");
            assert_eq!(c.typed_value("items[0].ok"), Some(DraftValue::Null));
            assert_eq!(c.typed_value("locked"), Some(DraftValue::Bool(true)));
            assert_eq!(c.typed_value("sw_locked"), Some(DraftValue::Bool(true)));
            let vals = c.validate_for_submit().expect("submit while disabled");
            assert!(!vals.contains_key("locked") && !vals.contains_key("sw_locked") && !vals.contains_key("readonly_code"));
        });
    });
    // Check -> uncheck Null-baseline checkbox returns to DraftValue::Null & pristine.
    h.press("cb-null-ok");
    h.surface.run_in_runtime(|| ctrl.with(|c| assert!(c.is_dirty() && c.typed_value("items[0].ok") == Some(DraftValue::Bool(true)))));
    h.press("cb-null-ok");
    h.surface.run_in_runtime(|| ctrl.with(|c| assert!(!c.is_dirty() && c.typed_value("items[0].ok") == Some(DraftValue::Null))));
    // Re-enable disabled controls -> still pristine and now included in submission!
    h.surface.run_in_runtime(|| is_dis.set(false));
    h.render();
    h.surface.run_in_runtime(|| {
        ctrl.with_mut(|c| {
            assert!(!c.is_dirty() && c.can_pop());
            let vals = c.validate_for_submit().expect("submit after re-enable");
            assert_eq!(vals.get("locked").map(String::as_str), Some("true"));
            assert_eq!(vals.get("sw_locked").map(String::as_str), Some("true"));
            assert_eq!(vals.get("readonly_code").map(String::as_str), Some("X1"));
        });
    });
}

#[test]
fn field_array_is_row_dirty_matches_reconciled_baseline_after_schema_default_replacement() {
    let mut ctrl = FormController::new().with_schema(
        FormSchema::new().field(
            FieldSchema::text("items[0].tier").with_default(DraftValue::Text("A".into())),
        ),
    );
    ctrl.register_array("items", vec![BTreeMap::new()]);
    let row0 = ctrl.array("items").expect("items").row_ids()[0];
    assert!(!ctrl.array("items").expect("items").is_row_dirty(row0));

    ctrl.set_text("items[0].tier", "CUSTOM");
    assert!(ctrl.array("items").expect("items").is_row_dirty(row0));

    ctrl.set_schema(Some(FormSchema::new().field(
        FieldSchema::text("items[0].tier").with_default(DraftValue::Text("B".into())),
    )));
    ctrl.set_text("items[0].tier", "A");
    assert!(
        ctrl.array("items").expect("items").is_row_dirty(row0),
        "is_row_dirty must agree with FieldArrayState::is_dirty when baseline changed to 'B'"
    );
    ctrl.set_text("items[0].tier", "B");
    assert!(
        !ctrl.array("items").expect("items").is_row_dirty(row0),
        "is_row_dirty must clear when live cell matches reconciled baseline 'B'"
    );
}
