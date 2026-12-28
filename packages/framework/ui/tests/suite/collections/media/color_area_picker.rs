use nativeview_abi::{ColorRgba, FrameId, SurfaceId};
use nativeview_backend_headless::HeadlessBackend;
use nativeview_reactive::{LocalSignal, Signal};
use nativeview_tables::{LayoutDirection, TestIdExt};
use nativeview_ui::{
    apply_color_area_key, color_rgba_to_hsva, format_alpha_valuetext, format_hex_string,
    format_hue_valuetext, format_surface_valuetext, hsva_from_alpha_norm, hsva_from_hue_norm,
    hsva_from_surface_norm, hsva_to_color_rgba, parse_color_input, use_color_area,
    ColorAreaControl, ColorAreaFormat, ColorAreaPicker, ColorHsva, Popover, Theme, ThemeProvider,
};
use nativeview_view::{view, ReactiveSurface};

#[test]
fn hsva_roundtrip_and_singularity_preserves_hue() {
    for hue in [0.0f32, 45.0, 120.0, 180.0, 240.0, 315.0] {
        let src = ColorHsva::new(hue, 0.8, 0.9, 0.5);
        let rgba = hsva_to_color_rgba(src);
        let back = color_rgba_to_hsva(rgba, 0.0);
        assert!((back.h - hue).abs() <= 2.0, "hue {hue} -> {}", back.h);
        assert!((back.s - 0.8).abs() <= 0.02);
        assert!((back.v - 0.9).abs() <= 0.02);
        assert!((back.a - 0.5).abs() <= 0.02);
    }

    // Singularity at S=0 (white/gray) and V=0 (black) MUST preserve fallback hue.
    let black = color_rgba_to_hsva(ColorRgba::BLACK, 215.0);
    assert_eq!(black.h, 215.0);
    assert_eq!(black.v, 0.0);

    let white = color_rgba_to_hsva(ColorRgba::WHITE, 142.0);
    assert_eq!(white.h, 142.0);
    assert_eq!(white.s, 0.0);
    assert_eq!(white.v, 1.0);

    // 360° endpoint stays consistent without jumping back to 0° in valuetext.
    let end_hue = hsva_from_hue_norm(ColorHsva::default(), 1.0, false);
    assert_eq!(end_hue.h, 360.0);
    assert_eq!(format_hue_valuetext(end_hue.h), "Hue 360° (Red)");
    assert_eq!(hsva_to_color_rgba(ColorHsva::new(360.0, 1.0, 1.0, 1.0)), ColorRgba::rgb(255, 0, 0));

    // Alpha = 0 preserves RGB and sets a = 0.0 cleanly.
    let transparent = ColorHsva::new(200.0, 0.7, 0.8, 0.0);
    assert_eq!(hsva_to_color_rgba(transparent).a, 0);

    // Non-finite inputs sanitize without panicking.
    let nan = ColorHsva::new(f32::NAN, f32::INFINITY, f32::NEG_INFINITY, f32::NAN);
    assert_eq!(nan, ColorHsva { h: 0.0, s: 0.0, v: 0.0, a: 0.0 });
}

#[test]
fn hex_rgb_hsl_oklch_parsing_and_formatting_edge_cases() {
    assert_eq!(parse_color_input("#f0a", false), Some(ColorRgba::rgb(255, 0, 170)));
    assert_eq!(parse_color_input("#f0a8", true), Some(ColorRgba::rgba(255, 0, 170, 0x88)));
    assert_eq!(parse_color_input("#f0a8", false), Some(ColorRgba::rgb(255, 0, 170)));
    assert_eq!(parse_color_input("2563eb", false), Some(ColorRgba::rgb(0x25, 0x63, 0xeb)));
    assert_eq!(parse_color_input("37, 99, 235", false), Some(ColorRgba::rgb(37, 99, 235)));
    assert_eq!(parse_color_input("37, 99, 235, 50%", true), Some(ColorRgba::rgba(37, 99, 235, 128)));
    assert_eq!(parse_color_input("rgb(37, 99, 235)", false), Some(ColorRgba::rgb(37, 99, 235)));
    assert_eq!(parse_color_input("rgba(37, 99, 235, 50%)", true), Some(ColorRgba::rgba(37, 99, 235, 128)));
    assert_eq!(parse_color_input("hsl(120 100% 50%)", false), Some(ColorRgba::rgb(0, 255, 0)));
    let ok = parse_color_input("oklch(62% 0.21 259)", false).expect("oklch parse");
    assert!(ok.b > ok.r);
    assert_eq!(parse_color_input("", true), None);
    assert_eq!(parse_color_input("#zzzzzz", true), None);
    assert_eq!(parse_color_input("300, 0, 0", true), None);

    assert_eq!(format_hex_string(ColorRgba::rgba(0x25, 0x63, 0xeb, 0x80), false), "#2563eb");
    assert_eq!(format_hex_string(ColorRgba::rgba(0x25, 0x63, 0xeb, 0x80), true), "#2563eb80");
}

#[test]
fn keyboard_navigation_rtl_and_aria_valuetext() {
    let start = ColorHsva::new(200.0, 0.5, 0.5, 0.5);

    let ltr = apply_color_area_key(ColorAreaControl::Surface, start, "ArrowRight", false, false);
    assert!(ltr.handled && ltr.changed && ltr.hsva.s > start.s);
    let rtl = apply_color_area_key(ColorAreaControl::Surface, start, "ArrowRight", false, true);
    assert!(rtl.handled && rtl.changed && rtl.hsva.s < start.s);

    let page_up = apply_color_area_key(ColorAreaControl::Surface, start, "PageUp", false, false);
    assert!((page_up.hsva.v - 0.6).abs() < 1e-4);
    let home = apply_color_area_key(ColorAreaControl::Surface, start, "Home", false, false);
    assert_eq!(home.hsva.s, 0.0);
    let end = apply_color_area_key(ColorAreaControl::Surface, start, "End", false, false);
    assert_eq!(end.hsva.s, 1.0);

    // `Home` / `End` are min / max in RTL too (ARIA semantics shared with Hue and Alpha).
    assert_eq!(apply_color_area_key(ColorAreaControl::Surface, start, "Home", false, true).hsva.s, 0.0);
    assert_eq!(apply_color_area_key(ColorAreaControl::Surface, start, "End", false, true).hsva.s, 1.0);
    assert_eq!(apply_color_area_key(ColorAreaControl::Surface, start, "Home", true, true).hsva.v, 0.0);
    assert_eq!(apply_color_area_key(ColorAreaControl::Hue, start, "Home", false, true).hsva.h, 0.0);

    let hue_end = apply_color_area_key(ColorAreaControl::Hue, start, "End", false, false);
    assert_eq!(hue_end.hsva.h, 360.0);
    let alpha_home = apply_color_area_key(ColorAreaControl::Alpha, start, "Home", false, false);
    assert_eq!(alpha_home.hsva.a, 0.0);

    let p_ltr = hsva_from_surface_norm(start, 0.2, 0.25, false);
    let p_rtl = hsva_from_surface_norm(start, 0.2, 0.25, true);
    assert!((p_ltr.s - 0.2).abs() < 1e-5 && (p_rtl.s - 0.8).abs() < 1e-5);
    assert!((p_ltr.v - 0.75).abs() < 1e-5);
    assert!(hsva_from_hue_norm(start, 0.5, false).h > 170.0);
    assert!((hsva_from_alpha_norm(start, 0.25, true).a - 0.75).abs() < 1e-5);

    let vt = format_surface_valuetext(start, true);
    assert!(vt.contains("Saturation 50%") && vt.contains("Brightness 50%") && vt.contains("Opacity 50%"));
    assert!(format_hue_valuetext(215.0).contains("215°") && format_hue_valuetext(215.0).contains("Blue"));
    assert_eq!(format_alpha_valuetext(0.5), "Opacity 50%");
}

#[test]
fn opaque_picker_selects_translucent_swatch_and_ignores_modifier_chords() {
    use std::cell::Cell;
    use std::rc::Rc;

    use nativeview_abi::EventFlags;

    use crate::common::UiHarness;

    let seen = Rc::new(Cell::new(None::<ColorRgba>));
    let sink = Rc::clone(&seen);
    let mut h = UiHarness::new(move || {
        let sink = Rc::clone(&sink);
        view! {
            ThemeProvider(theme: Theme::LIGHT) {
                ColorAreaPicker(
                    value: ColorRgba::rgb(10, 20, 30),
                    swatches: vec![ColorRgba::rgba(239, 68, 68, 128)],
                    on_change: move |c| sink.set(Some(c)),
                    test_id: "opaque-picker",
                )
            }
        }
    });

    h.press("color-area-swatch-0");
    assert_eq!(seen.take(), Some(ColorRgba::rgb(239, 68, 68)), "alpha-less picker applies the opaque swatch");

    let meta = EventFlags::from_modifiers(true, false, false, false, false);
    let ctrl = EventFlags::from_modifiers(false, true, false, false, false);
    let alt = EventFlags::from_modifiers(false, false, false, true, false);
    for flags in [meta, ctrl, alt, EventFlags::COMPOSING] {
        for tid in ["color-area-sv-surface", "color-area-hue-slider"] {
            h.keydown_with(tid, "ArrowRight", flags);
            assert_eq!(seen.take(), None, "{tid} must ignore {flags:?} chords");
        }
    }
    h.keydown("color-area-hue-slider", "ArrowRight", false);
    assert!(seen.take().is_some(), "plain ArrowRight still steps the hue");
}

#[test]
fn color_area_picker_mounts_inside_popover_light_dark_rtl_and_preserves_typing_draft() {
    for (theme, dir) in [
        (Theme::LIGHT, LayoutDirection::Ltr),
        (Theme::DARK, LayoutDirection::Rtl),
    ] {
        let mut surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
            let open = Signal::new(true);
            let color = LocalSignal::new(ColorRgba::rgba(0x25, 0x63, 0xeb, 0xcc));
            let handle = use_color_area(color.get(), true);
            // Typing shorthand `#abc` updates color live WITHOUT expanding draft mid-edit.
            assert_eq!(handle.edit_text("#abc".to_owned()), Some(ColorRgba::rgb(0xaa, 0xbb, 0xcc)));
            assert_eq!(handle.display_text(), "#abc");
            // Committing canonicalizes to full hex; switching to HSL/OKLCH formats cleanly.
            assert_eq!(handle.commit_text("#abc"), Some(ColorRgba::rgb(0xaa, 0xbb, 0xcc)));
            assert_eq!(handle.display_text(), "#aabbcc");
            handle.set_format(ColorAreaFormat::Hsl);
            assert!(handle.display_text().starts_with("hsl("));
            handle.set_format(ColorAreaFormat::Oklch);
            assert!(handle.display_text().starts_with("oklch("));
            handle.set_format(ColorAreaFormat::Hex);

            view! {
                ThemeProvider(theme: theme) {
                    Popover(open: open, trigger_label: "Pick color") {
                        ColorAreaPicker(
                            handle: handle,
                            value: color,
                            supports_alpha: true,
                            direction: dir,
                            swatches: vec![ColorRgba::rgb(239, 68, 68), ColorRgba::rgb(34, 197, 94)],
                            on_change: move |next| color.set(next),
                            test_id: "popover-color-area",
                        )
                    }
                }
            }
        });
        let mut headless = HeadlessBackend::new();
        surface
            .commit_to(FrameId(1), &mut headless)
            .expect("mount color area inside popover");
        assert!(surface.store().live_nodes().count() > 8);
    }
}

#[test]
fn color_area_picker_mounted_drag_reconciliation_allocates_nothing() {
    use std::cell::Cell;
    use std::rc::Rc;

    use nativeview_abi::{EventBatchBuf, InteractionEvent, PointerEventInput, TimestampUs};
    use nativeview_test_support::count_allocs;

    let (_, probe) = count_allocs(|| {
        let v = std::hint::black_box(vec![1u8; 64]);
        std::hint::black_box(v.len())
    });
    assert!(probe >= 1, "CountingAlloc positive control must observe >= 1 alloc");

    // Cover SV surface, Hue slider, AND Alpha slider drags with `supports_alpha: true` AND
    // populated preset swatches — all must allocate strictly 0 during steady-state moves!
    for (target_tid, samples) in [
        ("color-area-sv-surface", [(0.3f32, 0.4f32), (0.7, 0.2)]),
        ("color-area-hue-slider", [(0.15, 0.5), (0.65, 0.5)]),
        ("color-area-alpha-slider", [(0.25, 0.5), (0.75, 0.5)]),
    ] {
        let last_color = Rc::new(Cell::new(ColorRgba::rgb(64, 128, 255)));
        let last_cb = Rc::clone(&last_color);
        let mut surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
            let cb_cell = Rc::clone(&last_cb);
            view! {
                ThemeProvider(theme: Theme::LIGHT) {
                    ColorAreaPicker(
                        value: ColorRgba::rgb(64, 128, 255),
                        supports_alpha: true,
                        swatches: vec![
                            ColorRgba::rgb(239, 68, 68),
                            ColorRgba::rgb(34, 197, 94),
                            ColorRgba::rgb(59, 130, 246),
                        ],
                        on_change: move |c| cb_cell.set(c),
                        test_id: "alloc-picker",
                    )
                }
            }
        });
        let mut headless = HeadlessBackend::new();
        let mut fid = FrameId(1);
        surface.commit_to(fid, &mut headless).expect("initial mount");

        let target = surface.store().find_by_test_id(target_tid).expect("mounted target");

        let mut down = EventBatchBuf::new();
        down.push_pointer(PointerEventInput {
            pointer_id: 1,
            buttons: 1,
            norm: Some((0.8, 0.5)),
            ..PointerEventInput::at(SurfaceId::ROOT, target, TimestampUs(10_000), InteractionEvent::PointerDown, 160.0, 40.0)
        });
        assert!(surface.dispatch_events(down.as_validated()));
        fid = fid.next();
        surface.commit_to(fid, &mut headless).expect("down commit");

        let mut warm = EventBatchBuf::new();
        warm.push_pointer(PointerEventInput {
            pointer_id: 1,
            buttons: 1,
            norm: Some(samples[0]),
            ..PointerEventInput::at(SurfaceId::ROOT, target, TimestampUs(20_000), InteractionEvent::PointerMove, 80.0, 40.0)
        });
        assert!(surface.dispatch_events(warm.as_validated()));
        fid = fid.next();
        surface.commit_to(fid, &mut headless).expect("warm move commit");
        let color_after_warm = last_color.get();

        // Pre-build 8 monotonic move batches so batch building isn't counted as drag allocation.
        let batches: Vec<EventBatchBuf> = (0..8u64)
            .map(|i| {
                let norm = samples[(i as usize + 1) % 2];
                let mut b = EventBatchBuf::new();
                b.push_pointer(PointerEventInput {
                    pointer_id: 1,
                    buttons: 1,
                    norm: Some(norm),
                    ..PointerEventInput::at(
                        SurfaceId::ROOT,
                        target,
                        TimestampUs(30_000 + i * 16_000),
                        InteractionEvent::PointerMove,
                        norm.0 * 200.0,
                        norm.1 * 120.0,
                    )
                });
                b
            })
            .collect();

        // Measure mounted pointer event dispatch + reactive surface reconciliation (same scope as
        // `packages/core/view/tests/suite/zero_alloc.rs`, excluding Taffy's layout scratch).
        let ((ok, distinct_changes), allocs) = count_allocs(|| {
            let mut handled = true;
            let mut changes = 0u32;
            let mut prev = color_after_warm;
            for batch in &batches {
                handled &= surface.dispatch_events(batch.as_validated());
                fid = fid.next();
                let _ = surface.reconcile(fid);
                let cur = last_color.get();
                if cur != prev {
                    changes += 1;
                    prev = cur;
                }
            }
            (handled, changes)
        });
        assert!(ok, "mounted {target_tid} moves must succeed");
        assert!(distinct_changes >= 4, "drag on {target_tid} must genuinely mutate color (got {distinct_changes})");
        assert_eq!(allocs, 0, "mounted ColorAreaPicker {target_tid} drag allocated {allocs} times");
        fid = fid.next();
        surface.commit_to(fid, &mut headless).expect("post-drag backend commit");
    }
}
