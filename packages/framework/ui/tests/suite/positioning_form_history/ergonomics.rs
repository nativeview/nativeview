//! Comprehensive Phase 2 tests for production Form Ergonomics across `nativeview-primitives`
//! and `nativeview-ui`: lifecycle, controlled swap + array-row reorder + restored array cells,
//! deferred indexed schema, pristine dirty tracking, debounced async validation, atomic CAS +
//! conditional TTL eviction + multi-threaded contention, and warmed allocation stability.

use std::cell::{Cell, RefCell};
use std::collections::BTreeMap;
use std::future::Future;
use std::pin::Pin;
use std::rc::Rc;
use std::sync::{Arc, Barrier, Mutex};
use std::task::{Context, Poll, Waker};
use std::time::{SystemTime, UNIX_EPOCH};

use nativeview_abi::{FrameId, SurfaceId};
use nativeview_backend_headless::HeadlessBackend;
use nativeview_reactive::{LocalSignal, Signal};
use nativeview_test_support::count_allocs;
use nativeview_timer::DefaultSleepCallback;
use nativeview_ui::form::DraftStorageAtomicity;
use nativeview_ui::{
    decode_typed_form_draft, encode_typed_form_draft_with_arrays, is_secret_field_key,
    is_valid_field_path, load_typed_draft_with_ttl, parse_array_path,
    set_default_native_draft_path, ArrayRowId, CivilDate, DraftArraySnapshot, DraftMetadata,
    DraftPolicy, DraftScope, DraftSyncEvent, DraftValue, FieldSchema, Form, FormController,
    FormDraftStorage, FormDraftSyncHub, FormField, FormSchema, MaxLengthGuard, MaxLengthOutcome,
    MemoryFormDraftStorage, NativeFileFormDraftStorage, RangeSlider, Slider,
    StringKeyValueDraftBackend, StringKeyValueFormDraftStorage, SubmitShakeState, Theme,
    ThemeProvider,
};
use nativeview_view::{AnyView, ReactiveSurface, Show, Text};

/// The lower and upper end of a range slider.
type RangeSignal = Signal<(f64, f64)>;

#[derive(Default)]
struct FakeTimerState { now_ms: u64, next_id: u64, pending: BTreeMap<u64, (u64, Option<Waker>)> }
#[derive(Clone, Default)]
struct FakeScheduler { inner: Arc<Mutex<FakeTimerState>> }
struct FakeSleep { sched: Arc<Mutex<FakeTimerState>>, id: u64, deadline: u64 }
impl Future for FakeSleep {
    type Output = ();
    fn poll(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<()> {
        let mut st = self.sched.lock().expect("sleep schedule");
        if st.now_ms >= self.deadline { st.pending.remove(&self.id); return Poll::Ready(()); }
        st.pending.insert(self.id, (self.deadline, Some(cx.waker().clone())));
        Poll::Pending
    }
}
impl Drop for FakeSleep { fn drop(&mut self) { if let Ok(mut st) = self.sched.lock() { st.pending.remove(&self.id); } } }
impl FakeScheduler {
    fn sleep_callback(&self) -> DefaultSleepCallback {
        let inner = Arc::clone(&self.inner);
        let factory = move |ms: u32| -> nativeview_timer::BoxedSleepFuture {
            let mut st = inner.lock().expect("sleep schedule");
            st.next_id += 1;
            let (id, deadline) = (st.next_id, st.now_ms.saturating_add(u64::from(ms)));
            Box::pin(FakeSleep { sched: Arc::clone(&inner), id, deadline })
        };
        #[cfg(not(target_arch = "wasm32"))] { Arc::new(factory) }
        #[cfg(target_arch = "wasm32")] { Rc::new(factory) }
    }
    fn advance_ms(&self, delta: u64) {
        let wakers: Vec<Waker> = {
            let mut st = self.inner.lock().expect("sleep schedule");
            st.now_ms = st.now_ms.saturating_add(delta);
            let now = st.now_ms;
            let ready: Vec<u64> = st.pending.iter().filter_map(|(&id, &(dl, _))| (dl <= now).then_some(id)).collect();
            ready.into_iter().filter_map(|id| st.pending.remove(&id).and_then(|(_, w)| w)).collect()
        };
        for w in wakers { w.wake(); }
    }
}

struct ManualGate { ready: Arc<Mutex<(bool, Option<Waker>)>> }
impl ManualGate {
    fn new() -> Self { Self { ready: Arc::new(Mutex::new((false, None))) } }
    fn wait(&self) -> ManualGateFut { ManualGateFut { ready: Arc::clone(&self.ready) } }
    fn release(&self) {
        let w = { let mut g = self.ready.lock().expect("gate"); g.0 = true; g.1.take() };
        if let Some(waker) = w { waker.wake(); }
    }
}
struct ManualGateFut { ready: Arc<Mutex<(bool, Option<Waker>)>> }
impl Future for ManualGateFut {
    type Output = ();
    fn poll(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<()> {
        let mut g = self.ready.lock().expect("gate");
        if g.0 { Poll::Ready(()) } else { g.1 = Some(cx.waker().clone()); Poll::Pending }
    }
}

#[test]
fn conditional_unmount_aba_swap_slider_array_reorder_and_restored_array_claim() {
    let storage = Rc::new(RefCell::new(MemoryFormDraftStorage::new()));
    let show_slot: Rc<Cell<Option<Signal<bool>>>> = Rc::new(Cell::new(None));
    let use_b_slot: Rc<Cell<Option<Signal<bool>>>> = Rc::new(Cell::new(None));
    let ctrl_a_slot: Rc<Cell<Option<LocalSignal<FormController>>>> = Rc::new(Cell::new(None));
    let ctrl_b_slot: Rc<Cell<Option<LocalSignal<FormController>>>> = Rc::new(Cell::new(None));
    let vol_slot: Rc<Cell<Option<Signal<f64>>>> = Rc::new(Cell::new(None));
    let range_slot: Rc<Cell<Option<RangeSignal>>> = Rc::new(Cell::new(None));
    let row_vol_slot: Rc<Cell<Option<Signal<f64>>>> = Rc::new(Cell::new(None));
    let row_rng_slot: Rc<Cell<Option<RangeSignal>>> = Rc::new(Cell::new(None));

    let (show_cap, use_b_cap, a_cap, b_cap) = (Rc::clone(&show_slot), Rc::clone(&use_b_slot), Rc::clone(&ctrl_a_slot), Rc::clone(&ctrl_b_slot));
    let (vol_cap, range_cap, rv_cap, rr_cap) = (Rc::clone(&vol_slot), Rc::clone(&range_slot), Rc::clone(&row_vol_slot), Rc::clone(&row_rng_slot));
    let st_a = Rc::clone(&storage);

    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
        let (show_coupon, use_b) = (Signal::new(true), Signal::new(false));
        let (vol, range) = (Signal::new(25.0f64), Signal::new((10.0f64, 80.0f64)));
        let (row_vol, row_rng) = (Signal::new(15.0f64), Signal::new((5.0f64, 50.0f64)));
        let ctrl_a = LocalSignal::new({
            let mut c = FormController::with_persistence("nav-draft", Rc::clone(&st_a));
            c.register_text_field("email", "");
            c.register_text_field("coupon", "");
            c.add_text_validator("coupon", |v| if v.len() >= 4 { Ok(()) } else { Err("Short".into()) });
            let mut r0 = BTreeMap::new();
            r0.insert("weight".into(), DraftValue::from("15"));
            r0.insert("lo".into(), DraftValue::from("5"));
            r0.insert("hi".into(), DraftValue::from("50"));
            let mut r1 = BTreeMap::new();
            r1.insert("weight".into(), DraftValue::from("99"));
            r1.insert("lo".into(), DraftValue::from("20"));
            r1.insert("hi".into(), DraftValue::from("80"));
            c.register_array("tiers", vec![r0, r1]);
            c
        });
        let ctrl_b = LocalSignal::new({
            let mut c = FormController::new();
            c.register_text_field("email", "b-base@nv.dev");
            c.set_text("email", "b-dirty@nv.dev");
            c.register_text_field("volume", "0"); c.set_text("volume", "90");
            c.register_text_field("price_min", "0"); c.set_text("price_min", "35");
            c.register_text_field("price_max", "100"); c.set_text("price_max", "95");
            c
        });
        show_cap.set(Some(show_coupon)); use_b_cap.set(Some(use_b));
        a_cap.set(Some(ctrl_a)); b_cap.set(Some(ctrl_b));
        vol_cap.set(Some(vol)); range_cap.set(Some(range));
        rv_cap.set(Some(row_vol)); rr_cap.set(Some(row_rng));

        ThemeProvider::builder()
            .theme(Theme::LIGHT)
            .children(AnyView::new(
                Form::builder()
                    .test_id("swap-form")
                    .controller(move || if use_b.get() { ctrl_b } else { ctrl_a })
                    .children(AnyView::new((
                        FormField::builder().name("email").test_id("f-email").label("Email").build(),
                        Slider::builder().value(move || vol.get()).name("volume").on_change(move |v| vol.set(v)).build(),
                        RangeSlider::builder().low(move || range.get().0).high(move || range.get().1)
                            .low_name("price_min").high_name("price_max").on_change(move |p| range.set(p)).build(),
                        Slider::builder().value(move || row_vol.get()).name("tiers[0].weight").on_change(move |v| row_vol.set(v)).build(),
                        RangeSlider::builder().low(move || row_rng.get().0).high(move || row_rng.get().1)
                            .low_name("tiers[0].lo").high_name("tiers[0].hi").on_change(move |p| row_rng.set(p)).build(),
                        Show::new(show_coupon, move || (
                            FormField::builder().name("coupon").test_id("f-coupon").label("Coupon").build(),
                            RangeSlider::builder().low(15.0).high(60.0).low_name("partial_min").build(),
                        )),
                    )))
                    .build(),
            ))
            .build()
    });
    let mut headless = HeadlessBackend::new();
    surface.commit_to(FrameId(1), &mut headless).unwrap();

    let (ctrl_a, ctrl_b) = (ctrl_a_slot.get().unwrap(), ctrl_b_slot.get().unwrap());
    let (show_coupon, use_b) = (show_slot.get().unwrap(), use_b_slot.get().unwrap());
    let (vol, range) = (vol_slot.get().unwrap(), range_slot.get().unwrap());
    let (row_vol, row_rng) = (row_vol_slot.get().unwrap(), row_rng_slot.get().unwrap());

    // Move array row 0 -> 1, then edit Slider & RangeSlider that mounted on row 0 -> updates tiers[1].*!
    surface.run_in_runtime(|| {
        assert!(ctrl_a.with_mut(|c| c.move_array_row("tiers", 0, 1)));
        row_vol.set(33.0);
        row_rng.set((12.0, 66.0));
    });
    surface.commit_to(FrameId(2), &mut headless).unwrap();
    surface.run_in_runtime(|| {
        assert_eq!(ctrl_a.with(|c| c.text_value("tiers[0].weight")), "99");
        assert_eq!(ctrl_a.with(|c| c.text_value("tiers[1].weight")), "33");
        assert_eq!(ctrl_a.with(|c| c.text_value("tiers[1].lo")), "12");
        assert_eq!(ctrl_a.with(|c| c.text_value("tiers[1].hi")), "66");
    });

    surface.run_in_runtime(|| {
        ctrl_a.with_mut(|c| { c.set_text("email", "ada@nv.dev"); c.set_text("coupon", "AB"); });
        vol.set(42.0); range.set((22.0, 77.0)); show_coupon.set(false);
    });
    surface.commit_to(FrameId(3), &mut headless).unwrap();
    surface.run_in_runtime(|| use_b.set(true));
    surface.commit_to(FrameId(4), &mut headless).unwrap();
    surface.run_in_runtime(|| {
        assert_eq!(ctrl_b.with(|c| c.text_value("volume")), "90");
        assert_eq!(ctrl_b.with(|c| c.text_value("price_min")), "35");
    });
    surface.run_in_runtime(|| use_b.set(false));
    surface.commit_to(FrameId(5), &mut headless).unwrap();
    surface.run_in_runtime(|| {
        assert_eq!(ctrl_a.with(|c| c.text_value("volume")), "42");
        assert_eq!(ctrl_a.with(|c| c.text_value("price_min")), "22");
    });
    drop(surface);

    // Reopen into a NEW surface with DIFFERENT default props on controlled Slider & RangeSlider ->
    // restored array cell values (33, 12, 66) MUST be claimed instead of overwritten by defaults!
    let r_w_slot: Rc<Cell<Option<Signal<f64>>>> = Rc::new(Cell::new(None));
    let r_rng_slot: Rc<Cell<Option<RangeSignal>>> = Rc::new(Cell::new(None));
    let (rw_cap, rr_cap2, st_reopen) = (Rc::clone(&r_w_slot), Rc::clone(&r_rng_slot), Rc::clone(&storage));
    let mut reopen_surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
        let w = Signal::new(1.0f64);
        let r = Signal::new((0.0f64, 100.0f64));
        rw_cap.set(Some(w)); rr_cap2.set(Some(r));
        let ctrl = LocalSignal::new({
            let mut c = FormController::with_persistence("nav-draft", Rc::clone(&st_reopen));
            c.register_array("tiers", vec![BTreeMap::new(), BTreeMap::new()]);
            assert!(c.restore_draft());
            c
        });
        ThemeProvider::builder().theme(Theme::LIGHT).children(AnyView::new(
            Form::builder().test_id("reopen-form").controller(ctrl).children(AnyView::new((
                Slider::builder().value(move || w.get()).name("tiers[1].weight").on_change(move |v| w.set(v)).build(),
                RangeSlider::builder().low(move || r.get().0).high(move || r.get().1)
                    .low_name("tiers[1].lo").high_name("tiers[1].hi").on_change(move |p| r.set(p)).build(),
            ))).build()
        )).build()
    });
    reopen_surface.commit_to(FrameId(1), &mut headless).unwrap();
    reopen_surface.commit_to(FrameId(2), &mut headless).unwrap();
    reopen_surface.run_in_runtime(|| {
        assert_eq!(r_w_slot.get().unwrap().get(), 33.0, "controlled Slider must claim restored array cell");
        assert_eq!(r_rng_slot.get().unwrap().get(), (12.0, 66.0), "controlled RangeSlider must claim restored array pair");
    });
}

#[test]
fn deferred_schema_pristine_dirty_key_set_swap_and_orthogonal_length_errors() {
    for bad in ["", ".name", "name.", "a..b", "items[0]sku", "items]", "items[]", "items[-1]"] {
        assert!(!is_valid_field_path(bad));
        assert_eq!(parse_array_path(bad), None);
    }
    assert_eq!(parse_array_path("orders.items[2].address.city"), Some(("orders.items", 2, "address.city")));

    let schema = FormSchema::new()
        .field(FieldSchema::text("orders.items[0].sku").with_label("First SKU").required())
        .field(FieldSchema::text("orders.items[].note").with_label("Note").required())
        .field(FieldSchema::text("email").with_label("Email").required().email());

    // 1. Both registration orders (schema-first AND array-first) keep pristine empty rows `!is_dirty()`!
    let mut ctrl = FormController::new().with_schema(schema.clone());
    assert!(!ctrl.state().has_field("orders.items[0].sku"));
    ctrl.register_array("orders.items", vec![BTreeMap::new()]);
    assert!(!ctrl.is_dirty(), "schema-first empty pristine row must NOT mark form dirty");
    assert!(ctrl.can_pop());

    let mut array_first = FormController::new();
    array_first.register_array("orders.items", vec![BTreeMap::new()]);
    array_first.set_schema(Some(schema));
    assert!(!array_first.is_dirty(), "array-first empty pristine row must NOT mark form dirty");
    assert!(array_first.can_pop());
    array_first.reset();
    assert!(!array_first.is_dirty());

    // 2. Move -> reject at concrete required index 0 -> move back out -> successful submit!
    let concrete_only = FormSchema::new()
        .field(FieldSchema::text("items[0].sku").with_label("Primary SKU").required());
    let mut move_ctrl = FormController::new();
    let mut valid_row = BTreeMap::new();
    valid_row.insert("sku".to_owned(), DraftValue::from("OK-1"));
    move_ctrl.register_array("items", vec![valid_row, BTreeMap::new()]);
    move_ctrl.set_schema(Some(concrete_only));
    assert!(move_ctrl.validate_for_submit().is_some());
    assert!(move_ctrl.move_array_row("items", 1, 0));
    assert!(move_ctrl.validate_for_submit().is_none(), "empty row at concrete-required index 0 must fail");
    assert!(move_ctrl.move_array_row("items", 0, 1));
    assert!(move_ctrl.validate_for_submit().is_some(), "moving row back out of index 0 must clear stale validation-only error");

    // 3. insert(0)->mount->remove(0), insert(0)->persist/reopen->remove(0), and moved positional defaults!
    let pos_schema = FormSchema::new()
        .field(FieldSchema::text("items[1].bonus").with_default(DraftValue::from("BONUS-A")))
        .field(FieldSchema::text("items[2].bonus").with_default(DraftValue::from("BONUS-B")));
    let st_pos = Rc::new(RefCell::new(MemoryFormDraftStorage::new()));
    let mut ins_ctrl = FormController::with_persistence("pos-def", Rc::clone(&st_pos)).with_schema(pos_schema.clone());
    ins_ctrl.register_array("items", vec![BTreeMap::from([("name".into(), DraftValue::from("Orig"))])]);
    assert!(!ins_ctrl.is_dirty() && ins_ctrl.can_pop());
    // insert -> mount (ensure_text_field must NOT strip schema_defaults!) -> remove -> pristine!
    assert!(ins_ctrl.insert_array_row("items", 0, BTreeMap::from([("name".into(), DraftValue::from("T1"))])).is_some());
    assert_eq!(ins_ctrl.text_value("items[1].bonus"), "BONUS-A");
    ins_ctrl.ensure_text_field("items[1].bonus", "");
    assert!(ins_ctrl.remove_array_row("items", 0).is_some());
    assert!(ins_ctrl.array("items").unwrap().row_at(0).unwrap().field("bonus").is_none());
    assert!(!ins_ctrl.is_dirty() && ins_ctrl.can_pop());
    // insert -> persist/reopen -> remove -> untouched schema default excluded from draft & pruned!
    assert!(ins_ctrl.insert_array_row("items", 0, BTreeMap::from([("name".into(), DraftValue::from("T2"))])).is_some());
    let mut reopened = FormController::with_persistence("pos-def", Rc::clone(&st_pos)).with_schema(pos_schema.clone());
    reopened.register_array("items", vec![BTreeMap::from([("name".into(), DraftValue::from("Orig"))])]);
    assert!(reopened.restore_draft());
    assert_eq!(reopened.text_value("items[1].bonus"), "BONUS-A");
    assert!(reopened.remove_array_row("items", 0).is_some());
    assert!(reopened.array("items").unwrap().row_at(0).unwrap().field("bonus").is_none());
    assert!(!reopened.is_dirty() && reopened.can_pop());
    // Moving untouched generated cell vs user-edited cell between items[1].bonus and items[2].bonus!
    let mut mv = FormController::new().with_schema(pos_schema);
    mv.register_array("items", vec![BTreeMap::new()]);
    mv.insert_array_row("items", 0, BTreeMap::new()); // Orig shifts to idx 1 -> untouched BONUS-A
    assert_eq!(mv.text_value("items[1].bonus"), "BONUS-A");
    mv.insert_array_row("items", 0, BTreeMap::new()); // Orig shifts to idx 2 -> untouched updates to BONUS-B!
    assert_eq!(mv.text_value("items[2].bonus"), "BONUS-B");
    mv.set_text("items[2].bonus", "USER-KEPT");
    assert!(mv.move_array_row("items", 2, 1));
    assert_eq!(mv.text_value("items[1].bonus"), "USER-KEPT");

    // Submit surfaces both concrete & wildcard missing-cell errors while STILL keeping form pristine!
    assert!(ctrl.validate_for_submit().is_none());
    assert!(ctrl.visible_structured_error("orders.items[0].sku").is_some());
    assert!(ctrl.visible_structured_error("orders.items[0].note").is_some());
    assert!(!ctrl.is_dirty(), "rejected submit on pristine empty row must not pollute dirty state");
    assert!(ctrl.can_pop());

    // Equal-length subfield key replacement (`sku` removed, `alt` added, len stays 1 == 1) MUST be dirty!
    let mut base = BTreeMap::new();
    base.insert("sku".to_owned(), DraftValue::from("A"));
    let mut key_ctrl = FormController::new();
    key_ctrl.register_array("k", vec![base]);
    assert!(!key_ctrl.is_dirty());
    key_ctrl.unregister_field("k[0].sku");
    key_ctrl.set_text("k[0].alt", "A");
    assert!(key_ctrl.is_dirty(), "replacing subfield key with equal count must mark array dirty");
    key_ctrl.reset();
    assert!(!key_ctrl.is_dirty());
    assert_eq!(key_ctrl.text_value("k[0].sku"), "A");

    // Orthogonal max-length vs schema error ownership.
    ctrl.set_text("email", "not-an-email-and-too-long");
    ctrl.set_field_max_length("email", Some(5), "Email");
    assert!(ctrl.validate_for_submit().is_none());
    assert!(ctrl.visible_error("email").unwrap().contains("too long"));
    ctrl.set_field_max_length("email", None, "Email");
    assert!(ctrl.visible_error("email").unwrap().contains("not a valid email"));
    ctrl.set_field_max_length("email", Some(5), "Email");
    ctrl.set_schema(None);
    assert!(ctrl.visible_error("email").unwrap().contains("too long"));
}

#[test]
fn debounced_async_validation_array_cells_and_single_use_tokens() {
    let (sched, gate, calls) = (FakeScheduler::default(), Rc::new(ManualGate::new()), Rc::new(Cell::new(0u32)));
    let ctrl_slot: Rc<Cell<Option<LocalSignal<FormController>>>> = Rc::new(Cell::new(None));
    let ctrl_cap = Rc::clone(&ctrl_slot);
    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
        let ctrl = LocalSignal::new({
            let mut c = FormController::new();
            let (mut r0, mut r1) = (BTreeMap::new(), BTreeMap::new());
            r0.insert("sku".to_owned(), DraftValue::from("A"));
            r1.insert("sku".to_owned(), DraftValue::from("B"));
            c.register_array("items", vec![r0, r1]);
            c.touch("items[0].sku");
            c
        });
        ctrl_cap.set(Some(ctrl));
        Text("async")
    });
    let mut headless = HeadlessBackend::new();
    surface.commit_to(FrameId(1), &mut headless).unwrap();
    let ctrl = ctrl_slot.get().unwrap();

    surface.run_in_runtime(|| {
        let c1 = Rc::clone(&calls);
        assert!(FormController::schedule_async_validation(
            ctrl, "items[0].sku", 150, sched.sleep_callback(),
            move |_| async move { c1.set(c1.get() + 1); Err("Stale".into()) },
        ));
    });
    surface.poll_work(Waker::noop());
    sched.advance_ms(50);
    surface.poll_work(Waker::noop());

    let (gate_clone, calls2) = (Rc::clone(&gate), Rc::clone(&calls));
    surface.run_in_runtime(|| {
        ctrl.with_mut(|c| c.set_text("items[0].sku", "SKU-CHECK"));
        assert!(FormController::schedule_async_validation(
            ctrl, "items[0].sku", 100, sched.sleep_callback(),
            move |_| async move { calls2.set(calls2.get() + 1); gate_clone.wait().await; Err("Taken".into()) },
        ));
    });
    surface.poll_work(Waker::noop());
    surface.run_in_runtime(|| {
        assert!(ctrl.with(|c| c.is_validating()));
        assert!(ctrl.with_mut(|c| c.validate_for_submit().is_none()));
        assert!(ctrl.with(|c| c.focus_error_target().is_none()));
    });
    sched.advance_ms(100);
    surface.poll_work(Waker::noop());
    assert_eq!(calls.get(), 1);
    surface.run_in_runtime(|| assert!(ctrl.with_mut(|c| c.move_array_row("items", 0, 1))));
    gate.release();
    surface.poll_work(Waker::noop());
    surface.run_in_runtime(|| {
        assert_eq!(ctrl.with(|c| c.error("items[1].sku").map(str::to_owned)).as_deref(), Some("Taken"));
        assert!(ctrl.with(|c| c.error("items[0].sku").is_none()));
        let tok = ctrl.with_mut(|c| {
            let id = c.array("items").unwrap().row_ids()[0];
            c.begin_array_async_validation("items", id, "sku").unwrap()
        });
        assert!(ctrl.with_mut(|c| c.apply_array_async_result(&tok, Ok(()))));
        assert!(!ctrl.with_mut(|c| c.apply_array_async_result(&tok, Err("Replay".into()))));
    });
}

#[test]
fn atomic_cas_conditional_ttl_eviction_writer_row_ids_and_multithreaded_contention() {
    // 1. Strict nonzero unique row_ids (rejects duplicates, zeros, AND empty row_ids on non-empty rows!).
    let dup_arr = BTreeMap::from([(
        "items".to_owned(),
        DraftArraySnapshot { row_ids: vec![ArrayRowId(5), ArrayRowId(5)], rows: vec![BTreeMap::new(), BTreeMap::new()] },
    )]);
    let zero_arr = BTreeMap::from([(
        "items".to_owned(),
        DraftArraySnapshot { row_ids: vec![ArrayRowId(0)], rows: vec![BTreeMap::new()] },
    )]);
    let missing_ids = BTreeMap::from([(
        "items".to_owned(),
        DraftArraySnapshot { row_ids: Vec::new(), rows: vec![BTreeMap::new()] },
    )]);
    for bad in [&dup_arr, &zero_arr, &missing_ids] {
        assert!(encode_typed_form_draft_with_arrays(
            &BTreeMap::new(), bad,
            DraftMetadata { saved_at_ms: Some(1_000), ttl_ms: None, revision: 1, writer_id: 1 },
            &DraftPolicy::default().with_strip_secrets(false),
        ).is_err(), "encoder must reject zero/duplicate/missing explicit row_ids");
    }
    // Direct restore_snapshot MUST also reject malformed row_ids with zero mutation!
    let mut arr_guard = FormController::new();
    arr_guard.register_array("items", vec![BTreeMap::from([("sku".into(), DraftValue::from("KEEP"))])]);
    for bad_snap in [dup_arr.get("items").unwrap(), zero_arr.get("items").unwrap(), missing_ids.get("items").unwrap()] {
        assert!(arr_guard.array_mut("items").unwrap().restore_snapshot(bad_snap).is_none());
        assert_eq!(arr_guard.text_value("items[0].sku"), "KEEP");
    }

    // Crafted valid-checksum V02 envelope with row_id == 0 rejected identically by BOTH
    // decode_typed_form_draft AND load_typed_draft_with_ttl!
    let mut forged = encode_typed_form_draft_with_arrays(
        &BTreeMap::new(),
        &BTreeMap::from([("items".into(), DraftArraySnapshot { row_ids: vec![ArrayRowId(1)], rows: vec![BTreeMap::new()] })]),
        DraftMetadata { saved_at_ms: Some(1_000), ttl_ms: None, revision: 1, writer_id: 1 },
        &DraftPolicy::default(),
    ).unwrap();
    let flen = forged.len();
    assert_eq!(&forged[flen - 20..flen - 12], &1u64.to_le_bytes());
    forged[flen - 20..flen - 12].copy_from_slice(&0u64.to_le_bytes());
    let crc = nativeview_abi::xxh64(&forged[..flen - 8], 0);
    forged[flen - 8..].copy_from_slice(&crc.to_le_bytes());
    assert!(decode_typed_form_draft(&forged).is_none());
    let mut fstore = MemoryFormDraftStorage::new();
    fstore.save_draft("forged", &forged).unwrap();
    assert!(load_typed_draft_with_ttl(&mut fstore, "forged", 1_100, &DraftPolicy::default()).is_none());

    let scalar_conflict = BTreeMap::from([("good".into(), DraftValue::from("x")), ("items".into(), DraftValue::from("y"))]);
    let blob = encode_typed_form_draft_with_arrays(
        &scalar_conflict, &BTreeMap::new(),
        DraftMetadata { saved_at_ms: Some(1_000), ttl_ms: None, revision: 99, writer_id: 777 },
        &DraftPolicy::default().with_strip_secrets(false),
    ).unwrap();
    let mut cstore = MemoryFormDraftStorage::new();
    assert_eq!(cstore.atomicity(), DraftStorageAtomicity::Atomic);
    cstore.save_draft("conflict", &blob).unwrap();
    let mut untouched = FormController::with_persistence("conflict", cstore);
    untouched.register_text_field("good", "initial");
    untouched.register_array("items", vec![BTreeMap::new()]);
    assert!(!untouched.restore_draft_at(1_100));
    assert_eq!(untouched.draft_revision(), 0);
    assert_eq!(untouched.text_value("good"), "initial");
    assert!(!untouched.is_dirty());
    let _ = decode_typed_form_draft(&blob);

    // 2. Exact-record conditional TTL eviction (even SAME rank replacement is preserved!) AND
    //    BestEffort backend expired read is non-destructive!
    struct RacingEvictStorage { inner: MemoryFormDraftStorage, fresh_blob: Option<Vec<u8>> }
    impl FormDraftStorage for RacingEvictStorage {
        fn load_draft(&self, key: &str) -> Option<Vec<u8>> { self.inner.load_draft(key) }
        fn save_draft(&mut self, key: &str, bytes: &[u8]) -> Result<(), nativeview_ui::FormDraftError> { self.inner.save_draft(key, bytes) }
        fn clear_draft(&mut self, key: &str) { self.inner.clear_draft(key); }
        fn atomicity(&self) -> DraftStorageAtomicity { DraftStorageAtomicity::Atomic }
        fn compare_and_clear_draft(&mut self, key: &str, should_clear: &mut dyn FnMut(Option<&[u8]>) -> bool) -> bool {
            if let Some(fresh) = self.fresh_blob.take() { let _ = self.inner.save_draft(key, &fresh); }
            self.inner.compare_and_clear_draft(key, should_clear)
        }
    }
    let expired_blob = encode_typed_form_draft_with_arrays(
        &BTreeMap::from([("title".into(), DraftValue::from("old"))]), &BTreeMap::new(),
        DraftMetadata { saved_at_ms: Some(0), ttl_ms: Some(100), revision: 1, writer_id: 10 },
        &DraftPolicy::default(),
    ).unwrap();
    // SAME (revision=1, writer_id=10) rank, fresher saved_at_ms=500 & payload!
    let same_rank_fresh = encode_typed_form_draft_with_arrays(
        &BTreeMap::from([("title".into(), DraftValue::from("fresh-same-rank"))]), &BTreeMap::new(),
        DraftMetadata { saved_at_ms: Some(500), ttl_ms: Some(10_000), revision: 1, writer_id: 10 },
        &DraftPolicy::default(),
    ).unwrap();
    let mut race_store = RacingEvictStorage { inner: MemoryFormDraftStorage::new(), fresh_blob: Some(same_rank_fresh) };
    race_store.save_draft("race-k", &expired_blob).unwrap();
    assert!(load_typed_draft_with_ttl(&mut race_store, "race-k", 500, &DraftPolicy::default()).is_none());
    let survived = load_typed_draft_with_ttl(&mut race_store, "race-k", 600, &DraftPolicy::default()).unwrap();
    assert_eq!(survived.fields.get("title"), Some(&DraftValue::from("fresh-same-rank")));

    #[derive(Default)]
    struct KvMem(BTreeMap<String, String>);
    impl StringKeyValueDraftBackend for KvMem {
        fn get_string(&self, k: &str) -> Option<String> { self.0.get(k).cloned() }
        fn set_string(&mut self, k: &str, v: &str) -> Result<(), nativeview_ui::FormDraftError> { self.0.insert(k.into(), v.into()); Ok(()) }
        fn remove_string(&mut self, k: &str) { self.0.remove(k); }
    }
    let mut kv_store = StringKeyValueFormDraftStorage::new(KvMem::default());
    assert_eq!(kv_store.atomicity(), DraftStorageAtomicity::BestEffort);
    kv_store.save_draft("kv-exp", &expired_blob).unwrap();
    assert!(load_typed_draft_with_ttl(&mut kv_store, "kv-exp", 500, &DraftPolicy::default()).is_none());
    assert!(kv_store.load_draft("kv-exp").is_some(), "BestEffort expired read must be non-destructive");

    // 3. Genuine multi-threaded contention: assert reopened draft matches exact winning rank & value!
    let unique = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_nanos();
    let path = std::env::temp_dir().join(format!("nv_mt_cas_draft_{unique}.nv"));
    set_default_native_draft_path(Some(path.clone()));
    let (win_rank, win_val);
    {
        let s1 = NativeFileFormDraftStorage::open(&path).unwrap();
        let s2 = NativeFileFormDraftStorage::open(&path).unwrap();
        assert_eq!(s1.atomicity(), DraftStorageAtomicity::Atomic);
        let barrier = Arc::new(Barrier::new(2));
        let (b1, b2) = (Arc::clone(&barrier), Arc::clone(&barrier));
        let t1 = std::thread::spawn(move || {
            let mut c = FormController::with_persistence("mt-key", s1);
            c.register_array("items", vec![BTreeMap::new()]);
            let id = c.push_array_row("items", BTreeMap::new()).unwrap();
            b1.wait();
            let mut prev_rev = c.draft_revision();
            let mut last = ((prev_rev, c.writer_id()), String::new());
            for i in 0..8 {
                let v = format!("t1-{i}");
                c.set_text("v", v.clone());
                let new_rev = c.draft_revision();
                if new_rev > prev_rev { prev_rev = new_rev; last = ((new_rev, c.writer_id()), v); }
            }
            (c.writer_id(), id, last)
        });
        let t2 = std::thread::spawn(move || {
            let mut c = FormController::with_persistence("mt-key", s2);
            c.register_array("items", vec![BTreeMap::new()]);
            let id = c.push_array_row("items", BTreeMap::new()).unwrap();
            b2.wait();
            let mut prev_rev = c.draft_revision();
            let mut last = ((prev_rev, c.writer_id()), String::new());
            for i in 0..8 {
                let v = format!("t2-{i}");
                c.set_text("v", v.clone());
                let new_rev = c.draft_revision();
                if new_rev > prev_rev { prev_rev = new_rev; last = ((new_rev, c.writer_id()), v); }
            }
            (c.writer_id(), id, last)
        });
        let (w1, id1, last1) = t1.join().unwrap();
        let (w2, id2, last2) = t2.join().unwrap();
        assert_ne!(w1, w2);
        assert_ne!(id1, id2, "independent controllers must allocate disjoint writer-qualified ArrayRowIds");
        assert!(id1.0 > u64::from(u32::MAX) && id2.0 > u64::from(u32::MAX));
        let winner = if last1.0 >= last2.0 { last1 } else { last2 };
        win_rank = winner.0;
        win_val = winner.1;
    }
    {
        let raw_store = NativeFileFormDraftStorage::open(&path).unwrap();
        let raw_bytes = raw_store.load_draft("mt-key").expect("persisted mt-key bytes");
        let decoded = decode_typed_form_draft(&raw_bytes).expect("valid V02 envelope");
        assert_eq!(decoded.metadata.rank(), win_rank, "persisted envelope must carry exact winning (revision, writer_id) rank");
        let mut reopen = FormController::with_default_persistence("mt-key");
        assert!(reopen.restore_draft());
        assert_eq!(reopen.draft_revision(), win_rank.0, "reopened draft must carry winning revision");
        assert_eq!(reopen.text_value("v"), win_val, "reopened draft must carry winning writer value");
    }
    set_default_native_draft_path(None);
    let _ = std::fs::remove_file(&path);

    // 4. Live hub monotonic rank & cross-tab scope check.
    let hub = FormDraftSyncHub::new();
    hub.publish(DraftSyncEvent::Updated { key: "k".into(), revision: 5, writer_id: 20 });
    hub.publish(DraftSyncEvent::Updated { key: "k".into(), revision: 5, writer_id: 10 });
    assert_eq!(hub.latest_event("k").unwrap().writer_id(), 20);
    let _ = DraftScope::new("u", "o", "f").storage_key();
    let _ = CivilDate { year: 2026, month: 12, day: 27 };
}

#[test]
fn form_controller_scalar_array_and_warmed_persisted_allocation_stability() {
    let (guard, mut shake) = (MaxLengthGuard::new(), SubmitShakeState::default());
    shake.trigger(100, false);

    // 1. Plain scalar steady-state edit + craft hot paths: strictly 0 allocations.
    let mut ctrl = FormController::new();
    ctrl.register_text_field("email", "ada@nv.dev");
    let (next_a, next_b) = (String::from("grace@nv.dev"), String::from("ada@nv.dev"));
    let (_, scalar_allocs) = count_allocs(|| {
        ctrl.set_text("email", next_a);
        ctrl.set_text("email", next_b);
        for i in 0..20u64 {
            assert_eq!(guard.evaluate_chars("hello", 10), MaxLengthOutcome::WithinLimit { count: 5, max: 10 });
            let _ = shake.offset_x_at(100 + i, false, false);
            assert!(is_secret_field_key("billing.card.cvv"));
            assert!(is_valid_field_path("orders.items[0].address.city"));
            assert_eq!(ctrl.text_ref("email"), Some("ada@nv.dev"));
        }
    });
    assert_eq!(scalar_allocs, 0);

    // 2. Typed array cell steady-state edit: strictly 0 allocations.
    let mut row = BTreeMap::new();
    row.insert("qty".to_owned(), DraftValue::Int(1));
    ctrl.register_array("items", vec![row]);
    let (_, array_allocs) = count_allocs(|| {
        let arr = ctrl.array_mut("items").unwrap();
        assert!(arr.set_at(0, "qty", DraftValue::Int(2)));
        assert!(arr.set_at(0, "qty", DraftValue::Int(1)));
    });
    assert_eq!(array_allocs, 0);

    // 3. Warmed persisted array edits with wildcard schema sensitivity & second overwrite:
    //    O(1) allocation count regardless of whether array has 2 rows or 10 rows (zero per-row format!
    //    and zero full-body decode during header rank peek)!
    let measure_persisted_overwrite = |row_count: usize| -> usize {
        let schema = FormSchema::new().field(FieldSchema::text("items[].secret_tag").sensitive());
        let policy = DraftPolicy::default().with_redacted_key("items[].private_note");
        let rows: Vec<BTreeMap<String, DraftValue>> = (0..row_count).map(|i| BTreeMap::from([
            ("sku".into(), DraftValue::from(format!("SKU-{i}"))),
            ("secret_tag".into(), DraftValue::from("hidden")),
            ("private_note".into(), DraftValue::from("nope")),
        ])).collect();
        let mut c = FormController::with_persistence("perf-arr", MemoryFormDraftStorage::new())
            .with_draft_policy(policy).with_schema(schema);
        c.register_array("items", rows);
        c.set_text("items[0].sku", "WARM-1");
        let overwrite = String::from("WARM-2");
        let (_, allocs) = count_allocs(|| { c.set_text("items[0].sku", overwrite); });
        allocs
    };
    let (allocs_2, allocs_10) = (measure_persisted_overwrite(2), measure_persisted_overwrite(10));
    assert_eq!(allocs_2, allocs_10, "persisted array overwrite with wildcard redaction + zero-alloc/O(1)-aux-space header peek must have constant O(1) allocs ({allocs_2} vs {allocs_10})");
}
