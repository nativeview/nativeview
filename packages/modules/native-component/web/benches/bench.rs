//! Criterion micro-benchmark for `nativeview-native-component-web`: Custom Element tag resolution.

#[cfg(target_arch = "wasm32")]
fn main() {}

#[cfg(not(target_arch = "wasm32"))]
fn main() {
    use std::hint::black_box;

    use nativeview_backend_web::WebTableSystem;
    use nativeview_native_component::NativeComponent;
    use nativeview_native_component_web::NativeComponentWebSystem;
    use nativeview_store::{ChangeSet, NodeId, NodeStore};

    let mut store = NodeStore::new();
    let mut tx = store.tx();
    let node = tx.create();
    tx.set_children(NodeId::ROOT, &[node]);
    tx.edit::<NativeComponent>(node).component("Switch");
    tx.commit_into(&mut ChangeSet::default());
    let system = (0..64).fold(NativeComponentWebSystem::new(), |s, i| s.with_element(format!("C{i}"), "rn-other"))
        .with_element("Switch", "rn-switch");
    let mut c = criterion::Criterion::default().configure_from_args();
    c.bench_function("native_component_web_tag_name", |b| {
        b.iter(|| system.tag_name(&store, black_box(node)));
    });
    c.final_summary();
}
