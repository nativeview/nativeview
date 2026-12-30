//! Wave 8A-1 craft & physics primitive tests: `InlineEdit`, `MarqueeController`,
//! `CornerToastSwipePhysics`, and `sheet_scrollbar_gutter_px`.

use nativeview_primitives::craft::{
    InlineEditAction, InlineEditBlurBehavior, InlineEditState, MarqueeController, use_inline_edit,
    use_marquee,
};
#[cfg(feature = "button")]
use nativeview_primitives::sheet::layout::{
    SHEET_SCROLLBAR_GUTTER_BASE_PX, sheet_scrollbar_gutter_px,
};
#[cfg(feature = "button")]
use nativeview_primitives::toast::swipe::{
    CORNER_SWIPE_DISMISS_PX, CORNER_SWIPE_RUBBER_BAND_DIM_PX, CORNER_SWIPE_VELOCITY_PX_S,
    CornerToastSwipePhysics, corner_toast_rubber_band_offset, should_dismiss_corner_swipe,
};

use crate::run_with_disposable_scope;

// ---------------------------------------------------------------------------
// 1. InlineEdit
// ---------------------------------------------------------------------------

#[test]
fn inline_edit_lifecycle_ime_validation_blur_and_disposed_scope() {
    let mut st =
        InlineEditState::new("Project Alpha").with_blur_behavior(InlineEditBlurBehavior::Commit);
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
// 2. MarqueeController
// ---------------------------------------------------------------------------

#[test]
fn marquee_controller_measured_wrap_rtl_reverse_pauses_and_reduced_motion() {
    run_with_disposable_scope(
        || {
            let c = use_marquee(60.0);
            assert!(c.is_alive());
            // Before layout measurement, reverse parks cleanly at 0.0 and advance does not move.
            assert_eq!(c.translate_x(false, true, false), 0.0);
            c.advance(1.0, false);
            assert_eq!(c.offset_px(), 0.0, "unmeasured marquee must not advance");

            c.set_measured_width(200.0);
            c.advance(1.0, false); // +60px
            assert!((c.offset_px() - 60.0).abs() < 1e-3);
            assert!((c.translate_x(false, false, false) - (-60.0)).abs() < 1e-3);
            // Reverse LTR starts from -200 + 60 = -140.
            assert!((c.translate_x(false, true, false) - (-140.0)).abs() < 1e-3);
            // RTL mirrors flex-row direction.
            assert!((c.translate_x(true, false, false) - 60.0).abs() < 1e-3);
            assert!((c.translate_x(true, true, false) - 140.0).abs() < 1e-3);

            // Wrap modulo measured width on advance and on dynamic resize shrink (zero seam jump).
            c.advance(3.0, false); // 60 + 180 = 240 -> 40
            assert!((c.offset_px() - 40.0).abs() < 1e-3);
            c.set_measured_width(30.0); // 40 % 30 = 10
            assert!((c.offset_px() - 10.0).abs() < 1e-3);

            // NaN / Infinity inputs never poison offset_px or measured_width_px.
            c.advance(f32::NAN, false);
            c.advance(f32::INFINITY, false);
            c.set_measured_width(f32::NAN);
            c.set_measured_width(-50.0);
            assert!(c.offset_px().is_finite());
            assert!(c.measured_width_px().is_finite());
            assert!((c.measured_width_px() - 30.0).abs() < 1e-3);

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
            assert_eq!(ctrl.offset_px(), 0.0);
            assert_eq!(ctrl.measured_width_px(), 0.0);
            assert!(ctrl.is_paused());
            ctrl.advance(1.0, false);
        },
    );
}

// ---------------------------------------------------------------------------
// 3. CornerToastSwipePhysics (RubberBandSpec::APPLE reverse-swipe)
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
    assert!(
        r80 > r20 && r80 > 18.0,
        "deep pull rises smoothly past old 18px clamp: {r80}"
    );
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
    assert!(should_dismiss_corner_swipe(
        10.0,
        CORNER_SWIPE_VELOCITY_PX_S,
        false,
        false
    ));
    assert!(should_dismiss_corner_swipe(
        CORNER_SWIPE_DISMISS_PX,
        0.0,
        false,
        false
    ));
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
    assert!(
        (phys.offset_x() - mid_pos).abs() < 1e-3,
        "re-grab must preserve visual position"
    );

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
// 4. Sheet scrollbar gutter helper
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
