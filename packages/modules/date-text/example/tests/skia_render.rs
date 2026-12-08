//! Offscreen CPU-Skia pixel verification for `packages/modules/date-text/example`.
//!
//! Uses deterministic pinned epochs (`REFERENCE_EPOCH_S`) so pixel assertions never depend on
//! wall-clock time.

#![cfg(not(target_arch = "wasm32"))]

use nativeview_abi::{FrameId, SurfaceId};
use nativeview_backend_skia::SkiaBackend;
use nativeview_date_text::{DateText, DateTextMode, utc_components};
use nativeview_date_text_showcase::desktop::{
    WINDOW_HEIGHT, WINDOW_WIDTH, has_non_uniform_pixels, press_test_id, render_date_text_interior,
    run_headless_smoke,
};
use nativeview_date_text_showcase::{
    ALL_MODES, DateTextSpec, EPOCH_LEAP_DAY_2024, EPOCH_PRE_1970, EPOCH_SOLSTICE_2030,
    EpochPreset, REFERENCE_EPOCH_S, STAGE_HEIGHT, STAGE_WIDTH, ShowcaseApp, TimestampPreset,
    mode_test_id,
};
use nativeview_date_text_skia::DateTextSkiaSystem;
use nativeview_tables::TestIdExt;
use nativeview_view::ReactiveSurface;

#[test]
fn reference_epochs_and_presets_format_deterministically() {
    assert_eq!(utc_components(EPOCH_LEAP_DAY_2024), (2024, 2, 29, 14, 5, 9));
    assert_eq!(utc_components(EPOCH_SOLSTICE_2030), (2030, 6, 21, 12, 0, 0));
    assert_eq!(utc_components(EPOCH_PRE_1970), (1969, 12, 31, 23, 59, 59));

    let expected_past: [(DateTextMode, &str); 6] = [
        (DateTextMode::Timer, "45:00"),
        (DateTextMode::BoundedCountdown, "0:00"),
        (DateTextMode::Relative, "45m"),
        (DateTextMode::Offset, "-45m"),
        (DateTextMode::Time, "13:20"),
        (DateTextMode::Date, "2024-02-29"),
    ];
    for (mode, want) in expected_past {
        let spec = DateTextSpec::resolve(TimestampPreset::RecentPast, REFERENCE_EPOCH_S, 0, mode);
        assert_eq!(spec.format_preview(REFERENCE_EPOCH_S), want, "mode={mode:?}");
    }

    let soon_offset = DateTextSpec::resolve(
        TimestampPreset::SoonFuture,
        REFERENCE_EPOCH_S,
        0,
        DateTextMode::Offset,
    );
    assert_eq!(soon_offset.format_preview(REFERENCE_EPOCH_S), "+2m 30s");
    assert_eq!(soon_offset.iso8601_label(), "2024-02-29T14:07:39Z");

    let stopwatch = DateTextSpec::resolve(
        TimestampPreset::ElapsedStopwatch,
        REFERENCE_EPOCH_S,
        0,
        DateTextMode::Timer,
    );
    assert_eq!(stopwatch.format_preview(REFERENCE_EPOCH_S), "1:01:05");
    assert_eq!(stopwatch.iso8601_label(), "2024-02-29T13:04:04Z");

    let fallback = DateTextSpec::resolve(
        TimestampPreset::UnsetFallback,
        REFERENCE_EPOCH_S,
        0,
        DateTextMode::Timer,
    );
    assert_eq!(fallback.format_preview(REFERENCE_EPOCH_S), "<no deadline>");
    assert_eq!(fallback.iso8601_label(), "none");
    assert!(!fallback.is_time_varying());
}

#[test]
fn skia_renders_distinct_non_blank_pixels_across_all_modes_presets_epochs_and_nudges() {
    // 1. Non-vacuity: without DateTextSkiaSystem, the cropped DateText node is completely uniform.
    {
        let mut surface = ReactiveSurface::new(SurfaceId::ROOT, ShowcaseApp::new);
        let mut bare_backend = SkiaBackend::new();
        let blank = render_date_text_interior(
            &mut surface,
            &mut bare_backend,
            FrameId(1),
            WINDOW_WIDTH,
            WINDOW_HEIGHT,
        )
        .expect("render without DateTextSkiaSystem");
        assert_eq!(blank.width, STAGE_WIDTH as u32);
        assert_eq!(blank.height, STAGE_HEIGHT as u32);
        assert!(
            !has_non_uniform_pixels(&blank.rgba),
            "cropped DateText interior must stay uniform when DateTextSkiaSystem is unregistered"
        );
    }

    // 2. Full headless smoke passes deterministically.
    let report = run_headless_smoke(None).expect("headless smoke");
    assert_eq!(report.modes_verified, ALL_MODES.len());
    assert_eq!(report.distinct_mode_frames, ALL_MODES.len());
    assert_eq!(report.presets_verified, TimestampPreset::ALL.len());
    assert!(report.nudge_verified);
    assert!(report.epoch_switched);

    // 3. Detailed cropped pixel assertions across all 6 modes, presets, nudges, and pre-1970 epoch.
    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, ShowcaseApp::new);
    let mut backend = SkiaBackend::new();
    backend.register_table_system(DateTextSkiaSystem::with_fixed_now(REFERENCE_EPOCH_S));

    let mut frame_id = FrameId(1);
    let initial = render_date_text_interior(
        &mut surface,
        &mut backend,
        frame_id,
        WINDOW_WIDTH,
        WINDOW_HEIGHT,
    )
    .expect("render initial SoonFuture BoundedCountdown");
    assert_eq!(initial.width, STAGE_WIDTH as u32);
    assert_eq!(initial.height, STAGE_HEIGHT as u32);
    assert!(has_non_uniform_pixels(&initial.rgba));

    // Verify store row reflects the interactive state directly.
    let primary_node = surface
        .store()
        .get_by_test_id("showcase-date-text")
        .expect("showcase-date-text node");
    let row = surface
        .store()
        .try_row::<DateText>(primary_node)
        .expect("DateText row");
    assert_eq!(row.mode(), DateTextMode::BoundedCountdown);
    assert_eq!(row.target_epoch_s(), REFERENCE_EPOCH_S + 150);

    // Nudging +60s updates target_epoch_s and changes rendered glyph pixels (`2:30` -> `3:30`).
    press_test_id(&mut surface, "nudge-plus-btn").expect("nudge +60s");
    frame_id = frame_id.next();
    let nudged = render_date_text_interior(
        &mut surface,
        &mut backend,
        frame_id,
        WINDOW_WIDTH,
        WINDOW_HEIGHT,
    )
    .expect("render nudged +60s");
    assert!(has_non_uniform_pixels(&nudged.rgba));
    assert_ne!(
        nudged.rgba, initial.rgba,
        "+60s nudge must change cropped DateText glyph pixels"
    );
    assert_eq!(
        surface
            .store()
            .try_row::<DateText>(primary_node)
            .expect("DateText row")
            .target_epoch_s(),
        REFERENCE_EPOCH_S + 210
    );

    // Resetting restores the exact original pixels.
    press_test_id(&mut surface, "reset-nudge-btn").expect("reset nudge");
    frame_id = frame_id.next();
    let reset = render_date_text_interior(
        &mut surface,
        &mut backend,
        frame_id,
        WINDOW_WIDTH,
        WINDOW_HEIGHT,
    )
    .expect("render after reset");
    assert_eq!(reset.rgba, initial.rgba, "reset must restore exact initial pixels");

    // Switching presets in BoundedCountdown: SoonFuture (`2:30`) vs LongFuture (`2:15:00`) vs
    // RecentPast (`0:00`) vs UnsetFallback (`<no deadline>`) must all produce distinct non-blank frames.
    let mut preset_frames = vec![initial.rgba];
    for preset in [
        TimestampPreset::LongFuture,
        TimestampPreset::RecentPast,
        TimestampPreset::UnsetFallback,
    ] {
        press_test_id(&mut surface, preset.test_id()).expect("select preset");
        frame_id = frame_id.next();
        let rendered = render_date_text_interior(
            &mut surface,
            &mut backend,
            frame_id,
            WINDOW_WIDTH,
            WINDOW_HEIGHT,
        )
        .expect("render preset");
        assert!(has_non_uniform_pixels(&rendered.rgba));
        assert!(
            !preset_frames.contains(&rendered.rgba),
            "preset `{}` must produce distinct glyph pixels",
            preset.label()
        );
        preset_frames.push(rendered.rgba);
    }

    // Switching to Date mode on RecentPast (-45m) and cycling all 3 UTC epochs (including
    // pre-1970 negative epoch: `-1 - 2700 = -2701` -> `1969-12-31`) must produce 3 distinct
    // non-blank calendar date frames.
    press_test_id(&mut surface, TimestampPreset::RecentPast.test_id()).expect("RecentPast");
    press_test_id(&mut surface, mode_test_id(DateTextMode::Date)).expect("Date mode");
    let mut epoch_frames = Vec::new();
    for epoch in EpochPreset::ALL {
        press_test_id(&mut surface, epoch.test_id()).expect("select epoch");
        frame_id = frame_id.next();
        let rendered = render_date_text_interior(
            &mut surface,
            &mut backend,
            frame_id,
            WINDOW_WIDTH,
            WINDOW_HEIGHT,
        )
        .expect("render epoch");
        if epoch == EpochPreset::Pre1970 {
            let row = surface
                .store()
                .try_row::<DateText>(primary_node)
                .expect("DateText row");
            assert!(
                row.target_epoch_s() < 0,
                "EpochPreset::Pre1970 with RecentPast must yield negative target_epoch_s, got {}",
                row.target_epoch_s()
            );
            assert_eq!(row.target_epoch_s(), EPOCH_PRE_1970 - 2_700);
        }
        assert!(has_non_uniform_pixels(&rendered.rgba));
        assert!(
            !epoch_frames.contains(&rendered.rgba),
            "epoch `{}` must produce distinct Date pixels",
            epoch.label()
        );
        epoch_frames.push(rendered.rgba);
    }
}
