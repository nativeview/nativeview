use std::hint::black_box;

use criterion::{criterion_group, criterion_main, Criterion};
use nativeview_island::{
    island_storage_key, IslandCommand, IslandConfig, IslandProps, IslandState, IslandTrigger,
};
use nativeview_store::{ChangeSet, NodeId, NodeStore};

fn bench_island_core(c: &mut Criterion) {
    c.bench_function("island/config_parse_and_ws_url", |b| {
        b.iter(|| {
            let cfg = IslandConfig::parse(black_box(
                "sync=wss%3A%2F%2Fsync.example.test%2Fws%3Fv%3D1&room=demo%26team&token=abc&reset=0",
            ));
            black_box(cfg.effective_ws_url())
        });
    });

    c.bench_function("island/storage_key_encode", |b| {
        b.iter(|| black_box(island_storage_key(black_box("kitchen-sink"), Some(black_box("island-ks-1")))));
    });

    c.bench_function("island/state_transition_cycle", |b| {
        b.iter(|| {
            let mut st = IslandState::Active;
            black_box(st.transition(IslandCommand::Suspend));
            black_box(st.transition(IslandCommand::Reset));
            black_box(st.transition(IslandCommand::Resume));
            black_box(st.transition(IslandCommand::Unmount));
        });
    });

    let mut store = NodeStore::new();
    let node = {
        let mut tx = store.tx();
        let n = tx.create();
        tx.append_child(NodeId::ROOT, n);
        tx.commit_into(&mut ChangeSet::default());
        n
    };
    let props = IslandProps {
        app: "studio".into(),
        src: "/examples/_islands/studio/0123456789abcdef/nativeview_web_shell.js".into(),
        instance: "island-studio".into(),
        config: String::new(),
        trigger: IslandTrigger::Load,
        generation: 1,
        suspended: false,
    };
    let mut changes = ChangeSet::default();
    c.bench_function("island/props_write_commit", |b| {
        b.iter(|| {
            let mut tx = store.tx();
            black_box(&props).write_to(&mut tx, node);
            tx.commit_into(&mut changes);
        });
    });
}

criterion_group!(benches, bench_island_core);
criterion_main!(benches);
