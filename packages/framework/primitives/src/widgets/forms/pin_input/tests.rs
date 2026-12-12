//! Headless integration tests for [`super`] (`pin_input`).

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use nativeview_abi::{EventBatchBuf, FrameId, KeyEventInput, SurfaceId, TimestampUs};
use nativeview_backend_headless::HeadlessBackend;
use nativeview_tables::tables::{Interaction, TextContent};
use nativeview_tables::TestIdExt;
use nativeview_text_input::{TextInput as TextInputTable, TextInputEventBufExt};
use nativeview_view::{AnyView, Node, ReactiveSurface};

use super::*;

#[test]
fn pin_input_paste_split_numeric_filter_and_backspace() {
    let mut s = PinInputState::new(4, true);
    assert!(s.insert_text("12-a34"));
    assert_eq!(s.value(), "1234");
    assert!(s.is_complete());
    assert!(s.backspace());
    assert_eq!(s.value(), "123");
    assert!(!s.is_complete());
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
                    .children(AnyView::new((
                        Slot::builder().index(0).test_id("otp-0").build(),
                        Slot::builder().index(1).test_id("otp-1").build(),
                        Slot::builder().index(2).test_id("otp-2").build(),
                        Slot::builder().index(3).test_id("otp-3").build(),
                    )))
                    .build(),
            )
    });

    let mut headless = HeadlessBackend::new();
    surface.commit_to(FrameId(1), &mut headless).unwrap();

    // 1. Only hidden_input is focusable (single Tab stop); Root is NOT focusable.
    let root_node = surface.store().get_by_test_id("otp").unwrap();
    let input_node = surface.store().get_by_test_id("otp-input").unwrap();
    assert!(!surface.store().try_row::<Interaction>(root_node).unwrap().focusable());
    assert!(surface.store().try_row::<Interaction>(input_node).unwrap().focusable());

    let ti = surface.store().try_row::<TextInputTable>(input_node).unwrap();
    assert_eq!(ti.input_mode(), InputMode::Numeric);
    assert_eq!(ti.autofill(), Some(AutofillHint::OneTimeCode));

    // 2. While unfocused, data-active is "false" on every slot; Focus/Blur toggles it.
    #[cfg(feature = "web-html")]
    {
        use nativeview_web_html::{DataAttrList, HtmlDataAttrs};
        let read_active = |s: &ReactiveSurface, tid: &str| -> String {
            let n = s.store().get_by_test_id(tid).unwrap();
            let res = s.store().try_row::<HtmlDataAttrs>(n).unwrap().entries();
            s.store()
                .resource::<DataAttrList>(res)
                .unwrap()
                .iter()
                .find(|(k, _)| *k == "active")
                .map(|(_, v)| v.to_owned())
                .unwrap_or_default()
        };
        assert_eq!(read_active(&surface, "otp-0"), "false");
        assert_eq!(read_active(&surface, "otp-2"), "false");

        let mut batch = EventBatchBuf::new();
        batch.push_focus(SurfaceId::ROOT, input_node, TimestampUs(1));
        surface.dispatch_events(batch.as_validated());
        surface.commit_to(FrameId(2), &mut headless).unwrap();
        assert_eq!(read_active(&surface, "otp-0"), "true");

        let slot2 = surface.store().get_by_test_id("otp-2").unwrap();
        batch.clear();
        batch.push_press(SurfaceId::ROOT, slot2, TimestampUs(2), 0.0, 0.0);
        surface.dispatch_events(batch.as_validated());
        surface.commit_to(FrameId(3), &mut headless).unwrap();
        assert_eq!(read_active(&surface, "otp-0"), "false");
        assert_eq!(read_active(&surface, "otp-2"), "true");

        batch.clear();
        batch.push_blur(SurfaceId::ROOT, input_node, TimestampUs(3));
        surface.dispatch_events(batch.as_validated());
        surface.commit_to(FrameId(4), &mut headless).unwrap();
        assert_eq!(read_active(&surface, "otp-2"), "false");
    }

    // 3. Printable KeyDown("4") + TextInputEvent::Change("4") inserts '4' ONCE and does not bubble.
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

    // 4. Multi-char paste splits across all 4 slots and triggers on_complete.
    batch.clear();
    batch.push_text_change(SurfaceId::ROOT, input_node, TimestampUs(7), "48-29");
    surface.dispatch_events(batch.as_validated());
    surface.commit_to(FrameId(6), &mut headless).unwrap();

    assert_eq!(completed.borrow().as_deref(), Some("4829"));
    let slot_text = |s: &ReactiveSurface, tid: &str| -> String {
        let n = s.store().get_by_test_id(tid).unwrap();
        let child = s.store().children(n)[0];
        s.store()
            .try_row::<TextContent>(child)
            .map(|t| t.text().to_owned())
            .unwrap_or_default()
    };
    assert_eq!(slot_text(&surface, "otp-0"), "4");
    assert_eq!(slot_text(&surface, "otp-1"), "8");
    assert_eq!(slot_text(&surface, "otp-2"), "2");
    assert_eq!(slot_text(&surface, "otp-3"), "9");
}
