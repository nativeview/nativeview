//! TDD planted-fault suite for Studio Slice 5: `#[story]`, `StoryContext`, unified
//! `StoryFinding` / `BreakReport`, and pixel-exact `BreakRuler`.

use std::time::Instant;

use nativeview_abi::ColorRgba;
use nativeview_devtools::{
    BreakRuler, BreakRulerConfig, FindingKind, StoryContext, StoryPointer, WidthRange,
};
use nativeview_interop::traits::{ContainerSize, reactive::use_trait};
use nativeview_style::{SemanticColor, ThemeValues, TypedStyle};
use nativeview_tables::StylePatchExt;
use nativeview_tables::media::MediaQuery;
use nativeview_tables::tables::{AriaRole, Display, Overflow, ScrollAxes, TextOverflow, Visibility};
use nativeview_view::prelude::*;

#[story(
    name = "Clean Responsive Card",
    group = "Studio",
    widths = [320, 390, 768, 1280],
    contexts = [StoryContext::mobile(), StoryContext::dark()]
)]
fn clean_card_story() -> impl View {
    let theme = ThemeValues::light();
    let card_bg = theme.color(SemanticColor::Card);
    let fg = theme.color(SemanticColor::Foreground);
    let accent = theme.color(SemanticColor::Primary);
    let accent_fg = theme.color(SemanticColor::PrimaryForeground);

    view! {
        Node(
            test_id: "clean-card",
            style: TypedStyle::col()
                .width_pct(100.0)
                .padding(16.0)
                .gap(8.0)
                .bg(card_bg)
        ) {
            Node(style: TypedStyle::new().text_color(fg)) {
                Text("Short")
            }
            Node(
                test_id: "clean-cta",
                aria: AriaProps::new().role(AriaRole::Button).label("Continue"),
                on_press: |_| {},
                style: TypedStyle::row()
                    .width_px(120.0)
                    .height_px(48.0)
                    .bg(accent)
                    .text_color(accent_fg)
            ) {
                Text("Go")
            }
        }
    }
}

#[test]
fn clean_story_reports_zero_false_positives_across_full_sweep() {
    let ruler = BreakRuler::new(BreakRulerConfig::new(320, 420));
    let ctx = StoryContext::mobile();
    let report = ruler.sweep_story(&clean_card_story_story(), &ctx);

    assert_eq!(report.widths_tested, 101);
    assert!(
        report.is_clean(),
        "expected clean story to have zero findings, got:\n{}",
        report.assert_clean().unwrap_err()
    );
    assert!(report.assert_clean().is_ok());
    let json = report.to_json();
    assert!(json.contains("\"story_name\":\"Clean Responsive Card\""));
    assert!(json.contains("\"clean\":true"));
    assert!(json.contains("\"findings\":[]"));
}

#[test]
fn planted_narrow_band_fault_338_to_342_beats_binary_search() {
    let ruler = BreakRuler::new(BreakRulerConfig::new(320, 360).with_theme_bypass(false));
    let ctx = StoryContext::mobile();

    let report = ruler.sweep_view("Narrow Band Overlap", &ctx, || {
        Node::new()
            .style(TypedStyle::row().width_pct(100.0).height_px(60.0))
            .child(
                Node::new()
                    .test_id("sib-left")
                    .style(TypedStyle::new().width_px(160.0).height_px(48.0)),
            )
            .child(Node::new().test_id("sib-right").style(|| {
                let cw = use_trait::<ContainerSize>().width;
                let mut st = TypedStyle::new().width_px(140.0).height_px(48.0);
                if (338.0..=342.0).contains(&cw) {
                    st = st.margin_left(-20.0);
                }
                st
            }))
    });

    assert!(report.findings_at_width(330).is_empty());
    assert!(report.findings_at_width(350).is_empty());
    let overlaps = report.findings_of(FindingKind::SiblingOverlap);
    assert_eq!(overlaps.len(), 1, "got: {:?}", report.findings);
    assert_eq!(overlaps[0].widths, WidthRange::new(338, 342));
}

#[test]
fn disconnected_fault_bands_coalesce_into_two_distinct_ranges() {
    let ruler = BreakRuler::new(BreakRulerConfig::new(330, 355).with_theme_bypass(false));
    let ctx = StoryContext::mobile();

    let report = ruler.sweep_view("Disconnected Overlap Bands", &ctx, || {
        Node::new()
            .style(TypedStyle::row().width_pct(100.0).height_px(60.0))
            .child(Node::new().style(TypedStyle::new().width_px(160.0).height_px(48.0)))
            .child(Node::new().style(|| {
                let cw = use_trait::<ContainerSize>().width;
                let mut st = TypedStyle::new().width_px(140.0).height_px(48.0);
                if (338.0..=340.0).contains(&cw) || (345.0..=346.0).contains(&cw) {
                    st = st.margin_left(-20.0);
                }
                st
            }))
    });

    let overlaps = report.findings_of(FindingKind::SiblingOverlap);
    assert_eq!(overlaps.len(), 2, "expected 2 disjoint ranges, got: {:?}", overlaps);
    assert_eq!(overlaps[0].widths, WidthRange::new(338, 340));
    assert_eq!(overlaps[1].widths, WidthRange::new(345, 346));
}

#[test]
fn planted_line_wrap_jump_detected_at_exact_pixel() {
    let ruler = BreakRuler::new(BreakRulerConfig::new(120, 420).with_theme_bypass(false));
    let ctx = StoryContext::desktop();

    let report = ruler.sweep_view("Long Label Wrap", &ctx, || {
        Node::new()
            .style(TypedStyle::col().width_pct(100.0))
            .child(
                Node::new()
                    .test_id("headline")
                    .style(TypedStyle::new().width_pct(100.0))
                    .child(Text(
                        "Meridian — Brand Guidelines for Enterprise Design Partners",
                    )),
            )
    });

    let wraps = report.findings_of(FindingKind::LineWrapJump);
    assert!(!wraps.is_empty(), "got: {:?}", report.findings);
    let wrap = wraps[0];
    assert_eq!(wrap.widths.start_px, 120);
    assert!(wrap.widths.end_px < 420 && wrap.widths.end_px > 120);
    assert!(report.findings_at_width(420).is_empty());
}

#[test]
fn planted_content_clipping_and_self_overflow_clip_detected_at_exact_pixel() {
    // 1. Ancestor clipping: 360px fixed box inside 100%-width `overflow: hidden` clips for 340..=359.
    let ruler = BreakRuler::new(BreakRulerConfig::new(340, 380).with_theme_bypass(false));
    let ctx = StoryContext::desktop();

    let report = ruler.sweep_view("Clipped Banner", &ctx, || {
        Node::new()
            .test_id("clip-shell")
            .style(
                TypedStyle::col()
                    .width_pct(100.0)
                    .height_px(80.0)
                    .overflow(Overflow::Hidden),
            )
            .child(
                Node::new()
                    .test_id("fixed-banner")
                    .style(TypedStyle::new().width_px(360.0).height_px(40.0)),
            )
    });

    let clips = report.findings_of(FindingKind::ContentClipping);
    let banner_clip = clips
        .iter()
        .find(|f| f.test_id.as_deref() == Some("fixed-banner"))
        .expect("fixed-banner clip finding");
    assert_eq!(banner_clip.widths, WidthRange::new(340, 359));
    // Self-clipping OVERFLOW_CLIP must also fire on `clip-shell` via captured Taffy box edges!
    let shell_clip = clips
        .iter()
        .find(|f| f.test_id.as_deref() == Some("clip-shell"))
        .expect("clip-shell self-clipping OVERFLOW_CLIP finding");
    assert_eq!(shell_clip.widths, WidthRange::new(340, 359));
}

#[test]
fn intentional_ellipsis_and_horizontal_scroll_are_not_flagged_as_clipping() {
    let ruler = BreakRuler::new(BreakRulerConfig::new(200, 240).with_theme_bypass(false));
    let ctx = StoryContext::mobile();

    let report = ruler.sweep_view("Ellipsis And Scroll", &ctx, || {
        Node::new()
            .style(TypedStyle::col().width_pct(100.0).gap(8.0))
            // Intentional single-line ellipsis truncation inside overflow: hidden
            .child(
                Node::new()
                    .test_id("truncated-title")
                    .style(
                        TypedStyle::new()
                            .width_px(120.0)
                            .overflow(Overflow::Hidden)
                            .max_lines(1)
                            .text_overflow(TextOverflow::Ellipsis),
                    )
                    .child(Text("Very long intentionally truncated title with ellipsis")),
            )
            // Horizontal scroll container inside an outer overflow: hidden clip shell
            .child(
                Node::new()
                    .test_id("outer-clip")
                    .style(
                        TypedStyle::col()
                            .width_pct(100.0)
                            .height_px(60.0)
                            .overflow(Overflow::Hidden),
                    )
                    .child(
                        Node::new()
                            .test_id("h-scroller")
                            .with(ScrollProps::new().axes(ScrollAxes::Horizontal))
                            .style(TypedStyle::row().width_pct(100.0).height_px(48.0))
                            .child(
                                Node::new()
                                    .test_id("wide-strip")
                                    .style(TypedStyle::new().width_px(600.0).height_px(40.0)),
                            ),
                    ),
            )
    });

    let clips = report.findings_of(FindingKind::ContentClipping);
    assert!(
        !clips
            .iter()
            .any(|f| f.test_id.as_deref() == Some("wide-strip")),
        "child inside horizontal scroll container must not be flagged as clipped: {clips:?}"
    );
    assert!(
        !clips
            .iter()
            .any(|f| f.test_id.as_deref() == Some("truncated-title")),
        "intentional ellipsis truncation must not be flagged as clipping: {clips:?}"
    );
}

#[test]
fn hidden_ancestor_subtrees_produce_zero_false_positives() {
    let ruler = BreakRuler::new(BreakRulerConfig::new(340, 360));
    let ctx = StoryContext::desktop();

    let report = ruler.sweep_view("Hidden Subtree", &ctx, || {
        Node::new()
            .style(TypedStyle::col().width_pct(100.0))
            // Hidden by `display: none`: unlabeled tiny button & low-contrast text must be skipped.
            .child(
                Node::new()
                    .style(TypedStyle::col().display(Display::None))
                    .child(
                        Node::new()
                            .test_id("hidden-bad-btn")
                            .aria(AriaProps::new().role(AriaRole::Button))
                            .on_press(|_| {})
                            .style(
                                TypedStyle::new()
                                    .width_px(12.0)
                                    .height_px(12.0)
                                    .bg(ColorRgba::rgb(255, 255, 255))
                                    .text_color(ColorRgba::rgb(204, 204, 204)),
                            ),
                    ),
            )
            // Hidden by `visibility: hidden` on parent with NO visible override on child.
            .child(
                Node::new()
                    .style(TypedStyle::col().visibility(Visibility::Hidden))
                    .child(
                        Node::new()
                            .test_id("vis-hidden-btn")
                            .aria(AriaProps::new().role(AriaRole::Button))
                            .style(TypedStyle::new().width_px(12.0).height_px(12.0)),
                    ),
            )
    });

    assert!(
        report.is_clean(),
        "hidden subtrees must not emit findings: {:?}",
        report.findings
    );
}

#[test]
fn responsive_rules_control_visibility_for_break_ruler_and_a11y_audits() {
    let ruler = BreakRuler::new(
        BreakRulerConfig::new(360, 640)
            .with_step(280)
            .with_theme_bypass(false),
    );
    let ctx = StoryContext::desktop();

    let report = ruler.sweep_view("Responsive Rules Audit", &ctx, || {
        Node::new()
            .style(TypedStyle::col().width_pct(100.0).gap(8.0))
            // Base `display: none` revealed to `flex` at >= 600px: unnamed + small target.
            .child(
                Node::new()
                    .test_id("revealed-by-media")
                    .aria(AriaProps::new().role(AriaRole::Button))
                    .on_press(|_| {})
                    .style(
                        TypedStyle::new()
                            .display(Display::None)
                            .width_px(16.0)
                            .height_px(16.0)
                            .at_with(MediaQuery::min_width(600), |p| p.display(Display::Flex)),
                    ),
            )
            // Base visible small button faded to `opacity: 0` at >= 600px.
            .child(
                Node::new()
                    .test_id("faded-by-media")
                    .aria(AriaProps::new().role(AriaRole::Button).label("Faded"))
                    .on_press(|_| {})
                    .style(
                        TypedStyle::new()
                            .width_px(16.0)
                            .height_px(16.0)
                            .at_with(MediaQuery::min_width(600), |p| p.opacity(0.0)),
                    ),
            )
            // Base visible small button hidden via `visibility: hidden` at >= 600px.
            .child(
                Node::new()
                    .test_id("vis-hidden-by-media")
                    .aria(AriaProps::new().role(AriaRole::Button).label("Hidden"))
                    .on_press(|_| {})
                    .style(
                        TypedStyle::new()
                            .width_px(16.0)
                            .height_px(16.0)
                            .at_with(
                                MediaQuery::min_width(600),
                                |p| p.visibility(Visibility::Hidden),
                            ),
                    ),
            )
    });

    let at_360 = report.findings_at_width(360);
    let at_640 = report.findings_at_width(640);

    assert!(
        !at_360
            .iter()
            .any(|f| f.test_id.as_deref() == Some("revealed-by-media")),
        "hidden at 360px must not emit findings: {at_360:?}"
    );
    assert!(
        at_640.iter().any(|f| {
            f.test_id.as_deref() == Some("revealed-by-media")
                && f.kind == FindingKind::MissingA11yName
        }),
        "revealed unnamed button at 640px must emit MissingA11yName: {at_640:?}"
    );
    assert!(
        at_640.iter().any(|f| {
            f.test_id.as_deref() == Some("revealed-by-media")
                && f.kind == FindingKind::TouchTargetTooSmall
        }),
        "revealed 16x16 button at 640px must emit TouchTargetTooSmall: {at_640:?}"
    );
    assert!(
        at_360.iter().any(|f| {
            f.test_id.as_deref() == Some("faded-by-media")
                && f.kind == FindingKind::TouchTargetTooSmall
        }),
        "visible 16x16 button at 360px must emit TouchTargetTooSmall: {at_360:?}"
    );
    assert!(
        !at_640
            .iter()
            .any(|f| f.test_id.as_deref() == Some("faded-by-media")),
        "opacity-0 button at 640px must not emit findings: {at_640:?}"
    );
    assert!(
        !at_640
            .iter()
            .any(|f| f.test_id.as_deref() == Some("vis-hidden-by-media")),
        "visibility-hidden button at 640px must not emit findings: {at_640:?}"
    );
}

#[test]
fn planted_touch_target_shrinkage_caught_at_exact_44px_threshold() {
    // 1:1 viewport width avoids percentage rounding: strict `< 44.0` triggers for `36..=43`, clean at `44..=50`.
    let ruler = BreakRuler::new(BreakRulerConfig::new(36, 50).with_theme_bypass(false));
    let touch_ctx = StoryContext::mobile().with_pointer(StoryPointer::Touch);

    let report = ruler.sweep_view("Shrinking Touch CTA", &touch_ctx, || {
        Node::new()
            .style(TypedStyle::row().width_pct(100.0).height_px(80.0))
            .child(
                Node::new()
                    .test_id("tiny-cta")
                    .aria(AriaProps::new().role(AriaRole::Button).label("Save"))
                    .on_press(|_| {})
                    .style(TypedStyle::new().width_pct(100.0).height_px(48.0)),
            )
    });

    let small = report.findings_of(FindingKind::TouchTargetTooSmall);
    assert_eq!(small.len(), 1, "got: {:?}", report.findings);
    assert_eq!(small[0].test_id.as_deref(), Some("tiny-cta"));
    assert_eq!(small[0].widths, WidthRange::new(36, 43));
    assert!(report.findings_at_width(44).is_empty());
}

#[test]
fn planted_a11y_missing_name_low_contrast_and_theme_bypass_including_black_in_dark_mode() {
    let ruler = BreakRuler::new(BreakRulerConfig::new(360, 365));
    let ctx = StoryContext::dark();

    let report = ruler.sweep_view("Unified \"Dark\"\nFaults", &ctx, || {
        Node::new()
            .style(TypedStyle::col().width_pct(100.0).gap(8.0))
            .child(
                Node::new()
                    .test_id("unlabeled-btn")
                    .aria(AriaProps::new().role(AriaRole::Button))
                    .on_press(|_| {})
                    .style(TypedStyle::new().width_px(48.0).height_px(48.0)),
            )
            // Hardcoded `#000000` text on dark background -> LowContrast + ThemeBypass (explicit color!)
            .child(
                Node::new()
                    .test_id("hardcoded-black-in-dark")
                    .style(
                        TypedStyle::new()
                            .width_px(200.0)
                            .height_px(40.0)
                            .bg(ColorRgba::rgb(12, 12, 14))
                            .text_color(ColorRgba::rgb(0, 0, 0)),
                    )
                    .child(Text("Invisible black on dark")),
            )
    });

    assert!(!report.findings_of(FindingKind::MissingA11yName).is_empty());
    assert!(!report.findings_of(FindingKind::LowContrast).is_empty());
    assert!(!report.findings_of(FindingKind::ThemeBypass).is_empty());
    assert!(report.assert_clean().is_err());

    let json = report.to_json();
    assert!(json.contains("\\\"Dark\\\"\\nFaults"));
    assert!(json.contains("\"code\":\"MISSING_A11Y_NAME\""));
    assert!(json.contains("\"code\":\"LOW_CONTRAST\""));
    assert!(json.contains("\"code\":\"THEME_BYPASS\""));
}

#[test]
fn high_contrast_rtl_large_text_and_degenerate_config_bounds_work_cleanly() {
    // Reversed bounds + step_px == 0 + non-finite epsilons sanitize cleanly without panicking.
    let mut cfg = BreakRulerConfig::new(400, 380).with_step(0);
    cfg.wrap_epsilon_px = f32::NAN;
    cfg.overlap_epsilon_px = -1.0;
    let ruler = BreakRuler::new(cfg);

    for ctx in [
        StoryContext::high_contrast().with_size(f32::NAN, -10.0),
        StoryContext::rtl(),
        StoryContext::large_text(),
    ] {
        let report = ruler.sweep_view("Context Smoke", &ctx, || {
            Node::new()
                .style(TypedStyle::col().width_pct(100.0))
                .child(Text("OK"))
        });
        assert_eq!(report.min_width, 380);
        assert_eq!(report.max_width, 400);
        assert_eq!(report.step_px, 1);
        assert_eq!(report.widths_tested, 21);
        let json = report.to_json();
        assert!(!json.contains("NaN") && !json.contains("inf"));
    }
}

#[test]
fn high_contrast_theme_bypass_rejects_standard_contrast_light_token() {
    let ruler = BreakRuler::new(BreakRulerConfig::new(360, 362));
    let ctx = StoryContext::high_contrast();
    let std_only_color = nativeview_ui::Theme::LIGHT.text.tertiary;
    assert_ne!(
        std_only_color,
        nativeview_ui::Theme::HIGH_CONTRAST_LIGHT.text.tertiary
    );

    let report = ruler.sweep_view("High Contrast Bypass", &ctx, move || {
        Node::new()
            .style(TypedStyle::col().width_pct(100.0).gap(8.0))
            .child(
                Node::new()
                    .test_id("std-light-color")
                    .style(
                        TypedStyle::new()
                            .width_px(200.0)
                            .height_px(32.0)
                            .text_color(std_only_color),
                    )
                    .child(Text("Standard contrast gray")),
            )
            .child(
                Node::new()
                    .test_id("hc-light-color")
                    .style(
                        TypedStyle::new()
                            .width_px(200.0)
                            .height_px(32.0)
                            .text_color(nativeview_ui::Theme::HIGH_CONTRAST_LIGHT.text.primary),
                    )
                    .child(Text("High contrast ink")),
            )
    });

    let bypasses = report.findings_of(FindingKind::ThemeBypass);
    assert!(
        bypasses
            .iter()
            .any(|f| f.test_id.as_deref() == Some("std-light-color")),
        "standard-contrast token must be caught in high-contrast mode: {bypasses:?}"
    );
    assert!(
        !bypasses
            .iter()
            .any(|f| f.test_id.as_deref() == Some("hc-light-color")),
        "active high-contrast token must not be flagged: {bypasses:?}"
    );
}

#[test]
fn sweep_200_widths_meets_fast_iteration_budget() {
    let ruler = BreakRuler::new(BreakRulerConfig::new(300, 499));
    let ctx = StoryContext::mobile();
    let start = Instant::now();
    let report = ruler.sweep_story(&clean_card_story_story(), &ctx);
    let elapsed = start.elapsed();

    assert_eq!(report.widths_tested, 200);
    assert!(report.is_clean());
    assert!(
        elapsed.as_secs() < 5,
        "200-width sweep took too long: {elapsed:?}"
    );
}
