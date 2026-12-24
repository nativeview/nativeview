//! Registration smoke test of `nativeview-media-picker-skia`, plus a zero-allocation guard on its lookup.

use std::hint::black_box;

use nativeview_backend_skia::SkiaTableRegistry;
use nativeview_store::NvTable;
use nativeview_test_support::count_allocs;
use nativeview_media_picker::MediaPicker;

nativeview_test_support::install_counting_allocator!();

#[test]
fn register_installs_the_media_picker_table_system() {
    let mut registry = SkiaTableRegistry::new();
    nativeview_media_picker_skia::register(&mut registry);
    assert_eq!(registry.retained().iter().len(), 1);
    let system = registry.retained().get(MediaPicker::slot()).expect("the media-picker skia leaf is registered");
    assert_eq!(system.slot(), MediaPicker::slot());

    let (found, allocs) = count_allocs(|| (0..64).all(|_| registry.retained().get(black_box(MediaPicker::slot())).is_some()));
    assert!(found);
    assert_eq!(allocs, 0, "table-system lookup must make 0 heap allocations");
}
