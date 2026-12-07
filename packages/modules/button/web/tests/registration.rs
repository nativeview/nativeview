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
    assert_eq!(registry.iter().len(), 2);

    let btn_sys = registry.get(Button::slot()).expect("ButtonWebSystem registered");
    assert_eq!(btn_sys.slot(), Button::slot());
    let press_sys = registry.get(Pressable::slot()).expect("PressableWebSystem registered");
    assert_eq!(press_sys.slot(), Pressable::slot());

    let (found, allocs) = count_allocs(|| {
        (0..64).all(|_| {
            registry.get(black_box(Button::slot())).is_some()
                && registry.get(black_box(Pressable::slot())).is_some()
        })
    });
    assert!(found);
    assert_eq!(allocs, 0, "table-system lookup must make 0 heap allocations");
}
