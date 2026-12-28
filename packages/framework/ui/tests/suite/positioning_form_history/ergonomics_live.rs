//! Live UI integration tests for Form Ergonomics: bare vs configured caption geometry,
//! IME composition overflow + commit, form-scoped focus+scroll skipping disabled/hidden/closed
//! fields, dynamic focus-target key rebinding on swap, claimed `FieldRef` array row moves,
//! deterministic LTR/RTL/ReducedMotion shake progression, and live `<Form>` cross-tab sync.

use std::cell::{Cell, RefCell};
use std::collections::BTreeMap;
use std::rc::Rc;
use std::sync::atomic::{AtomicU64, Ordering};

use nativeview_abi::{
    EventBatchBuf, FrameId, LayoutEventInput, ScrollEventInput, SurfaceId, TimestampUs,
};
use nativeview_backend_headless::HeadlessBackend;
use nativeview_engine::ext::frame::set_work_clock;
use nativeview_interop::traits::{Locale, ReducedMotion};
use nativeview_reactive::{LocalSignal, Signal};
use nativeview_tables::tables::{
    Accessibility, AriaRelations, Display, FocusRequestToken, Interaction, Layout, Overlay,
    OverlayFlags, Scroll, ScrollAxes, Transform, Visibility,
};
use nativeview_tables::TestIdExt;
use nativeview_text_input::TextInputEventBufExt;
use crate::common::UiHarness;
use nativeview_text_input::TextInput;
use nativeview_ui::{
    decode_typed_form_draft, encode_typed_form_draft_with_arrays, load_typed_draft_with_ttl,
    Checkbox, CheckboxState, DraftMetadata, DraftPolicy, DraftValue, FieldSchema, Form,
    FormController, FormDraftStorage, FormDraftSyncHub, FormField, FormSchema, FormSubmitButton,
    Input, MemoryFormDraftStorage, Switch, TextInputEvent, Theme, ThemeProvider, TypedStyle,
};
use nativeview_view::{
    table_effect, view, AnyView, Node, Prop, ReactiveSurface, ScrollProps, Text, TraitValueScope,
};

static TEST_WORK_CLOCK_US: AtomicU64 = AtomicU64::new(1_000_000);

fn test_work_clock_fn() -> u64 { TEST_WORK_CLOCK_US.load(Ordering::SeqCst) }

struct WorkClockGuard(Option<fn() -> u64>);
impl WorkClockGuard {
    fn install(initial_us: u64) -> Self {
        TEST_WORK_CLOCK_US.store(initial_us, Ordering::SeqCst);
        Self(set_work_clock(Some(test_work_clock_fn)))
    }
}
impl Drop for WorkClockGuard {
    fn drop(&mut self) { let _ = set_work_clock(self.0); }
}

#[test]
fn live_ui_caption_geometry_ime_form_scoped_focus_scroll_rebind_and_array_move() {
    let val_slot: Rc<Cell<Option<Signal<String>>>> = Rc::new(Cell::new(None));
    let arr_ctrl_slot: Rc<Cell<Option<LocalSignal<FormController>>>> = Rc::new(Cell::new(None));
    let swap_b_slot: Rc<Cell<Option<Signal<bool>>>> = Rc::new(Cell::new(None));
    let (val_cap, arr_cap, swap_cap) = (Rc::clone(&val_slot), Rc::clone(&arr_ctrl_slot), Rc::clone(&swap_b_slot));

    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
        let text = Signal::new(String::from("ok"));
        let swap_b = Signal::new(false);
        val_cap.set(Some(text));
        swap_cap.set(Some(swap_b));

        // Form A and Form B share identical field name `"email"` to verify strict form scoping.
        let ctrl_a = LocalSignal::new({
            let mut c = FormController::new();
            c.register_text_field("email", "");
            c.add_text_validator("email", |v| if v.is_empty() { Err("A required".into()) } else { Ok(()) });
            c
        });
        let ctrl_b = LocalSignal::new({
            let mut c = FormController::new();
            c.register_text_field("email", "");
            c.add_text_validator("email", |v| if v.is_empty() { Err("B required".into()) } else { Ok(()) });
            c
        });

        let ctrl_scroll = LocalSignal::new({
            let mut c = FormController::new();
            for name in ["disabled_bad", "display_none_bad", "vis_hidden_bad", "closed_overlay_bad", "eligible_bad"] {
                c.register_text_field(name, "");
                c.add_text_validator(name, |v| if v.is_empty() { Err("Required".into()) } else { Ok(()) });
            }
            c
        });

        let ctrl_arr = LocalSignal::new({
            let mut c = FormController::new();
            let mut r0 = BTreeMap::new();
            r0.insert("sku".to_owned(), DraftValue::from("ROW-0"));
            let mut r1 = BTreeMap::new();
            r1.insert("sku".to_owned(), DraftValue::from("ROW-1"));
            c.register_array("items", vec![r0, r1]);
            c
        });
        // Second array controller with a DIFFERENT row ID (row ID = 2 after removing row 1) to
        // verify dynamic FocusScrollController key rebinding on controller swap!
        let ctrl_arr_b = LocalSignal::new({
            let mut c = FormController::new();
            let mut r0 = BTreeMap::new();
            r0.insert("sku".to_owned(), DraftValue::from(""));
            let mut r1 = BTreeMap::new();
            r1.insert("sku".to_owned(), DraftValue::from(""));
            c.register_array("items", vec![r0, r1]);
            c.remove_array_row("items", 0); // remaining row at index 0 has ArrayRowId(2)!
            c.array_mut("items").unwrap().add_subfield_validator("sku", |v| {
                if v.is_empty() { Err("SKU required".into()) } else { Ok(()) }
            });
            c
        });
        arr_cap.set(Some(ctrl_arr));

        TraitValueScope::<ReducedMotion, _>::new(
            false,
            ThemeProvider::builder()
                .theme(Theme::LIGHT)
                .children(AnyView::new((
                    Input::builder().id("bare-in").test_id("bare-in").value("hi").build(),
                    Input::builder()
                        .id("ime-in").test_id("ime-in").label("Bio").helper_text("Max 5")
                        .value(move || text.get()).max_length(5u16).overflow_tolerant_max_length(true).build(),
                    Form::builder()
                        .test_id("form-a").controller(ctrl_a)
                        .children(AnyView::new(FormField::builder().name("email").test_id("form-a-email").label("Email A").build()))
                        .build(),
                    Form::builder()
                        .test_id("form-b").controller(ctrl_b)
                        .children(AnyView::new((
                            FormField::builder().name("email").test_id("form-b-email").label("Email B").build(),
                            FormSubmitButton::builder().test_id("form-b-submit").children(AnyView::new(Text("B"))).build(),
                        )))
                        .build(),
                    Node::new()
                        .test_id("scroll-anc")
                        .with(ScrollProps::new().axes(ScrollAxes::Vertical))
                        .child(
                            Form::builder()
                                .test_id("scroll-form").controller(ctrl_scroll)
                                .children(AnyView::new((
                                    FormField::builder().name("disabled_bad").test_id("f-disabled").disabled(true).build(),
                                    FormField::builder().name("display_none_bad").test_id("f-dnone").nv_style(TypedStyle::new().display(Display::None)).build(),
                                    FormField::builder().name("vis_hidden_bad").test_id("f-vhidden").nv_style(TypedStyle::new().visibility(Visibility::Hidden)).build(),
                                    Node::new()
                                        .with(table_effect(Prop::Static(true), |tx, n, _: &bool| {
                                            tx.edit::<Overlay>(n).options(OverlayFlags::empty());
                                        }))
                                        .child(FormField::builder().name("closed_overlay_bad").test_id("f-closed").build()),
                                    FormField::builder().name("eligible_bad").test_id("f-eligible").build(),
                                    FormSubmitButton::builder().test_id("f-submit").children(AnyView::new(Text("Save"))).build(),
                                )))
                                .build(),
                        ),
                    Form::builder()
                        .test_id("arr-form")
                        .controller(move || if swap_b.get() { ctrl_arr_b } else { ctrl_arr })
                        .children(AnyView::new((
                            FormField::builder().name("items[0].sku").test_id("arr-f0").build(),
                            FormField::builder().name("items[1].sku").test_id("arr-f1").build(),
                            FormSubmitButton::builder().test_id("arr-submit").children(AnyView::new(Text("S"))).build(),
                        )))
                        .build(),
                )))
                .build(),
        )
    });
    let mut headless = HeadlessBackend::new();
    surface.commit_to(FrameId(1), &mut headless).unwrap();

    // 1. Bare Input omits caption slot (input leaf is the last child); helper-configured Input reserves positive min_height!
    let bare_node = surface.store().get_by_test_id("bare-in").unwrap();
    let bare_root = surface.store().parent(bare_node).unwrap();
    assert_eq!(surface.store().children(bare_root).last(), Some(&bare_node), "bare Input must omit field-caption-slot");

    let ime_node = surface.store().get_by_test_id("ime-in").unwrap();
    let ime_root = surface.store().parent(ime_node).unwrap();
    let ime_caption = *surface.store().children(ime_root).last().unwrap();
    assert_ne!(ime_caption, ime_node);
    assert!(
        surface.store().try_row::<Layout>(ime_caption).is_some_and(|l| l.min_height().positive_points_or(0.0) > 0.0),
        "helper-configured Input must reserve positive single-line caption min_height"
    );

    // 2. Label press focuses leaf; IME composition defers max_length until end.
    let lbl = surface.store().get_by_test_id("ime-in-label").unwrap();
    let mut batch = EventBatchBuf::new();
    batch.push_press(SurfaceId::ROOT, lbl, TimestampUs(1), 0.0, 0.0);
    surface.dispatch_events(batch.as_validated());
    surface.commit_to(FrameId(2), &mut headless).unwrap();
    assert_eq!(surface.store().try_row::<Interaction>(ime_node).unwrap().focus_request(), FocusRequestToken::A);

    let text = val_slot.get().unwrap();
    batch.clear();
    batch.push_composition(SurfaceId::ROOT, ime_node, TimestampUs(2), TextInputEvent::CompositionStart, "nihongonyuuryoku");
    surface.dispatch_events(batch.as_validated());
    surface.run_in_runtime(|| text.set("nihongonyuuryoku".into()));
    surface.commit_to(FrameId(3), &mut headless).unwrap();
    assert!(!surface.store().try_row::<Accessibility>(ime_node).unwrap().invalid());

    batch.clear();
    batch.push_composition(SurfaceId::ROOT, ime_node, TimestampUs(3), TextInputEvent::CompositionEnd, "nihongonyuuryoku");
    surface.dispatch_events(batch.as_validated());
    surface.commit_to(FrameId(4), &mut headless).unwrap();
    assert!(surface.store().try_row::<Accessibility>(ime_node).unwrap().invalid());
    let desc = surface
        .store()
        .try_row::<Accessibility>(ime_node)
        .and_then(|a| surface.store().resource::<AriaRelations>(a.relations()))
        .map(|r| r.described_by().to_owned());
    assert_eq!(desc.as_deref(), Some("ime-in-error"));

    // 3. Duplicate-name sibling forms: rejecting Form B focuses ONLY Form B's email!
    let form_a_email = surface.store().get_by_test_id("form-a-email").unwrap();
    let form_b_email = surface.store().get_by_test_id("form-b-email").unwrap();
    let form_b_submit = surface.store().get_by_test_id("form-b-submit").unwrap();
    batch.clear();
    batch.push_press(SurfaceId::ROOT, form_b_submit, TimestampUs(4), 0.0, 0.0);
    surface.dispatch_events(batch.as_validated());
    surface.commit_to(FrameId(5), &mut headless).unwrap();
    assert_eq!(surface.store().try_row::<Interaction>(form_a_email).unwrap().focus_request(), FocusRequestToken::None);
    assert_eq!(surface.store().try_row::<Interaction>(form_b_email).unwrap().focus_request(), FocusRequestToken::A);

    // 4. Trigger rejected submit FIRST so `into_view` subscribes target -> deliver target layout ->
    //    commit (subscribes scroll ancestor) -> deliver ancestor layout + scroll metrics -> commit!
    let scroll_anc = surface.store().get_by_test_id("scroll-anc").unwrap();
    let f_disabled = surface.store().get_by_test_id("f-disabled").unwrap();
    let f_dnone = surface.store().get_by_test_id("f-dnone").unwrap();
    let f_vhidden = surface.store().get_by_test_id("f-vhidden").unwrap();
    let f_closed = surface.store().get_by_test_id("f-closed").unwrap();
    let f_eligible = surface.store().get_by_test_id("f-eligible").unwrap();
    let f_submit = surface.store().get_by_test_id("f-submit").unwrap();

    batch.clear();
    batch.push_press(SurfaceId::ROOT, f_submit, TimestampUs(5), 0.0, 0.0);
    surface.dispatch_events(batch.as_validated());
    surface.commit_to(FrameId(6), &mut headless).unwrap();

    batch.clear();
    batch.push_layout(LayoutEventInput {
        surface: SurfaceId::ROOT, node: f_eligible, timestamp: TimestampUs(6),
        x: 0.0, y: 420.0, width: 360.0, height: 40.0,
    });
    surface.dispatch_events(batch.as_validated());
    surface.commit_to(FrameId(7), &mut headless).unwrap();

    batch.clear();
    batch.push_layout(LayoutEventInput {
        surface: SurfaceId::ROOT, node: scroll_anc, timestamp: TimestampUs(7),
        x: 0.0, y: 0.0, width: 400.0, height: 200.0,
    });
    batch.push_scroll(ScrollEventInput {
        surface: SurfaceId::ROOT, node: scroll_anc, timestamp: TimestampUs(7),
        x: 0.0, y: 0.0, content_width: 400.0, content_height: 800.0,
    });
    surface.dispatch_events(batch.as_validated());
    surface.commit_to(FrameId(8), &mut headless).unwrap();

    for skipped in [f_disabled, f_dnone, f_vhidden, f_closed] {
        assert_eq!(surface.store().try_row::<Interaction>(skipped).unwrap().focus_request(), FocusRequestToken::None);
    }
    assert_eq!(surface.store().try_row::<Interaction>(f_eligible).unwrap().focus_request(), FocusRequestToken::A);
    let scroll_row = surface.store().try_row::<Scroll>(scroll_anc).unwrap();
    assert!(scroll_row.requested_scroll_seq() > 0, "rejected submit must request scroll-into-view");
    assert!(scroll_row.requested_scroll_y().is_some_and(|y| y > 0.0), "scroll offset must be positive");

    // 5. Claimed FieldRef binding across array row move + dynamic focus target key rebinding on swap!
    let ctrl_arr = arr_ctrl_slot.get().unwrap();
    let arr_f0 = surface.store().get_by_test_id("arr-f0").unwrap();
    let arr_submit = surface.store().get_by_test_id("arr-submit").unwrap();
    surface.run_in_runtime(|| assert!(ctrl_arr.with_mut(|c| c.move_array_row("items", 0, 1))));
    surface.commit_to(FrameId(9), &mut headless).unwrap();

    batch.clear();
    batch.push_text_change(SurfaceId::ROOT, arr_f0, TimestampUs(9), "ROW-0-MOVED");
    surface.dispatch_events(batch.as_validated());
    surface.commit_to(FrameId(10), &mut headless).unwrap();
    surface.run_in_runtime(|| {
        assert_eq!(ctrl_arr.with(|c| c.text_value("items[0].sku")), "ROW-1");
        assert_eq!(ctrl_arr.with(|c| c.text_value("items[1].sku")), "ROW-0-MOVED");
    });

    // Swap arr-form to ctrl_arr_b (whose index-0 row has ArrayRowId(2)!) -> dynamic focus key
    // rebinds arr-f0 from "a:items#1:sku" to "a:items#2:sku", so rejecting focuses arr-f0!
    surface.run_in_runtime(|| swap_b_slot.get().unwrap().set(true));
    surface.commit_to(FrameId(11), &mut headless).unwrap();
    batch.clear();
    batch.push_press(SurfaceId::ROOT, arr_submit, TimestampUs(11), 0.0, 0.0);
    surface.dispatch_events(batch.as_validated());
    surface.commit_to(FrameId(12), &mut headless).unwrap();
    assert_eq!(surface.store().try_row::<Interaction>(arr_f0).unwrap().focus_request(), FocusRequestToken::A);
}

#[test]
fn live_form_rtl_shake_frame_progression_repeat_reject_and_reduced_motion() {
    let _clock_guard = WorkClockGuard::install(1_000_000);
    let locale_slot: Rc<Cell<Option<LocalSignal<Locale>>>> = Rc::new(Cell::new(None));
    let reduced_slot: Rc<Cell<Option<Signal<bool>>>> = Rc::new(Cell::new(None));
    let (loc_cap, red_cap) = (Rc::clone(&locale_slot), Rc::clone(&reduced_slot));

    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
        let locale = LocalSignal::new(Locale::EN_US);
        let reduced = Signal::new(false);
        loc_cap.set(Some(locale));
        red_cap.set(Some(reduced));
        let ctrl = LocalSignal::new({
            let mut c = FormController::new();
            c.register_text_field("code", "");
            c.add_text_validator("code", |_| Err("Invalid".into()));
            c
        });

        TraitValueScope::<Locale, _>::new(
            move || locale.get(),
            TraitValueScope::<ReducedMotion, _>::new(
                reduced,
                ThemeProvider::builder()
                    .theme(Theme::LIGHT)
                    .children(AnyView::new(
                        Form::builder()
                            .test_id("shake-form").controller(ctrl)
                            .children(AnyView::new((
                                FormField::builder().name("code").test_id("shake-code").build(),
                                FormSubmitButton::builder().test_id("shake-submit").children(AnyView::new(Text("Go"))).build(),
                            )))
                            .build(),
                    ))
                    .build(),
            ),
        )
    });
    let mut headless = HeadlessBackend::new();
    surface.commit_to(FrameId(1), &mut headless).unwrap();

    let form_node = surface.store().get_by_test_id("shake-form").unwrap();
    let submit_btn = surface.store().get_by_test_id("shake-submit").unwrap();
    let locale = locale_slot.get().unwrap();
    let reduced = reduced_slot.get().unwrap();

    let mut batch = EventBatchBuf::new();
    batch.push_press(SurfaceId::ROOT, submit_btn, TimestampUs(1), 0.0, 0.0);
    surface.dispatch_events(batch.as_validated());
    TEST_WORK_CLOCK_US.store(1_030_000, Ordering::SeqCst);
    surface.tick(1_030);
    surface.commit_to(FrameId(2), &mut headless).unwrap();
    surface.commit_to(FrameId(3), &mut headless).unwrap();
    let ltr_x = surface.store().try_row::<Transform>(form_node).map_or(0.0, |t| t.translate_x());
    assert!(ltr_x.abs() > 0.1, "LTR shake must produce non-zero translate_x (got {ltr_x})");

    surface.run_in_runtime(|| locale.set(Locale::new("ar")));
    TEST_WORK_CLOCK_US.store(2_000_000, Ordering::SeqCst);
    surface.tick(2_000);
    surface.commit_to(FrameId(4), &mut headless).unwrap();
    assert_eq!(surface.store().try_row::<Transform>(form_node).map_or(0.0, |t| t.translate_x()), 0.0);
    batch.clear();
    batch.push_press(SurfaceId::ROOT, submit_btn, TimestampUs(2), 0.0, 0.0);
    surface.dispatch_events(batch.as_validated());
    TEST_WORK_CLOCK_US.store(2_030_000, Ordering::SeqCst);
    surface.tick(2_030);
    surface.commit_to(FrameId(5), &mut headless).unwrap();
    surface.commit_to(FrameId(6), &mut headless).unwrap();
    let rtl_x = surface.store().try_row::<Transform>(form_node).map_or(0.0, |t| t.translate_x());
    assert!(ltr_x * rtl_x < 0.0, "RTL shake must mirror LTR direction (ltr_x={ltr_x}, rtl_x={rtl_x})");

    surface.run_in_runtime(|| reduced.set(true));
    surface.commit_to(FrameId(7), &mut headless).unwrap();
    assert_eq!(surface.store().try_row::<Transform>(form_node).map_or(0.0, |t| t.translate_x()), 0.0);
}

#[test]
fn live_form_cross_tab_hub_subscription_swap_and_teardown() {
    let hub = FormDraftSyncHub::new();
    let storage = Rc::new(RefCell::new(MemoryFormDraftStorage::new()));
    let use_b_slot: Rc<Cell<Option<Signal<bool>>>> = Rc::new(Cell::new(None));
    let ctrl_a_slot: Rc<Cell<Option<LocalSignal<FormController>>>> = Rc::new(Cell::new(None));
    let ctrl_b_slot: Rc<Cell<Option<LocalSignal<FormController>>>> = Rc::new(Cell::new(None));
    let (use_b_cap, a_cap, b_cap) = (Rc::clone(&use_b_slot), Rc::clone(&ctrl_a_slot), Rc::clone(&ctrl_b_slot));
    let (hub_in, st_in) = (hub.clone(), Rc::clone(&storage));

    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
        let use_b = Signal::new(false);
        let ctrl_a = LocalSignal::new(FormController::with_persistence("live-sync-a", Rc::clone(&st_in)).with_sync_hub(hub_in.clone()));
        let ctrl_b = LocalSignal::new(FormController::with_persistence("live-sync-b", Rc::clone(&st_in)).with_sync_hub(hub_in.clone()));
        use_b_cap.set(Some(use_b)); a_cap.set(Some(ctrl_a)); b_cap.set(Some(ctrl_b));
        ThemeProvider::builder()
            .theme(Theme::LIGHT)
            .children(AnyView::new(
                Form::builder()
                    .test_id("sync-form")
                    .controller(move || if use_b.get() { ctrl_b } else { ctrl_a })
                    .children(AnyView::new(FormField::builder().name("note").test_id("sync-note").build()))
                    .build(),
            ))
            .build()
    });
    let mut headless = HeadlessBackend::new();
    surface.commit_to(FrameId(1), &mut headless).unwrap();

    let (ctrl_a, ctrl_b, use_b) = (ctrl_a_slot.get().unwrap(), ctrl_b_slot.get().unwrap(), use_b_slot.get().unwrap());
    let mut ext_a = FormController::with_persistence("live-sync-a", Rc::clone(&storage)).with_sync_hub(hub.clone());
    surface.run_in_runtime(|| {
        ext_a.set_text("note", "from-other-tab-a");
        assert_eq!(ctrl_a.with(|c| c.text_value("note")), "from-other-tab-a");
    });

    surface.run_in_runtime(|| use_b.set(true));
    surface.commit_to(FrameId(2), &mut headless).unwrap();
    let mut ext_b = FormController::with_persistence("live-sync-b", Rc::clone(&storage)).with_sync_hub(hub.clone());
    surface.run_in_runtime(|| {
        ext_b.set_text("note", "from-other-tab-b");
        assert_eq!(ctrl_b.with(|c| c.text_value("note")), "from-other-tab-b");
    });

    drop(surface);
    ext_b.set_text("note", "after-teardown");
}

#[test]
fn initial_schema_defaults_replacement_touched_async_preservation_and_pre_redaction_validation() {
    // 1. Initial baseline schema-default provenance: move initial rows, replace schema, and clear schema!
    let schema_v1 = FormSchema::new()
        .field(FieldSchema::text("items[0].tier").with_default(DraftValue::from("TIER-0")))
        .field(FieldSchema::text("items[1].tier").with_default(DraftValue::from("TIER-1")));
    let mut ctrl = FormController::new().with_schema(schema_v1);
    ctrl.register_array("items", vec![BTreeMap::new(), BTreeMap::new()]);
    assert!(!ctrl.is_dirty() && ctrl.can_pop());
    assert_eq!(ctrl.text_value("items[0].tier"), "TIER-0");
    assert_eq!(ctrl.text_value("items[1].tier"), "TIER-1");

    // Moving initially-empty rows updates untouched concrete defaults cleanly!
    assert!(ctrl.move_array_row("items", 0, 1));
    assert_eq!(ctrl.text_value("items[0].tier"), "TIER-0");
    assert_eq!(ctrl.text_value("items[1].tier"), "TIER-1");
    assert!(ctrl.move_array_row("items", 1, 0));

    // Schema replacement (nonempty -> nonempty): prunes obsolete untouched `tier` on row 0,
    // installs `plan`, while preserving user-edited `items[1].tier`!
    ctrl.set_text("items[1].tier", "USER-CUSTOM");
    let schema_v2 = FormSchema::new()
        .field(FieldSchema::text("items[0].plan").with_default(DraftValue::from("PRO")))
        .field(FieldSchema::text("items[1].tier").with_default(DraftValue::from("TIER-1B")));
    ctrl.set_schema(Some(schema_v2));
    assert!(ctrl.array("items").unwrap().row_at(0).unwrap().field("tier").is_none());
    assert_eq!(ctrl.text_value("items[0].plan"), "PRO");
    assert_eq!(ctrl.text_value("items[1].tier"), "USER-CUSTOM");

    // Clearing schema (`set_schema(None)`): prunes untouched `plan` AND removes old generated
    // `tier` from baseline even though user edited `tier` live, so `reset()` never resurrects it!
    ctrl.set_schema(None);
    assert!(ctrl.array("items").unwrap().row_at(0).unwrap().field("plan").is_none());
    assert_eq!(ctrl.text_value("items[1].tier"), "USER-CUSTOM");
    assert!(ctrl.is_dirty());
    ctrl.reset();
    assert!(ctrl.array("items").unwrap().row_at(0).unwrap().field("plan").is_none());
    assert!(ctrl.array("items").unwrap().row_at(1).unwrap().field("tier").is_none(), "reset after set_schema(None) must not resurrect pruned generated baseline");
    assert!(!ctrl.is_dirty());

    // 1b. Live move 0 -> 1 -> 0 must NEVER mutate baseline: returns pristine & reset retains items[0].tier!
    let mut mv_base = FormController::new().with_schema(
        FormSchema::new().field(FieldSchema::text("items[0].tier").with_default(DraftValue::from("T0"))),
    );
    mv_base.register_array("items", vec![BTreeMap::new(), BTreeMap::new()]);
    assert!(!mv_base.is_dirty() && mv_base.can_pop());
    assert!(mv_base.move_array_row("items", 0, 1));
    assert!(mv_base.move_array_row("items", 1, 0));
    assert!(!mv_base.is_dirty() && mv_base.can_pop(), "move 0->1->0 must preserve pristine baseline");
    mv_base.reset();
    assert_eq!(mv_base.text_value("items[0].tier"), "T0");

    // 2. Unchanged generated default preserves touched + in-flight async validation across unrelated
    //    row append; changing default cancels stale async validation AND revalidates sync + max_length!
    let schema_async = FormSchema::new()
        .field(FieldSchema::text("items[0].tier").with_default(DraftValue::from("OK")))
        .field(FieldSchema::text("items[1].tier").with_default(DraftValue::from("OVERLIMIT")));
    let mut ac = FormController::new().with_schema(schema_async);
    ac.register_array("items", vec![BTreeMap::new()]);
    ac.array_mut("items").unwrap().add_subfield_validator("tier", |v| {
        if v.as_str().is_some_and(|s| s.starts_with("OVER")) { Err("Sync forbidden".into()) } else { Ok(()) }
    });
    let row0_id = ac.array("items").unwrap().row_ids()[0];
    ac.set_field_max_length("items[0].tier", Some(4), "Tier");
    assert!(ac.touch("items[0].tier"));
    assert_eq!(ac.visible_error("items[0].tier"), None);
    let tok1 = ac.begin_array_async_validation("items", row0_id, "tier").unwrap();
    // Unrelated append at end: row 0 stays at index 0 with unchanged default `"OK"`!
    assert!(ac.push_array_row("items", BTreeMap::new()).is_some());
    assert!(ac.array("items").unwrap().row_by_id(row0_id).unwrap().field("tier").unwrap().is_touched());
    assert!(ac.is_validating(), "unchanged generated default must preserve in-flight async validation");
    assert!(ac.apply_array_async_result(&tok1, Ok(())), "tok1 must remain valid after unrelated append");

    // Shift row 0 to index 1 (default changes `"OK" -> "OVERLIMIT"`): touched preserved, stale async
    // cancelled, AND BOTH sync validator & max_length error fire immediately!
    let tok2 = ac.begin_array_async_validation("items", row0_id, "tier").unwrap();
    assert!(ac.insert_array_row("items", 0, BTreeMap::new()).is_some());
    assert_eq!(ac.text_value("items[1].tier"), "OVERLIMIT");
    assert!(ac.array("items").unwrap().row_by_id(row0_id).unwrap().field("tier").unwrap().is_touched());
    assert!(!ac.is_validating(), "changed generated default must cancel stale in-flight async validation");
    assert!(!ac.apply_array_async_result(&tok2, Err("Stale".into())));
    assert_eq!(ac.visible_error("items[1].tier"), Some("Sync forbidden"));
    assert!(ac.visible_structured_error("items[1].tier").is_some());

    // Shift back to index 0 (default changes `"OVERLIMIT" -> "OK"`): BOTH sync & max_length clear cleanly!
    assert!(ac.remove_array_row("items", 0).is_some());
    assert_eq!(ac.text_value("items[0].tier"), "OK");
    assert_eq!(ac.visible_error("items[0].tier"), None, "over-limit->valid default change must clear sync & length errors");
    assert!(ac.structured_error("items[0].tier").is_none());

    // 2b. Dirty check against independently reconciled baseline after schema default replacement!
    let mut dirty_base = FormController::new().with_schema(
        FormSchema::new().field(FieldSchema::text("items[0].tier").with_default(DraftValue::from("A"))),
    );
    dirty_base.register_array("items", vec![BTreeMap::new()]);
    dirty_base.set_text("items[0].tier", "CUSTOM");
    dirty_base.set_schema(Some(
        FormSchema::new().field(FieldSchema::text("items[0].tier").with_default(DraftValue::from("B"))),
    ));
    dirty_base.set_text("items[0].tier", "A");
    assert!(dirty_base.is_dirty(), "editing back to old default 'A' must stay dirty when baseline is now 'B'");
    dirty_base.set_text("items[0].tier", "B");
    assert!(!dirty_base.is_dirty() && dirty_base.can_pop(), "matching new baseline 'B' must become clean");

    // 2c. Over-limit text -> DraftValue::Null clears stale length error & structured error -> submit succeeds!
    let mut null_len = FormController::new();
    null_len.register_typed_field("bio", DraftValue::from("ok"));
    null_len.set_field_max_length("bio", Some(4), "Bio");
    null_len.touch("bio");
    null_len.set_typed("bio", DraftValue::from("TOO-LONG"));
    assert!(null_len.visible_error("bio").is_some() && null_len.structured_error("bio").is_some());
    null_len.set_typed("bio", DraftValue::Null);
    assert_eq!(null_len.visible_error("bio"), None);
    assert!(null_len.structured_error("bio").is_none());
    assert!(null_len.validate_for_submit().is_some());
    null_len.set_typed("bio", DraftValue::from("fine"));
    assert!(null_len.validate_for_submit().is_some());

    // 3. Invalid path matching secret redaction (`"password."`) MUST be rejected BEFORE redaction
    //    filtering identically by BOTH `decode_typed_form_draft` AND `load_typed_draft_with_ttl`!
    let mut raw = encode_typed_form_draft_with_arrays(
        &BTreeMap::from([("passwordx".into(), DraftValue::from("s3cr3t"))]),
        &BTreeMap::new(),
        DraftMetadata { saved_at_ms: Some(1_000), ttl_ms: None, revision: 1, writer_id: 1 },
        &DraftPolicy::default().with_strip_secrets(false),
    ).unwrap();
    let pos = raw.windows(9).position(|w| w == b"passwordx").expect("locate passwordx");
    raw[pos + 8] = b'.'; // mutate key to invalid path `"password."`!
    let len = raw.len();
    let crc = nativeview_abi::xxh64(&raw[..len - 8], 0);
    raw[len - 8..].copy_from_slice(&crc.to_le_bytes());

    assert!(decode_typed_form_draft(&raw).is_none());
    let mut store = MemoryFormDraftStorage::new();
    store.save_draft("bad-secret-path", &raw).unwrap();
    assert!(
        load_typed_draft_with_ttl(&mut store, "bad-secret-path", 1_100, &DraftPolicy::default()).is_none(),
        "load_typed_draft_with_ttl must validate raw snapshot BEFORE redaction filtering"
    );
}

#[test]
fn pass15_reentrant_disabled_closure_drawn_disabled_controls_and_disabled_submit_validation() {
    // 1. FormField `disabled` reading the SAME FormController must neither panic nor cycle,
    //    and disabled required fields are skipped during submit validation until re-enabled!
    let ctrl_slot: Rc<Cell<Option<LocalSignal<FormController>>>> = Rc::new(Cell::new(None));
    let same_slot: Rc<Cell<Option<LocalSignal<CheckboxState>>>> = Rc::new(Cell::new(None));
    let (ctrl_cap, same_cap) = (Rc::clone(&ctrl_slot), Rc::clone(&same_slot));
    let mut h = UiHarness::new(move || {
        let same_billing = LocalSignal::new(CheckboxState::Checked);
        let ctrl = LocalSignal::new({
            let schema = FormSchema::new()
                .field(FieldSchema::boolean("same_as_billing").with_default(DraftValue::Bool(true)))
                .field(FieldSchema::text("shipping_zip").required())
                .field(FieldSchema::boolean("drawn_cb").with_default(DraftValue::Bool(true)))
                .field(FieldSchema::boolean("drawn_sw").with_default(DraftValue::Bool(true)));
            FormController::new().with_schema(schema)
        });
        ctrl_cap.set(Some(ctrl));
        same_cap.set(Some(same_billing));
        view! {
            ThemeProvider(theme: Theme::LIGHT) {
                Form(test_id: "reentrant-disabled-form", controller: ctrl) {
                    Checkbox(test_id: "cb-same", name: "same_as_billing", checked: same_billing, label: "Same", on_change: move |v: bool| same_billing.set(v.into()))
                    FormField(
                        test_id: "f-ship-zip",
                        name: "shipping_zip",
                        disabled: move || ctrl.with(|c| c.bool_value("same_as_billing") == Some(true)),
                        label: "Shipping ZIP",
                    )
                    Checkbox(test_id: "cb-drawn-dis", name: "drawn_cb", checked: CheckboxState::Checked, disabled: true, label: "Drawn CB")
                    Switch(test_id: "sw-drawn-dis", name: "drawn_sw", checked: true, disabled: true, label: "Drawn SW")
                }
            }
        }
    });
    h.render();
    let (ctrl, same_billing) = (ctrl_slot.get().expect("ctrl"), same_slot.get().expect("same"));

    // Drawn disabled Checkbox & Switch emit zero hidden TextInput nodes under their roots!
    for tid in ["cb-drawn-dis", "sw-drawn-dis"] {
        let mut stack = vec![h.find(tid)];
        let mut hidden_inputs = 0usize;
        while let Some(id) = stack.pop() {
            hidden_inputs += usize::from(h.surface.store().try_row::<TextInput>(id).is_some());
            stack.extend_from_slice(h.surface.store().children(id));
        }
        assert_eq!(hidden_inputs, 0, "disabled drawn control '{tid}' must omit HiddenInput");
    }

    // While shipping_zip is disabled, required validation skips it & submit omits all disabled fields.
    h.surface.run_in_runtime(|| {
        ctrl.with_mut(|c| {
            let vals = c.validate_for_submit().expect("submit succeeds while required shipping_zip is disabled");
            assert!(!vals.contains_key("shipping_zip"));
            assert!(!vals.contains_key("drawn_cb"));
            assert!(!vals.contains_key("drawn_sw"));
            assert_eq!(c.typed_value("drawn_cb"), Some(DraftValue::Bool(true)));
            assert_eq!(c.typed_value("drawn_sw"), Some(DraftValue::Bool(true)));
        });
        same_billing.set(CheckboxState::Unchecked);
    });
    h.render();

    // Once re-enabled, empty required shipping_zip is re-checked and blocks submit!
    h.surface.run_in_runtime(|| {
        ctrl.with_mut(|c| {
            assert!(c.validate_for_submit().is_none(), "re-enabled empty required shipping_zip must fail submit");
            assert_eq!(c.first_error_field().as_deref(), Some("shipping_zip"));
        });
    });
}
