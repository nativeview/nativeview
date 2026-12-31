//! Pass 25 adversarial review fixes (F1-F5, F7): single-owner `schedule_deliver` + pre-edit pump
//! guard (F1, F2), `has_pending_payload_ancestor_owner` gating for payload-less `flush()` (F3),
//! active `PumpFlagGuard` inside `pump_deferred_terminal` across panics (F4, F7), and direct-dep
//! version sum for dual-binding explicit refusal after eager `settle_effects` (F5).
use super::*;
use nativeview_reactive::{
    ErrorContext, ScopeId, create_child_scope, create_effect, current_scope_id, in_scope,
    provide_context_in_scope,
};
use nativeview_view::{Node, Prop, Show, View};

fn harness<V: View + 'static>(f: impl FnOnce() -> V + 'static) -> UiHarness {
    UiHarness::new(move || {
        ThemeProvider::builder()
            .theme(Theme::LIGHT)
            .children(AnyView::new(f()))
            .build()
    })
}

#[derive(Clone, Default, PartialEq)]
struct FormData {
    opt_raw: Option<String>,
    other: usize,
}

#[test]
fn f1_single_owner_pre_edit_pump_prevents_concurrent_resume_and_replay_leak() {
    // F1-1: [Press(hide), Submit("pre"->show=false), Change1("12"->show=true), Blur, Press(flush), Change2("1234")]
    for hide_in_submit in [true, false] {
        let reports = Rc::new(RefCell::new(Vec::new()));
        let log = Rc::clone(&reports);
        let mut h = harness(move || {
            let show = LocalSignal::new(true);
            let m_log = Rc::clone(&log);
            (
                Show::new(
                    move || show.get(),
                    move || {
                        let (v, c, s, b) = (
                            Rc::clone(&m_log),
                            Rc::clone(&m_log),
                            Rc::clone(&m_log),
                            Rc::clone(&m_log),
                        );
                        InputMask::builder()
                            .test_id("m")
                            .pattern(MaskPattern::parse("9999"))
                            .on_change(move |_: String| show.set(true))
                            .on_validation_change(move |st| v.borrow_mut().push(Validation(st)))
                            .on_complete(move |t| c.borrow_mut().push(Complete(t)))
                            .on_submit(move |t| {
                                s.borrow_mut().push(Submit(t));
                                if hide_in_submit {
                                    show.set(false);
                                }
                            })
                            .on_blur(move |()| b.borrow_mut().push(Blur))
                            .build()
                    },
                ),
                Node::new().test_id("hide").on_press(move |_| show.set(false)),
                Node::new().test_id("flush").on_press(|_| {
                    let _ = nativeview_reactive::flush();
                }),
            )
        });
        let (id, hide, flush_btn) = (h.find("m"), h.find("hide"), h.find("flush"));
        send(&mut h, |events, [p1, s, e1, b, pf, e2]| {
            events.push_press(SurfaceId::ROOT, hide, p1, 4.0, 4.0);
            events.push_submit(SurfaceId::ROOT, id, s, "pre");
            events.push_text_change(SurfaceId::ROOT, id, e1, "12");
            events.push_blur(SurfaceId::ROOT, id, b);
            events.push_press(SurfaceId::ROOT, flush_btn, pf, 4.0, 4.0);
            events.push_text_change(SurfaceId::ROOT, id, e2, "1234");
        });
        h.render();
        let expected = if hide_in_submit {
            vec![Submit("pre".into())]
        } else {
            vec![
                Submit("pre".into()),
                Validation(MaskValidationState::Incomplete { filled: 2, total: 4 }),
                Blur,
                DONE,
                Complete("1234".into()),
            ]
        };
        assert_eq!(*reports.borrow(), expected, "F1-1 hide_in_submit={hide_in_submit}");
    }

    // F1-2: replay_now() during pump_pre_edit_and_deliver must not spawn a second pump or deliver.
    for with_blur in [false, true] {
        let reports = Rc::new(RefCell::new(Vec::new()));
        let log = Rc::clone(&reports);
        let mut h = harness(move || {
            let show = LocalSignal::new(true);
            let model = LocalSignal::new(String::new());
            let pat = LocalSignal::new(MaskPattern::parse("999"));
            let m_log = Rc::clone(&log);
            Show::new(
                move || show.get(),
                move || {
                    let (v, c, s, b) = (
                        Rc::clone(&m_log),
                        Rc::clone(&m_log),
                        Rc::clone(&m_log),
                        Rc::clone(&m_log),
                    );
                    InputMask::builder()
                        .test_id("m")
                        .pattern(Prop::Derived(Box::new(move || pat.get())))
                        .raw_value(model)
                        .on_raw_change(move |t: String| {
                            if t == "12" {
                                show.set(false);
                            } else {
                                show.set(true);
                            }
                            model.set(t);
                        })
                        .on_validation_change(move |st| {
                            v.borrow_mut().push(Validation(st));
                            if st == (MaskValidationState::Incomplete { filled: 2, total: 3 }) {
                                pat.set(MaskPattern::parse("9999"));
                            }
                        })
                        .on_complete(move |t| c.borrow_mut().push(Complete(t)))
                        .on_submit(move |t| {
                            s.borrow_mut().push(Submit(t));
                            show.set(false);
                        })
                        .on_blur(move |()| b.borrow_mut().push(Blur))
                        .build()
                },
            )
        });
        let id = h.find("m");
        if with_blur {
            send(&mut h, |events, [e1, s, b, e2]| {
                events.push_text_change(SurfaceId::ROOT, id, e1, "12");
                events.push_submit(SurfaceId::ROOT, id, s, "12");
                events.push_blur(SurfaceId::ROOT, id, b);
                events.push_text_change(SurfaceId::ROOT, id, e2, "1234");
            });
        } else {
            send(&mut h, |events, [e1, s, e2]| {
                events.push_text_change(SurfaceId::ROOT, id, e1, "12");
                events.push_submit(SurfaceId::ROOT, id, s, "12");
                events.push_text_change(SurfaceId::ROOT, id, e2, "1234");
            });
        }
        assert_eq!(
            *reports.borrow(),
            [
                Validation(MaskValidationState::Incomplete { filled: 2, total: 3 }),
                Submit("12".into()),
            ],
            "F1-2 with_blur={with_blur}"
        );
    }
}

#[test]
fn f2_all_deliver_sites_defer_across_payloadless_flush_when_show_unmount_pending() {
    // 2a: finish_change_flush_and_deliver else branch
    {
        let reports = Rc::new(RefCell::new(Vec::new()));
        let log = Rc::clone(&reports);
        let snap = Rc::new(RefCell::new(Vec::new()));
        let snap_ref = Rc::clone(&snap);
        let log_snap = Rc::clone(&reports);
        let mut h = harness(move || {
            let show = LocalSignal::new(true);
            let model = LocalSignal::new(String::new());
            let m_log = Rc::clone(&log);
            (
                Show::new(
                    move || show.get(),
                    move || {
                        let (v, c) = (Rc::clone(&m_log), Rc::clone(&m_log));
                        InputMask::builder()
                            .test_id("m")
                            .pattern(MaskPattern::parse("9999"))
                            .raw_value(model)
                            .on_raw_change(move |t: String| {
                                model.set(t);
                                show.set(false);
                            })
                            .on_validation_change(move |st| v.borrow_mut().push(Validation(st)))
                            .on_complete(move |t| c.borrow_mut().push(Complete(t)))
                            .build()
                    },
                ),
                Node::new().test_id("flush").on_press(move |_| {
                    let _ = nativeview_reactive::flush();
                    *snap_ref.borrow_mut() = log_snap.borrow().clone();
                }),
            )
        });
        let (id, flush_btn) = (h.find("m"), h.find("flush"));
        send(&mut h, |events, [e, pf]| {
            events.push_text_change(SurfaceId::ROOT, id, e, "1234");
            events.push_press(SurfaceId::ROOT, flush_btn, pf, 4.0, 4.0);
        });
        h.render();
        assert!(snap.borrow().is_empty(), "F2a during flush: {:?}", *snap.borrow());
        assert!(reports.borrow().is_empty(), "F2a after render: {:?}", *reports.borrow());
    }

    // 2b: reconcile_effect on_post_mount(deliver)
    {
        let reports = Rc::new(RefCell::new(Vec::new()));
        let log = Rc::clone(&reports);
        let snap = Rc::new(RefCell::new(Vec::new()));
        let snap_ref = Rc::clone(&snap);
        let log_snap = Rc::clone(&reports);
        let mut h = harness(move || {
            let show = LocalSignal::new(true);
            let model = LocalSignal::new(String::new());
            let m_log = Rc::clone(&log);
            (
                Show::new(
                    move || show.get(),
                    move || {
                        let (v, c) = (Rc::clone(&m_log), Rc::clone(&m_log));
                        InputMask::builder()
                            .test_id("m")
                            .pattern(MaskPattern::parse("9999"))
                            .raw_value(model)
                            .on_raw_change(|_: String| {})
                            .on_validation_change(move |st| v.borrow_mut().push(Validation(st)))
                            .on_complete(move |t| c.borrow_mut().push(Complete(t)))
                            .build()
                    },
                ),
                Node::new().test_id("accept_hide").on_press(move |_| {
                    model.set("1234".into());
                    show.set(false);
                }),
                Node::new().test_id("flush").on_press(move |_| {
                    let _ = nativeview_reactive::flush();
                    *snap_ref.borrow_mut() = log_snap.borrow().clone();
                }),
            )
        });
        h.change_text_with_selection("m", "1234", TextSelection::collapsed(4));
        let (accept_hide, flush_btn) = (h.find("accept_hide"), h.find("flush"));
        send(&mut h, |events, [p1, pf]| {
            events.push_press(SurfaceId::ROOT, accept_hide, p1, 4.0, 4.0);
            events.push_press(SurfaceId::ROOT, flush_btn, pf, 4.0, 4.0);
        });
        h.render();
        assert!(snap.borrow().is_empty(), "F2b during flush: {:?}", *snap.borrow());
        assert!(reports.borrow().is_empty(), "F2b after render: {:?}", *reports.borrow());
    }

    // 2c: pat_eff on_post_mount(deliver)
    {
        let reports = Rc::new(RefCell::new(Vec::new()));
        let log = Rc::clone(&reports);
        let snap = Rc::new(RefCell::new(Vec::new()));
        let snap_ref = Rc::clone(&snap);
        let log_snap = Rc::clone(&reports);
        let mut h = harness(move || {
            let show = LocalSignal::new(true);
            let pat = LocalSignal::new(MaskPattern::parse("9999"));
            let m_log = Rc::clone(&log);
            (
                Show::new(
                    move || show.get(),
                    move || {
                        let (v, c) = (Rc::clone(&m_log), Rc::clone(&m_log));
                        InputMask::builder()
                            .test_id("m")
                            .pattern(Prop::Derived(Box::new(move || pat.get())))
                            .on_validation_change(move |st| v.borrow_mut().push(Validation(st)))
                            .on_complete(move |t| c.borrow_mut().push(Complete(t)))
                            .build()
                    },
                ),
                Node::new().test_id("switch_hide").on_press(move |_| {
                    pat.set(MaskPattern::parse("999"));
                    show.set(false);
                }),
                Node::new().test_id("flush").on_press(move |_| {
                    let _ = nativeview_reactive::flush();
                    *snap_ref.borrow_mut() = log_snap.borrow().clone();
                }),
            )
        });
        h.change_text_with_selection("m", "123", TextSelection::collapsed(3));
        reports.borrow_mut().clear();
        let (switch_hide, flush_btn) = (h.find("switch_hide"), h.find("flush"));
        send(&mut h, |events, [p1, pf]| {
            events.push_press(SurfaceId::ROOT, switch_hide, p1, 4.0, 4.0);
            events.push_press(SurfaceId::ROOT, flush_btn, pf, 4.0, 4.0);
        });
        h.render();
        assert!(snap.borrow().is_empty(), "F2c during flush: {:?}", *snap.borrow());
        assert!(reports.borrow().is_empty(), "F2c after render: {:?}", *reports.borrow());
    }

    // 2d: defer_after_deliver deliver_ime during payload-less flush
    {
        let reports = Rc::new(RefCell::new(Vec::new()));
        let log = Rc::clone(&reports);
        let snap = Rc::new(RefCell::new(Vec::new()));
        let snap_ref = Rc::clone(&snap);
        let log_snap = Rc::clone(&reports);
        let out = Rc::new(Cell::new(None));
        let slot = Rc::clone(&out);
        let mut h = harness(move || {
            let show = LocalSignal::new(true);
            let model = LocalSignal::new("123".to_owned());
            slot.set(Some(model));
            let m_log = Rc::clone(&log);
            (
                Show::new(
                    move || show.get(),
                    move || {
                        let (v, c, b) = (Rc::clone(&m_log), Rc::clone(&m_log), Rc::clone(&m_log));
                        InputMask::builder()
                            .test_id("m")
                            .pattern(MaskPattern::parse("9999"))
                            .raw_value(model)
                            .on_raw_change(|_: String| {})
                            .on_validation_change(move |st| v.borrow_mut().push(Validation(st)))
                            .on_complete(move |t| c.borrow_mut().push(Complete(t)))
                            .on_blur(move |()| b.borrow_mut().push(Blur))
                            .build()
                    },
                ),
                Node::new().test_id("hide").on_press(move |_| show.set(false)),
                Node::new().test_id("flush").on_press(move |_| {
                    let _ = nativeview_reactive::flush();
                    *snap_ref.borrow_mut() = log_snap.borrow().clone();
                }),
            )
        });
        let model = out.get().expect("model");
        h.change_text_with_selection("m", "1234", TextSelection::collapsed(4));
        let id = h.find("m");
        send(&mut h, |events, [start]| {
            events.push_composition(SurfaceId::ROOT, id, start, TextInputEvent::CompositionStart, "");
        });
        h.surface.in_root_scope(|| model.set("1234".into()));
        h.render();
        let (hide, flush_btn) = (h.find("hide"), h.find("flush"));
        send(&mut h, |events, [p1, b, pf]| {
            events.push_press(SurfaceId::ROOT, hide, p1, 4.0, 4.0);
            events.push_blur(SurfaceId::ROOT, id, b);
            events.push_press(SurfaceId::ROOT, flush_btn, pf, 4.0, 4.0);
        });
        h.render();
        assert!(snap.borrow().is_empty(), "F2d during flush: {:?}", *snap.borrow());
        assert!(reports.borrow().is_empty(), "F2d after render: {:?}", *reports.borrow());
    }
}

struct InScopeView<V> {
    scope: ScopeId,
    inner: V,
}

impl<V: View> View for InScopeView<V> {
    fn mount(
        self,
        cx: &mut nativeview_view::MountCx<'_>,
        target: &mut nativeview_view::ChildTarget<'_>,
    ) {
        in_scope(self.scope, || self.inner.mount(cx, target));
    }
}

#[test]
fn f3_plain_ancestor_effect_does_not_strand_terminals_across_payloadless_flush() {
    let reports = Rc::new(RefCell::new(Vec::new()));
    let log = Rc::clone(&reports);
    let snap = Rc::new(RefCell::new(Vec::new()));
    let snap_ref = Rc::clone(&snap);
    let log_snap = Rc::clone(&reports);
    let mut h = harness(move || {
        let dirty_owner = LocalSignal::new(0usize);
        let scratch = LocalSignal::new(0usize);
        create_effect(move || {
            let _ = scratch.get();
        });
        let child_slot = Rc::new(Cell::new(None::<ScopeId>));
        let cs = Rc::clone(&child_slot);
        let parent = current_scope_id();
        create_effect(move || {
            let _ = dirty_owner.get();
            if cs.get().is_none() {
                let child = create_child_scope(parent).expect("child");
                cs.set(Some(child));
            }
        });
        let _ = nativeview_reactive::flush();
        let mask_scope = child_slot.get().expect("plain owner child scope");
        let (v, c, s, b) = (
            Rc::clone(&log),
            Rc::clone(&log),
            Rc::clone(&log),
            Rc::clone(&log),
        );
        let mask = InScopeView {
            scope: mask_scope,
            inner: InputMask::builder()
                .test_id("m")
                .pattern(MaskPattern::parse("9999"))
                .on_validation_change(move |st| v.borrow_mut().push(Validation(st)))
                .on_complete(move |t| c.borrow_mut().push(Complete(t)))
                .on_submit(move |t| {
                    if t == "pre" {
                        scratch.with_mut(|n| *n += 1);
                    }
                    s.borrow_mut().push(Submit(t));
                })
                .on_blur(move |()| b.borrow_mut().push(Blur))
                .build(),
        };
        (
            mask,
            Node::new()
                .test_id("dirty")
                .on_press(move |_| dirty_owner.with_mut(|n| *n += 1)),
            Node::new().test_id("flush").on_press(move |_| {
                let _ = nativeview_reactive::flush();
                *snap_ref.borrow_mut() = log_snap.borrow().clone();
            }),
        )
    });
    let (id, dirty, flush_btn) = (h.find("m"), h.find("dirty"), h.find("flush"));
    send(&mut h, |events, [d, s1, e, s2, pf]| {
        events.push_press(SurfaceId::ROOT, dirty, d, 4.0, 4.0);
        events.push_submit(SurfaceId::ROOT, id, s1, "pre");
        events.push_text_change(SurfaceId::ROOT, id, e, "123");
        events.push_submit(SurfaceId::ROOT, id, s2, "post");
        events.push_press(SurfaceId::ROOT, flush_btn, pf, 4.0, 4.0);
    });
    assert_eq!(
        *snap.borrow(),
        [Submit("pre".into()), THREE, Submit("post".into())],
        "F3 batch 1 must flush all terminals inside payload-less flush()"
    );

    reports.borrow_mut().clear();
    snap.borrow_mut().clear();
    send(&mut h, |events, [e, b, pf]| {
        events.push_text_change(SurfaceId::ROOT, id, e, "1234");
        events.push_blur(SurfaceId::ROOT, id, b);
        events.push_press(SurfaceId::ROOT, flush_btn, pf, 4.0, 4.0);
    });
    assert_eq!(
        *snap.borrow(),
        [DONE, Complete("1234".into()), Blur],
        "F3 batch 2 must flush Blur inside payload-less flush()"
    );
}

#[test]
fn f4_panicking_deferred_terminal_under_error_context_never_wedges_future_terminals() {
    let reports = Rc::new(RefCell::new(Vec::new()));
    let log = Rc::clone(&reports);
    let ctx_slot = Rc::new(RefCell::new(None::<ErrorContext>));
    let cs = Rc::clone(&ctx_slot);
    let mut h = harness(move || {
        let root = current_scope_id();
        let ctx = ErrorContext::new_in_scope(root);
        provide_context_in_scope(root, ctx.clone());
        *cs.borrow_mut() = Some(ctx);
        let (v, c, s, b) = (
            Rc::clone(&log),
            Rc::clone(&log),
            Rc::clone(&log),
            Rc::clone(&log),
        );
        InputMask::builder()
            .test_id("m")
            .pattern(MaskPattern::parse("9999"))
            .on_validation_change(move |st| v.borrow_mut().push(Validation(st)))
            .on_complete(move |t| c.borrow_mut().push(Complete(t)))
            .on_submit(move |t| {
                assert_ne!(t, "boom", "submit-boom");
                s.borrow_mut().push(Submit(t));
            })
            .on_blur(move |()| b.borrow_mut().push(Blur))
            .build()
    });
    let ctx = ctx_slot.borrow().clone().expect("error context");
    let id = h.find("m");
    send(&mut h, |events, [e, s]| {
        events.push_text_change(SurfaceId::ROOT, id, e, "123");
        events.push_submit(SurfaceId::ROOT, id, s, "boom");
    });
    assert!(ctx.is_tripped_untracked(), "F4: submit panic must trip ErrorContext");
    h.surface.in_root_scope(|| ctx.clear_errors());
    h.render();
    reports.borrow_mut().clear();

    send(&mut h, |events, [e, s, b]| {
        events.push_text_change(SurfaceId::ROOT, id, e, "1234");
        events.push_submit(SurfaceId::ROOT, id, s, "ok");
        events.push_blur(SurfaceId::ROOT, id, b);
    });
    assert_eq!(
        *reports.borrow(),
        [DONE, Complete("1234".into()), Submit("ok".into()), Blur],
        "F4: future deferred terminals must run after ErrorContext recovery"
    );
}

#[test]
fn f5_dual_binding_none_memo_plus_direct_value_after_same_batch_settle_effects() {
    for mode in ["press_then_change", "two_changes_unrelated", "two_changes_explicit_refusal"] {
        let reports = Rc::new(RefCell::new(Vec::new()));
        let log = Rc::clone(&reports);
        let out = Rc::new(Cell::new(None));
        let slot = Rc::clone(&out);
        let mut h = harness(move || {
            let form = LocalSignal::new(FormData::default());
            let val = LocalSignal::new("123".to_owned());
            slot.set(Some(val));
            let (v, c) = (Rc::clone(&log), Rc::clone(&log));
            (
                InputMask::builder()
                    .test_id("m")
                    .pattern(MaskPattern::parse("9999"))
                    .raw_value(move || form.get().opt_raw)
                    .value(val)
                    .on_change(move |t: String| match mode {
                        "press_then_change" => form.with_mut(|f| f.other += 1),
                        "two_changes_unrelated" => {
                            if t == "123" {
                                val.set("123".into());
                            } else {
                                form.with_mut(|f| f.other += 1);
                            }
                        }
                        _ => val.set("123".into()),
                    })
                    .on_validation_change(move |st| v.borrow_mut().push(Validation(st)))
                    .on_complete(move |t| c.borrow_mut().push(Complete(t)))
                    .build(),
                Node::new().test_id("reassert").on_press(move |_| val.set("123".into())),
            )
        });
        let val = out.get().expect("val");
        let (id, reassert) = (h.find("m"), h.find("reassert"));
        if mode == "press_then_change" {
            send(&mut h, |events, [p, e]| {
                events.push_press(SurfaceId::ROOT, reassert, p, 4.0, 4.0);
                events.push_text_change_with_selection(
                    SurfaceId::ROOT,
                    id,
                    e,
                    "1234",
                    TextSelection::collapsed(4),
                );
            });
        } else {
            send(&mut h, |events, [e1, e2]| {
                events.push_text_change_with_selection(
                    SurfaceId::ROOT,
                    id,
                    e1,
                    "12",
                    TextSelection::collapsed(2),
                );
                events.push_text_change_with_selection(
                    SurfaceId::ROOT,
                    id,
                    e2,
                    "123",
                    TextSelection::collapsed(3),
                );
            });
            reports.borrow_mut().clear();
            send(&mut h, |events, [e1, e2]| {
                events.push_text_change_with_selection(
                    SurfaceId::ROOT,
                    id,
                    e1,
                    "123",
                    TextSelection::collapsed(3),
                );
                events.push_text_change_with_selection(
                    SurfaceId::ROOT,
                    id,
                    e2,
                    "1234",
                    TextSelection::collapsed(4),
                );
            });
        }
        reports.borrow_mut().clear();
        h.surface.in_root_scope(|| val.set("1234".into()));
        h.render();
        let expected = if mode == "two_changes_explicit_refusal" {
            Vec::new()
        } else {
            vec![DONE, Complete("1234".into())]
        };
        assert_eq!(*reports.borrow(), expected, "F5 mode={mode}");
    }
}
