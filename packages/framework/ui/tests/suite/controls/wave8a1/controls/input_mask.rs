//! `InputMask`: formatting, callbacks, controlled values, the caret and an IME.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use nativeview_abi::{EventBatchBuf, SurfaceId, TimestampUs};
use nativeview_reactive::LocalSignal;
use nativeview_text_input::{
    InputMode, TextInput as TextInputTable, TextInputEvent, TextInputEventBufExt, TextSelection,
};
use nativeview_ui::prelude::*;
use nativeview_view::{AnyView, TextProp};

use crate::common::UiHarness;

#[test]
fn input_mask_ui_numeric_mode_formatting_raw_complete_and_ime_guard() {
    let formatted_log: Rc<RefCell<Vec<String>>> = Rc::new(RefCell::new(Vec::new()));
    let raw_log: Rc<RefCell<Vec<String>>> = Rc::new(RefCell::new(Vec::new()));
    let complete_log: Rc<RefCell<Vec<String>>> = Rc::new(RefCell::new(Vec::new()));
    let f_cb = Rc::clone(&formatted_log);
    let r_cb = Rc::clone(&raw_log);
    let c_cb = Rc::clone(&complete_log);

    let mut h = UiHarness::new(move || {
        let fc = Rc::clone(&f_cb);
        let rc = Rc::clone(&r_cb);
        let cc = Rc::clone(&c_cb);
        ThemeProvider::builder()
            .theme(Theme::LIGHT)
            .children(AnyView::new(
                InputMask::builder()
                    .test_id("phone")
                    .pattern(MaskPattern::us_phone())
                    .label("Phone")
                    .helper_text("US 10-digit number")
                    .on_change(move |v: String| fc.borrow_mut().push(v))
                    .on_raw_change(move |v: String| rc.borrow_mut().push(v))
                    .on_complete(move |v: String| cc.borrow_mut().push(v))
                    .build(),
            ))
            .build()
    });

    // Auto InputMode::Numeric for digit-only phone mask.
    let input_id = h.find("phone");
    let ti = h
        .surface
        .store()
        .try_row::<TextInputTable>(input_id)
        .expect("TextInput row");
    assert_eq!(ti.input_mode(), InputMode::Numeric);

    // Partial entry formats cleanly without firing on_complete.
    h.change_text("phone", "415555");
    assert_eq!(
        formatted_log.borrow().last().map(String::as_str),
        Some("(415) 555")
    );
    assert_eq!(raw_log.borrow().last().map(String::as_str), Some("415555"));
    assert!(complete_log.borrow().is_empty());

    // Realistic IME flow: CompositionStart -> CompositionEnd("") cancel preserves "(415) 555"!
    let ts1 = TimestampUs(h.next_ts());
    let ts2 = TimestampUs(h.next_ts());
    let mut b1 = EventBatchBuf::new();
    b1.push_composition(
        SurfaceId::ROOT,
        input_id,
        ts1,
        TextInputEvent::CompositionStart,
        "あ",
    );
    b1.push_composition(
        SurfaceId::ROOT,
        input_id,
        ts2,
        TextInputEvent::CompositionEnd,
        "",
    );
    let _ = h.dispatch_events(b1.as_validated());
    h.render();
    assert_eq!(
        formatted_log.borrow().last().map(String::as_str),
        Some("(415) 555"),
        "IME cancel must not wipe existing masked value"
    );

    // Realistic commit batch: [CompositionEnd(slice), Change(full_buffer)] masks & fires on_complete.
    let ts3 = TimestampUs(h.next_ts());
    let ts4 = TimestampUs(h.next_ts());
    let ts5 = TimestampUs(h.next_ts());
    let mut b2 = EventBatchBuf::new();
    b2.push_composition(
        SurfaceId::ROOT,
        input_id,
        ts3,
        TextInputEvent::CompositionStart,
        "0199",
    );
    b2.push_composition(
        SurfaceId::ROOT,
        input_id,
        ts4,
        TextInputEvent::CompositionEnd,
        "0199",
    );
    b2.push_text_change(SurfaceId::ROOT, input_id, ts5, "(415) 5550199");
    let _ = h.dispatch_events(b2.as_validated());
    h.render();

    assert_eq!(
        formatted_log.borrow().last().map(String::as_str),
        Some("(415) 555-0199")
    );
    assert_eq!(
        raw_log.borrow().last().map(String::as_str),
        Some("4155550199")
    );
    assert_eq!(*complete_log.borrow(), vec!["(415) 555-0199"]);
}

#[test]
fn input_mask_controlled_unnormalized_sync_non_reactive_selection_and_ime_selection_guard() {
    let ext_val: Rc<Cell<Option<LocalSignal<String>>>> = Rc::new(Cell::new(None));
    let ext_slot = Rc::clone(&ext_val);
    let changes: Rc<RefCell<Vec<String>>> = Rc::new(RefCell::new(Vec::new()));
    let changes_cb = Rc::clone(&changes);

    let mut h = UiHarness::new(move || {
        let sig = LocalSignal::new("555-1234".to_owned());
        ext_slot.set(Some(sig));
        let cb = Rc::clone(&changes_cb);
        ThemeProvider::builder()
            .theme(Theme::LIGHT)
            .children(AnyView::new(
                InputMask::builder()
                    .test_id("cm")
                    .pattern(MaskPattern::us_phone())
                    .value(TextProp::Derived(Box::new(move || {
                        std::borrow::Cow::Owned(sig.get())
                    })))
                    .on_change(move |v: String| cb.borrow_mut().push(v))
                    .build(),
            ))
            .build()
    });

    // Unnormalized controlled value `"555-1234"` formats cleanly without reactive loop!
    let input_id = h.find("cm");
    let ti = h
        .surface
        .store()
        .try_row::<TextInputTable>(input_id)
        .expect("TextInput row");
    assert_eq!(ti.value(), "(555) 123-4");
    let vgen_before = ti.value_gen();

    // Updating to another unnormalized form with identical raw digits ("555 1234") is a no-op.
    let sig = ext_val.get().expect("ext sig");
    h.surface.in_root_scope(|| sig.set("555 1234".to_owned()));
    h.render();
    let vgen_after_same = h
        .surface
        .store()
        .try_row::<TextInputTable>(input_id)
        .expect("row")
        .value_gen();
    assert_eq!(vgen_after_same, vgen_before);

    // Cursor move via SelectionChange must NOT bump value_gen or trigger re-formatting.
    let ts_sel = TimestampUs(h.next_ts());
    let mut b_sel = EventBatchBuf::new();
    b_sel.push_selection_change(
        SurfaceId::ROOT,
        input_id,
        ts_sel,
        TextSelection::collapsed(3),
    );
    let _ = h.dispatch_events(b_sel.as_validated());
    h.render();
    assert_eq!(
        h.surface
            .store()
            .try_row::<TextInputTable>(input_id)
            .expect("row")
            .value_gen(),
        vgen_before,
        "selection move must not re-trigger value sync"
    );

    // During active IME composition, `on_change` must NOT write selection_gen (avoiding cursor jump).
    let sgen_before = h
        .surface
        .store()
        .try_row::<TextInputTable>(input_id)
        .expect("row")
        .selection_gen();
    let ts1 = TimestampUs(h.next_ts());
    let ts2 = TimestampUs(h.next_ts());
    let mut b_ime = EventBatchBuf::new();
    b_ime.push_composition(
        SurfaceId::ROOT,
        input_id,
        ts1,
        TextInputEvent::CompositionStart,
        "あ",
    );
    b_ime.push_text_change(SurfaceId::ROOT, input_id, ts2, "(555) 123-4あ");
    let _ = h.dispatch_events(b_ime.as_validated());
    h.render();
    let sgen_during_ime = h
        .surface
        .store()
        .try_row::<TextInputTable>(input_id)
        .expect("row")
        .selection_gen();
    assert_eq!(
        sgen_during_ime, sgen_before,
        "active IME composition must not force-write selection_gen"
    );
}

/// `on_raw_change` gives raw characters and `value` takes them. Where they start like the literals
/// of the mask (`20` in `2099-99-99`), handing them back must not take them for these literals.
#[test]
fn a_raw_value_handed_back_leaves_the_field_as_it_is() {
    let mut h = UiHarness::new(|| {
        let raw = LocalSignal::new(String::new());
        ThemeProvider::builder()
            .theme(Theme::LIGHT)
            .children(AnyView::new(
                InputMask::builder()
                    .test_id("day")
                    .pattern(MaskPattern::parse("2099-99-99"))
                    .value(TextProp::Derived(Box::new(move || {
                        std::borrow::Cow::Owned(raw.get())
                    })))
                    .on_raw_change(move |next: String| raw.set(next))
                    .build(),
            ))
            .build()
    });
    let mut typed = String::new();
    for (digit, shown) in [
        ('2', "202"),
        ('0', "2020"),
        ('1', "2020-1"),
        ('2', "2020-12"),
        ('2', "2020-12-2"),
        ('9', "2020-12-29"),
    ] {
        typed.push(digit);
        h.change_text("day", &typed);
        let field = h.find("day");
        assert_eq!(
            h.raw_str(field, "value"),
            Some(shown),
            "after typing {digit}"
        );
        shown.clone_into(&mut typed);
    }
}
