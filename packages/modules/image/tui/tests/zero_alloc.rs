//! Zero-allocation steady-state paint & measure guard for `nativeview-image-tui`.

use std::hint::black_box;
use std::sync::Arc;

use nativeview_backend_tui::{RasterProtocol, TuiBackend};
use nativeview_engine::StoreBackend;
use nativeview_image::{encode_rgba_png, DecodeMode, Image, ImageCache, ImageFit, ImageSrc};
use nativeview_store::{ChangeSet, Length, NodeId, NodeStore, Rgba};
use nativeview_tables::tables::{AlignItems, FlexDirection, Layout, Visual};
use nativeview_test_support::{measure_allocs, AllocStats};

nativeview_test_support::install_counting_allocator!();

fn run_zero_alloc_check(protocol: RasterProtocol) {
    // Positive control: confirm CountingAlloc actually intercepts heap allocations.
    let (_, ctrl) = measure_allocs(|| {
        black_box(Box::new(0x1234_5678u64));
    });
    assert!(ctrl.allocs >= 1 && ctrl.bytes >= 8, "CountingAlloc control failed: {ctrl:?}");

    let png_a = encode_rgba_png(16, 8, &[48u8, 160, 224, 255].repeat(16 * 8)).expect("png a");
    let png_b = encode_rgba_png(12, 12, &[220u8, 80, 60, 255].repeat(12 * 12)).expect("png b");

    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let (img_a, badge) = {
        let mut tx = store.tx();
        tx.edit::<Layout>(NodeId::ROOT)
            .flex_direction(FlexDirection::Row)
            .align_items(AlignItems::FlexStart)
            .width(Length::points(24.0 * 8.0))
            .height(Length::points(6.0 * 16.0));
        // Two distinct images of different sizes (proves multi-node cache never thrashes/allocs),
        // plus one measured intrinsic image and one sibling whose bg toggles every frame so
        // `flush` always emits non-empty ANSI bytes (`dirty > 0`).
        let a = tx.create();
        tx.edit::<Layout>(a)
            .width(Length::points(10.0 * 8.0))
            .height(Length::points(4.0 * 16.0));
        tx.edit::<Image>(a)
            .src(Some(&ImageSrc::EncodedBytes(Arc::from(png_a))))
            .fit(ImageFit::Contain)
            .intrinsic_width(Some(32))
            .intrinsic_height(Some(16));

        let b = tx.create();
        tx.edit::<Image>(b)
            .src(Some(&ImageSrc::EncodedBytes(Arc::from(png_b))))
            .fit(ImageFit::Cover)
            .intrinsic_width(Some(48))
            .intrinsic_height(Some(32));

        let sib = tx.create();
        tx.edit::<Layout>(sib)
            .width(Length::points(4.0 * 8.0))
            .height(Length::points(2.0 * 16.0));
        tx.edit::<Visual>(sib).background(Rgba::rgb(20, 30, 40));

        tx.set_children(NodeId::ROOT, &[a, b, sib]);
        tx.commit_into(&mut changes);
        (a, sib)
    };

    let cache = Arc::new(ImageCache::new(16, 4 * 1024 * 1024));
    cache.set_decode_mode(DecodeMode::Sync);

    let mut backend = TuiBackend::new(24, 6);
    backend.set_raster_protocol(protocol);
    nativeview_image_tui::register_on_with_cache(&mut backend, cache);
    backend.commit(&store, &changes).expect("warm commit");
    let mut ansi = Vec::with_capacity(32_768);
    backend.flush(None, &mut ansi);

    // Warm two alternating sibling states so ChangeSet + compositor buffers stay at capacity.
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
        ansi.clear();
        backend.flush(None, &mut ansi);
    }
    let _ = img_a;

    let (total_dirty, AllocStats { allocs, bytes, .. }) = measure_allocs(|| {
        let mut dirty_sum = 0usize;
        for step in 0..16 {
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
        "steady-state multi-image ImageTuiSystem paint under {protocol:?} must not allocate"
    );
}

#[test]
fn steady_state_image_tui_paint_is_zero_alloc() {
    run_zero_alloc_check(RasterProtocol::default());
    run_zero_alloc_check(RasterProtocol::KittyDirect);
}
