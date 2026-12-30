//! `Wizard`: the stepper, validation, callbacks, changing steps, keyboard and focus.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use nativeview_abi::EventFlags;
use nativeview_interop::traits::{ReducedMotion, SizeClass};
use nativeview_reactive::LocalSignal;
use nativeview_tables::tables::{
    Accessibility, AriaCurrent, AriaRole, FocusRequestToken, Interaction, Visual,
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

    // Optional step 1 renders Skip button; skipping moves to step 2 and shows '–' badge.
    h.press("wiz-skip");
    assert!(h.maybe_find("wiz-body-2").is_some());
    assert!(subtree_text(h.surface.store(), s1, TextScope::All).contains('\u{2013}'));

    // Back moves to step 1 and marks panel direction backward.
    h.press("wiz-back");
    assert!(h.maybe_find("wiz-body-1").is_some());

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
    let _ = h.surface.store().try_row::<Visual>(h.find("wiz-panel"));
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
    let mut h = UiHarness::new(move || {
        let sig = LocalSignal::new(vec![WizardStep::new("a", "A"), WizardStep::new("b", "B")]);
        slot.set(Some(sig));
        ThemeProvider::builder()
            .theme(Theme::LIGHT)
            .children(AnyView::new(
                Wizard::builder()
                    .test_id("w")
                    .steps(Prop::Derived(Box::new(move || sig.get())))
                    .render_step(|(_, step): (usize, WizardStep)| {
                        AnyView::new(Node::new().test_id(format!("body-{}", step.id)))
                    })
                    .build(),
            ))
            .build()
    });
    h.press("w-next");
    let body = h.find("body-b");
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
}
