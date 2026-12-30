//! `Wizard` navigation, validation tickets, changing steps and the reactive handle.

use nativeview_primitives::wizard::{
    StepStatus, WizardDirection, WizardMode, WizardState, WizardStep, WizardValidationResult,
    use_wizard,
};

use crate::run_with_disposable_scope;

#[test]
fn wizard_linear_nonlinear_validation_stale_ticket_and_disposed_scope() {
    let steps = vec![
        WizardStep::new("account", "Account"),
        WizardStep::new("billing", "Billing").with_optional(true),
        WizardStep::new("disabled", "Locked").with_disabled(true),
        WizardStep::new("review", "Review"),
    ];
    let mut wiz = WizardState::new(steps.clone());
    assert_eq!(wiz.current_index(), 0);
    assert_eq!(wiz.steps()[0].status, StepStatus::Current);
    assert_eq!(wiz.direction(), WizardDirection::Forward);
    // Linear mode blocks jumping ahead to unvisited step 3.
    assert!(!wiz.can_jump_to(3));
    assert!(!wiz.jump_to(3));

    // Sync validation failure marks step Error and blocks advance.
    let err = wiz.advance_with(|_, _| WizardValidationResult::Invalid("Email required".into()));
    assert!(err.is_err());
    assert_eq!(wiz.current_index(), 0);
    assert_eq!(wiz.steps()[0].status, StepStatus::Error);
    assert_eq!(wiz.error(), Some("Email required"));

    // Valid advance marks step 0 Complete and moves to step 1.
    assert_eq!(
        wiz.advance_with(|_, _| WizardValidationResult::Valid),
        Ok(1)
    );
    assert_eq!(wiz.steps()[0].status, StepStatus::Complete);
    assert_eq!(wiz.steps()[1].status, StepStatus::Current);

    // Optional step 1 can be skipped, automatically jumping over disabled step 2 to step 3!
    assert!(wiz.skip_current());
    assert_eq!(wiz.steps()[1].status, StepStatus::Skipped);
    assert_eq!(wiz.current_index(), 3);
    assert!(wiz.is_last());

    // Going back skips disabled step 2 back to step 1 and sets direction Backward.
    assert!(wiz.back());
    assert_eq!(wiz.current_index(), 1);
    assert_eq!(wiz.direction(), WizardDirection::Backward);

    // Async validation with stale ValidationTicket rejection after navigation away.
    let stale_ticket = wiz.begin_validation(Some(3)).expect("ticket issued");
    assert!(wiz.is_validating());
    // Navigating back cancels the in-flight ticket!
    assert!(wiz.back());
    assert_eq!(wiz.current_index(), 0);
    assert!(!wiz.is_validating());
    assert!(
        !wiz.resolve_validation(stale_ticket, WizardValidationResult::Valid),
        "stale ticket must be rejected after user navigated away"
    );
    assert_eq!(wiz.current_index(), 0);

    // NonLinear mode allows jumping directly to enabled unvisited step 3 (not disabled step 2).
    let mut nonlin = WizardState::new(steps).with_mode(WizardMode::NonLinear);
    assert!(!nonlin.can_jump_to(2));
    assert!(nonlin.can_jump_to(3));
    assert!(nonlin.jump_to(3));
    assert_eq!(nonlin.current_index(), 3);
    assert_eq!(nonlin.direction(), WizardDirection::Forward);
    // Completing the final step marks completed = true.
    assert_eq!(
        nonlin.advance_with(|_, _| WizardValidationResult::Valid),
        Ok(3)
    );
    assert!(nonlin.is_completed());
    nonlin.reset();
    assert!(!nonlin.is_completed());
    assert_eq!(nonlin.current_index(), 0);

    // Disposed-scope handle safety.
    run_with_disposable_scope(
        || {
            let h = use_wizard(
                vec![WizardStep::new("a", "A"), WizardStep::new("b", "B")],
                WizardMode::Linear,
            );
            assert!(h.is_alive());
            assert_eq!(h.next(), Ok(1));
            h
        },
        |h| {
            assert!(!h.is_alive());
            assert!(!h.back());
            assert!(h.next().is_err());
        },
    );
}

#[test]
fn wizard_oob_bounds_preserves_complete_status_set_steps_and_disabled_guard() {
    // 1. OOB prev_enabled_before / next_enabled_after on empty & non-empty wizards never panic.
    let empty = WizardState::new(vec![]);
    assert_eq!(empty.prev_enabled_before(0), None);
    assert_eq!(empty.prev_enabled_before(usize::MAX), None);
    assert_eq!(empty.next_enabled_after(0), None);
    assert_eq!(empty.next_enabled_after(usize::MAX), None);

    let mut wiz = WizardState::new(vec![
        WizardStep::new("s0", "Step 0"),
        WizardStep::new("s1", "Step 1"),
        WizardStep::new("s2", "Step 2"),
    ]);
    assert_eq!(wiz.prev_enabled_before(usize::MAX), Some(2));
    assert_eq!(wiz.next_enabled_after(usize::MAX), None);

    // 2. Completing Steps 0 & 1 then calling back() / jump_to(0) in Linear mode preserves
    //    StepStatus::Complete, completed_count, progress_ratio, and forward jump eligibility!
    assert_eq!(
        wiz.advance_with(|_, _| WizardValidationResult::Valid),
        Ok(1)
    );
    assert_eq!(
        wiz.advance_with(|_, _| WizardValidationResult::Valid),
        Ok(2)
    );
    assert_eq!(wiz.completed_count(), 2);
    assert!((wiz.progress_ratio() - (2.0 / 3.0)).abs() < 1e-4);

    assert!(wiz.jump_to(0));
    assert_eq!(wiz.current_index(), 0);
    assert_eq!(wiz.steps()[0].status, StepStatus::Complete);
    assert_eq!(wiz.steps()[1].status, StepStatus::Complete);
    assert_eq!(wiz.completed_count(), 2);
    assert!((wiz.progress_ratio() - (2.0 / 3.0)).abs() < 1e-4);
    assert!(wiz.can_jump_to(1), "completed step 1 must stay jumpable");
    assert!(
        wiz.can_jump_to(2),
        "step 2 immediately after completed step 1 must stay jumpable in Linear mode"
    );

    // 3. set_steps preserves statuses by id and clamps current to an enabled step.
    wiz.set_steps(vec![
        WizardStep::new("s0", "Step 0 Updated").with_disabled(true),
        WizardStep::new("s1", "Step 1 Updated"),
        WizardStep::new("s3", "Brand New Step"),
    ]);
    assert_eq!(
        wiz.current_index(),
        1,
        "disabled current must clamp to nearest enabled step"
    );
    assert_eq!(wiz.steps()[1].status, StepStatus::Complete);
    assert_eq!(wiz.steps()[2].status, StepStatus::Pending);

    // 4. All-disabled wizard refuses advance_with.
    let mut all_dis = WizardState::new(vec![
        WizardStep::new("d0", "Locked 0").with_disabled(true),
        WizardStep::new("d1", "Locked 1").with_disabled(true),
    ]);
    assert!(!all_dis.can_advance());
    assert!(
        all_dis
            .advance_with(|_, _| WizardValidationResult::Valid)
            .is_err(),
        "advance_with must reject disabled current step"
    );
}

fn steps<const N: usize>(ids: [&str; N]) -> Vec<WizardStep> {
    ids.map(|id| WizardStep::new(id, id)).into()
}

fn statuses(wizard: &WizardState) -> Vec<StepStatus> {
    wizard.steps().iter().map(|step| step.status).collect()
}

/// Screen readers announce the active step by its status, so there is only ever one.
#[test]
fn wizard_set_steps_leaves_exactly_one_current_step() {
    use StepStatus::{Complete, Current, Pending};

    let mut wiz = WizardState::new(steps(["a", "b", "c"]));
    let mut changed = steps(["a", "b", "c"]);
    changed[0].disabled = true;
    wiz.set_steps(changed);
    assert_eq!(wiz.current_index(), 1);
    assert_eq!(wiz.direction(), WizardDirection::Forward);
    assert_eq!(statuses(&wiz), [Pending, Current, Pending]);

    // The active step moves with its id.
    wiz.set_steps(steps(["a", "new", "b", "c"]));
    assert_eq!(wiz.current_index(), 2);
    assert_eq!(statuses(&wiz), [Pending, Pending, Current, Pending]);

    // Removed at the end: the step before it is next.
    assert!(
        wiz.advance_with(|_, _| WizardValidationResult::Valid)
            .is_ok()
    );
    assert_eq!(statuses(&wiz), [Pending, Pending, Complete, Current]);
    wiz.set_steps(steps(["a", "b"]));
    assert_eq!(wiz.current_index(), 1);
    assert_eq!(wiz.direction(), WizardDirection::Backward);
    assert_eq!(statuses(&wiz), [Pending, Complete]);

    // Nothing is left to be active, then something is again.
    let mut locked = steps(["a", "b"]);
    locked.iter_mut().for_each(|step| step.disabled = true);
    wiz.set_steps(locked);
    assert!(!statuses(&wiz).contains(&Current));
    assert!(!wiz.can_advance());
    wiz.set_steps(Vec::new());
    assert!(wiz.is_empty() && !wiz.is_completed());
    wiz.set_steps(steps(["z"]));
    assert_eq!(statuses(&wiz), [Current]);
}

#[test]
fn wizard_set_steps_drops_the_validation_of_a_step_that_is_gone() {
    let mut wiz = WizardState::new(steps(["a", "b"]));
    let ticket = wiz.begin_validation(None).expect("ticket");
    wiz.set_steps(steps(["a", "b", "c"]));
    assert!(wiz.is_validating(), "the active step is still there");
    wiz.set_steps(steps(["b", "c"]));
    assert!(!wiz.is_validating());
    assert!(!wiz.resolve_validation(ticket, WizardValidationResult::Valid));
    assert_eq!(wiz.current_index(), 0);
}

#[test]
fn validation_tracks_both_step_ids_across_insert_remove_reorder_and_disable() {
    let steps = |ids: &[&str]| {
        ids.iter()
            .map(|&id| WizardStep::new(id, id))
            .collect::<Vec<_>>()
    };
    for new_ids in [
        &["a", "new", "b", "c"][..],
        &["b", "c"],
        &["a", "b", "new", "c"],
        &["c", "a", "b"],
    ] {
        let mut wizard = WizardState::new(steps(&["a", "b", "c"]))
            .with_mode(WizardMode::NonLinear)
            .with_initial_step(1);
        let ticket = wizard.begin_validation(Some(2)).expect("ticket");
        wizard.set_steps(steps(new_ids));
        assert!(wizard.resolve_validation(ticket, WizardValidationResult::Valid));
        assert_eq!(wizard.current_step().map(|s| s.id.as_str()), Some("c"));
        assert!(!wizard.is_validating());
        assert!(wizard.begin_validation(None).is_some());
    }
    for id in ["a", "c"] {
        for remove in [false, true] {
            let mut list = steps(&["a", "b", "c"]);
            let mut wizard = WizardState::new(list.clone());
            let stale = wizard.begin_validation(Some(2)).expect("ticket");
            if remove {
                list.retain(|step| step.id != id);
            } else {
                for step in &mut list {
                    step.disabled = step.id == id;
                }
            }
            wizard.set_steps(list);
            assert!(!wizard.is_validating());
            let fresh = wizard.begin_validation(None).expect("replacement");
            assert!(!wizard.resolve_validation(stale, WizardValidationResult::Valid));
            assert!(wizard.is_validating());
            assert!(
                wizard.resolve_validation(fresh, WizardValidationResult::Invalid("bad".into()))
            );
            assert_eq!(wizard.error(), Some("bad"));
        }
    }
}

#[test]
fn back_from_an_invalid_step_keeps_the_error_badge_and_allows_returning_to_it() {
    let mut w = WizardState::new(vec![WizardStep::new("a", "A"), WizardStep::new("b", "B")]);
    assert_eq!(w.advance_with(|_, _| WizardValidationResult::Valid), Ok(1));
    assert!(
        w.advance_with(|_, _| WizardValidationResult::Invalid("bad".into()))
            .is_err()
    );
    assert!(w.back());
    assert_eq!(w.steps()[1].status, StepStatus::Error);
    assert!(w.can_jump_to(1));
}
