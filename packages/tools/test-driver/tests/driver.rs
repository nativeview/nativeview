use nativeview_store::Length;
use nativeview_test_driver::{AriaRole, TestDriver};
use nativeview_view::{AriaProps, Node, Text};
use std::{cell::Cell, rc::Rc, time::Duration};

#[test]
fn semantic_queries_follow_real_input_and_virtual_time() {
    let n = Rc::new(Cell::new(0));
    let out = n.clone();
    let mut driver = TestDriver::new(move || {
        Node::new()
            .width(Length::points(160.))
            .height(Length::points(48.))
            .test_id("save")
            .aria(AriaProps::new().role(AriaRole::Button).label("Save"))
            .on_press(move |_| out.set(out.get() + 1))
            .child(Text("Submit"))
    });
    let id = driver.find_by_role(AriaRole::Button, "Save").unwrap();
    assert_eq!(Some(id), driver.find_by_label("Save"));
    assert_eq!(Some(id), driver.find_by_test_id("save"));
    use nativeview_test_support::text::{TextScope, test_id_text};
    assert_eq!(
        test_id_text(driver.host().surface.store(), "save", TextScope::Visible),
        "Submit"
    );
    assert!(driver.find_by_text("Submit").is_some());
    assert_eq!(driver.find_by_label("Missing"), None);
    let rect = driver.rect(id).unwrap();
    assert_eq!((rect.width, rect.height), (160., 48.));
    driver.assert_rect(id, rect);
    driver.assert_accessible();
    let shot = driver.snapshot();
    assert!(shot.contains("Submit"));
    driver.advance(Duration::from_micros(500));
    driver.advance(Duration::from_micros(500));
    assert_eq!(driver.now(), Duration::from_millis(1));
    driver.assert_snapshot(&shot);
    driver.tap(id);
    assert_eq!(n.get(), 1);
    driver.double_tap(id);
    assert_eq!(n.get(), 3);
    driver.press_key("Tab");
    assert_eq!(driver.focused(), Some(id));
    driver.press_key("Enter");
    assert_eq!(n.get(), 4);
    driver.press_key("Escape");
}

#[test]
fn unnamed_controls_fail_the_same_audit_as_devtools() {
    let driver = TestDriver::new(|| Node::new().aria(AriaProps::new().role(AriaRole::Button)));
    assert!(
        driver
            .audit()
            .issues
            .iter()
            .any(|issue| issue.code == "MISSING_NAME")
    );
}

#[test]
fn matrix_visits_every_case_and_reports_overflow_by_width() {
    let reports = nativeview_test_driver::verify::audit_route("/wide", || {
        Node::new()
            .width(Length::points(600.))
            .height(Length::points(50.))
    });
    assert_eq!(reports.len(), 8);
    for report in reports {
        assert_eq!(
            report
                .issues
                .iter()
                .any(|i| i.code == "horizontal-overflow"),
            report.width == 390,
            "{report:?}"
        );
    }
}

#[test]
fn text_input_and_drag_dispatch_typed_host_events() {
    use nativeview_abi::InteractionEvent;
    use nativeview_tables::tables::Interaction;
    use nativeview_text_input::{TextInput, TextInputEvent};
    use nativeview_view::table_fn;
    use std::cell::RefCell;
    let text = Rc::new(RefCell::new(String::new()));
    let output = text.clone();
    let moves = Rc::new(Cell::new(0));
    let samples = moves.clone();
    let mut driver = TestDriver::new(move || {
        Node::new()
            .width(Length::points(200.))
            .height(Length::points(100.))
            .test_id("input")
            .with(table_fn(|tx, id| {
                tx.edit::<Interaction>(id).captures_text_keys(true);
            }))
            .on_event::<TextInput>(TextInputEvent::Change, move |cx| {
                *output.borrow_mut() = cx.event().text().to_owned()
            })
            .on_pointer(InteractionEvent::PointerMove, move |_| {
                samples.set(samples.get() + 1)
            })
    });
    let id = driver.find_by_test_id("input").unwrap();
    driver.type_text(id, "こんにちは 🏔");
    assert_eq!(&*text.borrow(), "こんにちは 🏔");
    driver.type_text(id, "");
    assert!(text.borrow().is_empty());
    driver.drag(id, -30., 10.);
    assert!(moves.get() > 0);
    assert_eq!(driver.now(), Duration::from_millis(128));
}

#[test]
fn scroll_is_clamped_and_reversible() {
    use nativeview_tables::tables::ScrollAxes;
    use nativeview_view::ScrollProps;
    let mut driver = TestDriver::new(|| {
        Node::new()
            .test_id("list")
            .width(Length::points(100.))
            .height(Length::points(100.))
            .with(ScrollProps::new().axes(ScrollAxes::Vertical))
            .child(
                Node::new()
                    .style(
                        nativeview_style::TypedStyle::new()
                            .height_px(800.)
                            .flex_shrink(0.),
                    )
                    .width(Length::points(100.))
                    .test_id("long"),
            )
    });
    let id = driver.find_by_test_id("list").unwrap();
    let child = driver.find_by_test_id("long").unwrap();
    assert_eq!(driver.rect(id).unwrap().height, 100.);
    assert_eq!(driver.rect(child).unwrap().height, 800.);
    driver.scroll(id, 0., 50.);
    assert_eq!(driver.host().backend.scene().scroll_offset(id), (0., 50.));
    driver.scroll(id, 0., -100.);
    assert_eq!(driver.host().backend.scene().scroll_offset(id), (0., 0.));
}

#[test]
fn contrast_on_a_real_text_run_is_checked() {
    use nativeview_abi::ColorRgba;
    let driver = TestDriver::new(|| {
        Text("Faint")
            .color(ColorRgba::rgb(190, 190, 190))
            .font_size(14.)
    });
    assert!(
        driver
            .audit()
            .issues
            .iter()
            .any(|issue| issue.code == "LOW_CONTRAST")
    );
}

#[test]
fn layout_events_commit_reactive_updates_before_the_first_query() {
    use nativeview_reactive::Signal;
    let driver = TestDriver::new(|| {
        let ready = Signal::new(false);
        Node::new()
            .width(Length::points(120.))
            .height(Length::points(48.))
            .on_layout(move |_| ready.set(true))
            .child(Text(move || if ready.get() { "Ready" } else { "Waiting" }))
    });
    assert!(driver.find_by_text("Ready").is_some());
}

#[test]
fn route_audit_checks_dark_canvas_text_size_and_keyboard_reachability() {
    use nativeview_abi::ColorRgba;
    use nativeview_test_driver::verify::audit_route;
    let reports = audit_route("/text", || {
        Node::new().on_press(|_| {}).child(
            Text("Dark text")
                .color(ColorRgba::rgb(20, 20, 20))
                .font_size(16.)
                .height(Length::points(2.)),
        )
    });
    for r in reports {
        let has = |code: &str| r.issues.iter().any(|i| i.code == code);
        assert!(has("keyboard-unreachable"), "{r:?}");
        assert_eq!(has("LOW_CONTRAST"), r.dark, "{r:?}");
        assert_eq!(has("text-clipped"), r.text_percent == 200, "{r:?}");
    }
}
#[test]
fn unresponsive_button_fails_but_immediate_state_change_passes() {
    use nativeview_reactive::Signal;
    use nativeview_test_driver::verify::audit_route;
    for responsive in [false, true] {
        let reports = audit_route("/action", move || {
            let done = Signal::new(false);
            Node::new()
                .width(Length::points(160.))
                .height(Length::points(48.))
                .aria(AriaProps::new().role(AriaRole::Button).label("Send"))
                .on_press(move |_| done.set(responsive))
                .child(Text(move || if done.get() { "Sent" } else { "Send" }))
        });
        for r in reports {
            assert_eq!(
                r.issues.iter().any(|i| i.code == "slow-response"),
                !responsive,
                "{r:?}"
            );
            assert_eq!(r.focus_order.len(), 1);
        }
    }
}

#[test]
fn displacement_is_observed_after_a_frame_loop_moves_a_sibling() {
    use nativeview_reactive::Signal;
    use nativeview_view::use_frame_loop;
    let reports = nativeview_test_driver::verify::audit_route("/loading", || {
        let loaded = Signal::new(false);
        use_frame_loop(move |_| {
            loaded.set(true);
            false
        })
        .start();
        Node::new()
            .style(nativeview_style::TypedStyle::col())
            .child(Node::new().height(move || Length::points(if loaded.get() { 64. } else { 16. })))
            .child(Text("Second row"))
    });
    for report in reports {
        assert!(report.max_shift_px >= 48., "{report:?}");
        assert!(
            report
                .issues
                .iter()
                .any(|issue| issue.code == "layout-shift")
        );
    }
}
