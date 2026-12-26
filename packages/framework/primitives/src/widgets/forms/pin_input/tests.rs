//! Headless integration tests for [`super`] (`pin_input`).

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use nativeview_abi::{
    EventBatchBuf, EventFlags, FrameId, KeyEventInput, KeyOutcome, LayoutEventInput,
    PointerEventInput, SurfaceId, TimestampUs,
};
use nativeview_backend_headless::HeadlessBackend;
use nativeview_reactive::{create_effect, untrack, LocalSignal};
use nativeview_style::{StyleEnv, ThemeValues};
use nativeview_tables::tables::{Accessibility, AriaRelations, Interaction, TextContent};
use nativeview_tables::TestIdExt;
use nativeview_text_input::{TextInput as TextInputTable, TextInputEventBufExt};
use nativeview_view::{AnyView, Node, ReactiveSurface, ScopedTheme, Text, View, component};

use super::*;

#[cfg(feature = "web-html")]
fn read_data_attr(surface: &ReactiveSurface, tid: &str, key: &str) -> String {
    use nativeview_web_html::{DataAttrList, HtmlDataAttrs};
    let n = surface.store().get_by_test_id(tid).unwrap();
    let res = surface.store().try_row::<HtmlDataAttrs>(n).unwrap().entries();
    surface
        .store()
        .resource::<DataAttrList>(res)
        .unwrap()
        .iter()
        .find(|(k, _)| *k == key)
        .map(|(_, v)| v.to_owned())
        .unwrap_or_default()
}

fn slot_text(surface: &ReactiveSurface, tid: &str) -> String {
    let n = surface.store().get_by_test_id(tid).unwrap();
    let child = surface.store().children(n)[0];
    surface
        .store()
        .try_row::<TextContent>(child)
        .map(|t| t.text().to_owned())
        .unwrap_or_default()
}

#[component]
fn CaptureCtx(target: Rc<RefCell<Option<PinInputContext>>>) -> impl View {
    *target.borrow_mut() = use_pin_input();
    Node::new()
}

fn slots_view(prefix: &'static str, range: std::ops::Range<usize>) -> AnyView {
    AnyView::new(
        range
            .map(|i| AnyView::new(Slot::builder().index(i).test_id(format!("{prefix}-{i}")).build()))
            .collect::<Vec<_>>(),
    )
}

#[test]
fn pin_input_single_tab_stop_focus_gated_data_active_and_no_double_insert_on_keydown() {
    let completed: Rc<RefCell<Option<String>>> = Rc::new(RefCell::new(None));
    let comp_cb = Rc::clone(&completed);
    let changes: Rc<RefCell<Vec<String>>> = Rc::new(RefCell::new(Vec::new()));
    let changes_cb = Rc::clone(&changes);
    let ancestor_keys = Rc::new(Cell::new(0u32));
    let anc_cb = Rc::clone(&ancestor_keys);

    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
        let comp = Rc::clone(&comp_cb);
        let ch = Rc::clone(&changes_cb);
        let anc = Rc::clone(&anc_cb);
        Node::new()
            .on_key(InteractionEvent::KeyDown, move |_| {
                anc.set(anc.get() + 1);
            })
            .child(
                Root::builder()
                    .length(4)
                    .numeric_only(true)
                    .test_id("otp")
                    .on_value_change(move |v| ch.borrow_mut().push(v))
                    .on_complete(move |code| *comp.borrow_mut() = Some(code))
                    .children(slots_view("otp", 0..4))
                    .build(),
            )
    });

    let mut headless = HeadlessBackend::new();
    surface.commit_to(FrameId(1), &mut headless).unwrap();

    let root_node = surface.store().get_by_test_id("otp").unwrap();
    let input_node = surface.store().get_by_test_id("otp-input").unwrap();
    assert!(!surface.store().try_row::<Interaction>(root_node).unwrap().focusable());
    assert!(surface.store().try_row::<Interaction>(input_node).unwrap().focusable());

    let ti = surface.store().try_row::<TextInputTable>(input_node).unwrap();
    assert_eq!(ti.input_mode(), InputMode::Numeric);
    assert_eq!(ti.autofill(), Some(AutofillHint::OneTimeCode));

    #[cfg(feature = "web-html")]
    {
        assert_eq!(read_data_attr(&surface, "otp-0", "active"), "false");
        assert_eq!(read_data_attr(&surface, "otp-2", "active"), "false");

        let mut batch = EventBatchBuf::new();
        batch.push_focus(SurfaceId::ROOT, input_node, TimestampUs(1));
        surface.dispatch_events(batch.as_validated());
        surface.commit_to(FrameId(2), &mut headless).unwrap();
        assert_eq!(read_data_attr(&surface, "otp-0", "active"), "true");

        let slot2 = surface.store().get_by_test_id("otp-2").unwrap();
        batch.clear();
        batch.push_press(SurfaceId::ROOT, slot2, TimestampUs(2), 0.0, 0.0);
        surface.dispatch_events(batch.as_validated());
        surface.commit_to(FrameId(3), &mut headless).unwrap();
        assert_eq!(read_data_attr(&surface, "otp-0", "active"), "false");
        assert_eq!(read_data_attr(&surface, "otp-2", "active"), "true");

        batch.clear();
        batch.push_blur(SurfaceId::ROOT, input_node, TimestampUs(3));
        surface.dispatch_events(batch.as_validated());
        surface.commit_to(FrameId(4), &mut headless).unwrap();
        assert_eq!(read_data_attr(&surface, "otp-2", "active"), "false");
    }

    let slot0 = surface.store().get_by_test_id("otp-0").unwrap();
    let mut batch = EventBatchBuf::new();
    batch.push_press(SurfaceId::ROOT, slot0, TimestampUs(4), 0.0, 0.0);
    batch.push_key_down(KeyEventInput::new(SurfaceId::ROOT, input_node, TimestampUs(5), "4"));
    batch.push_text_change(SurfaceId::ROOT, input_node, TimestampUs(6), "4");
    surface.dispatch_events(batch.as_validated());
    surface.commit_to(FrameId(5), &mut headless).unwrap();

    assert_eq!(ancestor_keys.get(), 0, "printable KeyDown must not bubble");
    assert_eq!(
        surface.store().try_row::<TextInputTable>(input_node).unwrap().value(),
        "4"
    );
    assert_eq!(changes.borrow().as_slice(), &["4"]);

    batch.clear();
    batch.push_text_change(SurfaceId::ROOT, input_node, TimestampUs(7), "48-29");
    surface.dispatch_events(batch.as_validated());
    surface.commit_to(FrameId(6), &mut headless).unwrap();

    assert_eq!(completed.borrow().as_deref(), Some("4829"));
    assert_eq!(slot_text(&surface, "otp-0"), "4");
    assert_eq!(slot_text(&surface, "otp-1"), "8");
    assert_eq!(slot_text(&surface, "otp-2"), "2");
    assert_eq!(slot_text(&surface, "otp-3"), "9");
}

#[test]
fn pin_input_prevents_double_backspace_and_supports_delete_and_soft_keyboard_backspace() {
    let changes: Rc<RefCell<Vec<String>>> = Rc::new(RefCell::new(Vec::new()));
    let changes_cb = Rc::clone(&changes);
    let captured_ctx: Rc<RefCell<Option<PinInputContext>>> = Rc::new(RefCell::new(None));
    let ctx_capture = Rc::clone(&captured_ctx);

    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
        let ch = Rc::clone(&changes_cb);
        let cap = Rc::clone(&ctx_capture);
        Root::builder()
            .length(4)
            .default_value("1234")
            .test_id("otp")
            .on_value_change(move |v| ch.borrow_mut().push(v))
            .children(AnyView::new((
                CaptureCtx::builder().target(cap).build(),
                slots_view("otp", 0..4),
            )))
            .build()
    });

    let mut headless = HeadlessBackend::new();
    surface.commit_to(FrameId(1), &mut headless).unwrap();
    let input_node = surface.store().get_by_test_id("otp-input").unwrap();
    let ctx = captured_ctx.borrow().unwrap();

    // 1. Hardware Backspace fires KeyDown("Backspace") + native echo Change("123"): must delete
    //    ONLY slot 3 (NOT double-delete to "12").
    let mut batch = EventBatchBuf::new();
    batch.push_key_down(KeyEventInput::new(SurfaceId::ROOT, input_node, TimestampUs(1), "Backspace"));
    batch.push_text_change(SurfaceId::ROOT, input_node, TimestampUs(2), "123");
    surface.dispatch_events(batch.as_validated());
    surface.commit_to(FrameId(2), &mut headless).unwrap();

    assert_eq!(surface.runtime().run(|| ctx.value()), "123");
    assert_eq!(surface.runtime().run(|| ctx.last_direction()), -1);
    assert_eq!(changes.borrow().as_slice(), &["123"]);

    // 2. Soft-keyboard backspace (TextInputEvent::Change without KeyDown) still deletes one slot.
    batch.clear();
    batch.push_text_change(SurfaceId::ROOT, input_node, TimestampUs(3), "12");
    surface.dispatch_events(batch.as_validated());
    surface.commit_to(FrameId(3), &mut headless).unwrap();
    assert_eq!(surface.runtime().run(|| ctx.value()), "12");

    // 3. Refill and test middle-slot Backspace + mismatched native trailing echo ("123").
    surface.runtime().run(|| ctx.set_value("1234"));
    surface.commit_to(FrameId(4), &mut headless).unwrap();
    let slot1 = surface.store().get_by_test_id("otp-1").unwrap();
    batch.clear();
    batch.push_press(SurfaceId::ROOT, slot1, TimestampUs(4), 0.0, 0.0);
    batch.push_key_down(KeyEventInput::new(SurfaceId::ROOT, input_node, TimestampUs(5), "Backspace"));
    batch.push_text_change(SurfaceId::ROOT, input_node, TimestampUs(6), "123");
    surface.dispatch_events(batch.as_validated());
    surface.commit_to(FrameId(5), &mut headless).unwrap();

    surface.runtime().run(|| {
        assert_eq!(ctx.slot(0), Some('1'));
        assert_eq!(ctx.slot(1), None);
        assert_eq!(ctx.slot(2), Some('3'));
        assert_eq!(ctx.slot(3), Some('4'));
    });

    // 4. Delete key clears active slot without moving active_index backward and without pushing
    //    a stale pending delete that could swallow a later soft-keyboard backspace.
    surface.runtime().run(|| ctx.set_value("5678"));
    surface.commit_to(FrameId(6), &mut headless).unwrap();
    batch.clear();
    batch.push_press(SurfaceId::ROOT, slot1, TimestampUs(7), 0.0, 0.0);
    batch.push_key_down(KeyEventInput::new(SurfaceId::ROOT, input_node, TimestampUs(8), "Delete"));
    surface.dispatch_events(batch.as_validated());
    surface.commit_to(FrameId(7), &mut headless).unwrap();

    surface.runtime().run(|| {
        assert_eq!(ctx.slot(1), None);
        assert_eq!(ctx.active_index(), 1);
        assert_eq!(ctx.value(), "578");
    });

    // 5. SelectAll + Backspace (`KeyDown("Backspace")` + `Change("")`) clears every slot.
    batch.clear();
    batch.push_key_down(KeyEventInput::new(SurfaceId::ROOT, input_node, TimestampUs(9), "Backspace"));
    batch.push_text_change(SurfaceId::ROOT, input_node, TimestampUs(10), "");
    surface.dispatch_events(batch.as_validated());
    surface.commit_to(FrameId(8), &mut headless).unwrap();
    surface.runtime().run(|| {
        assert_eq!(ctx.value(), "");
        assert_eq!(ctx.active_index(), 0);
    });
}

#[test]
fn pin_input_controlled_sync_reset_and_on_complete_non_duplication() {
    let ext_value: Rc<RefCell<Option<LocalSignal<String>>>> = Rc::new(RefCell::new(None));
    let ext_capture = Rc::clone(&ext_value);
    let change_log: Rc<RefCell<Vec<String>>> = Rc::new(RefCell::new(Vec::new()));
    let complete_log: Rc<RefCell<Vec<String>>> = Rc::new(RefCell::new(Vec::new()));
    let ch_cb = Rc::clone(&change_log);
    let comp_cb = Rc::clone(&complete_log);

    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
        let code = LocalSignal::new("12".to_owned());
        *ext_capture.borrow_mut() = Some(code);
        let ch = Rc::clone(&ch_cb);
        let comp = Rc::clone(&comp_cb);
        Root::builder()
            .length(4)
            .value(move || Some(code.get()))
            .test_id("ctrl")
            .on_value_change(move |v: String| {
                ch.borrow_mut().push(v.clone());
                code.set(v);
            })
            .on_complete(move |v| comp.borrow_mut().push(v))
            .children(slots_view("ctrl", 0..4))
            .build()
    });

    let mut headless = HeadlessBackend::new();
    surface.commit_to(FrameId(1), &mut headless).unwrap();
    let code_sig = ext_value.borrow().unwrap();
    let input_node = surface.store().get_by_test_id("ctrl-input").unwrap();

    assert_eq!(slot_text(&surface, "ctrl-0"), "1");
    assert_eq!(slot_text(&surface, "ctrl-1"), "2");
    assert!(change_log.borrow().is_empty());
    assert!(complete_log.borrow().is_empty());

    // User completes the code -> on_value_change and on_complete each fire ONCE (no echo loop).
    let mut batch = EventBatchBuf::new();
    batch.push_text_change(SurfaceId::ROOT, input_node, TimestampUs(1), "1234");
    surface.dispatch_events(batch.as_validated());
    surface.commit_to(FrameId(2), &mut headless).unwrap();

    assert_eq!(change_log.borrow().as_slice(), &["1234"]);
    assert_eq!(complete_log.borrow().as_slice(), &["1234"]);

    // Repeated identical text change must NOT re-fire on_complete.
    batch.clear();
    batch.push_text_change(SurfaceId::ROOT, input_node, TimestampUs(2), "1234");
    surface.dispatch_events(batch.as_validated());
    surface.commit_to(FrameId(3), &mut headless).unwrap();
    assert_eq!(complete_log.borrow().as_slice(), &["1234"]);

    // Controlled external reset to "" clears slots without firing callbacks.
    surface.runtime().run(|| code_sig.set(String::new()));
    surface.commit_to(FrameId(4), &mut headless).unwrap();
    assert_eq!(slot_text(&surface, "ctrl-0"), "");
    assert_eq!(slot_text(&surface, "ctrl-3"), "");
    assert_eq!(change_log.borrow().as_slice(), &["1234"]);
    assert_eq!(complete_log.borrow().as_slice(), &["1234"]);

    // Controlled external fill to "9999" syncs slots without firing on_complete.
    surface.runtime().run(|| code_sig.set("9999".to_owned()));
    surface.commit_to(FrameId(5), &mut headless).unwrap();
    assert_eq!(slot_text(&surface, "ctrl-0"), "9");
    assert_eq!(slot_text(&surface, "ctrl-3"), "9");
    assert_eq!(complete_log.borrow().as_slice(), &["1234"]);
}

#[test]
fn pin_input_rtl_navigation_read_only_status_aria_and_focus_callbacks() {
    let status_sig_cell: Rc<RefCell<Option<LocalSignal<PinInputStatus>>>> =
        Rc::new(RefCell::new(None));
    let status_cap = Rc::clone(&status_sig_cell);
    let focus_count = Rc::new(Cell::new(0u32));
    let blur_count = Rc::new(Cell::new(0u32));
    let f_cb = Rc::clone(&focus_count);
    let b_cb = Rc::clone(&blur_count);
    let captured_ctx: Rc<RefCell<Option<PinInputContext>>> = Rc::new(RefCell::new(None));
    let ctx_cap = Rc::clone(&captured_ctx);

    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
        let st = LocalSignal::new(PinInputStatus::Idle);
        let ro = LocalSignal::new(true);
        *status_cap.borrow_mut() = Some(st);
        let fc = Rc::clone(&f_cb);
        let bc = Rc::clone(&b_cb);
        let cap = Rc::clone(&ctx_cap);
        let rtl_env = StyleEnv { is_rtl: true, ..StyleEnv::default() };
        ScopedTheme::builder()
            .theme(ThemeValues::light())
            .env(rtl_env)
            .children(AnyView::new(
                Root::builder()
                    .length(6)
                    .default_value("123456")
                    .read_only(move || ro.get())
                    .status(move || st.get())
                    .autofocus(true)
                    .aria_labelledby("otp-label")
                    .aria_describedby("otp-hint")
                    .test_id("rtl")
                    .on_focus(move |()| fc.set(fc.get() + 1))
                    .on_blur(move |()| bc.set(bc.get() + 1))
                    .children(AnyView::new((
                        CaptureCtx::builder().target(cap).build(),
                        Group::builder()
                            .start(0)
                            .end(3)
                            .test_id("rtl-g0")
                            .children(slots_view("rtl", 0..3))
                            .build(),
                        Separator::builder()
                            .test_id("rtl-sep")
                            .children(AnyView::new(Text("-")))
                            .build(),
                        Group::builder()
                            .start(3)
                            .end(6)
                            .test_id("rtl-g1")
                            .children(slots_view("rtl", 3..6))
                            .build(),
                    )))
                    .build(),
            ))
            .build()
    });

    let mut headless = HeadlessBackend::new();
    surface.commit_to(FrameId(1), &mut headless).unwrap();

    let input_node = surface.store().get_by_test_id("rtl-input").unwrap();
    let sep_node = surface.store().get_by_test_id("rtl-sep").unwrap();
    let ctx = captured_ctx.borrow().unwrap();
    let status_sig = status_sig_cell.borrow().unwrap();

    // Autofocus, read_only, and ARIA relations wired on hidden input; Separator is aria-hidden.
    let inter = surface.store().try_row::<Interaction>(input_node).unwrap();
    assert!(inter.focusable());
    assert!(inter.autofocus());
    let ti = surface.store().try_row::<TextInputTable>(input_node).unwrap();
    assert!(ti.read_only());
    let a11y = surface.store().try_row::<Accessibility>(input_node).unwrap();
    assert!(a11y.read_only());
    assert!(!a11y.invalid());
    assert!(!a11y.busy());
    let rel = surface.store().resource::<AriaRelations>(a11y.relations()).unwrap();
    assert_eq!(rel.labelled_by(), "otp-label");
    assert_eq!(rel.described_by(), "otp-hint");
    assert!(surface.store().try_row::<Accessibility>(sep_node).unwrap().hidden());

    // Status transitions update aria-busy (Verifying) and aria-invalid (Error).
    surface
        .runtime()
        .run(|| status_sig.set(PinInputStatus::Verifying));
    surface.commit_to(FrameId(2), &mut headless).unwrap();
    let a11y = surface.store().try_row::<Accessibility>(input_node).unwrap();
    assert!(a11y.busy());
    assert!(!a11y.invalid());

    surface
        .runtime()
        .run(|| status_sig.set(PinInputStatus::Error));
    surface.commit_to(FrameId(3), &mut headless).unwrap();
    let a11y = surface.store().try_row::<Accessibility>(input_node).unwrap();
    assert!(!a11y.busy());
    assert!(a11y.invalid());

    // Focus/Blur callbacks fire once per transition; read_only blocks Backspace/Delete/Change
    // while allowing Home/End and RTL ArrowLeft/ArrowRight navigation.
    let mut batch = EventBatchBuf::new();
    batch.push_focus(SurfaceId::ROOT, input_node, TimestampUs(1));
    batch.push_key_down(KeyEventInput::new(SurfaceId::ROOT, input_node, TimestampUs(2), "Backspace"));
    batch.push_key_down(KeyEventInput::new(SurfaceId::ROOT, input_node, TimestampUs(3), "Delete"));
    batch.push_text_change(SurfaceId::ROOT, input_node, TimestampUs(4), "999999");
    batch.push_key_down(KeyEventInput::new(SurfaceId::ROOT, input_node, TimestampUs(5), "Home"));
    // In RTL, ArrowLeft moves to index + 1 (0 -> 1).
    batch.push_key_down(KeyEventInput::new(SurfaceId::ROOT, input_node, TimestampUs(6), "ArrowLeft"));
    surface.dispatch_events(batch.as_validated());
    surface.commit_to(FrameId(4), &mut headless).unwrap();

    assert_eq!(focus_count.get(), 1);
    surface.runtime().run(|| {
        assert_eq!(ctx.value(), "123456", "read_only must block edits");
        assert_eq!(ctx.active_index(), 1, "RTL ArrowLeft advances logical index");
    });

    // Clicking another slot while already focused must not double-fire on_focus.
    let slot4 = surface.store().get_by_test_id("rtl-4").unwrap();
    batch.clear();
    batch.push_press(SurfaceId::ROOT, slot4, TimestampUs(7), 0.0, 0.0);
    surface.dispatch_events(batch.as_validated());
    surface.commit_to(FrameId(5), &mut headless).unwrap();
    assert_eq!(focus_count.get(), 1);
    assert_eq!(surface.runtime().run(|| ctx.active_index()), 4);

    #[cfg(feature = "web-html")]
    {
        assert_eq!(read_data_attr(&surface, "rtl-g0", "active"), "false");
        assert_eq!(read_data_attr(&surface, "rtl-g0", "filled"), "true");
        assert_eq!(read_data_attr(&surface, "rtl-g1", "active"), "true");
        assert_eq!(read_data_attr(&surface, "rtl-g1", "status"), "error");
        assert_eq!(read_data_attr(&surface, "rtl-g1", "invalid"), "true");
        assert_eq!(read_data_attr(&surface, "rtl-g1", "readonly"), "true");
        assert_eq!(read_data_attr(&surface, "rtl-4", "complete"), "true");
    }

    batch.clear();
    batch.push_blur(SurfaceId::ROOT, input_node, TimestampUs(8));
    surface.dispatch_events(batch.as_validated());
    surface.commit_to(FrameId(6), &mut headless).unwrap();
    assert_eq!(blur_count.get(), 1);
    assert!(!surface.store().try_row::<Interaction>(input_node).unwrap().autofocus());

    // Imperative request_focus re-arms Interaction::autofocus cleanly after blur.
    surface.runtime().run(|| ctx.request_focus());
    surface.commit_to(FrameId(7), &mut headless).unwrap();
    assert!(surface.store().try_row::<Interaction>(input_node).unwrap().autofocus());
}

#[test]
fn pin_input_custom_slot_children_read_use_pin_input_slot_and_context_hooks() {
    #[component]
    fn CustomDigit() -> impl View {
        let slot = use_pin_input_slot().expect("slot context");
        let root = use_pin_input().expect("root context");
        Text(move || {
            let ch = slot.char().map_or('_', |c| if slot.is_masked() { '*' } else { c });
            format!(
                "i={}:c={ch}:f={}:a={}:st={}:dir={}:rev={}",
                slot.index(),
                u8::from(slot.is_filled()),
                u8::from(slot.is_active()),
                slot.status().as_str(),
                root.last_direction(),
                root.change_rev(),
            )
        })
    }

    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, || {
        Root::builder()
            .length(3)
            .status(PinInputStatus::Success)
            .test_id("cust")
            .children(AnyView::new((
                Slot::builder()
                    .index(0)
                    .test_id("cust-0")
                    .children(AnyView::new(CustomDigit::new()))
                    .build(),
                Slot::builder()
                    .index(1)
                    .test_id("cust-1")
                    .children(AnyView::new(CustomDigit::new()))
                    .build(),
                Slot::builder()
                    .index(2)
                    .test_id("cust-2")
                    .children(AnyView::new(CustomDigit::new()))
                    .build(),
            )))
            .build()
    });

    let mut headless = HeadlessBackend::new();
    surface.commit_to(FrameId(1), &mut headless).unwrap();
    assert_eq!(slot_text(&surface, "cust-0"), "i=0:c=_:f=0:a=0:st=success:dir=0:rev=0");

    let input_node = surface.store().get_by_test_id("cust-input").unwrap();
    let mut batch = EventBatchBuf::new();
    batch.push_focus(SurfaceId::ROOT, input_node, TimestampUs(1));
    batch.push_text_change(SurfaceId::ROOT, input_node, TimestampUs(2), "0");
    surface.dispatch_events(batch.as_validated());
    surface.commit_to(FrameId(2), &mut headless).unwrap();

    assert_eq!(slot_text(&surface, "cust-0"), "i=0:c=0:f=1:a=0:st=success:dir=1:rev=1");
    assert_eq!(slot_text(&surface, "cust-1"), "i=1:c=_:f=0:a=1:st=success:dir=1:rev=1");
}

#[test]
fn pin_input_hidden_input_hit_testing_key_prevent_default_and_direction_order() {
    let captured_ctx: Rc<RefCell<Option<PinInputContext>>> = Rc::new(RefCell::new(None));
    let ctx_cap = Rc::clone(&captured_ctx);
    let observed_dirs: Rc<RefCell<Vec<(String, i8)>>> = Rc::new(RefCell::new(Vec::new()));
    let dirs_cb = Rc::clone(&observed_dirs);
    let ancestor_keys = Rc::new(Cell::new(0u32));
    let anc_cb = Rc::clone(&ancestor_keys);

    #[component]
    fn Observer(target: Rc<RefCell<Option<PinInputContext>>>, log: Rc<RefCell<Vec<(String, i8)>>>) -> impl View {
        if let Some(ctx) = use_pin_input() {
            *target.borrow_mut() = Some(ctx);
            create_effect(move || { log.borrow_mut().push((ctx.value(), untrack(|| ctx.last_direction()))); });
        }
        Node::new()
    }

    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
        let (cap, log, anc) = (Rc::clone(&ctx_cap), Rc::clone(&dirs_cb), Rc::clone(&anc_cb));
        Node::new()
            .on_key(InteractionEvent::KeyDown, move |_| anc.set(anc.get() + 1))
            .child(Root::builder().length(6).test_id("hit").children(AnyView::new((
                Observer::builder().target(cap).log(log).build(),
                slots_view("hit", 0..6),
            ))).build())
    });

    let mut headless = HeadlessBackend::new();
    surface.commit_to(FrameId(1), &mut headless).unwrap();
    let input_node = surface.store().get_by_test_id("hit-input").unwrap();
    let ctx = captured_ctx.borrow().unwrap();

    // Publish slot rects (6 slots: 0..3 at x=0..136, 40px gap, 3..6 at x=176..312).
    let slot_xs = [0.0_f32, 48.0, 96.0, 176.0, 224.0, 272.0];
    let mut batch = EventBatchBuf::new();
    for (i, &x) in slot_xs.iter().enumerate() {
        let node = surface.store().get_by_test_id(&format!("hit-{i}")).unwrap();
        batch.push_layout(LayoutEventInput {
            surface: SurfaceId::ROOT, node, timestamp: TimestampUs(1), x, y: 10.0, width: 40.0, height: 48.0,
        });
    }
    // Empty input click at slot 4 clamps to slot 0; filled input click jumps to slot 4 without Press clobber.
    batch.push_pointer(PointerEventInput::at(SurfaceId::ROOT, input_node, TimestampUs(2), InteractionEvent::PointerDown, 244.0, 34.0));
    batch.push_press(SurfaceId::ROOT, input_node, TimestampUs(2), 0.0, 0.0);
    surface.dispatch_events(batch.as_validated());
    surface.commit_to(FrameId(2), &mut headless).unwrap();
    assert_eq!(surface.runtime().run(|| (ctx.active_index(), ctx.focused())), (0, true));

    surface.runtime().run(|| ctx.set_value("123456"));
    batch.clear();
    batch.push_pointer(PointerEventInput::at(SurfaceId::ROOT, input_node, TimestampUs(2), InteractionEvent::PointerDown, 244.0, 34.0));
    batch.push_press(SurfaceId::ROOT, input_node, TimestampUs(2), 0.0, 0.0);
    surface.dispatch_events(batch.as_validated());
    surface.commit_to(FrameId(3), &mut headless).unwrap();
    assert_eq!(surface.runtime().run(|| (ctx.active_index(), ctx.focused())), (4, true));

    batch.clear();
    batch.push_press(SurfaceId::ROOT, input_node, TimestampUs(3), 164.0, 34.0);
    surface.dispatch_events(batch.as_validated());
    surface.commit_to(FrameId(4), &mut headless).unwrap();
    assert_eq!(surface.runtime().run(|| ctx.active_index()), 3);

    // Nav, Backspace & Delete prevent_default + stop_propagation; Cmd/Ctrl chords pass untouched.
    for key in ["Backspace", "Delete", "ArrowLeft", "ArrowRight", "Home", "End"] {
        batch.clear();
        batch.push_key_down(KeyEventInput::new(SurfaceId::ROOT, input_node, TimestampUs(4), key));
        surface.dispatch_events(batch.as_validated());
        assert_eq!(surface.take_key_outcome(), KeyOutcome::DefaultPrevented, "key={key}");
    }
    assert_eq!(ancestor_keys.get(), 0);

    let mut cmd_v = KeyEventInput::new(SurfaceId::ROOT, input_node, TimestampUs(5), "v");
    cmd_v.flags = EventFlags::from_modifiers(true, false, false, false, false);
    batch.clear();
    batch.push_key_down(cmd_v);
    surface.dispatch_events(batch.as_validated());
    assert_eq!(surface.take_key_outcome(), KeyOutcome::Unconsumed);
    assert_eq!(ancestor_keys.get(), 1);

    // Backspace -> retype same digit (no swallowed echo) + Cmd+A -> Backspace (full clear)
    // + Cmd+A -> type digit (full replace rather than trailing delete).
    surface.runtime().run(|| ctx.set_value("12"));
    batch.clear();
    batch.push_key_down(KeyEventInput::new(SurfaceId::ROOT, input_node, TimestampUs(6), "Backspace"));
    batch.push_key_down(KeyEventInput::new(SurfaceId::ROOT, input_node, TimestampUs(7), "2"));
    batch.push_text_change(SurfaceId::ROOT, input_node, TimestampUs(7), "12");
    surface.dispatch_events(batch.as_validated());
    assert_eq!(surface.runtime().run(|| ctx.value()), "12");
    let mut cmd_a = KeyEventInput::new(SurfaceId::ROOT, input_node, TimestampUs(8), "a");
    cmd_a.flags = EventFlags::from_modifiers(true, false, false, false, false);
    batch.clear();
    batch.push_key_down(cmd_a.clone());
    batch.push_key_down(KeyEventInput::new(SurfaceId::ROOT, input_node, TimestampUs(9), "2"));
    batch.push_text_change(SurfaceId::ROOT, input_node, TimestampUs(9), "2");
    surface.dispatch_events(batch.as_validated());
    assert_eq!(surface.runtime().run(|| ctx.value()), "2");
    surface.runtime().run(|| ctx.set_value("12345"));
    batch.clear();
    batch.push_key_down(cmd_a);
    batch.push_key_down(KeyEventInput::new(SurfaceId::ROOT, input_node, TimestampUs(10), "Backspace"));
    surface.dispatch_events(batch.as_validated());
    assert_eq!(surface.runtime().run(|| ctx.value()), "");

    // Direction updates atomically BEFORE state inside batch (+1 on insert, -1 on clear).
    surface.commit_to(FrameId(5), &mut headless).unwrap();
    observed_dirs.borrow_mut().clear();
    surface.runtime().run(|| ctx.set_value("123"));
    surface.commit_to(FrameId(6), &mut headless).unwrap();
    surface.runtime().run(|| ctx.clear());
    surface.commit_to(FrameId(7), &mut headless).unwrap();
    assert_eq!(observed_dirs.borrow().as_slice(), &[("123".to_owned(), 1), (String::new(), -1)]);
}
