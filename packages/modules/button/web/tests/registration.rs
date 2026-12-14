//! Registration test of `nativeview-button-web`, plus a zero-allocation guard on its lookup.

use std::hint::black_box;

use nativeview_backend_web::WebTableRegistry;
use nativeview_button::{Button, Pressable};
use nativeview_store::NvTable;
use nativeview_test_support::count_allocs;

nativeview_test_support::install_counting_allocator!();

#[test]
fn register_installs_button_and_pressable_table_systems() {
    let (_, probe) = count_allocs(|| black_box(Box::new(1u8)));
    assert!(probe >= 1, "CountingAlloc positive control must observe >= 1 allocation");

    let mut registry = WebTableRegistry::new();
    nativeview_button_web::register(&mut registry);
    assert_eq!(registry.len(), 2);
    assert!(registry.contains(Button::slot()), "ButtonWebSystem registered");
    assert!(registry.contains(Pressable::slot()), "PressableWebSystem registered");

    let (found, allocs) = count_allocs(|| {
        (0..64).all(|_| {
            registry.contains(black_box(Button::slot()))
                && registry.contains(black_box(Pressable::slot()))
        })
    });
    assert!(found);
    assert_eq!(allocs, 0, "table-system lookup must make 0 heap allocations");
}
