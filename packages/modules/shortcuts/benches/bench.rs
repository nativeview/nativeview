//! Criterion micro-benchmarks for `nativeview-shortcuts`: `ShortcutRegistry::resolve` and
//! `ActiveShortcuts::matches_prevent_default`.

#[cfg(target_arch = "wasm32")]
fn main() {}

#[cfg(not(target_arch = "wasm32"))]
mod native {
    use std::hint::black_box;

    use criterion::{criterion_group, Criterion};
    use nativeview_shortcuts::{
        ActiveShortcuts, ModFlags, PhysicalKeyCode, PlatformKeyStyle, ShortcutBindings,
        ShortcutInput, ShortcutRegistry, ShortcutSpec, Shortcuts,
    };
    use nativeview_store::{ChangeSet, NodeId, NodeStore};

    fn bench_shortcuts_core(c: &mut Criterion) {
        let mut reg = ShortcutRegistry::new();
        let root = reg.push_scope(0, true, false);
        let keys = [
            PhysicalKeyCode::KeyA,
            PhysicalKeyCode::KeyB,
            PhysicalKeyCode::KeyC,
            PhysicalKeyCode::KeyK,
            PhysicalKeyCode::KeyS,
            PhysicalKeyCode::KeyP,
            PhysicalKeyCode::KeyF,
            PhysicalKeyCode::KeyZ,
        ];
        for &k in &keys {
            reg.register(root, ShortcutSpec::physical(ModFlags::PRIMARY, k));
        }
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

        let mut active = ActiveShortcuts::new();
        active.sync(&store, &changes);

        let hit = ShortcutInput {
            code: "KeyK",
            key: "k",
            key_code: 0,
            meta: true,
            ctrl: false,
            shift: false,
            alt: false,
            repeat: false,
            is_composing: false,
            in_text_input: false,
            in_interactive_control: false,
        };

        c.bench_function("shortcuts_active_prevent_default_hit", |b| {
            b.iter(|| {
                black_box(active.matches_prevent_default(
                    black_box(&hit),
                    PlatformKeyStyle::Apple,
                ))
            });
        });
    }

    criterion_group!(benches, bench_shortcuts_core);
}

#[cfg(not(target_arch = "wasm32"))]
fn main() {
    native::benches();
    criterion::Criterion::default()
        .configure_from_args()
        .final_summary();
}
