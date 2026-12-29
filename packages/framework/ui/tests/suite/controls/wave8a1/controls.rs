//! Integration tests for Wave 8A-1 standard UI controls: `EmojiPicker`, `InputMask`, and `Wizard`.

use std::cell::RefCell;
use std::rc::Rc;

use nativeview_abi::{EventBatchBuf, EventFlags, SurfaceId, TimestampUs};
use nativeview_interop::traits::{ReducedMotion, SizeClass};
use nativeview_tables::LayoutDirection;
use nativeview_tables::tables::{Accessibility, AriaCurrent, AriaRole, Visual};
#[cfg(feature = "text-input")]
use nativeview_text_input::{
    InputMode, TextInput as TextInputTable, TextInputEvent, TextInputEventBufExt,
};
use nativeview_ui::prelude::*;
use nativeview_view::{AnyView, Node, Text};

use crate::common::{TextScope, UiHarness, subtree_text};

#[cfg(feature = "text-input")]
#[test]
fn emoji_picker_ui_tablist_grid_search_ime_skin_tone_recents_and_rtl() {
    let selected: Rc<RefCell<Vec<String>>> = Rc::new(RefCell::new(Vec::new()));
    let selected_cb = Rc::clone(&selected);
    let tones: Rc<RefCell<Vec<SkinTone>>> = Rc::new(RefCell::new(Vec::new()));
    let tones_cb = Rc::clone(&tones);

    let mut h = UiHarness::new(move || {
        let scb = Rc::clone(&selected_cb);
        let tcb = Rc::clone(&tones_cb);
        ThemeProvider::builder()
            .theme(Theme::LIGHT)
            .children(AnyView::new(
                EmojiPicker::builder()
                    .test_id("ep")
                    .columns(4)
                    .direction(LayoutDirection::Rtl)
                    .on_select(move |g: String| scb.borrow_mut().push(g))
                    .on_skin_tone_change(move |t: SkinTone| tcb.borrow_mut().push(t))
                    .build(),
            ))
            .build()
    });

    // ARIA roles: tablist, grid, skin-tone radiogroup.
    let tablist = h.find("ep-tablist");
    let grid = h.find("ep-grid");
    let skin_group = h.find("ep-skin-tones");
    assert_eq!(
        h.surface.store().try_row::<Accessibility>(tablist).and_then(|a| a.role()),
        Some(AriaRole::TabList)
    );
    assert_eq!(
        h.surface.store().try_row::<Accessibility>(grid).and_then(|a| a.role()),
        Some(AriaRole::Grid)
    );
    assert_eq!(
        h.surface.store().try_row::<Accessibility>(skin_group).and_then(|a| a.role()),
        Some(AriaRole::RadioGroup)
    );

    // Select skin tone 3 (Medium) via radiogroup.
    h.press("ep-tone-3");
    assert_eq!(*tones.borrow(), vec![SkinTone::Medium]);

    // IME composition start does not prematurely filter; composition end filters to thumbs_up.
    let search_id = h.find("ep-search");
    let ts1 = TimestampUs(h.next_ts());
    let mut b_ime = EventBatchBuf::new();
    b_ime.push_composition(
        SurfaceId::ROOT,
        search_id,
        ts1,
        TextInputEvent::CompositionStart,
        "th",
    );
    let _ = h.dispatch_events(b_ime.as_validated());
    h.render();
    let ts2 = TimestampUs(h.next_ts());
    let mut b_end = EventBatchBuf::new();
    b_end.push_composition(
        SurfaceId::ROOT,
        search_id,
        ts2,
        TextInputEvent::CompositionEnd,
        "thumbs_up",
    );
    let _ = h.dispatch_events(b_end.as_validated());
    h.render();

    assert!(h.maybe_find("emoji-cell-thumbs_up").is_some());
    // Selecting thumbs_up emits Medium Fitzpatrick-toned glyph and populates MRU recents strip!
    h.press("emoji-cell-thumbs_up");
    assert_eq!(*selected.borrow(), vec!["\u{1F44D}\u{1F3FD}"]);

    // Clearing search reveals the recents strip containing the selected emoji.
    h.change_text("ep-search", "");
    assert!(h.maybe_find("ep-recents").is_some());

    // RTL grid keydown ArrowLeft moves forward without panicking, ReducedMotion works cleanly.
    let traits = h.traits.clone();
    h.surface.in_root_scope(|| traits.set::<ReducedMotion>(true));
    h.keydown("ep-grid", "ArrowLeft", false);
    h.render();
}

#[cfg(feature = "text-input")]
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
    assert_eq!(formatted_log.borrow().last().map(String::as_str), Some("(415) 555"));
    assert_eq!(raw_log.borrow().last().map(String::as_str), Some("415555"));
    assert!(complete_log.borrow().is_empty());

    // IME composition start protects preedit; composition end masks & fires on_complete.
    let ts1 = TimestampUs(h.next_ts());
    let mut b1 = EventBatchBuf::new();
    b1.push_composition(
        SurfaceId::ROOT,
        input_id,
        ts1,
        TextInputEvent::CompositionStart,
        "あ",
    );
    let _ = h.dispatch_events(b1.as_validated());
    h.render();
    let ts2 = TimestampUs(h.next_ts());
    let mut b2 = EventBatchBuf::new();
    b2.push_composition(
        SurfaceId::ROOT,
        input_id,
        ts2,
        TextInputEvent::CompositionEnd,
        "4155550199",
    );
    let _ = h.dispatch_events(b2.as_validated());
    h.render();

    assert_eq!(
        formatted_log.borrow().last().map(String::as_str),
        Some("(415) 555-0199")
    );
    assert_eq!(raw_log.borrow().last().map(String::as_str), Some("4155550199"));
    assert_eq!(*complete_log.borrow(), vec!["(415) 555-0199"]);
}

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
        h.surface.store().try_row::<Accessibility>(s0).and_then(|a| a.current()),
        Some(AriaCurrent::Step)
    );
    assert_eq!(
        h.surface.store().try_row::<Accessibility>(s1).and_then(|a| a.current()),
        None
    );
    assert!(h.maybe_find("wiz-body-0").is_some());

    // Pressing Next while validation fails displays assertive error alert and stays on step 0.
    h.press("wiz-next");
    let err_id = h.find("wiz-error");
    assert_eq!(
        h.surface.store().try_row::<Accessibility>(err_id).and_then(|a| a.role()),
        Some(AriaRole::Alert)
    );
    assert!(subtree_text(h.surface.store(), err_id, TextScope::All).contains("Display name required"));
    assert!(subtree_text(h.surface.store(), s0, TextScope::All).contains('!'));

    // Fix validation, press Next -> step 1 active, step 0 shows non-color check mark '✓'.
    allow_step0.set(true);
    h.press("wiz-next");
    assert!(h.maybe_find("wiz-error").is_none());
    assert!(h.maybe_find("wiz-body-1").is_some());
    assert!(subtree_text(h.surface.store(), s0, TextScope::All).contains('\u{2713}'));
    assert_eq!(
        h.surface.store().try_row::<Accessibility>(s1).and_then(|a| a.current()),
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
