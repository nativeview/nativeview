use super::*;
use nativeview_backend_skia::{CpuSkiaSurface, GpuSurfaceBackend, PixelBuffer};
use nativeview_date_text::DateTextMode;
use nativeview_store::{ChangeSet, Rgba};
use skia_safe::Color;

nativeview_test_support::install_counting_allocator!();

#[test]
fn date_text_skia_paints_formatted_countdown_with_zero_allocs() {
    let mut store = NodeStore::new();
    let mut tx = store.tx();
    let n = tx.create();
    tx.edit::<DateText>(n)
        .start_epoch_s(1000)
        .target_epoch_s(1090)
        .mode(DateTextMode::BoundedCountdown);
    tx.set_children(NodeId::ROOT, &[n]);
    let mut changes = ChangeSet::default();
    tx.commit_into(&mut changes);

    let sys = DateTextSkiaSystem::with_fixed_now(1030);
    let mut surf = CpuSkiaSurface::new_with_scale(80, 24, 1.0).expect("cpu surface");
    surf.canvas().clear(Color::BLACK);
    let target = PluginCanvas::new(surf.canvas(), 80.0, 24.0, Rgba::WHITE);
    let (painted, allocs) = nativeview_test_support::count_allocs(|| sys.paint(&store, n, &target));
    assert!(painted);
    assert_eq!(allocs, 0, "date-text Skia paint must be 0-alloc");

    let mut buf = PixelBuffer::new(80, 24);
    surf.copy_to_pixel_buffer(&mut buf).expect("readback");
    let lit_pixels = (0..80u32)
        .flat_map(|x| (0..24u32).map(move |y| (x, y)))
        .filter(|&(x, y)| buf.get_rgb(x, y).is_some_and(|(r, g, b)| r > 200 && g > 200 && b > 200))
        .count();
    assert!(lit_pixels > 10, "expected visible white glyph pixels, got {lit_pixels}");
}

#[test]
fn date_text_skia_honors_typography_watches_slot_and_untruncated_long_fallback() {
    let long_fallback = format!("{}END", ".".repeat(70));
    let mut store = NodeStore::new();
    let mut tx = store.tx();
    let styled = tx.create();
    let long_fb_node = tx.create();
    tx.edit::<DateText>(styled)
        .target_epoch_s(1_709_215_509)
        .mode(DateTextMode::Date);
    tx.edit::<Typography>(styled)
        .font_size(14.0)
        .font_weight(700)
        .text_align(TableTextAlign::Center)
        .color(Rgba::rgb(255, 0, 0));
    tx.edit::<DateText>(long_fb_node)
        .mode(DateTextMode::Timer)
        .fallback(&long_fallback);
    tx.set_children(NodeId::ROOT, &[styled, long_fb_node]);
    let mut changes = ChangeSet::default();
    tx.commit_into(&mut changes);

    let sys = DateTextSkiaSystem::with_fixed_now(1000);
    assert!(sys.watched_slots().contains(Typography::slot()));
    assert!(!sys.is_time_varying(&store, styled), "static Date mode caches cleanly");
    assert!(!sys.is_time_varying(&store, long_fb_node), "static fallback caches cleanly");

    // Styled node honors Typography color (red) instead of inherited white text color.
    let mut surf = CpuSkiaSurface::new_with_scale(140, 28, 1.0).expect("cpu surface");
    surf.canvas().clear(Color::BLACK);
    let target = PluginCanvas::new(surf.canvas(), 140.0, 28.0, Rgba::WHITE);
    let (painted, allocs) = nativeview_test_support::count_allocs(|| sys.paint(&store, styled, &target));
    assert!(painted);
    assert_eq!(allocs, 0);
    let mut buf = PixelBuffer::new(140, 28);
    surf.copy_to_pixel_buffer(&mut buf).expect("readback");
    let red_pixels = (0..140u32)
        .flat_map(|x| (0..28u32).map(move |y| (x, y)))
        .filter(|&(x, y)| buf.get_rgb(x, y).is_some_and(|(r, g, b)| r > 200 && g < 40 && b < 40))
        .count();
    assert!(red_pixels > 10, "expected red Typography glyphs, got {red_pixels}");

    // > 64 B fallback borrows verbatim (zero truncation) and paints with 0 allocs onto a wide canvas.
    let mut wide = CpuSkiaSurface::new_with_scale(800, 20, 1.0).expect("wide cpu surface");
    wide.canvas().clear(Color::BLACK);
    let wide_target = PluginCanvas::new(wide.canvas(), 800.0, 20.0, Rgba::WHITE);
    let (fb_painted, fb_allocs) =
        nativeview_test_support::count_allocs(|| sys.paint(&store, long_fb_node, &wide_target));
    assert!(fb_painted);
    assert_eq!(fb_allocs, 0);
    let mut wide_buf = PixelBuffer::new(800, 20);
    wide.copy_to_pixel_buffer(&mut wide_buf).expect("readback");
    // Verify glyphs painted past x=500 (past 64 chars at ~8px/char -> proves "END" wasn't truncated!).
    let tail_lit = (500..800u32)
        .flat_map(|x| (0..20u32).map(move |y| (x, y)))
        .filter(|&(x, y)| wide_buf.get_rgb(x, y).is_some_and(|(r, g, b)| r > 200 && g > 200 && b > 200))
        .count();
    assert!(tail_lit > 10, "expected untruncated >64 B fallback tail pixels past x=500, got {tail_lit}");
}
