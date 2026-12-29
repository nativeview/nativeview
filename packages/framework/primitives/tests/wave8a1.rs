//! Comprehensive Wave 8A-1 unit & reactive scope tests for `nativeview-primitives`:
//! - `EmojiPicker` (catalog, UTS #51 Fitzpatrick synthesis, fuzzy search, bounded MRU recents,
//!   2D RTL roving keyboard grid, IME guard, disposed-scope handle, 0-alloc idle reads)
//! - `InputMask` (slot grammar, escaped literals, custom slots, guide char, presets, exact caret
//!   mapping across mid-string insert, backspace/delete over literal delimiters, selection replace,
//!   paste stripping matching literals, IME composition guard, validation, disposed-scope handle)
//! - `Wizard` (Linear & NonLinear jump guards, StepStatus, WizardDirection, disabled/optional skip,
//!   sync validation error/recovery, async ValidationTicket stale rejection, reset, disposed scope)
//! - `InlineEdit` (Enter/Space/F2 start, Escape cancel, Enter commit, validation reject/recover,
//!   IME composition guard, BlurBehavior::Commit vs Cancel, sync_value guard, disposed scope)
//! - `MarqueeController` (resize-safe modulo wrap, LTR/RTL × reverse, hover/focus/manual pauses,
//!   reduced-motion reset, disposed scope)
//! - `CornerToastSwipePhysics` (1:1 dismiss axis LTR/RTL, RubberBandSpec::APPLE rising friction
//!   beyond 18px clamp, compact bidirectional, velocity dismiss & reversal cancel, mid-flight
//!   re-grab, spring-back convergence, reduced-motion snap)
//! - `sheet_scrollbar_gutter_px` (scrollable/non-scrollable + Dynamic Type scaling)

use std::borrow::Cow;

use nativeview_primitives::craft::{
    InlineEditAction, InlineEditBlurBehavior, InlineEditState, MarqueeController, use_inline_edit,
    use_marquee,
};
use nativeview_primitives::emoji_picker::{
    EMOJI_CATALOG, EmojiCategory, EmojiPickerAction, EmojiPickerState, SkinTone, apply_skin_tone,
    find_emoji_by_shortcode, find_emoji_index_by_shortcode, use_emoji_picker,
};
use nativeview_primitives::input_mask::{
    MaskPattern, MaskSelection, MaskSlotKind, MaskToken, MaskValidationState, InputMaskState,
    use_input_mask,
};
#[cfg(feature = "button")]
use nativeview_primitives::sheet::layout::{SHEET_SCROLLBAR_GUTTER_BASE_PX, sheet_scrollbar_gutter_px};
#[cfg(feature = "button")]
use nativeview_primitives::toast::swipe::{
    CORNER_SWIPE_DISMISS_PX, CORNER_SWIPE_RUBBER_BAND_DIM_PX, CORNER_SWIPE_VELOCITY_PX_S,
    CornerToastSwipePhysics, corner_toast_rubber_band_offset, should_dismiss_corner_swipe,
};
use nativeview_primitives::wizard::{
    StepStatus, WizardDirection, WizardMode, WizardState, WizardStep, WizardValidationResult,
    use_wizard,
};
use nativeview_reactive::{
    ReactiveRuntime, ScopeId, create_child_scope, current_scope_id, dispose_scope, in_scope,
};
use nativeview_test_support::measure_allocs;

nativeview_test_support::install_counting_allocator!();

fn run_with_disposable_scope<T>(
    setup: impl FnOnce() -> T,
    after_dispose: impl FnOnce(T),
) {
    let rt = ReactiveRuntime::new();
    rt.run(|| {
        let scope: ScopeId = create_child_scope(current_scope_id()).expect("child scope");
        let val = in_scope(scope, setup);
        dispose_scope(scope);
        after_dispose(val);
    });
}

// ---------------------------------------------------------------------------
// 1. EmojiPicker
// ---------------------------------------------------------------------------

#[test]
fn emoji_picker_catalog_skin_tone_zwj_and_fe0f_synthesis() {
    assert!(EMOJI_CATALOG.len() >= 80, "curated catalog must cover all categories");
    for cat in EmojiCategory::BROWSABLE {
        assert!(
            EMOJI_CATALOG.iter().any(|e| e.category == cat),
            "category {cat:?} must contain entries"
        );
    }

    // Default tone returns zero-alloc Cow::Borrowed.
    let thumbs = find_emoji_by_shortcode("thumbs_up").expect("thumbs_up in catalog");
    assert!(thumbs.supports_skin_tone);
    assert!(matches!(
        apply_skin_tone(thumbs, SkinTone::Default),
        Cow::Borrowed(_)
    ));
    let medium = apply_skin_tone(thumbs, SkinTone::Medium);
    assert_eq!(medium.as_ref(), "\u{1F44D}\u{1F3FD}");

    // Non-skin-tone glyph stays borrowed even when tone != Default.
    let fire = find_emoji_by_shortcode("fire").expect("fire in catalog");
    assert!(!fire.supports_skin_tone);
    assert!(matches!(
        apply_skin_tone(fire, SkinTone::Dark),
        Cow::Borrowed("\u{1F525}")
    ));

    // UTS #51: trailing FE0F variation selector stripped before Fitzpatrick modifier.
    let victory = find_emoji_by_shortcode("v").expect("v (victory hand) in catalog");
    let victory_light = apply_skin_tone(victory, SkinTone::Light);
    assert!(!victory_light.contains('\u{FE0F}'));
    assert_eq!(victory_light.as_ref(), "\u{270C}\u{1F3FB}");

    // UTS #51: ZWJ sequence inserts Fitzpatrick modifier on base person before ZWJ.
    let tech = find_emoji_by_shortcode("woman_technologist").expect("woman_technologist in catalog");
    let toned = apply_skin_tone(tech, SkinTone::MediumDark);
    assert!(toned.contains('\u{200D}'), "ZWJ joiner must be preserved");
    assert!(toned.contains('\u{1F3FE}'), "Fitzpatrick modifier must be inserted");
    let zwj_pos = toned.find('\u{200D}').expect("zwj");
    let tone_pos = toned.find('\u{1F3FE}').expect("tone");
    assert!(tone_pos < zwj_pos, "tone must precede ZWJ joiner");
}

#[test]
fn emoji_picker_search_recents_2d_rtl_grid_ime_and_zero_alloc_idle() {
    let mut st = EmojiPickerState::new().with_columns(4).with_max_recents(3);
    assert_eq!(st.category(), EmojiCategory::Smileys);
    assert!(st.visible_len() >= 6);
    assert_eq!(st.focused_index(), Some(0));

    // LTR 2D grid navigation: ArrowRight -> 1, ArrowDown -> 5, ArrowLeft -> 4, Home -> 4, End -> 7.
    assert_eq!(
        st.handle_grid_key("ArrowRight", false, false),
        EmojiPickerAction::FocusChanged(1)
    );
    assert_eq!(
        st.handle_grid_key("ArrowDown", false, false),
        EmojiPickerAction::FocusChanged(5)
    );
    assert_eq!(
        st.handle_grid_key("ArrowLeft", false, false),
        EmojiPickerAction::FocusChanged(4)
    );
    assert_eq!(
        st.handle_grid_key("End", false, false),
        EmojiPickerAction::FocusChanged(7.min(st.visible_len() - 1))
    );
    assert_eq!(
        st.handle_grid_key("Home", false, false),
        EmojiPickerAction::FocusChanged(4)
    );

    // RTL flips horizontal arrows: ArrowLeft advances forward (+1), ArrowRight moves back (-1).
    assert_eq!(
        st.handle_grid_key("ArrowLeft", true, false),
        EmojiPickerAction::FocusChanged(5)
    );
    assert_eq!(
        st.handle_grid_key("ArrowRight", true, false),
        EmojiPickerAction::FocusChanged(4)
    );

    // IME composition suppresses grid key handling and defers live search filtering.
    assert_eq!(
        st.handle_grid_key("Enter", false, true),
        EmojiPickerAction::None
    );
    st.set_composing(true);
    let len_before = st.visible_len();
    st.set_query("rocket");
    assert_eq!(st.visible_len(), len_before, "composing must not filter prematurely");
    st.end_composition("rocket");
    assert!(st.is_searching());
    let rocket_idx = find_emoji_index_by_shortcode("rocket").expect("rocket");
    assert!(st.visible_indices().contains(&rocket_idx));

    // Bounded MRU recents: deduplicates and evicts oldest past max_recents=3.
    let fire_idx = find_emoji_index_by_shortcode("fire").expect("fire");
    let heart_idx = find_emoji_index_by_shortcode("heart").expect("heart");
    let star_idx = find_emoji_index_by_shortcode("star").expect("star");
    assert!(st.select_catalog(rocket_idx).is_some());
    assert!(st.select_catalog(fire_idx).is_some());
    assert!(st.select_catalog(heart_idx).is_some());
    assert!(st.select_catalog(star_idx).is_some());
    assert_eq!(st.recents(), &[star_idx, heart_idx, fire_idx]);
    // Re-selecting fire promotes it to front without duplicating.
    assert!(st.select_catalog(fire_idx).is_some());
    assert_eq!(st.recents(), &[fire_idx, star_idx, heart_idx]);

    // Idle render reads allocate 0 bytes on default tone.
    st.clear_query();
    st.set_skin_tone(SkinTone::Default);
    let (_, stats) = measure_allocs(|| {
        for &idx in st.visible_indices() {
            let entry = &EMOJI_CATALOG[idx];
            let g = st.render_glyph(entry);
            std::hint::black_box(g.as_ref());
        }
    });
    assert_eq!(stats.allocs, 0, "idle default-tone emoji render must not allocate");
}

#[test]
fn emoji_picker_handle_is_disposed_scope_safe() {
    run_with_disposable_scope(
        || {
            let h = use_emoji_picker();
            assert!(h.is_alive());
            h.set_skin_tone(SkinTone::Light);
            assert_eq!(h.skin_tone(), SkinTone::Light);
            h
        },
        |h| {
            assert!(!h.is_alive());
            assert_eq!(h.category(), EmojiCategory::Smileys);
            assert_eq!(h.skin_tone(), SkinTone::Default);
            assert!(h.select_catalog(0).is_none());
        },
    );
}

// ---------------------------------------------------------------------------
// 2. InputMask
// ---------------------------------------------------------------------------

#[test]
fn input_mask_grammar_presets_escaped_literals_and_custom_transform() {
    let phone = MaskPattern::us_phone();
    assert!(phone.is_digits_only());
    assert_eq!(phone.slot_count(), 10);
    assert_eq!(phone.format_raw("4155550199"), "(415) 555-0199");
    assert_eq!(phone.extract_raw("(415) 555-0199"), "4155550199");
    assert_eq!(phone.validate(""), MaskValidationState::Empty);
    assert_eq!(phone.validate("415"), MaskValidationState::Incomplete { filled: 3, total: 10 });
    assert_eq!(phone.validate("4155550199"), MaskValidationState::Complete);

    let iso = MaskPattern::date_iso();
    assert_eq!(iso.format_raw("20261229"), "2026-12-29");
    assert_eq!(MaskPattern::date_mdy().format_raw("12292026"), "12/29/2026");
    assert_eq!(
        MaskPattern::credit_card().format_raw("4242424242424242"),
        "4242 4242 4242 4242"
    );
    assert_eq!(MaskPattern::time_24h().format_raw("0945"), "09:45");

    // Escaped literal `\9` stays literal '9' rather than digit slot.
    let prefixed = MaskPattern::parse(r"\+1 (999) 999").with_guide(Some('_'));
    assert_eq!(prefixed.slot_count(), 6);
    assert_eq!(prefixed.format_raw("415"), "+1 (415) ___");
    assert_eq!(prefixed.extract_raw("+1 (415) 222"), "415222");

    // Custom predicate/transform slot (uppercase hex).
    fn hex_upper(ch: char) -> Option<char> {
        ch.is_ascii_hexdigit().then(|| ch.to_ascii_uppercase())
    }
    let hex_pat = MaskPattern::custom(vec![
        MaskToken::Literal('#'),
        MaskToken::Slot(MaskSlotKind::Custom(hex_upper)),
        MaskToken::Slot(MaskSlotKind::Custom(hex_upper)),
        MaskToken::Slot(MaskSlotKind::Custom(hex_upper)),
    ]);
    assert_eq!(hex_pat.format_raw("a0f"), "#A0F");
    assert_eq!(hex_pat.extract_raw("#z9c!e"), "9CE");
}

#[test]
fn input_mask_caret_mid_insert_backspace_delete_over_delimiters_paste_and_ime() {
    let mut st = InputMaskState::new(MaskPattern::us_phone());

    // Incremental typing advances caret past literal delimiters.
    let r1 = st.apply_change("415");
    assert_eq!(r1.raw, "415");
    assert_eq!(r1.formatted, "(415");
    assert_eq!(r1.caret_char, 4);

    let r2 = st.apply_change("(4155");
    assert_eq!(r2.raw, "4155");
    assert_eq!(r2.formatted, "(415) 5");
    assert_eq!(r2.caret_char, 7);

    // Full phone number then mid-string insert & Backspace over literal ") ".
    let _ = st.set_value("4155550199");
    assert_eq!(st.formatted(), "(415) 555-0199");

    // Place caret right after ") " (index 6 -> right before '5') and press Backspace:
    // must delete the preceding slot '5' (the '5' in 415), NOT stall on literal ") "!
    st.set_selection_chars(6, 6);
    let bs = st.apply_backspace();
    assert_eq!(bs.raw, "415550199");
    assert_eq!(bs.formatted, "(415) 550-199");
    assert_eq!(bs.caret_char, 3);

    // Forward Delete right before literal "-" (index 9 in "(415) 550-199"):
    // must delete the slot character '1' after "-", keeping caret at index 9 ready for next delete!
    st.set_selection_chars(9, 9);
    let del = st.apply_delete();
    assert_eq!(del.raw, "41555099");
    assert_eq!(del.formatted, "(415) 550-99");
    assert_eq!(del.caret_char, 9);

    // Selection replacement + paste stripping matching delimiters.
    st.set_selection_chars(1, 4); // selects "415"
    let pasted = st.apply_paste("(650)");
    assert_eq!(pasted.raw, "65055099");
    assert_eq!(pasted.formatted, "(650) 550-99");

    // Mid-string insertion via apply_change (simulating host typing into middle of formatted text).
    let _ = st.set_value("123456");
    assert_eq!(st.formatted(), "(123) 456");
    st.set_selection_chars(2, 2); // between '1' and '2'
    let mid = st.apply_change("(1923) 456");
    assert_eq!(mid.raw, "1923456");
    assert_eq!(mid.formatted, "(192) 345-6");
    assert_eq!(mid.caret_char, 3);
    assert_eq!(st.selection(), MaskSelection::caret(3));

    // IME composition guard: active preedit is preserved verbatim and never corrupted;
    // end_composition masks cleanly.
    st.begin_composition();
    assert!(st.is_composing());
    let pre = st.apply_change("にほんご");
    assert_eq!(pre.formatted, "にほんご");
    let settled = st.end_composition("(800) 555-1212");
    assert!(!st.is_composing());
    assert_eq!(settled.raw, "8005551212");
    assert_eq!(settled.formatted, "(800) 555-1212");
    assert_eq!(settled.validation, MaskValidationState::Complete);

    // Disposed-scope handle safety.
    run_with_disposable_scope(
        || {
            let h = use_input_mask(MaskPattern::date_iso());
            assert!(h.is_alive());
            let _ = h.set_value("20261229");
            assert_eq!(h.formatted(), "2026-12-29");
            h
        },
        |h| {
            assert!(!h.is_alive());
            assert!(h.apply_change("2027").is_none());
        },
    );
}

// ---------------------------------------------------------------------------
// 3. Wizard
// ---------------------------------------------------------------------------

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

// ---------------------------------------------------------------------------
// 4. InlineEdit
// ---------------------------------------------------------------------------

#[test]
fn inline_edit_lifecycle_ime_validation_blur_and_disposed_scope() {
    let mut st = InlineEditState::new("Project Alpha")
        .with_blur_behavior(InlineEditBlurBehavior::Commit);
    assert!(!st.is_editing());
    assert_eq!(st.value(), "Project Alpha");

    // External sync while reading updates both value and draft.
    st.sync_value("Project Beta");
    assert_eq!(st.value(), "Project Beta");
    assert_eq!(st.draft(), "Project Beta");

    // Start editing via Enter key.
    assert_eq!(
        st.handle_key_with("Enter", false, |_| Ok(())),
        InlineEditAction::Started
    );
    assert!(st.is_editing());
    st.set_draft("Edited Draft");

    // External sync while editing does NOT clobber user's in-progress draft.
    st.sync_value("External Update");
    assert_eq!(st.draft(), "Edited Draft");

    // IME composition protects Enter and Escape.
    assert_eq!(
        st.handle_key_with("Enter", true, |_| Ok(())),
        InlineEditAction::None
    );
    st.set_composing(true);
    assert_eq!(
        st.handle_key_with("Escape", false, |_| Ok(())),
        InlineEditAction::None
    );
    st.set_composing(false);

    // Validation rejection keeps edit mode open and populates error.
    let rej = st.handle_key_with("Enter", false, |_| Err("Too short".into()));
    assert_eq!(rej, InlineEditAction::Rejected);
    assert!(st.is_editing());
    assert_eq!(st.error(), Some("Too short"));

    // Editing draft clears error, then Enter commits.
    st.set_draft("Valid Title");
    assert_eq!(st.error(), None);
    assert_eq!(
        st.handle_key_with("Enter", false, |_| Ok(())),
        InlineEditAction::Committed
    );
    assert!(!st.is_editing());
    assert_eq!(st.value(), "Valid Title");

    // BlurBehavior::Cancel discards draft on blur.
    st.set_blur_behavior(InlineEditBlurBehavior::Cancel);
    assert_eq!(st.begin_edit(), InlineEditAction::Started);
    st.set_draft("Throwaway");
    assert_eq!(st.handle_blur_with(|_| Ok(())), InlineEditAction::Cancelled);
    assert!(!st.is_editing());
    assert_eq!(st.value(), "Valid Title");
    assert_eq!(st.draft(), "Valid Title");

    // Disposed-scope handle safety.
    run_with_disposable_scope(
        || {
            let h = use_inline_edit("Hello", InlineEditBlurBehavior::Commit);
            assert!(h.is_alive());
            assert_eq!(h.begin_edit(), InlineEditAction::Started);
            h
        },
        |h| {
            assert!(!h.is_alive());
            assert_eq!(h.cancel(), InlineEditAction::None);
        },
    );
}

// ---------------------------------------------------------------------------
// 5. MarqueeController
// ---------------------------------------------------------------------------

#[test]
fn marquee_controller_measured_wrap_rtl_reverse_pauses_and_reduced_motion() {
    run_with_disposable_scope(
        || {
            let c = use_marquee(60.0);
            assert!(c.is_alive());
            // Before layout measurement, reverse parks cleanly at 0.0 instead of jumping.
            assert_eq!(c.translate_x(false, true, false), 0.0);

            c.set_measured_width(200.0);
            c.advance(1.0, false); // +60px
            assert!((c.offset_px() - 60.0).abs() < 1e-3);
            assert!((c.translate_x(false, false, false) - (-60.0)).abs() < 1e-3);
            // Reverse LTR starts from -200 + 60 = -140.
            assert!((c.translate_x(false, true, false) - (-140.0)).abs() < 1e-3);
            // RTL mirrors flex-row direction: track 1 sits at the right edge so forward translates
            // positively (+offset) and reverse translates from (span - offset).
            assert!((c.translate_x(true, false, false) - 60.0).abs() < 1e-3);
            assert!((c.translate_x(true, true, false) - 140.0).abs() < 1e-3);

            // Wrap modulo measured width on advance and on dynamic resize shrink (zero seam jump).
            c.advance(3.0, false); // 60 + 180 = 240 -> 40
            assert!((c.offset_px() - 40.0).abs() < 1e-3);
            c.set_measured_width(30.0); // 40 % 30 = 10
            assert!((c.offset_px() - 10.0).abs() < 1e-3);

            // Independent hover, focus, and manual pause sources.
            c.set_hover_paused(true);
            c.set_focus_paused(true);
            c.advance(1.0, false);
            assert!((c.offset_px() - 10.0).abs() < 1e-3);
            c.set_hover_paused(false);
            assert!(c.is_paused(), "still paused by focus");
            c.set_focus_paused(false);
            assert!(!c.is_paused());

            // Reduced motion resets offset to 0.0 and returns 0.0 translate_x.
            c.advance(0.5, true);
            assert_eq!(c.offset_px(), 0.0);
            assert_eq!(c.translate_x(false, false, true), 0.0);
            c
        },
        |ctrl: MarqueeController| {
            assert!(!ctrl.is_alive());
            ctrl.advance(1.0, false);
        },
    );
}

// ---------------------------------------------------------------------------
// 6. CornerToastSwipePhysics (RubberBandSpec::APPLE reverse-swipe)
// ---------------------------------------------------------------------------

#[cfg(feature = "button")]
#[test]
fn corner_toast_swipe_rubber_band_velocity_reversal_regrab_and_spring_back() {
    // 1:1 tracking on dismiss axis (+x in LTR, -x in RTL).
    assert_eq!(corner_toast_rubber_band_offset(50.0, false, false), 50.0);
    assert_eq!(corner_toast_rubber_band_offset(-50.0, true, false), -50.0);

    // Reverse non-dismiss axis uses RubberBandSpec::APPLE rising friction (no flat 18px clamp!).
    let r20 = corner_toast_rubber_band_offset(-20.0, false, false).abs();
    let r80 = corner_toast_rubber_band_offset(-80.0, false, false).abs();
    let r240 = corner_toast_rubber_band_offset(-240.0, false, false).abs();
    assert!(r20 > 0.0 && r20 < 20.0);
    assert!(r80 > r20 && r80 > 18.0, "deep pull rises smoothly past old 18px clamp: {r80}");
    assert!(
        r240 > r80 && r240 < CORNER_SWIPE_RUBBER_BAND_DIM_PX,
        "rubber-band rises monotonically below asymptote (r80={r80}, r240={r240})"
    );

    // RTL mirrors rubber-band onto +x.
    let rtl_rev = corner_toast_rubber_band_offset(80.0, true, false);
    assert!((rtl_rev - r80).abs() < 1e-4);

    // Compact mode tracks 1:1 bidirectionally.
    assert_eq!(corner_toast_rubber_band_offset(-64.0, false, true), -64.0);

    // Velocity-based dismiss & reversal-velocity cancel.
    assert!(should_dismiss_corner_swipe(10.0, CORNER_SWIPE_VELOCITY_PX_S, false, false));
    assert!(should_dismiss_corner_swipe(CORNER_SWIPE_DISMISS_PX, 0.0, false, false));
    assert!(
        !should_dismiss_corner_swipe(CORNER_SWIPE_DISMISS_PX + 10.0, -250.0, false, false),
        "sharp reversal velocity must cancel distance-based dismissal"
    );

    // Spring-back convergence and mid-flight re-grab without snap.
    let mut phys = CornerToastSwipePhysics::new();
    phys.begin_drag(false, false);
    let pulled = phys.update_drag(-100.0, false, false);
    assert!(pulled < -18.0);
    let dismissed = phys.end_drag(-100.0, -120.0, false, false, true, false);
    assert!(!dismissed);
    assert!(phys.is_animating());

    // Step partway through spring-back, then re-grab mid-flight without snapping to 0.
    assert!(phys.step(1.0 / 60.0));
    let mid_pos = phys.offset_x();
    assert!(mid_pos.abs() > 0.5);
    phys.begin_drag(false, false);
    assert!((phys.offset_x() - mid_pos).abs() < 1e-3, "re-grab must preserve visual position");

    // Release and step to full settle at 0.0.
    assert!(!phys.end_drag(0.0, 0.0, false, false, true, false));
    for _ in 0..120 {
        if !phys.step(1.0 / 60.0) {
            break;
        }
    }
    assert!(!phys.is_animating());
    assert_eq!(phys.offset_x(), 0.0);

    // Reduced motion snaps immediately to 0.0 without animating.
    phys.begin_drag(false, false);
    let _ = phys.update_drag(-60.0, false, false);
    assert!(!phys.end_drag(-60.0, 0.0, false, false, true, true));
    assert!(!phys.is_animating());
    assert_eq!(phys.offset_x(), 0.0);
}

// ---------------------------------------------------------------------------
// 7. Sheet scrollbar gutter helper
// ---------------------------------------------------------------------------

#[cfg(feature = "button")]
#[test]
fn sheet_scrollbar_gutter_scales_with_dynamic_type_and_zeroes_when_non_scrollable() {
    assert_eq!(sheet_scrollbar_gutter_px(false, 1.0), 0.0);
    assert_eq!(sheet_scrollbar_gutter_px(false, 1.5), 0.0);
    assert_eq!(
        sheet_scrollbar_gutter_px(true, 1.0),
        SHEET_SCROLLBAR_GUTTER_BASE_PX
    );
    assert_eq!(
        sheet_scrollbar_gutter_px(true, 1.5),
        SHEET_SCROLLBAR_GUTTER_BASE_PX * 1.5
    );
    assert_eq!(
        sheet_scrollbar_gutter_px(true, 3.0),
        SHEET_SCROLLBAR_GUTTER_BASE_PX * 1.5,
        "text_scale clamps above at 1.5"
    );
    assert_eq!(
        sheet_scrollbar_gutter_px(true, 0.5),
        SHEET_SCROLLBAR_GUTTER_BASE_PX,
        "text_scale clamps below at 1.0"
    );
}
