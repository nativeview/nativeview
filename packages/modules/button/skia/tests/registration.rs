//! Registration test of `nativeview-button-skia`, plus a zero-allocation guard on its lookup.

use std::hint::black_box;

use nativeview_backend_skia::SkiaTableRegistry;
use nativeview_button::Button;
use nativeview_store::NvTable;
use nativeview_test_support::count_allocs;

nativeview_test_support::install_counting_allocator!();

#[test]
fn register_installs_the_button_table_system() {
    let (_, probe) = count_allocs(|| black_box(Box::new(1u8)));
    assert!(probe >= 1, "CountingAlloc positive control must observe >= 1 allocation");

    let mut registry = SkiaTableRegistry::new();
    nativeview_button_skia::register(&mut registry);
    assert_eq!(registry.retained().iter().len(), 1);
    let system = registry
        .retained()
        .get(Button::slot())
        .expect("the button skia leaf is registered");
    assert_eq!(system.slot(), Button::slot());

    let (found, allocs) =
        count_allocs(|| (0..64).all(|_| registry.retained().get(black_box(Button::slot())).is_some()));
    assert!(found);
    assert_eq!(allocs, 0, "table-system lookup must make 0 heap allocations");
}
