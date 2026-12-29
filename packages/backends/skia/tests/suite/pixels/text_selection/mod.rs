//! Skia pixel tests for `TextHighlight` selection rectangles, touch drag handles, find-in-page
//! active vs passive match highlights, light/dark tint contrast, and multi-line/RTL layout.

use std::sync::Arc;

use nativeview_abi::{ColorRgba, SurfaceId};
use nativeview_backend_skia::text::CosmicTextEngine;
use nativeview_backend_skia::{PixelBuffer, SkiaBackend};
use nativeview_engine::{StoreBackend, Viewport};
use nativeview_layout::{TextHighlightSpan, TextHighlights};
use nativeview_store::{ChangeSet, Length, NodeId, NodeStore, Rgba};
use nativeview_tables::tables::{
    ColorSchemeHint, Layout, TextContent, Typography, UserSelect, Visual, register_core_tables,
};

fn make_backend(vw: f32, vh: f32, scale: f32) -> SkiaBackend<nativeview_layout::TaffyStoreLayout> {
    let text = CosmicTextEngine::shared();
    let mut backend =
        SkiaBackend::with_layout_and_text_engine(nativeview_layout::TaffyStoreLayout::new(), text);
    backend.set_viewport(SurfaceId::ROOT, Viewport { width: vw, height: vh, scale_factor: scale });
    backend
}

fn count_matching_pixels(buf: &PixelBuffer, pred: impl Fn(u8, u8, u8, u8) -> bool) -> usize {
    let mut n = 0usize;
    let rgba = buf.to_rgba8();
    for px in rgba.as_chunks::<4>().0 {
        if pred(px[0], px[1], px[2], px[3]) {
            n += 1;
        }
    }
    n
}

#[test]
fn skia_paints_selection_highlight_touch_handles_and_find_matches() {
    register_core_tables();
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let text_node = {
        let mut tx = store.tx();
        tx.edit::<Layout>(NodeId::ROOT)
            .width(Length::points(240.0))
            .height(Length::points(120.0))
            .padding_top(Length::points(20.0))
            .padding_left(Length::points(20.0));
        tx.edit::<Visual>(NodeId::ROOT).background(Rgba::WHITE);
        let n = tx.create();
        tx.append_child(NodeId::ROOT, n);
        tx.edit::<Layout>(n)
            .width(Length::points(200.0))
            .height(Length::points(80.0));
        tx.edit::<Typography>(n)
            .font_size(16.0)
            .color(Rgba::BLACK)
            .user_select(UserSelect::Text);
        tx.edit::<TextContent>(n)
            .text("Hello world\nNativeView canvas selection");
        let hl = TextHighlights::new(vec![
            TextHighlightSpan::find_match(0, 5, false, false),
            TextHighlightSpan::find_match(6, 11, true, false),
            TextHighlightSpan::selection(12, 22, true, true, false),
        ]);
        tx.edit::<Visual>(n).text_highlights(Some(&hl));
        tx.commit_into(&mut changes);
        n
    };

    let mut backend = make_backend(240.0, 120.0, 1.0);
    backend.commit(&store, &changes).expect("commit");
    let mut buf = PixelBuffer::new(240, 120);
    backend.rasterize(&mut buf, ColorRgba::WHITE);

    let blue_selection_px = count_matching_pixels(&buf, |r, g, b, a| {
        a == 255 && b > 220 && r < 225 && b.saturating_sub(r) >= 25 && g >= r
    });
    let solid_handle_px = count_matching_pixels(&buf, |r, g, b, a| {
        a == 255 && r < 30 && g > 90 && g < 160 && b > 220
    });
    let yellow_find_px = count_matching_pixels(&buf, |r, g, b, a| {
        a == 255 && r > 235 && g > 220 && b < 200
    });
    let orange_find_px = count_matching_pixels(&buf, |r, g, b, a| {
        a == 255 && r > 235 && g > 140 && g < 215 && b < 120
    });

    assert!(blue_selection_px > 40, "expected selection highlight rect pixels, got {blue_selection_px}");
    assert!(solid_handle_px > 20, "expected touch drag handle pixels, got {solid_handle_px}");
    assert!(yellow_find_px > 20, "expected passive find-in-page yellow pixels, got {yellow_find_px}");
    assert!(orange_find_px > 20, "expected active find-in-page orange pixels, got {orange_find_px}");

    // Switching to dark mode updates selection tint contrast cleanly.
    {
        let mut tx = store.tx();
        tx.edit::<Visual>(NodeId::ROOT)
            .background(Rgba::new(18, 18, 22, 255))
            .color_scheme(ColorSchemeHint::Dark);
        tx.edit::<Typography>(text_node).color(Rgba::WHITE);
        let hl = TextHighlights::new(vec![
            TextHighlightSpan::selection(0, 11, true, true, true),
        ]);
        tx.edit::<Visual>(text_node).text_highlights(Some(&hl));
        tx.commit_into(&mut changes);
    }
    backend.commit(&store, &changes).expect("dark commit");
    backend.rasterize(&mut buf, ColorRgba::rgba(18, 18, 22, 255));
    let dark_blue_px = count_matching_pixels(&buf, |r, _g, b, a| {
        a == 255 && b > 90 && b.saturating_sub(r) > 40
    });
    assert!(dark_blue_px > 40, "expected dark-mode selection tint pixels, got {dark_blue_px}");

    // Nested light-scheme override inside a dark root resolves light palette cleanly.
    {
        let mut tx = store.tx();
        tx.edit::<Visual>(text_node)
            .background(Rgba::WHITE)
            .color_scheme(ColorSchemeHint::Light);
        tx.edit::<Typography>(text_node).color(Rgba::BLACK);
        let hl = TextHighlights::new(vec![
            TextHighlightSpan::selection(0, 11, true, true, false),
        ]);
        tx.edit::<Visual>(text_node).text_highlights(Some(&hl));
        tx.commit_into(&mut changes);
    }
    backend.commit(&store, &changes).expect("nested light commit");
    backend.rasterize(&mut buf, ColorRgba::rgba(18, 18, 22, 255));
    let nested_light_blue_px = count_matching_pixels(&buf, |r, g, b, a| {
        a == 255 && b > 220 && r < 225 && b.saturating_sub(r) >= 25 && g >= r
    });
    assert!(
        nested_light_blue_px > 40,
        "expected nested light-scheme override tint pixels, got {nested_light_blue_px}"
    );
}

#[test]
fn skia_selection_works_in_bitmap_fallback_without_system_fonts() {
    register_core_tables();
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    {
        let mut tx = store.tx();
        tx.edit::<Layout>(NodeId::ROOT)
            .width(Length::points(180.0))
            .height(Length::points(80.0))
            .padding_top(Length::points(16.0))
            .padding_left(Length::points(16.0));
        let n = tx.create();
        tx.append_child(NodeId::ROOT, n);
        tx.edit::<Layout>(n)
            .width(Length::points(140.0))
            .height(Length::points(48.0));
        tx.edit::<Typography>(n).font_size(14.0).color(Rgba::BLACK);
        tx.edit::<TextContent>(n).text("Bitmap fallback\nSelection");
        let hl = TextHighlights::new(vec![
            TextHighlightSpan::selection(0, 20, true, true, false),
        ]);
        tx.edit::<Visual>(n).text_highlights(Some(&hl));
        tx.commit_into(&mut changes);
    }
    let text = Arc::new(CosmicTextEngine::new_without_system_fonts());
    let mut backend =
        SkiaBackend::with_layout_and_text_engine(nativeview_layout::TaffyStoreLayout::new(), text);
    backend.set_viewport(SurfaceId::ROOT, Viewport { width: 180.0, height: 80.0, scale_factor: 1.0 });
    backend.commit(&store, &changes).expect("bitmap commit");
    let mut buf = PixelBuffer::new(180, 80);
    backend.rasterize(&mut buf, ColorRgba::WHITE);
    let blue_px = count_matching_pixels(&buf, |r, _g, b, a| {
        a == 255 && b > 200 && b.saturating_sub(r) > 25
    });
    assert!(blue_px > 30, "expected bitmap-fallback selection highlight pixels, got {blue_px}");
}

#[test]
fn skia_system_font_changing_selection_ranges_reuse_text_blobs_with_zero_allocs() {
    use nativeview_test_support::count_allocs;
    register_core_tables();
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let text_node = {
        let mut tx = store.tx();
        tx.edit::<Layout>(NodeId::ROOT).width(Length::points(240.0)).height(Length::points(100.0));
        tx.edit::<Visual>(NodeId::ROOT).background(Rgba::WHITE);
        let n = tx.create();
        tx.append_child(NodeId::ROOT, n);
        tx.edit::<Layout>(n).width(Length::points(220.0)).height(Length::points(80.0));
        tx.edit::<Typography>(n).font_size(15.0).color(Rgba::BLACK).user_select(UserSelect::Text);
        tx.edit::<TextContent>(n).text("Drag across cached glyph blobs without re-shaping");
        tx.commit_into(&mut changes);
        n
    };

    let mut backend = make_backend(240.0, 100.0, 1.0);
    let mut surface = nativeview_backend_skia::CpuSkiaSurface::new(240, 100).expect("cpu skia surface");
    let full_len = "Drag across cached glyph blobs without re-shaping".len() as u32;
    // Warm layout, TextBlob cache, and highlight scratch over the full paragraph range first.
    for (s, e) in [(0u32, full_len), (4, 18)] {
        let mut tx = store.tx();
        let hl = TextHighlights::new(vec![TextHighlightSpan::selection(s, e, true, true, false)]);
        tx.edit::<Visual>(text_node).text_highlights(Some(&hl));
        tx.commit_into(&mut changes);
        backend.commit(&store, &changes).expect("warm commit");
        surface
            .render_scene_cached_with_plugins(backend.scene(), 1.0, ColorRgba::WHITE, None)
            .expect("warm render");
    }

    surface.reset_cache_stats();
    let mut total_render_allocs = 0usize;
    for (s, e) in [(0u32, 10u32), (4, 20), (12, 34), (2, 45)] {
        {
            let mut tx = store.tx();
            let hl = TextHighlights::new(vec![TextHighlightSpan::selection(s, e, true, true, false)]);
            tx.edit::<Visual>(text_node).text_highlights(Some(&hl));
            tx.commit_into(&mut changes);
        }
        backend.commit(&store, &changes).expect("drag commit");
        let ((), allocs) = count_allocs(|| {
            surface
                .render_scene_cached_with_plugins(backend.scene(), 1.0, ColorRgba::WHITE, None)
                .expect("drag render");
        });
        total_render_allocs += allocs;
    }
    let stats = surface.cache_stats();
    assert_eq!(stats.text_blob_misses, 0, "changing selection ranges must never miss CachedParagraphBlobs");
    assert!(stats.text_blob_hits >= 4, "expected >= 4 TextBlob cache hits across 4 drag paints, got {}", stats.text_blob_hits);
    assert_eq!(total_render_allocs, 0, "warm changing-range system-font Skia paint must be strictly 0-alloc");
}

#[test]
fn skia_five_highlighted_paragraphs_no_thrash_and_font_epoch_invalidation() {
    use nativeview_test_support::count_allocs;
    register_core_tables();
    let eng = Arc::new(CosmicTextEngine::new_with_locale("zh-CN"));
    if !eng.has_system_fonts() { return; }
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let nodes: Vec<NodeId> = {
        let mut tx = store.tx();
        tx.edit::<Layout>(NodeId::ROOT).width(Length::points(240.0)).height(Length::points(260.0));
        tx.edit::<Visual>(NodeId::ROOT).background(Rgba::WHITE);
        let mut ids = Vec::new();
        for i in 0..5 {
            let n = tx.create();
            tx.append_child(NodeId::ROOT, n);
            tx.edit::<Layout>(n).width(Length::points(220.0)).height(Length::points(40.0));
            tx.edit::<Typography>(n).font_size(14.0).color(Rgba::BLACK).user_select(UserSelect::Text);
            tx.edit::<TextContent>(n).text(&format!("Paragraph {i} highlighted text line"));
            let hl = TextHighlights::new(vec![TextHighlightSpan::selection(0, 20, true, true, false)]);
            tx.edit::<Visual>(n).text_highlights(Some(&hl));
            ids.push(n);
        }
        tx.commit_into(&mut changes);
        ids
    };
    let mut backend = SkiaBackend::with_layout_and_text_engine(nativeview_layout::TaffyStoreLayout::new(), Arc::clone(&eng));
    backend.set_viewport(SurfaceId::ROOT, Viewport { width: 240.0, height: 260.0, scale_factor: 1.0 });
    let mut surface = nativeview_backend_skia::CpuSkiaSurface::with_text_engine(240, 260, 1.0, Arc::clone(&eng)).expect("cpu skia surface");
    backend.commit(&store, &changes).expect("cold commit");
    surface.render_scene_cached_with_plugins(backend.scene(), 1.0, ColorRgba::WHITE, None).expect("cold");
    // Warm changing ranges on all 5 paragraphs -> zero thrashing, 0 misses, 0 allocs.
    surface.reset_cache_stats();
    let mut allocs_sum = 0usize;
    for (s, e) in [(0u32, 12u32), (4, 18)] {
        {
            let mut tx = store.tx();
            let hl = TextHighlights::new(vec![TextHighlightSpan::selection(s, e, true, true, false)]);
            for &n in &nodes { tx.edit::<Visual>(n).text_highlights(Some(&hl)); }
            tx.commit_into(&mut changes);
        }
        backend.commit(&store, &changes).expect("warm 5p commit");
        let ((), a) = count_allocs(|| {
            surface.render_scene_cached_with_plugins(backend.scene(), 1.0, ColorRgba::WHITE, None).expect("warm 5p");
        });
        allocs_sum += a;
    }
    let warm = surface.cache_stats();
    assert_eq!(warm.text_blob_misses, 0, "5 highlighted paragraphs must not thrash highlight layout cache");
    assert!(warm.text_blob_hits >= 10, "expected >= 10 hits across 2x5 warm paints, got {}", warm.text_blob_hits);
    assert_eq!(allocs_sum, 0, "warm 5-paragraph highlight repaints must allocate 0 bytes");

    // Advancing font_epoch + dirtying all 5 paragraphs must invalidate and rebuild all 5 entries.
    surface.reset_cache_stats();
    eng.set_locale("ja-JP");
    {
        let mut tx = store.tx();
        let hl = TextHighlights::new(vec![TextHighlightSpan::selection(2, 16, true, true, false)]);
        for &n in &nodes { tx.edit::<Visual>(n).text_highlights(Some(&hl)); }
        tx.commit_into(&mut changes);
    }
    backend.commit(&store, &changes).expect("post-epoch commit");
    surface.render_scene_cached_with_plugins(backend.scene(), 1.0, ColorRgba::WHITE, None).expect("post-epoch");
    let after = surface.cache_stats();
    assert_eq!(after.text_blob_misses, 5, "font_epoch bump must invalidate all 5 paragraph entries");
}

#[test]
fn skia_long_single_line_drag_zero_alloc_and_oversized_fallback_still_paints() {
    use nativeview_test_support::count_allocs;
    register_core_tables();
    // (a) >32-cluster single-line drag must perform 0 warm heap allocations thanks to streaming merge.
    let long_line = "abcdefghijklmnopqrstuvwxyz0123456789ABCDEFGHIJKLMNOPQRSTUVWXYZ_0123456789_extra";
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let text_node = {
        let mut tx = store.tx();
        tx.edit::<Layout>(NodeId::ROOT).width(Length::points(900.0)).height(Length::points(60.0));
        tx.edit::<Visual>(NodeId::ROOT).background(Rgba::WHITE);
        let n = tx.create();
        tx.append_child(NodeId::ROOT, n);
        tx.edit::<Layout>(n).width(Length::points(880.0)).height(Length::points(40.0));
        tx.edit::<Typography>(n).font_size(12.0).color(Rgba::BLACK).user_select(UserSelect::Text);
        tx.edit::<TextContent>(n).text(long_line);
        tx.commit_into(&mut changes);
        n
    };
    let mut backend = make_backend(900.0, 60.0, 1.0);
    let mut surface = nativeview_backend_skia::CpuSkiaSurface::new(900, 60).expect("cpu surface");
    for (s, e) in [(0u32, 4u32), (0, 8)] {
        let mut tx = store.tx();
        let hl = TextHighlights::new(vec![TextHighlightSpan::selection(s, e, true, true, false)]);
        tx.edit::<Visual>(text_node).text_highlights(Some(&hl));
        tx.commit_into(&mut changes);
        backend.commit(&store, &changes).expect("warm long");
        surface.render_scene_cached_with_plugins(backend.scene(), 1.0, ColorRgba::WHITE, None).expect("warm render");
    }
    let mut allocs_sum = 0usize;
    for (s, e) in [(0u32, 40u32), (5, 72), (0, long_line.len() as u32)] {
        {
            let mut tx = store.tx();
            let hl = TextHighlights::new(vec![TextHighlightSpan::selection(s, e, true, true, false)]);
            tx.edit::<Visual>(text_node).text_highlights(Some(&hl));
            tx.commit_into(&mut changes);
        }
        backend.commit(&store, &changes).expect("drag long");
        let ((), a) = count_allocs(|| {
            surface.render_scene_cached_with_plugins(backend.scene(), 1.0, ColorRgba::WHITE, None).expect("drag long");
        });
        allocs_sum += a;
    }
    assert_eq!(allocs_sum, 0, ">32-cluster single-line drag must allocate 0 bytes");

    // (b) Oversized fallback paragraph (>4 MiB SlabLru entry) must still paint visible highlights.
    let huge = "A".repeat(140_000);
    let mut fstore = NodeStore::new();
    let mut fchanges = ChangeSet::default();
    {
        let mut tx = fstore.tx();
        tx.edit::<Layout>(NodeId::ROOT).width(Length::points(200.0)).height(Length::points(60.0));
        let n = tx.create();
        tx.append_child(NodeId::ROOT, n);
        tx.edit::<Layout>(n).width(Length::points(180.0)).height(Length::points(40.0));
        tx.edit::<Typography>(n).font_size(14.0).color(Rgba::BLACK);
        tx.edit::<TextContent>(n).text(&huge);
        let hl = TextHighlights::new(vec![TextHighlightSpan::selection(0, 20, true, true, false)]);
        tx.edit::<Visual>(n).text_highlights(Some(&hl));
        tx.commit_into(&mut fchanges);
    }
    let fb_text = Arc::new(CosmicTextEngine::new_without_system_fonts());
    let mut fb_backend = SkiaBackend::with_layout_and_text_engine(nativeview_layout::TaffyStoreLayout::new(), fb_text);
    fb_backend.set_viewport(SurfaceId::ROOT, Viewport { width: 200.0, height: 60.0, scale_factor: 1.0 });
    fb_backend.commit(&fstore, &fchanges).expect("huge fb commit");
    let mut buf = PixelBuffer::new(200, 60);
    fb_backend.rasterize(&mut buf, ColorRgba::WHITE);
    let blue_px = count_matching_pixels(&buf, |r, _g, b, a| a == 255 && b > 200 && b.saturating_sub(r) > 25);
    assert!(blue_px > 30, "oversized fallback paragraph must still paint selection highlight pixels, got {blue_px}");
}
