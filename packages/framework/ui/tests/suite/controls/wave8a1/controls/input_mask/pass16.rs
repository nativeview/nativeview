//! Pass 16: multi-mask batch reconcile, ClearOnComplete save fills, and pattern-then-value replay.
use super::*;
use nativeview_view::{Node, Prop, Show};

fn change_blur(h: &mut UiHarness, id: &str, text: &str) {
    let node = h.find(id);
    send(h, |events, [edit, blur]| {
        events.push_text_change(SurfaceId::ROOT, node, edit, text);
        events.push_blur(SurfaceId::ROOT, node, blur);
    });
}

#[test]
fn two_masks_settle_independently_after_reconcile_and_survive_unmount() {
    let reports = Rc::new(RefCell::new(Vec::new()));
    let log = Rc::clone(&reports);
    let visible = Rc::new(Cell::new(None::<LocalSignal<bool>>));
    let slot = Rc::clone(&visible);
    let mut h = UiHarness::new(move || {
        let show_a = LocalSignal::new(true);
        slot.set(Some(show_a));
        let model_a = LocalSignal::new("123".to_owned());
        let model_b = LocalSignal::new("123".to_owned());
        let a_log = Rc::clone(&log);
        let b_log = Rc::clone(&log);
        let save_log = Rc::clone(&log);
        ThemeProvider::builder()
            .theme(Theme::LIGHT)
            .children(AnyView::new((
                Show::new(
                    move || show_a.get(),
                    move || {
                        let done = Rc::clone(&a_log);
                        let blur = Rc::clone(&a_log);
                        InputMask::builder()
                            .test_id("a")
                            .pattern(MaskPattern::parse("9999"))
                            .raw_value(model_a)
                            .on_raw_change(move |text: String| model_a.set(text))
                            .on_complete(move |text| {
                                done.borrow_mut().push(Complete(format!("a:{text}")))
                            })
                            .on_blur(move |()| blur.borrow_mut().push(Complete("a-blur".into())))
                            .build()
                    },
                ),
                InputMask::builder()
                    .test_id("b")
                    .pattern(MaskPattern::parse("9999"))
                    .raw_value(model_b)
                    .on_raw_change(move |text: String| model_b.set(text))
                    .on_complete({
                        let done = Rc::clone(&b_log);
                        move |text| done.borrow_mut().push(Complete(format!("b:{text}")))
                    })
                    .on_blur(move |()| b_log.borrow_mut().push(Complete("b-blur".into())))
                    .build(),
                Node::new()
                    .test_id("save")
                    .on_press(move |_| save_log.borrow_mut().push(Submit("save".into()))),
            )))
            .build()
    });
    let a = h.find("a");
    let b = h.find("b");
    let save = h.find("save");
    send(&mut h, |events, [edit_a, blur_a, edit_b, blur_b, press]| {
        events.push_text_change(SurfaceId::ROOT, a, edit_a, "1234");
        events.push_blur(SurfaceId::ROOT, a, blur_a);
        events.push_text_change(SurfaceId::ROOT, b, edit_b, "5678");
        events.push_blur(SurfaceId::ROOT, b, blur_b);
        events.push_press(SurfaceId::ROOT, save, press, 4.0, 4.0);
    });
    assert_eq!(
        *reports.borrow(),
        [
            Submit("save".into()),
            Complete("a:1234".into()),
            Complete("a-blur".into()),
            Complete("b:5678".into()),
            Complete("b-blur".into()),
        ],
        "both masks deliver completion + blur after reconcile cleanly"
    );

    reports.borrow_mut().clear();
    let show_a = visible.get().expect("visible");
    change_blur(&mut h, "a", "9999");
    h.surface.in_root_scope(|| show_a.set(false));
    h.render();
    assert!(h.maybe_find("a").is_none());
    let save = h.find("save");
    send(&mut h, |events, [press]| {
        events.push_press(SurfaceId::ROOT, save, press, 4.0, 4.0);
    });
    assert_eq!(
        reports.borrow().last(),
        Some(&Submit("save".into())),
        "unmount then save: {:?}",
        reports.borrow()
    );
}

#[test]
fn save_after_clear_on_complete_leaves_empty_and_accepts_programmatic_fill() {
    // 1. Same-batch [Change, Blur, Press(Save -> no-op)] with ClearOnComplete leaves empty
    //    and delivers completion + blur after reconcile, then accepts a programmatic fill.
    let reports = Rc::new(RefCell::new(Vec::new()));
    let log = Rc::clone(&reports);
    let model_slot = Rc::new(Cell::new(None::<LocalSignal<String>>));
    let slot = Rc::clone(&model_slot);
    let mut cleared = UiHarness::new(move || {
        let model = LocalSignal::new("123".to_owned());
        slot.set(Some(model));
        let handle = InputMaskHandle::with_initial(MaskPattern::parse("9999"), "123");
        let v_log = Rc::clone(&log);
        let c_log = Rc::clone(&log);
        let b_log = Rc::clone(&log);
        let s_log = Rc::clone(&log);
        ThemeProvider::builder()
            .theme(Theme::LIGHT)
            .children(AnyView::new((
                InputMask::builder()
                    .test_id("m")
                    .pattern(MaskPattern::parse("9999"))
                    .raw_value(model)
                    .handle(Some(handle))
                    .on_raw_change(move |text: String| model.set(text))
                    .on_validation_change(move |status: MaskValidationState| {
                        v_log.borrow_mut().push(Validation(status));
                        if status.is_complete() {
                            let _ = handle.set_value("");
                        }
                    })
                    .on_complete(move |t| c_log.borrow_mut().push(Complete(t)))
                    .on_blur(move |()| b_log.borrow_mut().push(Blur))
                    .build(),
                Node::new()
                    .test_id("save")
                    .on_press(move |_| s_log.borrow_mut().push(Submit("save".into()))),
            )))
            .build()
    });
    let id = cleared.find("m");
    let save = cleared.find("save");
    send(&mut cleared, |events, [edit, blur, press]| {
        events.push_text_change(SurfaceId::ROOT, id, edit, "1234");
        events.push_blur(SurfaceId::ROOT, id, blur);
        events.push_press(SurfaceId::ROOT, save, press, 4.0, 4.0);
    });
    assert_eq!(field(&cleared).0, "");
    assert_eq!(
        *reports.borrow(),
        [Submit("save".into()), DONE, Complete("1234".into()), Blur]
    );
    reports.borrow_mut().clear();
    let model = model_slot.get().expect("model");
    cleared.surface.in_root_scope(|| model.set("9999".to_owned()));
    cleared.render();
    assert_eq!(field(&cleared).0, "9999");
    assert!(reports.borrow().is_empty());

    // 2. Same-batch [Change, Blur, Press(Save -> model.set("9999"))] without clearing
    //    accepts the Save fill and delivers completion + blur after reconcile cleanly.
    let reports2 = Rc::new(RefCell::new(Vec::new()));
    let log2 = Rc::clone(&reports2);
    let mut h = UiHarness::new(move || {
        let model = LocalSignal::new("123".to_owned());
        let v_log = Rc::clone(&log2);
        let c_log = Rc::clone(&log2);
        let b_log = Rc::clone(&log2);
        let s_log = Rc::clone(&log2);
        ThemeProvider::builder()
            .theme(Theme::LIGHT)
            .children(AnyView::new((
                InputMask::builder()
                    .test_id("m")
                    .pattern(MaskPattern::parse("9999"))
                    .raw_value(model)
                    .on_raw_change(move |text: String| model.set(text))
                    .on_validation_change(move |status| v_log.borrow_mut().push(Validation(status)))
                    .on_complete(move |t| c_log.borrow_mut().push(Complete(t)))
                    .on_blur(move |()| b_log.borrow_mut().push(Blur))
                    .build(),
                Node::new().test_id("save").on_press(move |_| {
                    s_log.borrow_mut().push(Submit("save".into()));
                    model.set("9999".to_owned());
                }),
            )))
            .build()
    });
    let id = h.find("m");
    let save = h.find("save");
    send(&mut h, |events, [edit, blur, press]| {
        events.push_text_change(SurfaceId::ROOT, id, edit, "1234");
        events.push_blur(SurfaceId::ROOT, id, blur);
        events.push_press(SurfaceId::ROOT, save, press, 4.0, 4.0);
    });
    assert_eq!(field(&h).0, "9999");
    assert_eq!(
        *reports2.borrow(),
        [Submit("save".into()), DONE, Complete("9999".into()), Blur]
    );
}

#[test]
fn pattern_tick_then_value_tick_replays_the_full_visa_paste() {
    for raw in [true, false] {
        let out = Rc::new(Cell::new(None));
        let slot = Rc::clone(&out);
        let mut h = UiHarness::new(move || {
            let model = LocalSignal::new("37".to_owned());
            let candidate = LocalSignal::new(String::new());
            let pattern = LocalSignal::new(MaskPattern::parse("9999 999999 99999"));
            slot.set(Some((model, candidate, pattern)));
            let mask = InputMask::builder()
                .test_id("m")
                .pattern(Prop::Derived(Box::new(move || pattern.get())));
            let input = if raw {
                mask.raw_value(model)
                    .on_raw_change(move |text: String| candidate.set(text))
                    .build()
            } else {
                mask.value(model)
                    .on_change(move |text: String| candidate.set(text))
                    .build()
            };
            ThemeProvider::builder()
                .theme(Theme::LIGHT)
                .children(AnyView::new(input))
                .build()
        });
        let (model, candidate, pattern) = out.get().expect("mounted");
        let end = field(&h).0.len() as u32;
        select(&mut h, 0, end);
        splice(&mut h, 0, end as usize, "4242424242424242");
        h.surface
            .in_root_scope(|| pattern.set(MaskPattern::parse("9999 9999 9999 9999")));
        h.render();
        h.surface.in_root_scope(|| model.set(candidate.get()));
        h.render();
        if h.surface.in_root_scope(|| model.get()) != h.surface.in_root_scope(|| candidate.get()) {
            h.surface.in_root_scope(|| model.set(candidate.get()));
            h.render();
        }
        assert_eq!(field(&h).0, "4242 4242 4242 4242", "raw={raw}");
    }
}
