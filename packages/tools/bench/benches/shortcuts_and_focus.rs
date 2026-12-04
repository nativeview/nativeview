use nativeview_tables::semantics::StaticSemanticOracle;
use std::hint::black_box;

use criterion::{criterion_group, criterion_main, BatchSize, Criterion};
use nativeview_abi::NodeId;
use nativeview_engine::{resolve_focus_recovery, snapshot_focus_anchor, FocusAnchor};
use nativeview_shortcuts::{
    ActiveShortcuts, ModFlags, PhysicalKeyCode, PlatformKeyStyle, ShortcutBindings, ShortcutInput,
    ShortcutRegistry, ShortcutSpec, Shortcuts,
};
use nativeview_store::{ChangeSet, NodeStore};
use nativeview_tables::interaction::FocusModality;
use nativeview_tables::tables::{register_core_tables, Interaction};

fn build_registry(count: usize) -> ShortcutRegistry {
    let mut reg = ShortcutRegistry::new();
    let root = reg.push_scope(0, true, false);
    for i in 0..count {
        let letter_idx = 1 + (i % 26) as u8;
        let code = PhysicalKeyCode::try_from_u8(letter_idx).unwrap_or(PhysicalKeyCode::KeyA);
        let mods = match (i / 26) % 4 {
            0 => ModFlags::PRIMARY,
            1 => ModFlags::PRIMARY.union(ModFlags::SHIFT),
            2 => ModFlags::PRIMARY.union(ModFlags::ALT),
            _ => ModFlags::CTRL.union(ModFlags::SHIFT),
        };
        let _ = reg.register(root, ShortcutSpec::physical(mods, code).allow_in_text_input());
    }
    reg
}

fn bench_shortcuts(c: &mut Criterion) {
    register_core_tables();

    let reg_16 = build_registry(16);
    let hit_input = ShortcutInput {
        key: "л",
        code: "KeyK",
        meta: true,
        ..Default::default()
    };

    c.bench_function("shortcut_resolve_hit_16_bindings", |b| {
        b.iter(|| {
            black_box(reg_16.resolve(black_box(&hit_input), black_box(PlatformKeyStyle::Apple)))
        });
    });

    let reg_64 = build_registry(64);
    let miss_input = ShortcutInput {
        key: "x",
        code: "KeyX",
        ..Default::default()
    };

    c.bench_function("shortcut_resolve_miss_64_bindings", |b| {
        b.iter(|| {
            black_box(reg_64.resolve(black_box(&miss_input), black_box(PlatformKeyStyle::Apple)))
        });
    });

    // Populate a NodeStore with 32 active PackedShortcutRules and sync into ActiveShortcuts.
    let reg_32 = build_registry(32);
    let mut packed = Vec::new();
    reg_32.collect_active_packed(&mut packed);
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    {
        let mut tx = store.tx();
        let host = tx.create();
        let res = ShortcutBindings::new(packed);
        tx.edit::<Shortcuts>(host).bindings(Some(&res));
        tx.set_children(NodeId::ROOT, &[host]);
        tx.commit_into(&mut changes);
    }
    let mut active_shortcuts = ActiveShortcuts::new();
    active_shortcuts.sync(&store, &changes);

    c.bench_function("web_matches_prevent_default_shortcut_32_bindings", |b| {
        b.iter(|| {
            black_box(active_shortcuts.matches_prevent_default(
                black_box(&hit_input),
                black_box(PlatformKeyStyle::Apple),
            ))
        });
    });
}

fn bench_focus_unmount_recovery(c: &mut Criterion) {
    register_core_tables();

    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let mut rows = Vec::with_capacity(100);
    let mut btns = Vec::with_capacity(100);
    let list = {
        let mut tx = store.tx();
        let list = tx.create();
        for _ in 0..100 {
            let row = tx.create();
            let btn = tx.create();
            tx.edit::<Interaction>(btn).focusable(true).tab_index(Some(0));
            tx.set_children(row, &[btn]);
            rows.push(row);
            btns.push(btn);
        }
        tx.set_children(list, &rows);
        tx.set_children(NodeId::ROOT, &[list]);
        tx.commit_into(&mut changes);
        list
    };

    let mid_row = rows[50];
    let mid_btn = btns[50];
    let mut anchor = FocusAnchor::default();
    let mut scratch = Vec::with_capacity(32);
    snapshot_focus_anchor(
        &store,
        &StaticSemanticOracle,
        &mut anchor,
        Some(mid_btn),
        FocusModality::Keyboard,
        &mut scratch,
    );

    let remaining_rows: Vec<NodeId> = rows
        .iter()
        .copied()
        .filter(|&r| r != mid_row)
        .collect();
    {
        let mut tx = store.tx();
        tx.set_children(list, &remaining_rows);
        tx.remove(mid_row);
        tx.commit_into(&mut changes);
    }

    c.bench_function("focus_unmount_recovery_100_siblings", |b| {
        b.iter_batched(
            || anchor.clone(),
            |mut a| {
                black_box(resolve_focus_recovery(
                    black_box(&store),
                    &StaticSemanticOracle,
                    black_box(&mut a),
                    black_box(FocusModality::Keyboard),
                    None,
                    None,
                    black_box(&mut scratch),
                ))
            },
            BatchSize::SmallInput,
        );
    });
}

criterion_group!(benches, bench_shortcuts, bench_focus_unmount_recovery);
criterion_main!(benches);
