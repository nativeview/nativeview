//! `Wizard`: the stepper, validation, callbacks, changing steps, keyboard and focus.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use nativeview_abi::EventFlags;
use nativeview_interop::traits::{ReducedMotion, SizeClass};
use nativeview_reactive::LocalSignal;
use nativeview_tables::tables::{
    Accessibility, AriaCurrent, AriaRole, FocusRequestToken, Interaction, Transform,
};
use nativeview_ui::prelude::*;
use nativeview_view::{AnyView, Node, Prop, Text};

use super::super::focus_request;
use crate::common::{TextScope, UiHarness, subtree_text};

#[test]
fn wizard_ui_stepper_aria_current_validation_skip_compact_and_reduced_motion() {
    let allow_step0 = Rc::new(std::cell::Cell::new(false));
    let allow_cb = Rc::clone(&allow_step0);
    let completed = Rc::new(std::cell::Cell::new(false));
    let completed_cb = Rc::clone(&completed);

    let mut h = UiHarness::new(move || {
        let acb = Rc::clone(&allow_cb);
        let ccb = Rc::clone(&completed_cb);
        ThemeProvider::builder()
            .theme(Theme::DARK)
            .children(AnyView::new(
                Wizard::builder()
                    .test_id("wiz")
                    .steps(vec![
                        WizardStep::new("profile", "Profile"),
                        WizardStep::new("extras", "Extras").with_optional(true),
                        WizardStep::new("done", "Confirm"),
                    ])
                    .on_validate(move |(idx, _id): (usize, String)| {
                        if idx == 0 && !acb.get() {
                            WizardValidationResult::Invalid("Display name required".into())
                        } else {
                            WizardValidationResult::Valid
                        }
                    })
                    .on_complete(move |()| ccb.set(true))
                    .render_step(move |(idx, st): (usize, WizardStep)| {
                        AnyView::new(
                            Node::new()
                                .test_id(format!("wiz-body-{idx}"))
                                .child(Text(format!("Step body: {}", st.title))),
                        )
                    })
                    .build(),
            ))
            .build()
    });

    // UiHarness defaults SizeClass to Compact; start in Expanded desktop mode to test full stepper.
    let traits_init = h.traits.clone();
    h.surface
        .in_root_scope(|| traits_init.set::<SizeClass>(SizeClass::Expanded));
    h.render();

    // Step 0 has aria-current="step", step 1 does not.
    let s0 = h.find("wiz-step-0");
    let s1 = h.find("wiz-step-1");
    assert_eq!(
        h.surface
            .store()
            .try_row::<Accessibility>(s0)
            .and_then(|a| a.current()),
        Some(AriaCurrent::Step)
    );
    assert_eq!(
        h.surface
            .store()
            .try_row::<Accessibility>(s1)
            .and_then(|a| a.current()),
        None
    );
    assert!(h.maybe_find("wiz-body-0").is_some());

    // Pressing Next while validation fails displays assertive error alert and stays on step 0.
    h.press("wiz-next");
    let err_id = h.find("wiz-error");
    assert_eq!(
        h.surface
            .store()
            .try_row::<Accessibility>(err_id)
            .and_then(|a| a.role()),
        Some(AriaRole::Alert)
    );
    assert!(
        subtree_text(h.surface.store(), err_id, TextScope::All).contains("Display name required")
    );
    assert!(subtree_text(h.surface.store(), s0, TextScope::All).contains('!'));

    assert!(
        h.raw_str(s0, "accessibilityLabel")
            .is_some_and(|s| s.contains("Error"))
    );

    // Fix validation, press Next -> step 1 active, step 0 shows non-color check mark '✓'.
    allow_step0.set(true);
    h.press("wiz-next");
    assert!(h.maybe_find("wiz-error").is_none());
    assert!(h.maybe_find("wiz-body-1").is_some());
    assert!(subtree_text(h.surface.store(), s0, TextScope::All).contains('\u{2713}'));
    assert_eq!(
        h.surface
            .store()
            .try_row::<Accessibility>(s1)
            .and_then(|a| a.current()),
        Some(AriaCurrent::Step)
    );

    assert!(
        h.raw_str(s0, "accessibilityLabel")
            .is_some_and(|s| s.contains("Complete"))
    );
    let panel = h.find("wiz-panel");
    let offset = |h: &UiHarness| {
        h.surface
            .store()
            .try_row::<Transform>(panel)
            .map_or(0.0, |row| row.translate_x())
    };
    assert!(offset(&h) > 0.0 && h.opacity(panel) < 1.0);

    // Optional step 1 renders Skip button; skipping moves to step 2 and shows '–' badge.
    h.press("wiz-skip");
    assert!(h.maybe_find("wiz-body-2").is_some());
    assert!(subtree_text(h.surface.store(), s1, TextScope::All).contains('\u{2013}'));

    assert!(
        h.raw_str(s1, "accessibilityLabel")
            .is_some_and(|s| s.contains("Skipped"))
    );

    // Back moves to step 1 and marks panel direction backward.
    h.press("wiz-back");
    assert!(h.maybe_find("wiz-body-1").is_some());

    #[cfg(feature = "web-html")]
    assert_eq!(h.raw_str(panel, "data-direction"), Some("backward"));
    assert!(offset(&h) < 0.0 && h.opacity(panel) < 1.0);

    // Advance to final step and Finish triggers on_complete.
    h.press("wiz-next");
    assert!(h.maybe_find("wiz-body-2").is_some());
    h.press("wiz-next");
    assert!(completed.get());

    // Compact SizeClass switches full stepper to compact "Step X of Y" header.
    let traits = h.traits.clone();
    h.surface.in_root_scope(|| {
        traits.set::<SizeClass>(SizeClass::Compact);
        traits.set::<ReducedMotion>(true);
    });
    h.render();
    assert!(h.maybe_find("wiz-compact-header").is_some());
    assert!(h.maybe_find("wiz-stepper").is_none());

    // Non-IME keydown on Next works cleanly; IME keydown is ignored.
    let _ = h.keydown_with("wiz-back", "Enter", EventFlags::COMPOSING);
    assert!(h.maybe_find("wiz-body-2").is_some());
    h.keydown("wiz-back", "Enter", false);
    assert!(h.maybe_find("wiz-body-1").is_some());
    assert_eq!((offset(&h), h.opacity(panel)), (0.0, 1.0));
    h.keydown("wiz-next", " ", false);
    assert!(h.maybe_find("wiz-body-2").is_some());
    assert_eq!((offset(&h), h.opacity(panel)), (0.0, 1.0));
}

#[test]
fn wizard_reactive_steps_transition_callbacks_async_complete_stepper_keys_and_empty_steps() {
    let steps_sig: Rc<Cell<Option<LocalSignal<Vec<WizardStep>>>>> = Rc::new(Cell::new(None));
    let steps_slot = Rc::clone(&steps_sig);
    let handle_slot: Rc<Cell<Option<WizardHandle>>> = Rc::new(Cell::new(None));
    let h_slot = Rc::clone(&handle_slot);
    let step_changes: Rc<RefCell<Vec<(usize, WizardDirection)>>> =
        Rc::new(RefCell::new(Vec::new()));
    let sc_cb = Rc::clone(&step_changes);
    let completions: Rc<Cell<u32>> = Rc::new(Cell::new(0));
    let comp_cb = Rc::clone(&completions);
    let render_calls: Rc<Cell<u32>> = Rc::new(Cell::new(0));
    let rc_cb = Rc::clone(&render_calls);

    let mut h = UiHarness::new(move || {
        let initial = vec![
            WizardStep::new("s0", "One"),
            WizardStep::new("s1", "Locked").with_disabled(true),
            WizardStep::new("s2", "Three"),
        ];
        let sig = LocalSignal::new(initial.clone());
        let wh = use_wizard(initial, WizardMode::Linear);
        steps_slot.set(Some(sig));
        h_slot.set(Some(wh));
        let sc = Rc::clone(&sc_cb);
        let comp = Rc::clone(&comp_cb);
        let rcb = Rc::clone(&rc_cb);
        ThemeProvider::builder()
            .theme(Theme::LIGHT)
            .children(AnyView::new(
                Wizard::builder()
                    .test_id("w")
                    .handle(Some(wh))
                    .steps(Prop::Derived(Box::new(move || sig.get())))
                    .on_step_change(move |ev: (usize, WizardDirection)| sc.borrow_mut().push(ev))
                    .on_complete(move |()| comp.set(comp.get() + 1))
                    .render_step(move |(idx, st): (usize, WizardStep)| {
                        rcb.set(rcb.get() + 1);
                        AnyView::new(
                            Node::new()
                                .test_id(format!("w-body-{idx}"))
                                .child(Text(st.title)),
                        )
                    })
                    .build(),
            ))
            .build()
    });

    let traits = h.traits.clone();
    h.surface
        .in_root_scope(|| traits.set::<SizeClass>(SizeClass::Expanded));
    h.render();

    // on_step_change must NOT fire on initial mount!
    assert!(
        step_changes.borrow().is_empty(),
        "on_step_change must skip initial mount"
    );

    // Future step 2 in Linear mode exposes Interaction::disabled (aria-disabled="true").
    let s2 = h.find("w-step-2");
    assert!(
        h.surface
            .store()
            .try_row::<Interaction>(s2)
            .is_some_and(|i| i.disabled()),
        "unjumpable future step in Linear mode must expose disabled/aria-disabled"
    );

    // Advance from step 0 -> skips disabled step 1 -> lands on step 2 and fires on_step_change once.
    h.press("w-next");
    assert_eq!(*step_changes.borrow(), vec![(2, WizardDirection::Forward)]);

    // Keyboard ArrowLeft from step 2 jumps back to completed step 0 (skipping disabled step 1) and
    // advances FocusRequestToken on step 0!
    let s0 = h.find("w-step-0");
    let tok_before = h
        .surface
        .store()
        .try_row::<Interaction>(s0)
        .map_or(FocusRequestToken::None, |i| i.focus_request());
    h.keydown("w-step-2", "ArrowLeft", false);
    assert_eq!(
        step_changes.borrow().last().copied(),
        Some((0, WizardDirection::Backward))
    );
    let tok_after = h
        .surface
        .store()
        .try_row::<Interaction>(s0)
        .map_or(FocusRequestToken::None, |i| i.focus_request());
    assert_ne!(
        tok_after, tok_before,
        "stepper ArrowLeft must focus target step"
    );

    // Stepper End jumps to step 2 (still jumpable because step 0 is Complete!), then async
    // validation ticket completion triggers on_complete!
    h.keydown("w-step-0", "End", false);
    let wh = handle_slot.get().expect("wizard handle");
    h.surface.in_root_scope(|| {
        let ticket = wh
            .write(|s| s.begin_validation(None))
            .flatten()
            .expect("ticket");
        let _ = wh.write(|s| s.resolve_validation(ticket, WizardValidationResult::Valid));
    });
    h.render();
    assert_eq!(
        completions.get(),
        1,
        "async validation resolving final step must fire on_complete once"
    );

    // Reactive empty steps update: renders "No steps" in compact mode and never invokes render_step.
    let calls_before_empty = render_calls.get();
    let ssig = steps_sig.get().expect("steps sig");
    h.surface.in_root_scope(|| {
        ssig.set(vec![]);
        traits.set::<SizeClass>(SizeClass::Compact);
    });
    h.render();
    let compact = h.find("w-compact-header");
    assert!(subtree_text(h.surface.store(), compact, TextScope::All).contains("No steps"));
    assert_eq!(
        render_calls.get(),
        calls_before_empty,
        "empty steps must never invoke render_step with a fabricated WizardStep"
    );
}

/// Only the keyboard in the stepper moves the focus there. The button people press keeps it.
#[test]
fn next_keeps_the_focus_after_the_keyboard_was_in_the_stepper() {
    let mut h = UiHarness::new(|| {
        ThemeProvider::builder()
            .theme(Theme::LIGHT)
            .children(AnyView::new(
                Wizard::builder()
                    .test_id("w")
                    .steps(vec![
                        WizardStep::new("a", "A"),
                        WizardStep::new("b", "B"),
                        WizardStep::new("c", "C"),
                    ])
                    .render_step(|_: (usize, WizardStep)| AnyView::new(Node::new()))
                    .build(),
            ))
            .build()
    });
    let traits = h.traits.clone();
    h.surface
        .in_root_scope(|| traits.set::<SizeClass>(SizeClass::Expanded));
    h.render();

    h.press("w-next");
    h.keydown("w-step-1", "ArrowLeft", false);
    let first = focus_request(&h, "w-step-0");
    assert_ne!(first, FocusRequestToken::None);

    h.press("w-next");
    h.press("w-next");
    assert_eq!(focus_request(&h, "w-step-1"), FocusRequestToken::None);
    assert_eq!(focus_request(&h, "w-step-2"), FocusRequestToken::None);
    h.press("w-back");
    h.press("w-back");
    assert_eq!(focus_request(&h, "w-step-0"), first);

    // The stepper mounts again when the window grows. That is no request either.
    for size in [SizeClass::Compact, SizeClass::Expanded] {
        h.surface.in_root_scope(|| traits.set::<SizeClass>(size));
        h.render();
    }
    assert_eq!(focus_request(&h, "w-step-0"), FocusRequestToken::None);
}

/// A step added in front of the active one changes its number, not what people typed into it.
#[test]
fn a_step_added_before_the_active_one_keeps_its_panel_mounted() {
    let steps: Rc<Cell<Option<LocalSignal<Vec<WizardStep>>>>> = Rc::default();
    let slot = Rc::clone(&steps);
    let changes = Rc::new(RefCell::new(Vec::new()));
    let log = Rc::clone(&changes);
    let handles = Rc::new(Cell::new(None));
    let out = Rc::clone(&handles);
    let mut h = UiHarness::new(move || {
        let sig = LocalSignal::new(vec![WizardStep::new("a", "A"), WizardStep::new("b", "B")]);
        slot.set(Some(sig));
        let wh = use_wizard(sig.get(), WizardMode::Linear);
        out.set(Some(wh));
        ThemeProvider::builder()
            .theme(Theme::LIGHT)
            .children(AnyView::new(
                Wizard::builder()
                    .test_id("w")
                    .steps(Prop::Derived(Box::new(move || sig.get())))
                    .handle(Some(wh))
                    .on_step_change(move |e: (usize, WizardDirection)| log.borrow_mut().push(e))
                    .on_validate(move |(idx, _): (usize, String)| {
                        assert_eq!(wh.with(WizardState::current_index), Some(idx));
                        WizardValidationResult::Valid
                    })
                    .render_step(|(_, step): (usize, WizardStep)| {
                        AnyView::new(Node::new().test_id(format!("body-{}", step.id)))
                    })
                    .build(),
            ))
            .build()
    });
    h.press("w-next");
    let body = h.find("body-b");
    let wh = handles.get().expect("wizard");
    let ticket = h
        .surface
        .in_root_scope(|| wh.write(|s| s.begin_validation(None)))
        .flatten()
        .expect("validation");
    let sig = steps.get().expect("steps signal");
    h.surface.in_root_scope(|| {
        sig.set(vec![
            WizardStep::new("a", "A"),
            WizardStep::new("new", "New"),
            WizardStep::new("b", "B"),
        ]);
    });
    h.render();
    assert_eq!(h.maybe_find("body-b"), Some(body));
    assert!(h.text_of("w-compact-header").contains("Step 3 of 3"));
    assert_eq!(*changes.borrow(), [(1, WizardDirection::Forward)]);
    h.surface.in_root_scope(|| {
        assert_eq!(
            wh.write(|s| s.resolve_validation(ticket, WizardValidationResult::Valid)),
            Some(true)
        );
        assert!(!wh.is_validating());
        assert!(wh.is_completed());
    });
    h.render();
    h.surface
        .in_root_scope(|| sig.set(vec![WizardStep::new("x", "X")]));
    h.render();
    assert_eq!(changes.borrow().len(), 2);
}

#[test]
fn footer_keys_ignore_repeats_chords_and_ime_and_validation_can_defer() {
    let pending = Rc::new(RefCell::new(None));
    let captured = Rc::clone(&pending);
    let mut h = UiHarness::new(move || {
        let steps = vec![
            WizardStep::new("opt", "Optional").with_optional(true),
            WizardStep::new("b", "B"),
            WizardStep::new("c", "C"),
            WizardStep::new("d", "D"),
        ];
        let wh = use_wizard(steps.clone(), WizardMode::Linear);
        ThemeProvider::builder()
            .theme(Theme::LIGHT)
            .children(AnyView::new(
                Wizard::builder()
                    .test_id("w")
                    .handle(Some(wh))
                    .steps(steps)
                    .on_validate(move |_: (usize, String)| {
                        let ticket = wh
                            .write(|s| s.begin_validation(None))
                            .flatten()
                            .expect("async guard");
                        captured.replace(Some((wh, ticket)));
                        WizardValidationResult::Valid
                    })
                    .render_step(|(_, step): (usize, WizardStep)| {
                        AnyView::new(Node::new().test_id(format!("body-{}", step.id)))
                    })
                    .build(),
            ))
            .build()
    });
    let ignore = |h: &mut UiHarness, id: &str, body: &str| {
        for flags in [
            EventFlags::COMPOSING,
            EventFlags::from_modifiers(false, false, false, false, true),
            EventFlags::from_modifiers(true, false, false, false, false),
            EventFlags::from_modifiers(false, true, false, false, false),
            EventFlags::from_modifiers(false, false, true, false, false),
            EventFlags::from_modifiers(false, false, false, true, false),
        ] {
            for key in ["Enter", " "] {
                let _ = h.keydown_with(id, key, flags);
                assert!(h.maybe_find(body).is_some(), "{id} {key} {flags:?}");
            }
        }
    };
    ignore(&mut h, "w-skip", "body-opt");
    h.keydown("w-skip", "Enter", false);
    ignore(&mut h, "w-next", "body-b");
    ignore(&mut h, "w-back", "body-b");
    assert!(pending.borrow().is_none());
    h.keydown("w-next", "Enter", false);
    let (wh, ticket) = pending.take().expect("pending");
    assert!(h.maybe_find("body-b").is_some());
    h.surface.in_root_scope(|| {
        assert!(wh.is_validating());
        assert_eq!(
            wh.write(|s| s.resolve_validation(ticket, WizardValidationResult::Valid)),
            Some(true)
        );
    });
    h.render();
    assert!(h.maybe_find("body-c").is_some());
}

#[test]
fn rtl_panel_enters_from_the_left_then_settles_and_reverses() {
    let mut h = UiHarness::new(|| {
        ThemeProvider::builder()
            .theme(Theme::LIGHT)
            .children(AnyView::new(
                Wizard::builder()
                    .test_id("rtl")
                    .direction(nativeview_tables::LayoutDirection::Rtl)
                    .steps(vec![WizardStep::new("a", "A"), WizardStep::new("b", "B")])
                    .render_step(|_: (usize, WizardStep)| AnyView::new(Node::new()))
                    .build(),
            ))
            .build()
    });
    let panel = h.find("rtl-panel");
    let offset = |h: &UiHarness| {
        h.surface
            .store()
            .try_row::<Transform>(panel)
            .map_or(0.0, |row| row.translate_x())
    };
    assert_eq!((offset(&h), h.opacity(panel)), (0.0, 1.0));
    h.press("rtl-next");
    let start = offset(&h);
    assert!(start < 0.0);
    for now in [0, 50] {
        h.surface.tick(now);
        h.render();
    }
    assert!(offset(&h) > start && offset(&h) < 0.0);
    h.press("rtl-back");
    assert!(offset(&h) > 0.0);
    for now in (100..=500).step_by(50) {
        h.surface.tick(now);
        h.render();
    }
    assert_eq!((offset(&h), h.opacity(panel)), (0.0, 1.0));
}

#[test]
fn deferred_jump_follows_the_destination_and_cancels_when_it_disappears() {
    let slot = Rc::new(Cell::new(None));
    let out = Rc::clone(&slot);
    let steps = |ids: &[&str]| {
        ids.iter()
            .map(|&id| WizardStep::new(id, id))
            .collect::<Vec<_>>()
    };
    let mut h = UiHarness::new(move || {
        let list = LocalSignal::new(steps(&["a", "b", "c"]));
        let wh = use_wizard(list.get(), WizardMode::NonLinear);
        out.set(Some((wh, list)));
        ThemeProvider::builder()
            .theme(Theme::LIGHT)
            .children(AnyView::new(
                Wizard::builder()
                    .test_id("w")
                    .handle(Some(wh))
                    .steps(Prop::Derived(Box::new(move || list.get())))
                    .render_step(|(_, step): (usize, WizardStep)| {
                        AnyView::new(Node::new().test_id(format!("body-{}", step.id)))
                    })
                    .build(),
            ))
            .build()
    });
    let (wh, list) = slot.get().expect("wizard");
    let ticket = h
        .surface
        .in_root_scope(|| wh.write(|s| s.begin_validation(Some(2))))
        .flatten()
        .expect("initial ticket");
    h.surface
        .in_root_scope(|| list.set(steps(&["a", "b", "new", "c"])));
    h.render();
    h.surface.in_root_scope(|| {
        assert_eq!(
            wh.write(|s| s.resolve_validation(ticket, WizardValidationResult::Valid)),
            Some(true)
        );
    });
    h.render();
    assert!(h.maybe_find("body-c").is_some());
    let stale = h
        .surface
        .in_root_scope(|| wh.write(|s| s.begin_validation(Some(1))))
        .flatten()
        .expect("return ticket");
    h.surface.in_root_scope(|| list.set(steps(&["a", "c"])));
    h.render();
    h.surface.in_root_scope(|| {
        assert!(!wh.is_validating());
        assert_eq!(
            wh.write(|s| s.resolve_validation(stale, WizardValidationResult::Valid)),
            Some(false)
        );
    });
    h.keydown("w-back", " ", false);
    assert!(h.maybe_find("body-a").is_some());
}
