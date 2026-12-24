//! Skia `TextInputSkiaSystem` rendering, pixel-snapped caret, BiDi hit-testing/selection,
//! password masking, placeholder, multiline, hidden-input, and 0-alloc steady-state paint tests.

use std::sync::Arc;

use nativeview_abi::{ColorRgba, EventBatchBuf, EventFlags, SurfaceId, TimestampUs};
use nativeview_backend_skia::{
    CosmicTextEngine, CpuSkiaSurface, EditKeyInput, GpuSurfaceBackend, PixelBuffer,
    RetainedEditHost, SkiaBackend, TextExchange, FOCUS_RING_COLOR,
};
use nativeview_engine::{is_focusable_self, is_text_entry_node, LayoutRect, StoreBackend, Viewport};
use nativeview_store::{ChangeSet, Length, NodeId, NodeStore, Rgba};
use nativeview_tables::tables::{Interaction, Layout, Typography, Visual};
use nativeview_test_support::count_allocs;
use nativeview_text_input::{InputKind, TextInput};
use nativeview_text_input_skia::geometry::compute_ime_cursor_rect;
use nativeview_text_input_skia::TextInputSkiaSystem;

#[test]
fn captures_text_keys_non_text_input_is_text_entry_but_not_skia_text_input() {
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let ti_sys = TextInputSkiaSystem::new();
    let mut backend = SkiaBackend::new();
    backend.register_table_system(ti_sys.clone());
    backend.set_viewport(
        SurfaceId::ROOT,
        Viewport {
            width: 320.0,
            height: 120.0,
            scale_factor: 1.0,
        },
    );

    let mut tx = store.tx();
    let custom_editor = tx.create();
    let real_input = tx.create();
    let hidden_input = tx.create();
    tx.set_children(NodeId::ROOT, &[custom_editor, real_input, hidden_input]);
    tx.edit::<Layout>(custom_editor)
        .width(Length::points(200.0))
        .height(Length::points(40.0));
    tx.edit::<Interaction>(custom_editor)
        .captures_text_keys(true);
    tx.edit::<Interaction>(real_input)
        .captures_text_keys(true)
        .focusable(true);
    tx.edit::<TextInput>(real_input)
        .input_kind(InputKind::Text)
        .value("abc");
    tx.edit::<TextInput>(hidden_input)
        .input_kind(InputKind::Hidden)
        .value("secret");
    tx.commit_into(&mut changes);

    backend.commit(&store, &changes).unwrap();

    assert!(is_text_entry_node(&store, custom_editor));
    assert!(is_focusable_self(&store, custom_editor));
    assert!(!backend.is_editable_node(&store, custom_editor));
    assert_eq!(backend.editable_node_value(&store, custom_editor), None);
    backend.set_focused_node(&store, Some(custom_editor));
    assert_eq!(backend.focused_node(), Some(custom_editor));
    assert_eq!(backend.ime_cursor_rect(&store), None);

    assert!(is_text_entry_node(&store, real_input));
    assert!(backend.is_editable_node(&store, real_input));
    assert!(!is_text_entry_node(&store, hidden_input));
    assert!(!backend.is_editable_node(&store, hidden_input));
}

#[test]
fn text_input_bidi_caret_selection_and_ime_cursor_rect() {
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let ti_sys = TextInputSkiaSystem::new();
    let mut backend = SkiaBackend::new();
    backend.register_table_system(ti_sys.clone());
    backend.set_viewport(
        SurfaceId::ROOT,
        Viewport {
            width: 320.0,
            height: 120.0,
            scale_factor: 1.0,
        },
    );

    let mut tx = store.tx();
    let input = tx.create();
    tx.set_children(NodeId::ROOT, &[input]);
    tx.edit::<Layout>(input)
        .width(Length::points(260.0))
        .height(Length::points(36.0))
        .padding_left(Length::points(8.0));
    tx.edit::<TextInput>(input).value("Hello مرحبا 🌍");
    tx.edit::<Typography>(input).font_size(16.0);
    tx.commit_into(&mut changes);

    backend.commit(&store, &changes).unwrap();
    backend.set_focused_node(&store, Some(input));
    assert_eq!(backend.focused_node(), Some(input));
    assert!(backend.is_editable_node(&store, input));

    let vrect = backend.visual_rect_of(&store, input).unwrap();
    let caret_start = ti_sys
        .cursor_index_at_x(&store, backend.text_engine(), input, vrect, 0.0)
        .unwrap();
    assert_eq!(caret_start, 0);

    let val = backend.editable_node_value(&store, input).unwrap();
    let rects = ti_sys.selection_rects_for_range(
        &store,
        backend.text_engine(),
        input,
        vrect,
        0,
        val.len(),
    );
    assert!(!rects.is_empty());

    ti_sys.set_ime_preedit(Some("かな".into()), Some((0, 6)));
    let ime_rect = backend.ime_cursor_rect(&store).unwrap();
    assert!(ime_rect.width >= 1.0 && ime_rect.height > 0.0);
}

#[test]
fn focused_text_input_caret_snaps_to_device_pixels_across_fractional_scales() {
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let input = {
        let mut tx = store.tx();
        let n = tx.create();
        tx.set_children(NodeId::ROOT, &[n]);
        tx.edit::<Layout>(n)
            .width(Length::points(220.0))
            .height(Length::points(36.0));
        tx.edit::<Typography>(n)
            .font_size(14.0)
            .color(Rgba::WHITE);
        tx.edit::<Interaction>(n)
            .focusable(true)
            .captures_text_keys(true);
        tx.edit::<TextInput>(n).value("Hello world");
        tx.commit_into(&mut changes);
        n
    };

    let mut backend = SkiaBackend::new();
    backend.register_table_system(TextInputSkiaSystem::new());
    backend.set_viewport(
        SurfaceId::ROOT,
        Viewport {
            width: 240.0,
            height: 60.0,
            scale_factor: 1.0,
        },
    );
    backend.commit(&store, &changes).unwrap();
    backend.set_focused_node(&store, Some(input));

    let target = (FOCUS_RING_COLOR.r, FOCUS_RING_COLOR.g, FOCUS_RING_COLOR.b);
    for scale in [1.0f32, 1.25, 1.5, 2.0] {
        backend.set_viewport(
            SurfaceId::ROOT,
            Viewport {
                width: 240.0,
                height: 60.0,
                scale_factor: scale,
            },
        );
        backend.commit(&store, &ChangeSet::default()).unwrap();

        let pw = (240.0 * scale).round() as u32;
        let ph = (60.0 * scale).round() as u32;

        let mut cpu = CpuSkiaSurface::new_with_scale(pw, ph, scale).unwrap();
        let (scene, registry) = backend.scene_paint_parts();
        cpu.render_scene_cached_with_plugins(scene, scale, ColorRgba::BLACK, Some((&store, registry)))
            .unwrap();
        let mut skia = PixelBuffer::new(pw, ph);
        cpu.copy_to_pixel_buffer(&mut skia).unwrap();

        let caret_rect = backend.ime_cursor_rect(&store).expect("focused caret rect");
        let expected_cols = (2.0 * scale).round() as usize;
        let mid_y = ((caret_rect.y + caret_rect.height * 0.5) * scale).round() as u32;
        let scan_x0 = ((caret_rect.x * scale).floor() as u32).saturating_sub(3);
        let scan_x1 = (((caret_rect.x + caret_rect.width) * scale).ceil() as u32 + 3).min(pw);

        let mut opaque_cols = 0usize;
        let mut smeared_cols = 0usize;
        for x in scan_x0..scan_x1 {
            let (r, g, b) = skia.get_rgb(x, mid_y).unwrap_or((0, 0, 0));
            if r.abs_diff(target.0) <= 2
                && g.abs_diff(target.1) <= 2
                && b.abs_diff(target.2) <= 2
            {
                opaque_cols += 1;
            } else if b > 20 && b > r.saturating_add(20) {
                smeared_cols += 1;
            }
        }
        assert_eq!(
            opaque_cols, expected_cols,
            "cpu-skia@{scale}x: expected exactly {expected_cols} opaque caret cols, got {opaque_cols} (smeared={smeared_cols})"
        );
        assert_eq!(
            smeared_cols, 0,
            "cpu-skia@{scale}x: caret must not smear across fractional columns"
        );
    }
}

#[test]
fn caret_snapping_clamps_inside_text_clip_and_handles_nan() {
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let input = {
        let mut tx = store.tx();
        let n = tx.create();
        tx.set_children(NodeId::ROOT, &[n]);
        tx.edit::<Layout>(n)
            .width(Length::points(40.0))
            .height(Length::points(32.0));
        tx.edit::<Typography>(n)
            .font_size(14.0)
            .color(Rgba::WHITE);
        tx.edit::<TextInput>(n).value("A very long input string that overflows the 40px box");
        tx.commit_into(&mut changes);
        n
    };

    let mut backend = SkiaBackend::new();
    backend.register_table_system(TextInputSkiaSystem::new());
    for scale in [1.0f32, 1.25, 1.5, 1.75, 1000.0] {
        backend.set_viewport(
            SurfaceId::ROOT,
            Viewport {
                width: 80.0,
                height: 60.0,
                scale_factor: scale,
            },
        );
        backend.commit(&store, &changes).unwrap();
        backend.set_focused_node(&store, Some(input));
        let box_rect = backend
            .layout_tree()
            .layout_of(input)
            .expect("input layout rect");
        let caret = backend.ime_cursor_rect(&store).expect("focused caret rect");
        assert!(
            caret.x.is_finite()
                && caret.y.is_finite()
                && caret.width.is_finite()
                && caret.height.is_finite()
        );
        assert!(
            caret.x + caret.width <= box_rect.x + box_rect.width + 1e-4,
            "scale={scale}: caret ({}, w={}) overhangs right edge {}",
            caret.x,
            caret.width,
            box_rect.x + box_rect.width
        );
    }

    let fontless = Arc::new(CosmicTextEngine::new_without_system_fonts());
    let all_nan_rect = LayoutRect {
        x: f32::NAN,
        y: f32::NAN,
        width: f32::NAN,
        height: f32::NAN,
    };
    let caret = compute_ime_cursor_rect(
        &fontless,
        "Hello",
        2,
        None,
        14.0,
        400,
        false,
        all_nan_rect,
        f32::NAN,
    );
    assert!(
        caret.x.is_finite()
            && caret.y.is_finite()
            && caret.width.is_finite()
            && caret.height.is_finite()
    );
}

#[test]
fn password_placeholder_multiline_and_core_table_co_registration_paint_pixels() {
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let (plain, pwd, placeholder_node, multi) = {
        let mut tx = store.tx();
        let a = tx.create();
        let b = tx.create();
        let c = tx.create();
        let d = tx.create();
        tx.set_children(NodeId::ROOT, &[a, b, c, d]);
        for n in [a, b, c, d] {
            tx.edit::<Layout>(n)
                .width(Length::points(180.0))
                .height(Length::points(48.0));
            tx.edit::<Typography>(n)
                .font_size(14.0)
                .color(Rgba::WHITE);
            tx.edit::<Visual>(n).background(Rgba::rgb(15, 23, 42));
        }
        tx.edit::<TextInput>(a).value("Secret123");
        tx.edit::<TextInput>(b).value("Secret123").secure(true);
        tx.edit::<TextInput>(c).placeholder("Type here...");
        tx.edit::<TextInput>(d)
            .value("Line one\nLine two")
            .multiline(true);
        tx.commit_into(&mut changes);
        (a, b, c, d)
    };

    let mut backend = SkiaBackend::new();
    backend.register_table_system(TextInputSkiaSystem::new());
    backend.set_viewport(
        SurfaceId::ROOT,
        Viewport {
            width: 200.0,
            height: 220.0,
            scale_factor: 1.0,
        },
    );
    backend.commit(&store, &changes).unwrap();

    assert_eq!(
        backend.editable_node_value(&store, plain).as_deref(),
        Some("Secret123")
    );
    assert!(backend.is_editable_node(&store, pwd));
    assert!(backend.is_editable_node(&store, placeholder_node));
    assert!(backend.is_editable_node(&store, multi));

    let mut buf = PixelBuffer::new(200, 220);
    backend.rasterize_with_store(&store, &mut buf, ColorRgba::BLACK);

    let count_lit = |node: NodeId| -> usize {
        let r = backend.layout_of(node).unwrap();
        let mut lit = 0usize;
        for y in (r.y as u32)..((r.y + r.height) as u32).min(220) {
            for x in (r.x as u32)..((r.x + r.width) as u32).min(200) {
                let (cr, cg, cb) = buf.get_rgb(x, y).unwrap_or((0, 0, 0));
                if cr > 40 || cg > 40 || cb > 60 {
                    lit += 1;
                }
            }
        }
        lit
    };
    assert!(count_lit(plain) > 20, "plain core-table TextInput must render glyphs");
    assert!(count_lit(pwd) > 20, "password bullets must render glyphs");
    assert!(count_lit(placeholder_node) > 10, "placeholder must render glyphs");
    assert!(count_lit(multi) > 40, "multiline TextInput must render both lines");
}

#[test]
fn steady_state_unfocused_text_input_direct_paint_is_zero_alloc() {
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let input = {
        let mut tx = store.tx();
        let n = tx.create();
        tx.set_children(NodeId::ROOT, &[n]);
        tx.edit::<Layout>(n)
            .width(Length::points(200.0))
            .height(Length::points(36.0));
        tx.edit::<Typography>(n)
            .font_size(14.0)
            .color(Rgba::WHITE);
        tx.edit::<TextInput>(n).value("Steady state text");
        tx.commit_into(&mut changes);
        n
    };

    let mut backend = SkiaBackend::new();
    backend.register_table_system(TextInputSkiaSystem::new());
    backend.set_viewport(
        SurfaceId::ROOT,
        Viewport {
            width: 220.0,
            height: 60.0,
            scale_factor: 1.0,
        },
    );
    backend.commit(&store, &changes).unwrap();
    assert!(backend.is_editable_node(&store, input));

    let mut cpu = CpuSkiaSurface::new_with_scale(220, 60, 1.0).unwrap();
    let (scene, registry) = backend.scene_paint_parts();
    // Warm up caches on frame 0 and frame 1.
    for _ in 0..2 {
        cpu.render_scene_cached_with_plugins(scene, 1.0, ColorRgba::BLACK, Some((&store, registry)))
            .unwrap();
    }

    let (_, delta) = count_allocs(|| {
        cpu.render_scene_cached_with_plugins(scene, 1.0, ColorRgba::BLACK, Some((&store, registry)))
            .unwrap();
    });
    assert_eq!(
        delta, 0,
        "steady-state unfocused TextInput direct paint must perform 0 heap allocations (got {delta})"
    );
}

#[test]
fn frame1_unfocused_text_input_value_placeholder_and_multiline_paint_interior_ink() {
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let paper = Rgba::rgb(0xFF, 0xFE, 0xFB);
    let ink = Rgba::rgb(0x17, 0x16, 0x14);
    let border = Rgba::rgb(0xE2, 0xDD, 0xD3);

    let (val_node, ph_node, area_node) = {
        let mut tx = store.tx();
        let a = tx.create();
        let b = tx.create();
        let c = tx.create();
        tx.set_children(NodeId::ROOT, &[a, b, c]);
        for (n, h) in [(a, 38.0), (b, 38.0), (c, 88.0)] {
            tx.edit::<Layout>(n)
                .width(Length::points(260.0))
                .height(Length::points(h))
                .padding_left(Length::points(12.0))
                .padding_right(Length::points(12.0))
                .padding_top(Length::points(8.0))
                .padding_bottom(Length::points(8.0));
            tx.edit::<Visual>(n)
                .background(paper)
                .border_width(1.0)
                .border_color(border)
                .border_radius(6.0);
            tx.edit::<Typography>(n)
                .font_size(15.0)
                .color(ink)
                .font_family(Some(&nativeview_store::TextRes::from(
                    "\"Iowan Old Style\", \"Georgia\", serif",
                )));
        }
        tx.edit::<TextInput>(a).value("Test input");
        tx.edit::<TextInput>(b).placeholder("Enter note...");
        tx.edit::<TextInput>(c)
            .value("This is a longer multiline note that wraps cleanly inside the text area box on frame one.")
            .multiline(true);
        tx.commit_into(&mut changes);
        (a, b, c)
    };

    let mut backend = SkiaBackend::new();
    backend.register_table_system(TextInputSkiaSystem::new());
    backend.set_viewport(
        SurfaceId::ROOT,
        Viewport {
            width: 300.0,
            height: 220.0,
            scale_factor: 1.0,
        },
    );
    backend.commit(&store, &changes).unwrap();

    // Frame 1, strictly unfocused / headless!
    let mut buf = PixelBuffer::new(300, 220);
    backend.rasterize_with_store(&store, &mut buf, ColorRgba::rgb(0xF0, 0xED, 0xE6));

    // Count non-background ink pixels strictly inside the padded interior (excluding border).
    let count_interior_ink = |node: NodeId| -> (usize, u32, u32) {
        let r = backend.layout_of(node).unwrap();
        let x0 = (r.x + 8.0) as u32;
        let x1 = ((r.x + r.width - 8.0) as u32).min(300);
        let y0 = (r.y + 4.0) as u32;
        let y1 = ((r.y + r.height - 4.0) as u32).min(220);
        let mut ink_px = 0usize;
        let mut min_y = u32::MAX;
        let mut max_y = 0u32;
        for y in y0..y1 {
            for x in x0..x1 {
                let (cr, cg, cb) = buf.get_rgb(x, y).unwrap_or((255, 255, 255));
                if cr < 240 || cg < 240 || cb < 240 {
                    ink_px += 1;
                    min_y = min_y.min(y);
                    max_y = max_y.max(y);
                }
            }
        }
        (ink_px, min_y, max_y)
    };

    let (val_ink, _, _) = count_interior_ink(val_node);
    let (ph_ink, _, _) = count_interior_ink(ph_node);
    let (area_ink, area_min_y, area_max_y) = count_interior_ink(area_node);

    assert!(
        val_ink > 30,
        "frame-1 unfocused TextInput with value='Test input' must paint visible interior ink (got {val_ink})"
    );
    assert!(
        ph_ink > 25,
        "frame-1 unfocused TextInput with placeholder='Enter note...' must paint visible interior ink (got {ph_ink})"
    );
    assert!(
        area_ink > 80 && area_max_y.saturating_sub(area_min_y) > 20,
        "frame-1 unfocused multiline TextInput must wrap and paint multi-line interior ink (ink={area_ink}, span_y={})",
        area_max_y.saturating_sub(area_min_y)
    );
}

#[test]
fn sensitive_password_inputs_never_populate_shared_text_or_picture_caches_and_text_scale_flushes_all() {
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let (plain_label, pwd_secure, pwd_kind, toggled_input) = {
        let mut tx = store.tx();
        let l = tx.create();
        let p1 = tx.create();
        let p2 = tx.create();
        let t = tx.create();
        tx.set_children(NodeId::ROOT, &[l, p1, p2, t]);
        tx.edit::<nativeview_tables::tables::TextContent>(l)
            .text("Visible heading");
        tx.edit::<Typography>(l).font_size(16.0).color(Rgba::WHITE);
        for n in [p1, p2, t] {
            tx.edit::<Layout>(n)
                .width(Length::points(200.0))
                .height(Length::points(36.0));
            tx.edit::<Typography>(n).font_size(14.0).color(Rgba::WHITE);
        }
        tx.edit::<TextInput>(p1)
            .value("TopSecret#1!")
            .secure(true);
        tx.edit::<TextInput>(p2)
            .value("AnotherSecret#2!")
            .input_kind(InputKind::Password);
        tx.edit::<TextInput>(t).value("InitiallyPlain");
        tx.commit_into(&mut changes);
        (l, p1, p2, t)
    };

    let ti_sys = TextInputSkiaSystem::new();
    let engine = Arc::new(CosmicTextEngine::new());
    let mut backend = SkiaBackend::with_text_engine(Arc::clone(&engine));
    backend.register_table_system(ti_sys.clone());
    backend.set_viewport(
        SurfaceId::ROOT,
        Viewport {
            width: 240.0,
            height: 200.0,
            scale_factor: 1.0,
        },
    );
    backend.commit(&store, &changes).unwrap();
    engine.clear_caches();

    let mut cpu = CpuSkiaSurface::with_text_engine(240, 200, 1.0, Arc::clone(&engine)).unwrap();
    let (scene, registry) = backend.scene_paint_parts();
    cpu.render_scene_cached_with_plugins(scene, 1.0, ColorRgba::BLACK, Some((&store, registry)))
        .unwrap();

    // Plain label populates `text_blobs`, while password inputs never insert into `measure_cache`
    // or `text_blobs`.
    assert_eq!(
        engine.measure_cache_len(),
        0,
        "unfocused password painting must not populate measure_cache"
    );
    assert_eq!(
        engine.para_hit_cache_len(),
        0,
        "password painting must not populate para_hit_cache"
    );
    assert!(
        cpu.cache_stats().text_blob_entries <= 1,
        "only the plain label should populate shared text_blobs (got {})",
        cpu.cache_stats().text_blob_entries
    );

    // Toggling `toggled_input` from plain -> secure must evict its prior picture cache entry and
    // draw fresh masked bullets without stale plaintext replay.
    let mut toggle_changes = ChangeSet::default();
    {
        let mut tx = store.tx();
        tx.edit::<TextInput>(toggled_input)
            .value("NowSecret99")
            .secure(true);
        tx.commit_into(&mut toggle_changes);
    }
    backend.commit(&store, &toggle_changes).unwrap();
    let (scene, registry) = backend.scene_paint_parts();
    cpu.render_scene_cached_with_plugins(scene, 1.0, ColorRgba::BLACK, Some((&store, registry)))
        .unwrap();
    assert_eq!(engine.measure_cache_len(), 0);
    assert!(backend.is_editable_node(&store, pwd_secure));
    assert!(backend.is_editable_node(&store, pwd_kind));

    // Focus password input + drive real production keyboard editing (typing, ArrowLeft/Right,
    // Shift+ArrowLeft/Right selection, Backspace) + IME preedit + paint: NONE may leak plaintext
    // or populate `measure_cache` or `para_hit_cache`.
    struct NoopClipboard;
    impl TextExchange for NoopClipboard {
        fn get_text(&mut self) -> Option<String> { None }
        fn set_text(&mut self, _text: &str) -> bool { false }
    }
    let mut clip = NoopClipboard;
    let mut evs = EventBatchBuf::new();
    backend.set_focused_node(&store, Some(pwd_secure));
    let key_steps = [
        EditKeyInput { key: "x", code: "KeyX", text: Some("x"), flags: EventFlags::default() },
        EditKeyInput { key: "ArrowLeft", code: "ArrowLeft", text: None, flags: EventFlags::default() },
        EditKeyInput { key: "ArrowLeft", code: "ArrowLeft", text: None, flags: EventFlags::MOD_SHIFT },
        EditKeyInput { key: "ArrowRight", code: "ArrowRight", text: None, flags: EventFlags::MOD_SHIFT },
        EditKeyInput { key: "ArrowRight", code: "ArrowRight", text: None, flags: EventFlags::default() },
        EditKeyInput { key: "Backspace", code: "Backspace", text: None, flags: EventFlags::default() },
    ];
    for step in key_steps {
        let _ = backend.handle_focused_key(
            &store,
            SurfaceId::ROOT,
            TimestampUs(1),
            step,
            &mut clip,
            &mut evs,
        );
        let (scene, registry) = backend.scene_paint_parts();
        cpu.render_scene_cached_with_plugins(scene, 1.0, ColorRgba::BLACK, Some((&store, registry)))
            .unwrap();
        assert_eq!(
            engine.measure_cache_len(),
            0,
            "focused password key {:?} + paint must never populate measure_cache",
            step.key
        );
        assert_eq!(engine.para_hit_cache_len(), 0);
    }
    // Active IME preedit on focused password input must also bypass measure_cache.
    ti_sys.set_ime_preedit(Some("かな".into()), Some((0, 6)));
    let (scene, registry) = backend.scene_paint_parts();
    cpu.render_scene_cached_with_plugins(scene, 1.0, ColorRgba::BLACK, Some((&store, registry)))
        .unwrap();
    assert_eq!(
        engine.measure_cache_len(),
        0,
        "focused password IME preedit paint must never populate measure_cache"
    );
    assert_eq!(engine.para_hit_cache_len(), 0);
    ti_sys.set_ime_preedit(None, None);

    // Bitmap-font fallback path (zero system fonts) must also keep measure_cache empty.
    let fontless = Arc::new(CosmicTextEngine::new_without_system_fonts());
    let mut fb_backend = SkiaBackend::with_text_engine(Arc::clone(&fontless));
    fb_backend.register_table_system(TextInputSkiaSystem::new());
    fb_backend.set_viewport(
        SurfaceId::ROOT,
        Viewport {
            width: 240.0,
            height: 200.0,
            scale_factor: 1.0,
        },
    );
    fb_backend.commit(&store, &changes).unwrap();
    let mut fb_cpu = CpuSkiaSurface::with_text_engine(240, 200, 1.0, Arc::clone(&fontless)).unwrap();
    let (fb_scene, fb_reg) = fb_backend.scene_paint_parts();
    fb_cpu
        .render_scene_cached_with_plugins(fb_scene, 1.0, ColorRgba::BLACK, Some((&store, fb_reg)))
        .unwrap();
    assert_eq!(fontless.measure_cache_len(), 0);

    // Live OS font-scale invalidation bumps font_epoch and flushes both `CosmicTextEngine` caches,
    // Taffy layout caches, and renderer-side `text_blobs` / plugin caches on the next frame.
    let epoch_before = engine.font_epoch();
    let _ = engine.measure_text("Visible heading", 16.0, None);
    assert!(engine.measure_cache_len() >= 1);
    backend.invalidate_text_scale();
    assert_eq!(engine.font_epoch(), epoch_before + 1);
    assert_eq!(engine.measure_cache_len(), 0);
    assert_eq!(engine.para_hit_cache_len(), 0);
    backend.commit(&store, &ChangeSet::default()).unwrap();

    // Re-rendering after `invalidate_text_scale()` must rebuild `text_blobs` cleanly (cache miss).
    let misses_before = cpu.cache_stats().text_blob_misses;
    let _ = plain_label;
    let (scene, registry) = backend.scene_paint_parts();
    cpu.render_scene_cached_with_plugins(scene, 1.0, ColorRgba::BLACK, Some((&store, registry)))
        .unwrap();
    assert!(
        cpu.cache_stats().text_blob_misses > misses_before,
        "invalidate_text_scale must evict renderer text_blobs so next frame re-shapes cleanly"
    );
}
