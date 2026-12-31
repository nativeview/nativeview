//! Acceptance can happen in the edit callback, later in the batch, or on another tick.
use super::*;
use nativeview_reactive::{SharedSignal, create_effect};
use nativeview_view::{View, component};

#[path = "answers.rs"]
mod answers;
#[path = "regress.rs"]
mod regress;
#[path = "pass16.rs"]
mod pass16;
#[path = "pass17.rs"]
mod pass17;
#[path = "pass18.rs"]
mod pass18;
#[path = "pass19.rs"]
mod pass19;
#[path = "pass20.rs"]
mod pass20;
#[path = "pass21.rs"]
mod pass21;
#[path = "pass22.rs"]
mod pass22;
#[path = "pass23.rs"]
mod pass23;
#[path = "pass24.rs"]
mod pass24;
#[path = "pass25.rs"]
mod pass25;

#[derive(Debug, PartialEq, Eq)]
enum Report {
    Validation(MaskValidationState),
    Complete(String),
    Submit(String),
    Blur,
}

use Report::{Blur, Complete, Submit, Validation};
const DONE: Report = Validation(MaskValidationState::Complete);
const THREE: Report = Validation(MaskValidationState::Incomplete {
    filled: 3,
    total: 4,
});

#[derive(Clone, Copy, PartialEq, Eq)]
enum Acceptance {
    Immediate,
    Truncate,
    Consume,
    ClearOnComplete,
    NextTick,
    Sibling,
    Background,
    Uncontrolled,
}

#[component]
fn AcceptLater(candidate: LocalSignal<String>, accepted: LocalSignal<String>) -> impl View {
    create_effect(move || {
        let next = candidate.get();
        if !next.is_empty() {
            accepted.set(next);
        }
    });
    AnyView::empty()
}

struct Field {
    h: UiHarness,
    reports: Rc<RefCell<Vec<Report>>>,
    model: LocalSignal<String>,
    handle: InputMaskHandle,
    shared: SharedSignal<String>,
}

fn mount(accept: Acceptance, initial: &'static str, clear_on_complete: bool) -> Field {
    let reports = Rc::new(RefCell::new(Vec::new()));
    let log = Rc::clone(&reports);
    let controls = Rc::new(Cell::new(None));
    let out = Rc::clone(&controls);
    let shared = SharedSignal::new(initial.to_owned());
    let source = shared.clone();
    let h = UiHarness::new(move || {
        let pattern = MaskPattern::parse("9999");
        let model = LocalSignal::new(initial.to_owned());
        let candidate = LocalSignal::new(String::new());
        let handle = InputMaskHandle::with_initial(pattern.clone(), initial);
        out.set(Some((model, handle)));
        let states = Rc::clone(&log);
        let completions = Rc::clone(&log);
        let submits = Rc::clone(&log);
        let mask = InputMask::builder()
            .test_id("m")
            .pattern(pattern)
            .handle(Some(handle))
            .on_raw_change(move |text: String| match accept {
                Acceptance::Immediate | Acceptance::ClearOnComplete => model.set(text),
                Acceptance::Truncate => model.set(text[..3].to_owned()),
                Acceptance::Consume => model.set(String::new()),
                Acceptance::Sibling => candidate.set(text),
                _ => {}
            })
            .on_validation_change(move |status: MaskValidationState| {
                states.borrow_mut().push(Validation(status));
                if clear_on_complete && status.is_complete() {
                    let _ = handle.set_value("");
                }
            })
            .on_complete(move |text: String| {
                completions.borrow_mut().push(Complete(text));
                if accept == Acceptance::ClearOnComplete {
                    let _ = handle.set_value("");
                }
            })
            .on_submit(move |text: String| submits.borrow_mut().push(Submit(text)))
            .on_blur(move |()| log.borrow_mut().push(Blur));
        let input = match accept {
            Acceptance::Background => mask.raw_value(source.subscribe()).build(),
            Acceptance::Uncontrolled => mask.build(),
            _ => mask.raw_value(model).build(),
        };
        let later = (accept == Acceptance::Sibling).then(|| AcceptLater::new(candidate, model));
        ThemeProvider::builder()
            .theme(Theme::LIGHT)
            .children(AnyView::new((input, later)))
            .build()
    });
    let (model, handle) = controls.get().expect("mounted mask");
    Field {
        h,
        reports,
        model,
        handle,
        shared,
    }
}

#[test]
fn parent_accepting_on_the_next_tick_reports_completion_once() {
    let Field {
        mut h,
        reports,
        model,
        ..
    } = mount(Acceptance::NextTick, "123", false);
    splice(&mut h, 3, 3, "4");
    check_edit(&h, "123", 3);
    assert!(reports.borrow().is_empty());
    h.surface.in_root_scope(|| model.set("1234".into()));
    h.render();
    check_edit(&h, "1234", 4);
    h.surface.in_root_scope(|| model.set("1234".into()));
    h.render();
    assert_eq!(*reports.borrow(), [DONE, Complete("1234".into())]);
}

#[test]
fn background_acceptance_wakes_the_mask() {
    let Field {
        mut h,
        reports,
        shared,
        ..
    } = mount(Acceptance::Background, "", false);
    splice(&mut h, 0, 0, "1234");
    check_edit(&h, "", 0);
    assert!(reports.borrow().is_empty());
    std::thread::spawn(move || shared.set("1234".into()))
        .join()
        .expect("background write");
    let _ = h.surface.poll_work(std::task::Waker::noop());
    h.render();
    check_edit(&h, "1234", 4);
    assert_eq!(*reports.borrow(), [DONE, Complete("1234".into())]);
}

#[test]
fn later_sibling_effect_accepts_the_same_edit() {
    let Field { mut h, reports, .. } = mount(Acceptance::Sibling, "", false);
    splice(&mut h, 0, 0, "1234");
    check_edit(&h, "1234", 4);
    assert_eq!(*reports.borrow(), [DONE, Complete("1234".into())]);
}

#[test]
fn validation_precedes_submit_in_one_batch() {
    let Field { mut h, reports, .. } = mount(Acceptance::Immediate, "123", false);
    let id = h.find("m");
    send(&mut h, |events, [edit, submit]| {
        events.push_text_change(SurfaceId::ROOT, id, edit, "1234");
        events.push_submit(SurfaceId::ROOT, id, submit, "1234");
    });
    assert_eq!(
        *reports.borrow(),
        [DONE, Complete("1234".into()), Submit("1234".into())]
    );
}

#[test]
fn ime_validation_precedes_blur_in_one_batch() {
    let Field { mut h, reports, .. } = mount(Acceptance::Immediate, "123", false);
    let id = h.find("m");
    send(&mut h, |events, [start, edit, end, blur]| {
        events.push_composition(
            SurfaceId::ROOT,
            id,
            start,
            TextInputEvent::CompositionStart,
            "4",
        );
        events.push_text_change_with_selection(
            SurfaceId::ROOT,
            id,
            edit,
            "1234",
            TextSelection::collapsed(4),
        );
        events.push_composition(
            SurfaceId::ROOT,
            id,
            end,
            TextInputEvent::CompositionEnd,
            "4",
        );
        events.push_blur(SurfaceId::ROOT, id, blur);
    });
    assert_eq!(*reports.borrow(), [DONE, Complete("1234".into()), Blur]);
}

#[test]
fn a_complete_code_can_be_edited_and_completed_again_in_one_batch() {
    let Field { mut h, reports, .. } = mount(Acceptance::Immediate, "1234", false);
    let id = h.find("m");
    send(&mut h, |events, [delete, insert]| {
        events.push_text_change_with_selection(
            SurfaceId::ROOT,
            id,
            delete,
            "123",
            TextSelection::collapsed(3),
        );
        events.push_text_change_with_selection(
            SurfaceId::ROOT,
            id,
            insert,
            "1239",
            TextSelection::collapsed(4),
        );
    });
    check_edit(&h, "1239", 4);
    assert_eq!(*reports.borrow(), [THREE, DONE, Complete("1239".into())]);
}

fn check_callback_clear(accept: Acceptance) {
    let Field {
        mut h,
        reports,
        handle,
        ..
    } = mount(accept, "", true);
    splice(&mut h, 0, 0, "1234");
    assert_eq!(h.surface.in_root_scope(|| handle.formatted()), "");
    assert_eq!(*reports.borrow(), [DONE, Complete("1234".into())]);
}

#[test]
fn controlled_completion_snapshots_the_code_before_validation_clears_it() {
    check_callback_clear(Acceptance::Immediate);
}

#[test]
fn uncontrolled_completion_snapshots_the_code_before_validation_clears_it() {
    check_callback_clear(Acceptance::Uncontrolled);
}

#[test]
fn a_literal_does_not_arm_validation_for_a_programmatic_write() {
    let out = Rc::new(Cell::new(None));
    let slot = Rc::clone(&out);
    let reports = Rc::new(Cell::new(0));
    let count = Rc::clone(&reports);
    let mut h = UiHarness::new(move || {
        let model = LocalSignal::new(String::new());
        slot.set(Some(model));
        let input = InputMask::builder()
            .test_id("m")
            .pattern(MaskPattern::parse("(9999"))
            .raw_value(model)
            .value("ignored")
            .on_change(|_: String| {})
            .on_validation_change(move |_| count.set(count.get() + 1))
            .build();
        ThemeProvider::builder()
            .theme(Theme::LIGHT)
            .children(AnyView::new(input))
            .build()
    });
    type_at_end(&mut h, "(");
    check_edit(&h, "(", 1);
    h.surface
        .in_root_scope(|| out.get().expect("mounted model").set("1234".into()));
    h.render();
    assert_eq!(field(&h).0, "(1234");
    assert_eq!(reports.get(), 0);
}

#[test]
fn imperative_reset_cancels_the_wait_for_a_parent_answer() {
    for (initial, reset) in [("123", ""), ("", ""), ("123", "456")] {
        let Field {
            mut h,
            reports,
            model,
            handle,
            ..
        } = mount(Acceptance::NextTick, initial, false);
        splice(&mut h, initial.len(), initial.len(), "4");
        assert_eq!(field(&h).0, initial);
        h.surface.in_root_scope(|| {
            let _ = handle.set_value(reset);
        });
        h.render();
        assert_eq!(field(&h).0, reset);
        h.surface.in_root_scope(|| model.set("9876".into()));
        h.render();
        assert_eq!(field(&h).0, "9876");
        assert!(reports.borrow().is_empty(), "{initial:?} -> {reset:?}");
    }
}

#[test]
fn replacing_a_digit_can_be_truncated_by_a_late_parent() {
    let Field {
        mut h,
        reports,
        model,
        ..
    } = mount(Acceptance::NextTick, "1234", false);
    select(&mut h, 3, 4);
    splice(&mut h, 3, 4, "5");
    assert_eq!(field(&h).0, "1234");
    assert!(reports.borrow().is_empty());
    h.surface.in_root_scope(|| model.set("123".into()));
    h.render();
    assert_eq!(field(&h).0, "123");
    assert_eq!(*reports.borrow(), [THREE]);
}

#[test]
fn a_late_prefix_answers_the_edit_but_an_unrelated_fill_does_not() {
    for accepted in ["123", "9876"] {
        let Field {
            mut h,
            reports,
            model,
            ..
        } = mount(Acceptance::NextTick, "", false);
        splice(&mut h, 0, 0, "1234");
        check_edit(&h, "", 0);
        h.surface.in_root_scope(|| model.set(accepted.into()));
        h.render();
        assert_eq!(field(&h).0, accepted);
        if accepted.len() == 4 {
            assert!(reports.borrow().is_empty());
        } else {
            assert_eq!(*reports.borrow(), [THREE]);
        }
    }
}
