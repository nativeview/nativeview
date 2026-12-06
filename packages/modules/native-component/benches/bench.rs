//! Criterion micro-benchmarks for `nativeview-native-component`.

#[cfg(target_arch = "wasm32")]
fn main() {}

#[cfg(not(target_arch = "wasm32"))]
#[path = "../tests/support/mod.rs"]
mod support;

#[cfg(not(target_arch = "wasm32"))]
fn main() {
    use std::hint::black_box;

    use nativeview_native_component::{NativeComponent, NativeComponentProps};

    let mut c = criterion::Criterion::default().configure_from_args();
    let (store, node) = support::store_with_row("RNCSlider", &[7; 256]);
    c.bench_function("native_component_row_and_props_read", |b| {
        b.iter(|| {
            let row = store.try_row::<NativeComponent>(black_box(node))?;
            Some(row.component().len() + store.resource::<NativeComponentProps>(row.props())?.len())
        });
    });
    c.final_summary();
}
