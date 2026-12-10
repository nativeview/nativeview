//! Criterion micro-benchmark for `nativeview-shortcuts-web`: `WebBackend::dispatch_web_keydown`
//! with `ShortcutsKeyInterceptor` installed.

#[cfg(target_arch = "wasm32")]
fn main() {}

#[cfg(not(target_arch = "wasm32"))]
mod native {
    use std::hint::black_box;

    use criterion::{criterion_group, Criterion};
    use nativeview_abi::EventFlags;
    use nativeview_backend_web::{WebBackend, WebKeyDown};
    use nativeview_engine::StoreBackend;
    use nativeview_shortcuts::{
        ModFlags, PhysicalKeyCode, PlatformKeyStyle, ShortcutBindings, ShortcutRegistry,
        ShortcutSpec, Shortcuts,
    };
    use nativeview_shortcuts_web::install_shortcuts_web_with_platform;
    use nativeview_store::{ChangeSet, NodeId, NodeStore};

    fn bench_shortcuts_web_keydown(c: &mut Criterion) {
        let mut reg = ShortcutRegistry::new();
        let scope = reg.push_scope(0, true, false);
        reg.register(
            scope,
            ShortcutSpec::physical(ModFlags::PRIMARY, PhysicalKeyCode::KeyK),
        );
        let mut packed = Vec::new();
        reg.collect_active_packed(&mut packed);
        let mut store = NodeStore::new();
        let mut changes = ChangeSet::default();
        let mut tx = store.tx();
        let host = tx.create();
        tx.edit::<Shortcuts>(host)
            .bindings(Some(&ShortcutBindings::new(packed)));
        tx.set_children(NodeId::ROOT, &[host]);
        tx.commit_into(&mut changes);

        let mut backend = WebBackend::new();
        let _hook = install_shortcuts_web_with_platform(&mut backend, PlatformKeyStyle::Apple);
        backend.commit(&store, &changes).expect("commit");

        let mut key = WebKeyDown::new("k", "KeyK", 75);
        key.modifiers = EventFlags::MOD_META;

        c.bench_function("shortcuts_web_run_keydown_hit", |b| {
            b.iter(|| black_box(backend.run_key_down(black_box(&key), || Some(nativeview_abi::KeyOutcome::Consumed))));
        });
    }

    criterion_group!(benches, bench_shortcuts_web_keydown);
}

#[cfg(not(target_arch = "wasm32"))]
fn main() {
    native::benches();
    criterion::Criterion::default()
        .configure_from_args()
        .final_summary();
}
