//! Comprehensive unit, Unicode UAX #29, RTL, reduced-motion, IME, NaN/bounds safety, and
//! `CountingAlloc` zero-allocation tests for `nativeview_primitives::craft`.

use nativeview_abi::{ColorRgba, EventFlags, NV_POINTER_TYPE_MOUSE, NV_POINTER_TYPE_TOUCH};
use nativeview_interop::traits::PointerKind;
use nativeview_primitives::craft::{
    apply_smart_transforms, civil_from_days, compute_badge_anchor, compute_logo_optical_size,
    compute_progressive_blur_bands, compute_text_box_trim, contrast_safe_swatch_border,
    contrast_safe_swatch_border_with_tokens, derive_name_placeholder, detect_pasted_url,
    detect_smart_transform, format_middle_truncated, grapheme_count, icon_button_padding_asymmetry,
    icon_optical_offset, is_composing_flags, is_composing_key, is_inside_fenced_code_block,
    is_inside_inline_code, middle_truncate_parts, middle_truncate_to_width, next_grapheme_end,
    normalize_cut, normalize_paste, parse_hex_color, parse_natural_date,
    parse_natural_date_with_week_start, progressive_blur_velocity_scale, resolve_composer_enter,
    scan_hex_color_tokens, should_allow_pull, split_hex_color_segments, text_box_trim_style,
    write_error_announcement, write_middle_truncated_into, BadgeCorner, BadgePlacementConfig,
    BlurEdgeSide, BlurSwapConfig, BlurSwapSample, BlurSwapState, ButtonToInputConfig,
    ButtonToInputState, CivilDate, CivilWeekday, CollapseCardPhase, CollapseCardState,
    ComposerEnterAction, ComposerEnterMode, ControlCursorRole, CursorPolicy, DateLocale,
    ErrorLivePoliteness, FontCapMetrics, GraphemeIter, HexTextSegment, IconShapeKind,
    LogoDimensions, LogoOpticalConfig, MiddleTruncateConfig, MorphPhase, NaturalDateKind,
    PasteIntentController, PasteIntentKind, PasteInterceptOutcome, PlaceholderFieldKind,
    ProgressiveBlurConfig, PullDecision, PullPhase, PullToRefreshConfig, PullToRefreshState,
    RefreshUndoStore, ScrollLandmarkAction, ScrollLandmarkConfig, ScrollLandmarkMode,
    ScrollLandmarkState, SmartTransformConfig, StructuredError, SubmitAttempt, SubmitFlightGuard,
    TextBoxTrimMode, LRI,
};
use nativeview_tables::interaction::CursorKind;
use nativeview_tables::tables::{AriaLive, AriaRole};
use nativeview_test_support::measure_allocs;

nativeview_test_support::install_counting_allocator!();

#[test]
fn middle_truncate_handles_uax29_graphemes_mid_utf8_sub_ellipsis_width_and_rtl() {
    // Mid-codepoint byte index clamps safely without panicking.
    assert_eq!(next_grapheme_end("é", 1), "é".len());
    assert_eq!(next_grapheme_end("你好", 2), "你".len());

    // Real UAX #29 clusters via `unicode-segmentation`:
    // - Thai ก้ (U+0E01 + U+0E49) stays 1 cluster!
    // - `a\u{200D}b` yields 2 clusters (Unicode GB9 attaches ZWJ to `a`, breaks before `b`)!
    // - Hangul Jamo L+V+T, ZWJ family, regional flags, combining accents.
    assert_eq!(grapheme_count("ก\u{0E49}"), 1);
    let zwj_clusters: Vec<&str> = GraphemeIter::new("a\u{200D}b").map(|(_, g)| g).collect();
    assert_eq!(zwj_clusters, vec!["a\u{200D}", "b"]);
    assert_eq!(grapheme_count("a\u{200D}b"), 2);
    assert_eq!(grapheme_count("\u{1100}\u{1161}\u{11A8}"), 1);
    assert_eq!(grapheme_count("👨‍👩‍👧‍👦"), 1);
    assert_eq!(grapheme_count("🇩🇪"), 1);
    assert_eq!(grapheme_count("e\u{0301}"), 1);

    let path = "/Users/ada/workspace/native-view-engine/packages/framework/ui/src/lib.rs";
    let cfg = MiddleTruncateConfig::new(26, 8);
    let out = format_middle_truncated(path, cfg);
    assert!(out.starts_with("/Users/"));
    assert!(out.contains('…'));
    assert!(out.ends_with("lib.rs"));
    assert!(grapheme_count(&out) <= 26);

    // Width-measured truncation respects proportional advance budget and preserves tail.
    let w_parts = middle_truncate_to_width(path, 120.0, cfg, |s| (grapheme_count(s) as f32) * 8.0);
    assert!(w_parts.truncated);
    assert!(w_parts.tail.ends_with("lib.rs"));
    assert!(((grapheme_count(w_parts.head) + 1 + grapheme_count(w_parts.tail)) as f32) * 8.0 <= 120.0);

    // Sub-ellipsis width returns empty ellipsis so rendered output never overflows available width.
    let tiny = middle_truncate_to_width("abcdef", 4.0, cfg, |s| (grapheme_count(s) as f32) * 10.0);
    assert!(tiny.truncated);
    assert_eq!(tiny.head, "");
    assert_eq!(tiny.ellipsis, "");
    assert_eq!(tiny.tail, "");

    // Non-truncating width returns full slice untouched.
    let fit = middle_truncate_to_width("main.rs", 200.0, cfg, |s| (s.len() as f32) * 8.0);
    assert!(!fit.truncated);
    assert_eq!(fit.head, "main.rs");

    // RTL directional isolation wraps truncated output cleanly.
    let rtl_out = format_middle_truncated(
        "0123456789abcdef0123456789abcdef",
        MiddleTruncateConfig::new(14, 6).with_rtl(true),
    );
    assert!(rtl_out.starts_with(LRI));
    assert!(rtl_out.contains("abcdef"));

    // Degenerate budgets never panic.
    assert_eq!(format_middle_truncated("abcdef", MiddleTruncateConfig::new(0, 4)), "");
    assert_eq!(format_middle_truncated("abcdef", MiddleTruncateConfig::new(1, 4)), "…");
}

#[test]
fn structured_error_announcement_and_live_politeness() {
    let polite = StructuredError::new("Password is too short")
        .with_why("Passwords must be at least 12 characters")
        .with_next_action("Add 4 more characters to continue.");
    assert!(polite.is_complete());
    assert_eq!(polite.politeness.aria_live(), AriaLive::Polite);
    assert_eq!(polite.politeness.aria_role(), AriaRole::Status);
    assert_eq!(
        polite.announcement(),
        "Password is too short. Passwords must be at least 12 characters. Add 4 more characters to continue."
    );

    let assertive = StructuredError::new("Payment declined!").assertive();
    assert!(!assertive.is_complete());
    assert_eq!(assertive.politeness.aria_live(), AriaLive::Assertive);
    assert_eq!(assertive.politeness.aria_role(), AriaRole::Alert);
    assert_eq!(assertive.announcement(), "Payment declined!");
}

#[test]
fn hex_color_parser_scanner_and_theme_token_contrast_border() {
    assert_eq!(parse_hex_color("#0f8").unwrap().rgba, ColorRgba::rgb(0x00, 0xff, 0x88));
    assert_eq!(parse_hex_color("#0f8a").unwrap().rgba.a, 0xaa);
    assert_eq!(parse_hex_color("  #3B82F6 ").unwrap().rgba, ColorRgba::rgb(0x3b, 0x82, 0xf6));
    assert_eq!(parse_hex_color("#3B82F680").unwrap().rgba.a, 0x80);

    for bad in ["#12", "#12345", "#1234567", "#gggggg", "3B82F6"] {
        assert!(parse_hex_color(bad).is_none());
    }

    let line = "Accent #3B82F6, alpha (#ffffff80), ignore foo#123456 and #1234567890, end #000.";
    let tokens: Vec<_> = scan_hex_color_tokens(line).collect();
    assert_eq!(tokens.len(), 3);
    assert_eq!(&line[tokens[0].start..tokens[0].end], "#3B82F6");
    assert_eq!(&line[tokens[1].start..tokens[1].end], "#ffffff80");
    assert_eq!(&line[tokens[2].start..tokens[2].end], "#000");

    let segs: Vec<_> = split_hex_color_segments("bg #fff!").collect();
    assert!(matches!(segs.as_slice(), [
        HexTextSegment::Text("bg "),
        HexTextSegment::Color { raw: "#fff", .. },
        HexTextSegment::Text("!"),
    ]));

    let strong = ColorRgba::rgb(120, 120, 130);
    let subtle = ColorRgba::rgb(220, 220, 225);
    assert_eq!(
        contrast_safe_swatch_border_with_tokens(ColorRgba::WHITE, ColorRgba::WHITE, strong, subtle),
        strong
    );
    assert_eq!(
        contrast_safe_swatch_border_with_tokens(ColorRgba::rgb(59, 130, 246), ColorRgba::WHITE, strong, subtle),
        subtle
    );
    assert!(
        contrast_safe_swatch_border(ColorRgba::WHITE, ColorRgba::WHITE).a
            > contrast_safe_swatch_border(ColorRgba::rgb(59, 130, 246), ColorRgba::WHITE).a
    );
}

#[test]
fn badge_placement_optical_icon_and_logo_row_nan_and_inverted_bounds() {
    let cart = compute_badge_anchor(24.0, 24.0, BadgePlacementConfig::CART, false);
    assert_eq!((cart.top, cart.right, cart.translate_x_pct, cart.translate_y_pct), (Some(0.0), Some(0.0), 50.0, -50.0));
    let cart_rtl = compute_badge_anchor(24.0, 24.0, BadgePlacementConfig::CART, true);
    assert_eq!((cart_rtl.left, cart_rtl.right, cart_rtl.translate_x_pct), (Some(0.0), None, -50.0));

    let avatar = compute_badge_anchor(40.0, 40.0, BadgePlacementConfig::AVATAR, false);
    assert!(avatar.bottom.unwrap() > 5.0 && avatar.bottom.unwrap() < 7.0);
    assert_eq!(BadgeCorner::TopLeft.resolve_for_rtl(true), BadgeCorner::TopRight);

    let play_ltr = icon_optical_offset(IconShapeKind::PlayRight, 24.0, false);
    let play_rtl = icon_optical_offset(IconShapeKind::PlayRight, 24.0, true);
    assert!((play_ltr.x - 2.0).abs() < 1e-4 && (play_rtl.x + 2.0).abs() < 1e-4);

    let (ps, pe) = icon_button_padding_asymmetry(16.0, true, false);
    assert!(ps < pe);

    let inverted = LogoOpticalConfig {
        base_height_px: f32::NAN,
        area_exponent: f32::NAN,
        min_height_px: 50.0,
        max_height_px: 20.0,
    };
    let safe = compute_logo_optical_size(LogoDimensions::new(200.0, 50.0), inverted);
    assert!(safe.height_px.is_finite() && (20.0..=50.0).contains(&safe.height_px));

    let cfg = LogoOpticalConfig::default();
    let square = compute_logo_optical_size(LogoDimensions::new(100.0, 100.0), cfg);
    let wide = compute_logo_optical_size(LogoDimensions::new(400.0, 100.0), cfg);
    assert!(wide.height_px < square.height_px && wide.height_px >= cfg.min_height_px);
}

#[test]
fn scroll_landmark_jump_restore_and_interrupted_jump_recovery() {
    let mut lm = ScrollLandmarkState::new(ScrollLandmarkConfig::default());
    assert_eq!(lm.mode(), ScrollLandmarkMode::Hidden);

    lm.on_scroll(840.0);
    assert_eq!(lm.mode(), ScrollLandmarkMode::JumpToTop);
    assert_eq!(lm.activate(), ScrollLandmarkAction::ScrollTo(0.0));
    lm.on_scroll(0.0);
    assert_eq!(lm.mode(), ScrollLandmarkMode::RestorePrevious { offset_px: 840.0 });
    assert_eq!(lm.activate(), ScrollLandmarkAction::ScrollTo(840.0));
    assert_eq!(lm.saved_offset_px(), None);

    assert_eq!(lm.activate(), ScrollLandmarkAction::ScrollTo(0.0));
    lm.on_scroll(500.0);
    lm.on_scroll(620.0);
    assert_eq!(lm.saved_offset_px(), None);
    assert_eq!(lm.mode(), ScrollLandmarkMode::JumpToTop);

    assert_eq!(lm.activate(), ScrollLandmarkAction::ScrollTo(0.0));
    lm.cancel_pending_jump();
    assert_eq!(lm.saved_offset_px(), None);
}

#[test]
fn collapse_card_preserves_state_without_destroying() {
    let mut card = CollapseCardState::new(true).with_unread_count(3);
    assert!(card.collapse());
    assert!(!card.collapse());
    assert_eq!(card.phase(), CollapseCardPhase::Collapsed);
    assert_eq!(card.unread_count(), 3);
    assert!(card.toggle());
    assert_eq!(card.toggle_count(), 2);
}

#[test]
fn pull_to_refresh_retains_undo_across_aborted_or_failed_pulls_and_signals_threshold() {
    assert!(!should_allow_pull(PointerKind::Fine, None, false));
    assert!(!should_allow_pull(PointerKind::Fine, Some(NV_POINTER_TYPE_MOUSE), false));
    assert!(should_allow_pull(PointerKind::Coarse, None, false));
    assert!(should_allow_pull(PointerKind::Fine, Some(NV_POINTER_TYPE_TOUCH), false));

    let mut store: RefreshUndoStore<&str> = RefreshUndoStore::new(PullToRefreshConfig::default());
    assert!(!store.on_pull_start(true, PointerKind::Fine, None));
    assert!(!store.on_pull_start(false, PointerKind::Coarse, None));
    assert!(store.on_pull_start(true, PointerKind::Coarse, None));

    // Crossing threshold sets `crossed_threshold = true`; reversing below sets `crossed_threshold = true` again.
    let armed = store.on_pull_delta(200.0);
    assert!(matches!(
        armed,
        PullDecision::Updated { armed: true, crossed_threshold: true, .. }
    ));
    let still_armed = store.on_pull_delta(210.0);
    assert!(matches!(
        still_armed,
        PullDecision::Updated { armed: true, crossed_threshold: false, .. }
    ));
    let disarmed = store.on_pull_delta(30.0);
    assert!(matches!(
        disarmed,
        PullDecision::Updated { armed: false, crossed_threshold: true, .. }
    ));

    let _ = store.on_pull_delta(220.0);
    let PullDecision::TriggerRefresh(rid1) = store.on_pull_end() else {
        panic!("expected TriggerRefresh");
    };
    assert!(store.capture_snapshot(rid1, vec!["old-1", "old-2"], 412.5, 1_000));
    assert!(store.finish_refresh(rid1, 1_200));
    assert!(!store.finish_refresh(rid1, 1_300)); // duplicate finish rejected

    // Aborted pull while Undo is available MUST preserve the committed Undo snapshot, and
    // duplicate `on_pull_start` during `Pulling` must be rejected without wiping `had_undo`!
    assert!(store.on_pull_start(true, PointerKind::Coarse, None));
    assert!(!store.on_pull_start(true, PointerKind::Coarse, None));
    let _ = store.on_pull_delta(20.0);
    assert_eq!(store.on_pull_end(), PullDecision::Cancelled);
    assert_eq!(store.state().phase(), PullPhase::UndoAvailable);

    // Failed replacement refresh MUST also preserve the prior committed Undo snapshot!
    assert!(store.on_pull_start(true, PointerKind::Coarse, None));
    let _ = store.on_pull_delta(220.0);
    let PullDecision::TriggerRefresh(rid2) = store.on_pull_end() else {
        panic!("expected second TriggerRefresh");
    };
    assert!(!store.capture_snapshot(rid1, vec!["stale"], 10.0, 2_000)); // stale ID rejected
    assert!(store.capture_snapshot(rid2, vec!["mid"], 99.0, 2_000));
    assert!(store.fail_refresh(rid2));
    assert_eq!(store.state().phase(), PullPhase::UndoAvailable);

    // Expiry during an in-flight replacement refresh clears committed Undo so failure -> Idle!
    let mut exp_store: RefreshUndoStore<&str> = RefreshUndoStore::new(PullToRefreshConfig {
        undo_window_ms: 500,
        ..Default::default()
    });
    assert!(exp_store.on_pull_start(true, PointerKind::Coarse, None));
    let _ = exp_store.on_pull_delta(220.0);
    let PullDecision::TriggerRefresh(e1) = exp_store.on_pull_end() else { panic!() };
    assert!(exp_store.capture_snapshot(e1, vec!["old"], 10.0, 100));
    assert!(exp_store.finish_refresh(e1, 100));
    assert!(exp_store.on_pull_start(true, PointerKind::Coarse, None));
    let _ = exp_store.on_pull_delta(220.0);
    let PullDecision::TriggerRefresh(e2) = exp_store.on_pull_end() else { panic!() };
    assert!(exp_store.tick(700)); // expires committed Undo while replacement refresh runs
    assert!(exp_store.fail_refresh(e2));
    assert_eq!(exp_store.state().phase(), PullPhase::Idle);
    assert!(exp_store.undo().is_none());

    let restored = store.undo().expect("prior committed undo snapshot preserved");
    assert_eq!(restored.items, vec!["old-1", "old-2"]);
    assert!((restored.scroll_offset_px - 412.5).abs() < 1e-4);
}

#[test]
fn paste_with_intent_handles_utf8_cjk_untrimmed_undo_and_ime_guard() {
    assert!(detect_pasted_url("你好世界").is_none());
    assert!(detect_pasted_url("日本語テキストテスト").is_none());
    assert!(detect_pasted_url("javascript:alert(1)").is_none());
    assert!(detect_pasted_url("https://user:pass@example.com").is_none());

    let mut ctrl = PasteIntentController::new();
    let raw_with_ws = "  https://nativeview.org/docs  ";
    let PasteInterceptOutcome::ConvertedToCard { entry_id } = ctrl.intercept_paste(raw_with_ws) else {
        panic!("expected ConvertedToCard");
    };
    assert_eq!(ctrl.get(entry_id).unwrap().kind, PasteIntentKind::RichUrlCard);
    assert!(ctrl.handle_undo_key("z", EventFlags::MOD_META | EventFlags::COMPOSING, true).is_none());
    assert_eq!(
        ctrl.handle_undo_key("z", EventFlags::MOD_META, true).unwrap(),
        PasteInterceptOutcome::RevertedToRaw {
            entry_id,
            raw_text: raw_with_ws.to_owned(),
        }
    );
}

#[test]
fn natural_date_parser_locales_week_start_and_extreme_bounds_safety() {
    // Public CivilDate inputs with month == 0 or extreme day offsets never panic or overflow!
    let bad = CivilDate { year: 2026, month: 0, day: 0 };
    assert!(bad.add_months_clamped(1).month >= 1);
    assert!(bad.add_days(i64::MAX).year <= 999_999);
    assert!(bad.add_days(i64::MIN).year >= -999_999);
    let _ = civil_from_days(i64::MAX);
    let _ = civil_from_days(i64::MIN);

    let wed = CivilDate::new(2026, 12, 30).unwrap();
    let d = |y, m, day| CivilDate::new(y, m, day).unwrap();

    assert_eq!(
        parse_natural_date_with_week_start("start of week", wed, DateLocale::En, CivilWeekday::Sun)
            .unwrap()
            .date,
        d(2026, 12, 27)
    );
    assert_eq!(
        parse_natural_date_with_week_start("end of week", wed, DateLocale::En, CivilWeekday::Sun)
            .unwrap()
            .date,
        d(2027, 1, 2)
    );
    assert_eq!(
        parse_natural_date_with_week_start("start of week", wed, DateLocale::De, CivilWeekday::Mon)
            .unwrap()
            .date,
        d(2026, 12, 28)
    );
    assert_eq!(
        parse_natural_date_with_week_start("end of week", wed, DateLocale::De, CivilWeekday::Mon)
            .unwrap()
            .date,
        d(2027, 1, 3)
    );

    let sun = d(2026, 12, 27);
    assert_eq!(parse_natural_date("next Sunday", sun, DateLocale::En).unwrap().date, d(2027, 1, 3));
    assert_eq!(parse_natural_date("übermorgen", sun, DateLocale::De).unwrap().date, d(2026, 12, 29));
    assert_eq!(parse_natural_date("nächsten Freitag", sun, DateLocale::De).unwrap().date, d(2027, 1, 1));
    assert_eq!(parse_natural_date("29.02.2024", sun, DateLocale::De).unwrap().kind, NaturalDateKind::ExplicitDate);
    assert_eq!(parse_natural_date("next month", d(2024, 1, 31), DateLocale::En).unwrap().date, d(2024, 2, 29));
    assert_eq!(parse_natural_date("next month", d(2025, 1, 31), DateLocale::En).unwrap().date, d(2025, 2, 28));
}

#[test]
fn smart_text_transforms_double_backticks_repeat_guard_empty_cut_and_placeholders() {
    let cfg = SmartTransformConfig::default();
    // Double-backtick inline code spans containing single backticks must NOT be corrupted!
    let dbl = "Keep ``a `->` b`` intact, transform -> here";
    assert!(is_inside_inline_code(dbl, 11));
    assert!(!is_inside_inline_code(dbl, dbl.len()));
    let dbl_out = apply_smart_transforms(dbl, cfg);
    assert_eq!(dbl_out, "Keep ``a `->` b`` intact, transform → here");

    let code = "Use `a -> b` or:\n```rust\nfn f() -> i32 { 1 }\n```\nDone -> \"yes\"...";
    let out = apply_smart_transforms(code, cfg);
    assert!(out.contains("`a -> b`"));
    assert!(out.contains("fn f() -> i32"));
    assert!(out.ends_with("Done → “yes”…"));

    assert_eq!(normalize_cut(" hello  ,world", 0, 0), (" hello  ,world".to_owned(), 0));
    assert_eq!(normalize_cut("hello world there", 6, 11), ("hello there".to_owned(), 6));
    assert_eq!(normalize_paste("hello", 5, 5, "world"), ("hello world".to_owned(), 11));
    assert_eq!(normalize_paste("東京", 6, 6, "駅"), ("東京駅".to_owned(), 9));

    assert_eq!(
        derive_name_placeholder("Jürgen Müller", PlaceholderFieldKind::Email, "acme.de", "you@acme.de"),
        "juergen.mueller@acme.de"
    );

    assert!(is_composing_flags(EventFlags::COMPOSING));
    assert!(is_composing_key("Process", EventFlags::EMPTY));
    let enter = |flags, txt: &str| {
        resolve_composer_enter("Enter", flags, txt, txt.len(), ComposerEnterMode::EnterToSend, true)
    };
    assert_eq!(enter(EventFlags::COMPOSING, "日本語"), ComposerEnterAction::Ignore);
    assert_eq!(enter(EventFlags::MOD_REPEAT, "hello"), ComposerEnterAction::Ignore);
    assert_eq!(enter(EventFlags::EMPTY, "hello"), ComposerEnterAction::Send);
    assert_eq!(enter(EventFlags::MOD_SHIFT, "hello"), ComposerEnterAction::InsertNewline);
    let in_fence = "```rust\nlet x = 1;";
    assert!(is_inside_fenced_code_block(in_fence, in_fence.len()));
    assert_eq!(enter(EventFlags::EMPTY, in_fence), ComposerEnterAction::InsertNewline);
    assert_eq!(enter(EventFlags::MOD_META, in_fence), ComposerEnterAction::Send);
}

#[test]
fn blur_swap_mid_flight_retarget_morph_reduced_motion_and_policy_expiry() {
    // Mid-flight `BlurSwapState::trigger()` retargets seamlessly from current blur without snapping to 0!
    let mut swap = BlurSwapState::new(BlurSwapConfig::default());
    swap.trigger();
    let mid = swap.tick(70.0, false);
    assert!((mid.blur_px - 2.0).abs() < 0.05);
    let decaying = swap.tick(35.0, false);
    assert!(decaying.blur_px > 1.0 && decaying.blur_px < 1.8);
    swap.trigger();
    let retargeted = swap.sample(false);
    assert!(
        (retargeted.blur_px - decaying.blur_px).abs() < 0.05,
        "mid-flight trigger must preserve blur continuity: before={}, after={}",
        decaying.blur_px,
        retargeted.blur_px
    );
    assert_eq!(swap.sample(true), BlurSwapSample::REST);

    let cfg = ProgressiveBlurConfig { side: BlurEdgeSide::Top, band_count: 4, ..Default::default() };
    let still = compute_progressive_blur_bands(cfg, 0.0, false);
    let fast = compute_progressive_blur_bands(cfg, 2400.0, false);
    assert!(fast.as_slice()[3].blur_px < still.as_slice()[3].blur_px * 0.5);
    assert!(progressive_blur_velocity_scale(cfg, 2400.0, false) < 0.5);

    // ButtonToInputState: immediate focus_input clear on close() + full reduced-motion pose resolution.
    let mut morph = ButtonToInputState::new(ButtonToInputConfig::default());
    morph.open();
    let rm_open = morph.frame(true);
    assert_eq!(rm_open.phase, MorphPhase::Expanded);
    assert!((rm_open.width_px - 280.0).abs() < 1e-4);
    assert_eq!(rm_open.blur_px, 0.0);
    assert!(rm_open.focus_input);

    let half = morph.tick(110.0, false);
    morph.close();
    assert!(!morph.frame(false).focus_input, "focus_input must clear immediately on collapse");
    let rm_closed = morph.frame(true);
    assert_eq!(rm_closed.phase, MorphPhase::Collapsed);
    assert!((rm_closed.width_px - 112.0).abs() < 1e-4);
    let rev = morph.tick(55.0, false);
    assert_eq!(rev.phase, MorphPhase::Collapsing);
    assert!(rev.width_px < half.width_px);

    let bad_metrics = FontCapMetrics { cap_height_ratio: f32::NAN, ascent_ratio: 0.2, descent_ratio: f32::NAN };
    let adj = compute_text_box_trim(16.0, 1.5, bad_metrics, TextBoxTrimMode::Both);
    assert!(adj.margin_top_px.is_finite() && adj.margin_bottom_px.is_finite());
    let _st = text_box_trim_style(16.0, 1.5, FontCapMetrics::INTER, TextBoxTrimMode::Both);

    assert_eq!(CursorPolicy::CRAFT.resolve(ControlCursorRole::NavigationLink), CursorKind::Pointer);
    assert_eq!(CursorPolicy::CRAFT.resolve(ControlCursorRole::InPlaceControl), CursorKind::Default);

    let mut guard = SubmitFlightGuard::new().with_cooldown_ms(200).with_timeout_ms(5_000);
    let t1 = guard.try_begin(1_000).ticket().unwrap();
    assert_eq!(guard.try_begin(1_050), SubmitAttempt::DroppedInFlight);
    assert!(!guard.complete(t1, 6_500));
    let t2 = guard.try_begin(6_501).ticket().unwrap();
    assert!(!guard.fail(t2, 12_000));
    let t3 = guard.try_begin(12_001).ticket().unwrap();
    assert!(guard.fail(t3, 12_050));
    let t4 = guard.try_begin(12_051).ticket().unwrap();
    assert!(guard.complete(t4, 12_100));
    assert_eq!(guard.try_begin(12_200), SubmitAttempt::DroppedCooldown);
}

#[test]
fn all_craft_hot_paths_are_strictly_zero_alloc() {
    let path = "/Users/ada/projects/native-view-engine/packages/framework/primitives/src/craft/truncate.rs";
    let trunc_cfg = MiddleTruncateConfig::new(28, 10);
    let mut trunc_buf = String::with_capacity(128);
    let mut err_buf = String::with_capacity(128);
    let hex_text = "Primary #3B82F6 surface #FFFFFF80 border #111";
    let anchor = CivilDate::new(2026, 12, 27).unwrap();
    let mut landmark = ScrollLandmarkState::new(ScrollLandmarkConfig::default());
    let mut card = CollapseCardState::new(true);
    let mut pull = PullToRefreshState::new(PullToRefreshConfig::default());
    let mut swap = BlurSwapState::new(BlurSwapConfig::default());
    let mut morph = ButtonToInputState::new(ButtonToInputConfig::default());
    let mut guard = SubmitFlightGuard::new();
    let blur_cfg = ProgressiveBlurConfig::default();
    let smart_cfg = SmartTransformConfig::default();

    let ((), stats) = measure_allocs(|| {
        for i in 0..200u64 {
            assert!(middle_truncate_parts(path, trunc_cfg).truncated);
            assert!(middle_truncate_to_width(path, 120.0, trunc_cfg, |s| s.len() as f32 * 7.0).truncated);
            write_middle_truncated_into(path, trunc_cfg, &mut trunc_buf);
            write_error_announcement("Failed", Some("Expired"), Some("Retry"), &mut err_buf);

            for span in scan_hex_color_tokens(hex_text) {
                let _ = contrast_safe_swatch_border(span.color.rgba, ColorRgba::WHITE);
            }
            let _ = compute_badge_anchor(40.0, 40.0, BadgePlacementConfig::AVATAR, i % 2 == 1);
            let _ = icon_optical_offset(IconShapeKind::PlayRight, 20.0, i % 2 == 1);
            let _ = compute_logo_optical_size(LogoDimensions::new(240.0, 60.0), LogoOpticalConfig::default());

            landmark.on_scroll(600.0);
            let _ = landmark.activate();
            landmark.on_scroll(0.0);
            let _ = landmark.activate();
            let _ = card.toggle();

            assert!(pull.on_pull_start(true, PointerKind::Coarse, Some(NV_POINTER_TYPE_TOUCH)));
            let _ = pull.on_pull_delta(160.0);
            if let PullDecision::TriggerRefresh(rid) = pull.on_pull_end() {
                assert!(pull.finish_refresh(rid, i * 100, true));
                assert!(pull.consume_undo());
            }

            assert!(detect_pasted_url("https://nativeview.org/guides/craft").is_some());
            assert!(detect_pasted_url("你好世界").is_none());
            assert!(parse_natural_date("next Friday", anchor, DateLocale::En).is_some());
            assert!(parse_natural_date_with_week_start("start of week", anchor, DateLocale::De, CivilWeekday::Mon).is_some());

            let _ = detect_smart_transform("hello ->", 8, smart_cfg);
            let _ = resolve_composer_enter("Enter", EventFlags::EMPTY, "hello", 5, ComposerEnterMode::EnterToSend, true);

            swap.trigger();
            let _ = swap.tick(70.0, false);
            let _ = compute_progressive_blur_bands(blur_cfg, 1200.0, false);
            let _ = progressive_blur_velocity_scale(blur_cfg, 1200.0, false);
            morph.toggle();
            let _ = morph.tick(16.0, false);

            let _ = compute_text_box_trim(14.0, 1.45, FontCapMetrics::SYSTEM_SANS, TextBoxTrimMode::Both);
            let _ = CursorPolicy::CRAFT.resolve(ControlCursorRole::InPlaceControl);
            if let Some(t) = guard.try_begin(i * 10).ticket() {
                assert!(guard.complete(t, i * 10 + 5));
            }
        }
    });

    assert_eq!(
        stats.allocs, 0,
        "all 12 Batch 7G craft hot paths must perform 0 heap allocations (observed {} allocs / {} bytes)",
        stats.allocs, stats.bytes
    );
}
