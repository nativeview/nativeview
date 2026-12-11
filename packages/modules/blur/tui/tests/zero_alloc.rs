//! Non-vacuous zero-allocation steady-state guard for `nativeview-blur-tui`.

use std::hint::black_box;

use nativeview_backend_tui::TuiBackend;
use nativeview_blur::{BlurMaterial, BlurSurface};
use nativeview_engine::StoreBackend;
use nativeview_store::{ChangeSet, Length, NodeId, NodeStore, Rgba};
use nativeview_tables::tables::{Layout, Position, Visual};
use nativeview_test_support::{measure_allocs, AllocStats};

nativeview_test_support::install_counting_allocator!();

#[test]
fn steady_state_blur_tui_paint_is_zero_alloc() {
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let blur_node;
    {
        let mut tx = store.tx();
        tx.edit::<Layout>(NodeId::ROOT)
            .width(Length::points(20.0 * 8.0))
            .height(Length::points(8.0 * 16.0));
        let bg = tx.create();
        tx.edit::<Layout>(bg)
            .position(Position::Absolute)
            .inset_left(Length::points(0.0))
            .inset_top(Length::points(0.0))
            .width(Length::points(20.0 * 8.0))
            .height(Length::points(8.0 * 16.0));
        tx.edit::<Visual>(bg).background(Rgba::rgb(40, 110, 210));

        blur_node = tx.create();
        tx.edit::<Layout>(blur_node)
            .position(Position::Absolute)
            .inset_left(Length::points(2.0 * 8.0))
            .inset_top(Length::points(1.0 * 16.0))
            .width(Length::points(16.0 * 8.0))
            .height(Length::points(6.0 * 16.0));
        tx.edit::<BlurSurface>(blur_node)
            .material(BlurMaterial::Regular)
            .intensity(0.8)
            .tint(Some(Rgba::new(255, 255, 255, 36)));

        tx.set_children(NodeId::ROOT, &[bg, blur_node]);
        tx.commit_into(&mut changes);
    }

    let mut backend = TuiBackend::new(20, 8);
    nativeview_blur_tui::register_on(&mut backend);
    backend.commit(&store, &changes).expect("warm commit");
    backend.paint_with_store(&store);
    let mut ansi = Vec::with_capacity(16_384);
    backend.flush(None, &mut ansi);

    // Warm one state mutation so ChangeSet scratch capacity is settled.
    {
        let mut tx = store.tx();
        tx.edit::<BlurSurface>(blur_node)
            .material(BlurMaterial::Thick)
            .intensity(0.3);
        tx.commit_into(&mut changes);
    }
    backend.paint_with_store(&store);
    ansi.clear();
    backend.flush(None, &mut ansi);

    let mut total_dirty = 0usize;
    let ((), AllocStats { allocs, bytes, .. }) = measure_allocs(|| {
        for step in 0..64usize {
            let (mat, inten) = if step % 2 == 0 {
                (BlurMaterial::UltraThin, 0.25)
            } else {
                (BlurMaterial::Thick, 1.0)
            };
            {
                let mut tx = store.tx();
                tx.edit::<BlurSurface>(blur_node)
                    .material(mat)
                    .intensity(inten);
                tx.commit_into(&mut changes);
            }
            backend.paint_with_store(&store);
            ansi.clear();
            total_dirty += black_box(backend.flush(None, &mut ansi));
        }
    });
    assert!(total_dirty > 0, "zero_alloc guard must flush non-zero dirty cells");
    assert_eq!(
        (allocs, bytes),
        (0, 0),
        "steady-state BlurTuiSystem paint+flush must not allocate"
    );
}
