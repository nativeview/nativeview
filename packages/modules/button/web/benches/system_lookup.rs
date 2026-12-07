//! Criterion micro-benchmark for `nativeview-button-web`: registry lookup and SSR emission.

#[cfg(target_arch = "wasm32")]
fn main() {}

#[cfg(not(target_arch = "wasm32"))]
fn main() {
    use std::hint::black_box;

    use nativeview_backend_web::{WebBackend, WebTableRegistry};
    use nativeview_button::{Button, ButtonRole, ButtonSize, ButtonVariant, Pressable};
    use nativeview_store::{ChangeSet, NodeId, NodeStore, NvTable};

    let mut registry = WebTableRegistry::new();
    nativeview_button_web::register(&mut registry);

    let mut store = NodeStore::new();
    let mut tx = store.tx();
    let btn = tx.create();
    let press = tx.create();
    tx.edit::<Button>(btn)
        .label("Continue")
        .variant(ButtonVariant::Primary)
        .size(ButtonSize::Md)
        .role(ButtonRole::Submit);
    tx.edit::<Pressable>(press).role(ButtonRole::Button);
    tx.set_children(NodeId::ROOT, &[btn, press]);
    tx.commit_into(&mut ChangeSet::default());

    let mut web = WebBackend::new();
    nativeview_button_web::register(web.table_registry_mut());

    let mut c = criterion::Criterion::default().configure_from_args();
    c.bench_function("button_web_system_lookup", |b| {
        b.iter(|| {
            registry.get(black_box(Button::slot())).is_some()
                && registry.get(black_box(Pressable::slot())).is_some()
        });
    });
    c.bench_function("button_web_render_ssr", |b| {
        b.iter(|| black_box(web.render_ssr(black_box(&store)).html.len()));
    });
    c.final_summary();
}
