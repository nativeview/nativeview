//! Pass 21 adversarial review fixes (4 P1, 4 P2): causal per-mask/ancestor-owner pending check,
//! 2-hop sequential terminal pump with pending-effect yield, restored `Memo` deduplication for
//! derived bindings, literal-only formatted prefix rejection, pre-blur settlement before
//! same-batch post-blur edits, explicit second-change rejection tracking, and replay preservation.
use super::*;
use nativeview_reactive::create_effect;
use nativeview_view::{Node, Prop, Show, View, component};

fn amex() -> MaskPattern {
    MaskPattern::parse("9999 999999 99999")
}

fn visa() -> MaskPattern {
    MaskPattern::parse("9999 9999 9999 9999")
}

fn paste_all(h: &mut UiHarness, text: &str) {
    let end = field(h).0.len() as u32;
    select(h, 0, end);
    splice(h, 0, end as usize, text);
}

fn themed(view: impl View + 'static) -> impl View {
    ThemeProvider::builder()
        .theme(Theme::LIGHT)
        .children(AnyView::new(view))
        .build()
}

fn harness<V: View + 'static>(f: impl FnOnce() -> V + 'static) -> UiHarness {
    UiHarness::new(move || themed(f()))
}

#[test]
fn p1_1_unrelated_dirty_signals_tooltip_and_empty_ime_never_defer_blur_or_submit() {
    // 1. [Press(unrelated_sig), Blur(m), Focus(other)] -> [Blur, Submit("other")]
    let reports = Rc::new(RefCell::new(Vec::new()));
    let log = Rc::clone(&reports);
    let mut h = harness(move || {
        let unrelated = LocalSignal::new(0i32);
        create_effect(move || {
            let _ = unrelated.get();
        });
        let (b_log, f_log) = (Rc::clone(&log), Rc::clone(&log));
        (
            InputMask::builder()
                .test_id("m")
                .pattern(MaskPattern::parse("9999"))
                .on_blur(move |()| b_log.borrow_mut().push(Blur))
                .build(),
            Node::new().test_id("unrelated").on_press(move |_| unrelated.set(1)),
            Node::new()
                .test_id("other")
                .on_focus(move |_| f_log.borrow_mut().push(Submit("other".into()))),
        )
    });
    let (id, un, other) = (h.find("m"), h.find("unrelated"), h.find("other"));
    send(&mut h, |events, [press, blur, focus]| {
        events.push_press(SurfaceId::ROOT, un, press, 4.0, 4.0);
        events.push_blur(SurfaceId::ROOT, id, blur);
        events.push_focus(SurfaceId::ROOT, other, focus);
    });
    assert_eq!(*reports.borrow(), [Blur, Submit("other".into())], "case 1");

    // 2. [Press(unrelated), Blur, Change("1234")] -> [Blur, DONE, Complete("1234")]
    let reports = Rc::new(RefCell::new(Vec::new()));
    let log = Rc::clone(&reports);
    let mut h = harness(move || {
        let unrelated = LocalSignal::new(0i32);
        create_effect(move || {
            let _ = unrelated.get();
        });
        let (v_log, c_log, b_log) = (Rc::clone(&log), Rc::clone(&log), Rc::clone(&log));
        (
            InputMask::builder()
                .test_id("m")
                .pattern(MaskPattern::parse("9999"))
                .default_value("123")
                .on_validation_change(move |s| v_log.borrow_mut().push(Validation(s)))
                .on_complete(move |t| c_log.borrow_mut().push(Complete(t)))
                .on_blur(move |()| b_log.borrow_mut().push(Blur))
                .build(),
            Node::new().test_id("unrelated").on_press(move |_| unrelated.set(1)),
        )
    });
    let (id, un) = (h.find("m"), h.find("unrelated"));
    send(&mut h, |events, [press, blur, edit]| {
        events.push_press(SurfaceId::ROOT, un, press, 4.0, 4.0);
        events.push_blur(SurfaceId::ROOT, id, blur);
        events.push_text_change(SurfaceId::ROOT, id, edit, "1234");
    });
    assert_eq!(*reports.borrow(), [Blur, DONE, Complete("1234".into())], "case 2");

    // 3, 5, 6. [Press(unrelated), Blur/Submit, Press(unmount)] and [Submit(unrelated), Blur, Press(unmount)]
    for mode in ["blur_unmount", "submit_unmount", "submit_unrelated_blur_unmount"] {
        let reports = Rc::new(RefCell::new(Vec::new()));
        let log = Rc::clone(&reports);
        let mut h = harness(move || {
            let show = LocalSignal::new(true);
            let unrelated = LocalSignal::new(0i32);
            create_effect(move || {
                let _ = unrelated.get();
            });
            let mask_log = Rc::clone(&log);
            (
                Show::new(
                    move || show.get(),
                    move || {
                        let (b_log, s_log) = (Rc::clone(&mask_log), Rc::clone(&mask_log));
                        InputMask::builder()
                            .test_id("m")
                            .pattern(MaskPattern::parse("9999"))
                            .default_value("123")
                            .on_blur(move |()| b_log.borrow_mut().push(Blur))
                            .on_submit(move |t| {
                                s_log.borrow_mut().push(Submit(t));
                                if mode == "submit_unrelated_blur_unmount" {
                                    unrelated.set(1);
                                }
                            })
                            .build()
                    },
                ),
                Node::new().test_id("unrelated").on_press(move |_| unrelated.set(1)),
                Node::new().test_id("hide").on_press(move |_| show.set(false)),
            )
        });
        let (id, un, hide) = (h.find("m"), h.find("unrelated"), h.find("hide"));
        send(&mut h, |events, [e1, e2, e3]| {
            if mode == "submit_unrelated_blur_unmount" {
                events.push_submit(SurfaceId::ROOT, id, e1, "123");
                events.push_blur(SurfaceId::ROOT, id, e2);
                events.push_press(SurfaceId::ROOT, hide, e3, 4.0, 4.0);
            } else {
                events.push_press(SurfaceId::ROOT, un, e1, 4.0, 4.0);
                if mode == "blur_unmount" {
                    events.push_blur(SurfaceId::ROOT, id, e2);
                } else {
                    events.push_submit(SurfaceId::ROOT, id, e2, "123");
                }
                events.push_press(SurfaceId::ROOT, hide, e3, 4.0, 4.0);
            }
        });
        let expected = match mode {
            "blur_unmount" => vec![Blur],
            "submit_unmount" => vec![Submit("123".into())],
            _ => vec![Submit("123".into()), Blur],
        };
        assert_eq!(*reports.borrow(), expected, "mode={mode}");
    }

    // 4. NextTick [Press(unrelated), Blur, Press(accept)] -> [Blur] only
    let reports = Rc::new(RefCell::new(Vec::new()));
    let log = Rc::clone(&reports);
    let mut h = harness(move || {
        let model = LocalSignal::new("123".to_owned());
        let candidate = LocalSignal::new(String::new());
        let unrelated = LocalSignal::new(0i32);
        create_effect(move || {
            let _ = unrelated.get();
        });
        let (v_log, c_log, b_log) = (Rc::clone(&log), Rc::clone(&log), Rc::clone(&log));
        (
            InputMask::builder()
                .test_id("m")
                .pattern(MaskPattern::parse("9999"))
                .raw_value(model)
                .on_raw_change(move |t: String| candidate.set(t))
                .on_validation_change(move |s| v_log.borrow_mut().push(Validation(s)))
                .on_complete(move |t| c_log.borrow_mut().push(Complete(t)))
                .on_blur(move |()| b_log.borrow_mut().push(Blur))
                .build(),
            Node::new().test_id("unrelated").on_press(move |_| unrelated.set(1)),
            Node::new().test_id("accept").on_press(move |_| model.set(candidate.get())),
        )
    });
    h.change_text_with_selection("m", "1234", TextSelection::collapsed(4));
    let (id, un, acc) = (h.find("m"), h.find("unrelated"), h.find("accept"));
    send(&mut h, |events, [p1, blur, p2]| {
        events.push_press(SurfaceId::ROOT, un, p1, 4.0, 4.0);
        events.push_blur(SurfaceId::ROOT, id, blur);
        events.push_press(SurfaceId::ROOT, acc, p2, 4.0, 4.0);
    });
    assert_eq!(*reports.borrow(), [Blur], "case 4");

    // 7 & 8. Tooltip-wrapped InputMask [Blur, Focus(other)] and empty IME CompStart("") [Blur, Focus(other)]
    for mode in ["tooltip", "empty_ime"] {
        let reports = Rc::new(RefCell::new(Vec::new()));
        let log = Rc::clone(&reports);
        let mut h = harness(move || {
            let (b_log, f_log) = (Rc::clone(&log), Rc::clone(&log));
            let mask = InputMask::builder()
                .test_id("m")
                .pattern(MaskPattern::parse("9999"))
                .on_blur(move |()| b_log.borrow_mut().push(Blur))
                .build();
            #[cfg(feature = "overlays")]
            let wrapped = if mode == "tooltip" {
                AnyView::new(Tooltip::builder().content("Hint").open(true).children(AnyView::new(mask)).build())
            } else {
                AnyView::new(mask)
            };
            #[cfg(not(feature = "overlays"))]
            let wrapped = AnyView::new(mask);
            (
                wrapped,
                Node::new()
                    .test_id("other")
                    .on_focus(move |_| f_log.borrow_mut().push(Submit("other".into()))),
            )
        });
        let (id, other) = (h.find("m"), h.find("other"));
        if mode == "empty_ime" {
            send(&mut h, |events, [start]| {
                events.push_composition(SurfaceId::ROOT, id, start, TextInputEvent::CompositionStart, "");
            });
        }
        send(&mut h, |events, [blur, focus]| {
            events.push_blur(SurfaceId::ROOT, id, blur);
            events.push_focus(SurfaceId::ROOT, other, focus);
        });
        assert_eq!(*reports.borrow(), [Blur, Submit("other".into())], "mode={mode}");
    }
}

#[test]
fn p1_2_deferred_terminal_pump_delivers_effects_before_following_blur() {
    // 1. [Change("1234"), Submit(model.set(candidate)), Blur]
    let reports = Rc::new(RefCell::new(Vec::new()));
    let log = Rc::clone(&reports);
    let mut h = harness(move || {
        let model = LocalSignal::new("123".to_owned());
        let candidate = LocalSignal::new(String::new());
        let (v, c, s, b) = (Rc::clone(&log), Rc::clone(&log), Rc::clone(&log), Rc::clone(&log));
        InputMask::builder()
            .test_id("m")
            .pattern(MaskPattern::parse("9999"))
            .raw_value(model)
            .on_raw_change(move |t: String| candidate.set(t))
            .on_validation_change(move |st| v.borrow_mut().push(Validation(st)))
            .on_complete(move |t| c.borrow_mut().push(Complete(t)))
            .on_submit(move |t| {
                s.borrow_mut().push(Submit(t));
                model.set(candidate.get());
            })
            .on_blur(move |()| b.borrow_mut().push(Blur))
            .build()
    });
    let id = h.find("m");
    send(&mut h, |events, [edit, submit, blur]| {
        events.push_text_change(SurfaceId::ROOT, id, edit, "1234");
        events.push_submit(SurfaceId::ROOT, id, submit, "1234");
        events.push_blur(SurfaceId::ROOT, id, blur);
    });
    assert_eq!(*reports.borrow(), [Submit("1234".into()), DONE, Complete("1234".into()), Blur]);

    // 2. [Change(15 Amex digits under Visa), Submit(pattern.set(amex)), Blur]
    let reports2 = Rc::new(RefCell::new(Vec::new()));
    let log2 = Rc::clone(&reports2);
    let mut h2 = harness(move || {
        let model = LocalSignal::new(String::new());
        let pattern = LocalSignal::new(visa());
        let (v, c, s, b) = (Rc::clone(&log2), Rc::clone(&log2), Rc::clone(&log2), Rc::clone(&log2));
        InputMask::builder()
            .test_id("m")
            .pattern(Prop::Derived(Box::new(move || pattern.get())))
            .raw_value(model)
            .on_raw_change(move |t: String| model.set(t))
            .on_validation_change(move |st| v.borrow_mut().push(Validation(st)))
            .on_complete(move |t| c.borrow_mut().push(Complete(t)))
            .on_submit(move |t| {
                s.borrow_mut().push(Submit(t));
                pattern.set(amex());
            })
            .on_blur(move |()| b.borrow_mut().push(Blur))
            .build()
    });
    let id = h2.find("m");
    send(&mut h2, |events, [edit, submit, blur]| {
        events.push_text_change(SurfaceId::ROOT, id, edit, "378282246310005");
        events.push_submit(SurfaceId::ROOT, id, submit, "3782 8224 6310 005");
        events.push_blur(SurfaceId::ROOT, id, blur);
    });
    assert_eq!(
        *reports2.borrow(),
        [
            Validation(MaskValidationState::Incomplete { filled: 15, total: 16 }),
            Submit("3782 8224 6310 005".into()),
            DONE,
            Complete("3782 822463 10005".into()),
            Blur,
        ]
    );

    // 3. Cross-mask: [Change(m1, "1234"), Submit(m1 -> m2_model.set("5678")), Change(m2, "5678"), Blur(m2)]
    let reports3 = Rc::new(RefCell::new(Vec::new()));
    let log3 = Rc::clone(&reports3);
    let mut h3 = harness(move || {
        let m1_model = LocalSignal::new("123".to_owned());
        let m2_model = LocalSignal::new("567".to_owned());
        let (v, c, b) = (Rc::clone(&log3), Rc::clone(&log3), Rc::clone(&log3));
        (
            InputMask::builder()
                .test_id("m1")
                .pattern(MaskPattern::parse("9999"))
                .raw_value(m1_model)
                .on_raw_change(move |t: String| m1_model.set(t))
                .on_submit(move |_| m2_model.set("5678".into()))
                .build(),
            InputMask::builder()
                .test_id("m2")
                .pattern(MaskPattern::parse("9999"))
                .raw_value(m2_model)
                .on_raw_change(|_: String| {})
                .on_validation_change(move |st| v.borrow_mut().push(Validation(st)))
                .on_complete(move |t| c.borrow_mut().push(Complete(t)))
                .on_blur(move |()| b.borrow_mut().push(Blur))
                .build(),
        )
    });
    let (m1, m2) = (h3.find("m1"), h3.find("m2"));
    send(&mut h3, |events, [e1, s1, e2, b2]| {
        events.push_text_change(SurfaceId::ROOT, m1, e1, "1234");
        events.push_submit(SurfaceId::ROOT, m1, s1, "1234");
        events.push_text_change(SurfaceId::ROOT, m2, e2, "5678");
        events.push_blur(SurfaceId::ROOT, m2, b2);
    });
    assert_eq!(*reports3.borrow(), [DONE, Complete("5678".into()), Blur]);
}

#[derive(Clone, Default, PartialEq)]
struct FormData {
    phone: String,
    opt_phone: Option<String>,
    other: usize,
}

#[component]
fn BumpOtherOnCandidate(candidate: LocalSignal<String>, form: LocalSignal<FormData>) -> impl View {
    create_effect(move || {
        if !candidate.get().is_empty() {
            form.with_mut(|f| f.other += 1);
        }
    });
    AnyView::empty()
}

#[test]
fn p1_3_derived_projection_preserves_pending_and_user_owned_across_unrelated_field_writes() {
    for via_sibling in [false, true] {
        let reports = Rc::new(RefCell::new(Vec::new()));
        let log = Rc::clone(&reports);
        let out = Rc::new(Cell::new(None));
        let slot = Rc::clone(&out);
        let mut h = harness(move || {
            let form = LocalSignal::new(FormData { phone: "123".into(), ..FormData::default() });
            let candidate = LocalSignal::new(String::new());
            slot.set(Some(form));
            let (v, c) = (Rc::clone(&log), Rc::clone(&log));
            let mask = InputMask::builder()
                .test_id("m")
                .pattern(MaskPattern::parse("9999"))
                .raw_value(move || form.get().phone)
                .on_raw_change(move |t: String| {
                    candidate.set(t);
                    if !via_sibling {
                        form.with_mut(|f| f.other += 1);
                    }
                })
                .on_validation_change(move |s| v.borrow_mut().push(Validation(s)))
                .on_complete(move |t| c.borrow_mut().push(Complete(t)))
                .build();
            (mask, via_sibling.then(|| BumpOtherOnCandidate::new(candidate, form)))
        });
        let form = out.get().expect("form");
        h.change_text_with_selection("m", "1234", TextSelection::collapsed(4));
        assert!(reports.borrow().is_empty(), "via_sibling={via_sibling}");
        h.surface.in_root_scope(|| form.with_mut(|f| f.phone = "1234".into()));
        h.render();
        assert_eq!(
            *reports.borrow(),
            [DONE, Complete("1234".into())],
            "unrelated form.other write must not wipe derived pending_edits (via_sibling={via_sibling})"
        );
    }

    // Derived Option<String> returning None preserves user_owned across unrelated form.other writes.
    let reports = Rc::new(RefCell::new(Vec::new()));
    let log = Rc::clone(&reports);
    let out = Rc::new(Cell::new(None));
    let slot = Rc::clone(&out);
    let mut h = harness(move || {
        let form = LocalSignal::new(FormData::default());
        let pattern = LocalSignal::new(MaskPattern::parse("9999"));
        slot.set(Some((form, pattern)));
        let v = Rc::clone(&log);
        InputMask::builder()
            .test_id("m")
            .pattern(Prop::Derived(Box::new(move || pattern.get())))
            .raw_value(move || form.get().opt_phone)
            .on_validation_change(move |s| v.borrow_mut().push(Validation(s)))
            .build()
    });
    let (form, pattern) = out.get().expect("opt");
    paste_all(&mut h, "1234");
    reports.borrow_mut().clear();
    h.surface.in_root_scope(|| form.with_mut(|f| f.other += 1));
    h.render();
    h.surface.in_root_scope(|| pattern.set(MaskPattern::parse("99999")));
    h.render();
    assert_eq!(
        *reports.borrow(),
        [Validation(MaskValidationState::Incomplete { filled: 4, total: 5 })],
        "None derived option must preserve user_owned across unrelated form writes"
    );
}

#[test]
fn p1_4_formatted_prefix_matching_rejects_literal_only_prefixes() {
    for (start_spec, next_spec, pasted, foreign) in [
        ("(999) 999-9999", "(999) 999-9999", "4155550199", "("),
        ("USD 9999", "USD 9999", "1234", "USD"),
        (r"\+1 (999) 999-9999", "9999", "4155550199", "+1"),
        (r"\+1 (999) 999-9999", "9999", "1234567890", "+1"),
    ] {
        let reports = Rc::new(RefCell::new(Vec::new()));
        let log = Rc::clone(&reports);
        let out = Rc::new(Cell::new(None));
        let slot = Rc::clone(&out);
        let mut h = harness(move || {
            let model = LocalSignal::new(String::new());
            let pattern = LocalSignal::new(MaskPattern::parse(start_spec));
            slot.set(Some((model, pattern)));
            let v = Rc::clone(&log);
            InputMask::builder()
                .test_id("m")
                .pattern(Prop::Derived(Box::new(move || pattern.get())))
                .value(model)
                .on_change(|_: String| {})
                .on_validation_change(move |s| v.borrow_mut().push(Validation(s)))
                .build()
        });
        let (model, pattern) = out.get().expect("mounted");
        paste_all(&mut h, pasted);
        assert!(reports.borrow().is_empty());
        h.surface.in_root_scope(|| {
            if next_spec != start_spec {
                pattern.set(MaskPattern::parse(next_spec));
            }
            model.set(foreign.to_owned());
        });
        h.render();
        assert!(
            reports.borrow().is_empty(),
            "literal-only {foreign:?} must NOT match under {start_spec}->{next_spec} ({pasted}): {:?}",
            reports.borrow()
        );
    }

    // Control positive: genuine truncated formatted reply "12-3" still matches "12-34".
    let reports = Rc::new(RefCell::new(Vec::new()));
    let log = Rc::clone(&reports);
    let out = Rc::new(Cell::new(None));
    let slot = Rc::clone(&out);
    let mut h = harness(move || {
        let model = LocalSignal::new(String::new());
        slot.set(Some(model));
        let v = Rc::clone(&log);
        InputMask::builder()
            .test_id("m")
            .pattern(MaskPattern::parse("99-99"))
            .value(model)
            .on_change(|_: String| {})
            .on_validation_change(move |s| v.borrow_mut().push(Validation(s)))
            .build()
    });
    let model = out.get().expect("mounted");
    paste_all(&mut h, "1234");
    h.surface.in_root_scope(|| model.set("12-3".into()));
    h.render();
    assert_eq!(*reports.borrow(), [THREE]);
}

#[test]
fn p2_1_same_batch_blur_followed_by_change_settles_pre_blur_work_first() {
    // 1. [Press(model.set("1234")), Blur, Change("12345")] on NextTick "99999"
    let reports = Rc::new(RefCell::new(Vec::new()));
    let log = Rc::clone(&reports);
    let out = Rc::new(Cell::new(None));
    let slot = Rc::clone(&out);
    let mut h = harness(move || {
        let model = LocalSignal::new("123".to_owned());
        let candidate = LocalSignal::new(String::new());
        slot.set(Some((model, candidate)));
        let (v, c, b) = (Rc::clone(&log), Rc::clone(&log), Rc::clone(&log));
        (
            InputMask::builder()
                .test_id("m")
                .pattern(MaskPattern::parse("99999"))
                .raw_value(model)
                .on_raw_change(move |t: String| candidate.set(t))
                .on_validation_change(move |s| v.borrow_mut().push(Validation(s)))
                .on_complete(move |t| c.borrow_mut().push(Complete(t)))
                .on_blur(move |()| b.borrow_mut().push(Blur))
                .build(),
            Node::new().test_id("accept").on_press(move |_| model.set(candidate.get())),
        )
    });
    let (model, candidate) = out.get().expect("mounted");
    h.change_text_with_selection("m", "1234", TextSelection::collapsed(4));
    let (id, acc) = (h.find("m"), h.find("accept"));
    send(&mut h, |events, [press, blur, edit]| {
        events.push_press(SurfaceId::ROOT, acc, press, 4.0, 4.0);
        events.push_blur(SurfaceId::ROOT, id, blur);
        events.push_text_change_with_selection(SurfaceId::ROOT, id, edit, "12345", TextSelection::collapsed(5));
    });
    assert_eq!(
        *reports.borrow(),
        [Validation(MaskValidationState::Incomplete { filled: 4, total: 5 }), Blur]
    );
    reports.borrow_mut().clear();
    h.surface.in_root_scope(|| model.set(candidate.get()));
    h.render();
    assert_eq!(*reports.borrow(), [DONE, Complete("12345".into())]);

    // 2. [Change("123"), Blur, Change("1234")] -> [THREE, Blur, DONE, Complete("1234")]
    let Field { mut h, reports, .. } = mount(Acceptance::Immediate, "", false);
    let id = h.find("m");
    send(&mut h, |events, [e1, blur, e2]| {
        events.push_text_change_with_selection(SurfaceId::ROOT, id, e1, "123", TextSelection::collapsed(3));
        events.push_blur(SurfaceId::ROOT, id, blur);
        events.push_text_change_with_selection(SurfaceId::ROOT, id, e2, "1234", TextSelection::collapsed(4));
    });
    assert_eq!(*reports.borrow(), [THREE, Blur, DONE, Complete("1234".into())]);
}

#[test]
fn p2_2_same_batch_accepted_change_then_explicit_sync_rejection_cancels_second_proposal() {
    let reports = Rc::new(RefCell::new(Vec::new()));
    let log = Rc::clone(&reports);
    let out = Rc::new(Cell::new(None));
    let slot = Rc::clone(&out);
    let mut h = harness(move || {
        let model = LocalSignal::new(String::new());
        slot.set(Some(model));
        let (v, c) = (Rc::clone(&log), Rc::clone(&log));
        InputMask::builder()
            .test_id("m")
            .pattern(MaskPattern::parse("9999"))
            .raw_value(model)
            .on_raw_change(move |t: String| {
                if t.len() <= 3 {
                    model.set(t);
                } else {
                    model.set("123".into());
                }
            })
            .on_validation_change(move |s| v.borrow_mut().push(Validation(s)))
            .on_complete(move |t| c.borrow_mut().push(Complete(t)))
            .build()
    });
    let model = out.get().expect("mounted");
    let id = h.find("m");
    send(&mut h, |events, [e1, e2]| {
        events.push_text_change_with_selection(SurfaceId::ROOT, id, e1, "123", TextSelection::collapsed(3));
        events.push_text_change_with_selection(SurfaceId::ROOT, id, e2, "1234", TextSelection::collapsed(4));
    });
    assert_eq!(*reports.borrow(), [THREE]);
    reports.borrow_mut().clear();
    h.surface.in_root_scope(|| model.set("1234".into()));
    h.render();
    assert!(
        reports.borrow().is_empty(),
        "explicit sync rejection on Change 2 must NOT leak '1234' to Tick 2: {:?}",
        reports.borrow()
    );
}

#[test]
fn p2_3_disjoint_earlier_pending_answer_preserves_later_pending_replay() {
    let reports = Rc::new(RefCell::new(Vec::new()));
    let log = Rc::clone(&reports);
    let out = Rc::new(Cell::new(None));
    let slot = Rc::clone(&out);
    let mut h = harness(move || {
        let model = LocalSignal::new(String::new());
        let candidate = LocalSignal::new(String::new());
        let pattern = LocalSignal::new(MaskPattern::parse("aa-aa"));
        slot.set(Some((model, candidate, pattern)));
        let (v, c) = (Rc::clone(&log), Rc::clone(&log));
        InputMask::builder()
            .test_id("m")
            .pattern(Prop::Derived(Box::new(move || pattern.get())))
            .value(model)
            .on_change(move |t: String| candidate.set(t))
            .on_validation_change(move |s| v.borrow_mut().push(Validation(s)))
            .on_complete(move |t| c.borrow_mut().push(Complete(t)))
            .build()
    });
    let (model, candidate, pattern) = out.get().expect("mounted");
    paste_all(&mut h, "xy");
    paste_all(&mut h, "ab-cd1234");
    assert_eq!(h.surface.in_root_scope(|| candidate.get()), "ab-cd");

    h.surface.in_root_scope(|| {
        pattern.set(MaskPattern::parse("9999"));
        model.set("xy".into());
    });
    h.render();

    h.surface.in_root_scope(|| model.set("ab-cd".into()));
    h.render();
    assert_eq!(
        h.surface.in_root_scope(|| candidate.get()),
        "1234",
        "accepting earlier 'xy' under disjoint '9999' must not wipe 'ab-cd1234' replay"
    );
    h.surface.in_root_scope(|| model.set(candidate.get()));
    h.render();
    assert_eq!(field(&h).0, "1234");
    assert_eq!(reports.borrow().last(), Some(&Complete("1234".into())));
}
