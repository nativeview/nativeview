//! Mechanical Tier-1 UI architectural invariants:
//! - `[INV:dynamic-type-monotonic]`: `Typography::scaled` and `Theme::with_text_scale` maintain
//!   strict typographic hierarchy order, monotonic growth in `scale`, linear scaling on UI/body
//!   roles across `1.0×..=3.0×`, idempotency, and finite sanitization across `[0.5, 3.5]`.
//! - `[INV:dynamic-type-no-fixed-text-height]`: text-bearing `nativeview-ui` components never hardcode
//!   `.height_px(...)` constraints that clip 150%–300% Dynamic Type.
//! - Core Controls (Slice C): `slider-no-text-input`, `tooltip-focusable-describedby`,
//!   `controls-form-draft-safe` (see `core_controls_guard`).

use nativeview_arch_invariants::{
    assert_no_violations, core_controls_guard, dynamic_type_guard, gpu_drop_order_guard,
    repo_index, state_border_guard,
};
use nativeview_ui::{Theme, Typography};

/// Enforces `[INV:dynamic-type-monotonic]` across 301 samples covering `[0.50, 3.50]`.
#[test]
fn inv_dynamic_type_monotonic() {
    let mut prev: Option<Typography> = None;
    for i in 0..=300 {
        let s = 0.5 + (i as f32) * 0.01;
        let t = Typography::scaled(s);

        // Strict role ordering at every single scale factor.
        assert!(
            t.caption.size < t.label.size
                && t.label.size < t.ui.size
                && t.ui.size < t.body.size
                && t.body.size < t.docs_body.size
                && t.docs_body.size < t.title.size
                && t.title.size < t.heading.size
                && t.heading.size < t.display_sm.size
                && t.display_sm.size < t.display_md.size
                && t.display_md.size < t.display_lg.size,
            "strict hierarchy violated at scale {s}: {t:?}"
        );
        assert!(
            (t.code.size - t.ui.size).abs() < 1e-4,
            "code role must track ui role at scale {s}"
        );

        // Non-decreasing in `s` for every role.
        if let Some(p) = prev {
            assert!(t.caption.size >= p.caption.size);
            assert!(t.label.size >= p.label.size);
            assert!(t.ui.size >= p.ui.size);
            assert!(t.code.size >= p.code.size);
            assert!(t.body.size >= p.body.size);
            assert!(t.docs_body.size >= p.docs_body.size);
            assert!(t.title.size >= p.title.size);
            assert!(t.heading.size >= p.heading.size);
            assert!(t.display_sm.size >= p.display_sm.size);
            assert!(t.display_md.size >= p.display_md.size);
            assert!(t.display_lg.size >= p.display_lg.size);
        }
        prev = Some(t);

        // Linear WCAG 1.4.4 / 1.4.10 scaling on reading & UI roles across [1.0, 3.0].
        if (1.0..=3.0).contains(&s) {
            assert!((t.caption.size - 11.0 * s).abs() < 1e-3);
            assert!((t.label.size - 12.0 * s).abs() < 1e-3);
            assert!((t.ui.size - 13.0 * s).abs() < 1e-3);
            assert!((t.code.size - 13.0 * s).abs() < 1e-3);
            assert!((t.body.size - 15.0 * s).abs() < 1e-3);
            assert!((t.docs_body.size - 16.0 * s).abs() < 1e-3);
        }
    }

    // Idempotency (never double-scales), explicit pin preservation at 1.0× default, and clean
    // TraitScope override precedence (including back to 1.0×).
    let once = Theme::DARK.with_text_scale(2.0);
    let twice = once.with_text_scale(2.0);
    assert_eq!(once, twice, "Theme::with_text_scale must be idempotent");
    assert_eq!(
        once.apply_trait_text_scale(1.0),
        once,
        "explicit Theme::with_text_scale must be preserved when ambient trait scale is default 1.0"
    );
    let overridden = once.apply_trait_text_scale(1.5);
    assert!(
        (overridden.text_scale - 1.5).abs() < 1e-4
            && (overridden.typography.body.size - 22.5).abs() < 1e-3,
        "non-default trait scale must cleanly rescale from Typography::DEFAULT (never double-scale)"
    );
    let scoped_reset = once.apply_scoped_text_scale(1.0);
    assert!(
        (scoped_reset.text_scale - 1.0).abs() < 1e-4
            && (scoped_reset.typography.body.size - 15.0).abs() < 1e-3,
        "explicit <TraitScope::<TextScale>(1.0)> must cleanly reset back to 1.0x"
    );
    let ambient = Theme::DARK.apply_trait_text_scale(1.5);
    assert!((ambient.text_scale - 1.5).abs() < 1e-4);
    assert!((ambient.typography.body.size - 22.5).abs() < 1e-3);

    // Sanitization of NaN, ±Inf, <= 0, and extreme values.
    for invalid in [f32::NAN, f32::INFINITY, f32::NEG_INFINITY, 0.0, -3.0] {
        let t = Theme::LIGHT.with_text_scale(invalid);
        assert_eq!(t.text_scale, 1.0);
        assert_eq!(t.typography, Typography::DEFAULT);
    }
    assert_eq!(Theme::LIGHT.with_text_scale(0.1).text_scale, 0.5);
    assert_eq!(Theme::LIGHT.with_text_scale(10.0).text_scale, 3.5);
}

/// Enforces `[INV:dynamic-type-no-fixed-text-height]` across `packages/framework/ui/src/components/`.
#[test]
fn inv_dynamic_type_no_fixed_text_height() {
    let violations = dynamic_type_guard::check_dynamic_type_no_fixed_text_height(repo_index());
    assert_no_violations(
        "no fixed height_px on text-bearing nativeview-ui components ([INV:dynamic-type-no-fixed-text-height])",
        &violations,
    );
}

/// Enforces `[INV:slider-no-text-input]`: sliders own zero `TextInput` rows and AccessKit
/// `SetNumericValue` arrives as a `setnumericvalue` custom event.
#[test]
fn inv_slider_no_text_input() {
    let violations = core_controls_guard::check_slider_no_text_input(repo_index());
    assert_no_violations("sliders own zero TextInput rows ([INV:slider-no-text-input])", &violations);
}

/// Enforces `[INV:no-handrolled-ui-controls]`: `packages/framework/docs/src/` must compose
/// `nativeview-ui` controls instead of hand-rolling `AriaRole::{Switch,Checkbox,Slider,RadioGroup}`.
#[test]
fn inv_no_handrolled_ui_controls() {
    let violations = core_controls_guard::check_no_handrolled_ui_controls(repo_index());
    assert_no_violations(
        "docs must use nativeview-ui controls instead of hand-rolled AriaRole controls ([INV:no-handrolled-ui-controls])",
        &violations,
    );
}

/// Enforces `[INV:tooltip-focusable-describedby]`: focusable controls merge the tooltip id into
/// their own `aria-describedby` and report focus/blur.
#[test]
fn inv_tooltip_focusable_describedby() {
    let violations = core_controls_guard::check_tooltip_focusable_describedby(repo_index());
    assert_no_violations(
        "tooltip descriptions land on the focusable control ([INV:tooltip-focusable-describedby])",
        &violations,
    );
}

/// Enforces `[INV:controls-form-draft-safe]`: controls never write `FormController` fields
/// directly, only through `use_form_value` (prop is the source of truth; restored drafts are
/// applied once through `on_change`).
#[test]
fn inv_controls_form_draft_safe() {
    let violations = core_controls_guard::check_controls_form_draft_safe(repo_index());
    assert_no_violations(
        "named controls never clobber restored drafts ([INV:controls-form-draft-safe])",
        &violations,
    );
}

/// Enforces `[INV:ui-state-invariant-border-width]` and `[INV:ui-focus-ring-outline]` across
/// `packages/framework/ui/src/components/` (focus rings must use layout-neutral `.outline(…)`).
#[test]
fn inv_ui_state_invariant_border_width() {
    let violations = state_border_guard::check_ui_state_invariant_border_width(repo_index());
    assert_no_violations(
        "nativeview-ui border width identical in every state including focus ([INV:ui-state-invariant-border-width], [INV:ui-focus-ring-outline])",
        &violations,
    );
}

/// Enforces `[INV:gpu-context-loss-drop-order]` across `hosts/skia-shell` and `packages/backends/skia`.
#[test]
fn inv_gpu_context_loss_drop_order() {
    let violations = gpu_drop_order_guard::check_gpu_context_loss_drop_order(repo_index());
    assert_no_violations(
        "GPU teardown drop order and lazy DesktopSession ([INV:gpu-context-loss-drop-order])",
        &violations,
    );
}
