//! Zero-allocation steady-state paint & animation guard for `nativeview-shader-tui` (CPU path).

use std::hint::black_box;

use nativeview_backend_tui::{RasterProtocol, TuiBackend};
use nativeview_engine::StoreBackend;
use nativeview_shader::{ShaderPreset, ShaderView};
use nativeview_shader_tui::ShaderTuiSystem;
use nativeview_store::{ChangeSet, Length, NodeId, NodeStore, Rgba};
use nativeview_tables::tables::{FlexDirection, Layout, Visual};
use nativeview_test_support::{measure_allocs, AllocStats};

nativeview_test_support::install_counting_allocator!();

fn run_zero_alloc_check(protocol: RasterProtocol, animate: bool) {
    let (_, ctrl) = measure_allocs(|| {
        black_box(Box::new(0x55AA_55AAu64));
    });
    assert!(ctrl.allocs >= 1 && ctrl.bytes >= 8, "CountingAlloc control failed: {ctrl:?}");

    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let badge = {
        let mut tx = store.tx();
        tx.edit::<Layout>(NodeId::ROOT)
            .flex_direction(FlexDirection::Row)
            .width(Length::points(22.0 * 8.0))
            .height(Length::points(5.0 * 16.0));

        // Two shaders of DIFFERENT sizes (proves multi-node scratch pool never reallocates).
        let n1 = ShaderView::preset(ShaderPreset::AuroraGlow)
            .time_s(0.5)
            .animate(animate)
            .create(&mut tx);
        tx.edit::<Layout>(n1)
            .width(Length::points(8.0 * 8.0))
            .height(Length::points(4.0 * 16.0));

        let n2 = ShaderView::preset(ShaderPreset::RippleWave)
            .time_s(0.25)
            .animate(animate)
            .create(&mut tx);
        tx.edit::<Layout>(n2)
            .width(Length::points(10.0 * 8.0))
            .height(Length::points(5.0 * 16.0));

        let sib = tx.create();
        tx.edit::<Layout>(sib)
            .width(Length::points(4.0 * 8.0))
            .height(Length::points(2.0 * 16.0));
        tx.edit::<Visual>(sib).background(Rgba::rgb(20, 30, 40));

        tx.set_children(NodeId::ROOT, &[n1, n2, sib]);
        tx.commit_into(&mut changes);
        sib
    };

    let mut backend = TuiBackend::new(22, 5);
    backend.set_raster_protocol(protocol);
    if animate {
        backend.register_table_system(ShaderTuiSystem::new());
    } else {
        backend.register_table_system(ShaderTuiSystem::with_fixed_time(0.5));
    }
    backend.commit(&store, &changes).expect("warm commit");
    let mut ansi = Vec::with_capacity(32_768);
    backend.flush(None, &mut ansi);

    let mut c_even = ChangeSet::default();
    let mut c_odd = ChangeSet::default();
    for step in 0..2 {
        let mut tx = store.tx();
        let bg = if step == 0 {
            Rgba::rgb(40, 60, 80)
        } else {
            Rgba::rgb(80, 40, 60)
        };
        tx.edit::<Visual>(badge).background(bg);
        let cs = if step == 0 { &mut c_even } else { &mut c_odd };
        tx.commit_into(cs);
        backend.commit(&store, cs).expect("warm toggle");
        if animate {
            let _ = backend.advance_animations(&store, 0.12);
        }
        ansi.clear();
        backend.flush(None, &mut ansi);
    }

    let (total_dirty, AllocStats { allocs, bytes, .. }) = measure_allocs(|| {
        let mut dirty_sum = 0usize;
        for step in 0..12 {
            let cs = if step % 2 == 0 { &mut c_even } else { &mut c_odd };
            {
                let mut tx = store.tx();
                let bg = if step % 2 == 0 {
                    Rgba::rgb(40, 60, 80)
                } else {
                    Rgba::rgb(80, 40, 60)
                };
                tx.edit::<Visual>(badge).background(bg);
                tx.commit_into(cs);
            }
            backend.commit(&store, cs).expect("steady commit");
            if animate {
                assert!(backend.advance_animations(&store, 0.12));
            }
            ansi.clear();
            let d = backend.flush(None, &mut ansi);
            assert!(d > 0 && !ansi.is_empty(), "flush must emit dirty ANSI bytes");
            dirty_sum += d;
        }
        black_box(dirty_sum)
    });
    assert!(total_dirty > 0);
    assert_eq!(
        (allocs, bytes),
        (0, 0),
        "steady-state multi-shader ShaderTuiSystem paint (protocol={protocol:?}, animate={animate}) must not allocate"
    );
}

#[test]
fn steady_state_shader_tui_paint_is_zero_alloc() {
    run_zero_alloc_check(RasterProtocol::default(), false);
    #[cfg(not(feature = "wgpu"))]
    run_zero_alloc_check(RasterProtocol::default(), true);
    run_zero_alloc_check(RasterProtocol::KittyDirect, false);
}
