//! Unit tests for `nativeview-canvas-tui`: canonical 96x96 parity fixture, recorded `DrawList`,
//! `DirectCanvasRegistry` closures, nested clip rects, generation invalidation, and Kitty `U=1` +
//! HalfBlock output.

use nativeview_abi::ColorRgba;
use nativeview_backend_tui::{RasterProtocol, TermColor, TuiBackend};
use nativeview_canvas::parity::{canonical_parity_96x96_draw_list, verify_canonical_parity_96x96};
use nativeview_canvas::{
    Canvas, CanvasPainter, DirectCanvasRegistry, DrawListRecorder, GuardedPainter,
};
use nativeview_engine::StoreBackend;
use nativeview_store::{ChangeSet, Length, NodeId, NodeStore};
use nativeview_tables::tables::Layout;
use tiny_skia::{Color, Pixmap};

use super::*;

#[test]
fn canonical_96x96_parity_fixture_passes_on_tiny_skia_sink() {
    let dl = canonical_parity_96x96_draw_list();
    let mut pm = Pixmap::new(96, 96).expect("96x96 pixmap");
    pm.fill(Color::TRANSPARENT);
    {
        let sink = TinySkiaCanvasSink::new(pm.as_mut(), 96.0, 96.0);
        let mut guarded = GuardedPainter::new(sink);
        dl.replay(&mut guarded);
    }
    let mut straight = vec![0u8; 96 * 96 * 4];
    nativeview_backend_tui::unpremultiply_rgba_into(pm.data(), &mut straight);
    verify_canonical_parity_96x96(
        |x, y| {
            let off = ((y * 96 + x) * 4) as usize;
            [
                straight[off],
                straight[off + 1],
                straight[off + 2],
                straight[off + 3],
            ]
        },
        4,
    )
    .expect("canonical 96x96 parity");
}

#[test]
fn recorded_draw_list_and_generation_bump_render_and_invalidate() {
    let mut rec1 = DrawListRecorder::new();
    rec1.clear(ColorRgba::rgb(220, 40, 40));
    let dl1 = rec1.finish();

    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let node = {
        let mut tx = store.tx();
        tx.edit::<Layout>(NodeId::ROOT)
            .width(Length::points(12.0 * 8.0))
            .height(Length::points(6.0 * 16.0));
        let n = tx.create();
        tx.set_children(NodeId::ROOT, &[n]);
        tx.edit::<Layout>(n)
            .width(Length::points(8.0 * 8.0))
            .height(Length::points(4.0 * 16.0));
        tx.edit::<Canvas>(n)
            .draw_list_ephemeral(&dl1)
            .generation(1);
        tx.commit_into(&mut changes);
        n
    };

    let mut backend = TuiBackend::new(12, 6);
    register_on(&mut backend);
    backend.commit(&store, &changes).expect("commit");

    let c1 = backend.grid().get(2, 1).expect("cell");
    assert!(
        c1.fg == TermColor::Rgb(220, 40, 40) || c1.bg == TermColor::Rgb(220, 40, 40),
        "expected red canvas cell: {c1:?}"
    );

    // Swap draw list and bump generation -> updates rendered color to green.
    let mut rec2 = DrawListRecorder::new();
    rec2.clear(ColorRgba::rgb(30, 210, 80));
    let dl2 = rec2.finish();
    let mut changes2 = ChangeSet::default();
    {
        let mut tx = store.tx();
        tx.edit::<Canvas>(node)
            .draw_list_ephemeral(&dl2)
            .generation(2);
        tx.commit_into(&mut changes2);
    }
    backend.commit(&store, &changes2).expect("commit 2");
    let c2 = backend.grid().get(2, 1).expect("cell 2");
    assert!(
        c2.fg == TermColor::Rgb(30, 210, 80) || c2.bg == TermColor::Rgb(30, 210, 80),
        "expected green canvas cell after generation bump: {c2:?}"
    );
}

#[test]
fn direct_canvas_registry_and_kitty_placeholders_work() {
    let direct = DirectCanvasRegistry::new();
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let _node = {
        let mut tx = store.tx();
        tx.edit::<Layout>(NodeId::ROOT)
            .width(Length::points(12.0 * 8.0))
            .height(Length::points(6.0 * 16.0));
        let n = tx.create();
        tx.set_children(NodeId::ROOT, &[n]);
        tx.edit::<Layout>(n)
            .width(Length::points(8.0 * 8.0))
            .height(Length::points(4.0 * 16.0));
        direct.bind(&mut tx, n, |p: &mut dyn CanvasPainter, sz| {
            p.clear(ColorRgba::rgb(16, 24, 48));
            p.clip_rect(0.0, 0.0, sz.width * 0.5, sz.height);
            p.fill_rect(0.0, 0.0, sz.width, sz.height, ColorRgba::rgb(250, 204, 21));
            p.restore_clip();
        });
        tx.commit_into(&mut changes);
        n
    };

    let mut backend = TuiBackend::new(12, 6);
    register_on_with_direct(&mut backend, direct);
    backend.commit(&store, &changes).expect("commit");

    // Left half is clipped yellow, right half stays navy background.
    let left = backend.grid().get(1, 1).expect("left cell");
    let right = backend.grid().get(6, 1).expect("right cell");
    assert!(
        left.fg == TermColor::Rgb(250, 204, 21) || left.bg == TermColor::Rgb(250, 204, 21),
        "expected clipped yellow on left: {left:?}"
    );
    assert!(
        right.fg == TermColor::Rgb(16, 24, 48) || right.bg == TermColor::Rgb(16, 24, 48),
        "expected navy unclipped on right: {right:?}"
    );

    // Kitty U=1 upload + placeholders.
    backend.set_raster_protocol(RasterProtocol::KittyDirect);
    backend.paint_with_store(&store);
    let mut ansi = Vec::new();
    backend.flush(None, &mut ansi);
    let out = String::from_utf8_lossy(&ansi);
    assert!(out.contains("\x1b_Ga=T") && out.contains("U=1"));
    assert!(out.contains('\u{10EEEE}'));
}

#[test]
fn direct_canvas_callback_does_not_hold_pool_mutex() {
    let direct = DirectCanvasRegistry::new();
    let sys = CanvasTuiSystem::with_direct(direct.clone());
    let pool_probe = Arc::clone(&sys.pool);
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let _node = {
        let mut tx = store.tx();
        tx.edit::<Layout>(NodeId::ROOT)
            .width(Length::points(8.0 * 8.0))
            .height(Length::points(4.0 * 16.0));
        let n = tx.create();
        tx.set_children(NodeId::ROOT, &[n]);
        tx.edit::<Layout>(n)
            .width(Length::points(6.0 * 8.0))
            .height(Length::points(2.0 * 16.0));
        direct.bind(&mut tx, n, move |p: &mut dyn CanvasPainter, _sz| {
            assert!(
                pool_probe.try_lock().is_ok(),
                "CanvasTuiSystem::pool must not be locked during DirectCanvasRegistry::paint"
            );
            p.clear(ColorRgba::rgb(32, 64, 96));
        });
        tx.commit_into(&mut changes);
        n
    };

    let mut backend = TuiBackend::new(8, 4);
    backend.register_table_system(sys);
    backend.commit(&store, &changes).expect("commit");
}
