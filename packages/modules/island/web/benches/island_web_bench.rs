use std::hint::black_box;
use std::sync::Arc;

use criterion::{criterion_group, criterion_main, Criterion};
use nativeview_backend_web::WebBackend;
use nativeview_island::{IslandProps, IslandTrigger};
use nativeview_island_web::{register_island_systems, IslandWebSystem};
use nativeview_store::{ChangeSet, NodeId, NodeStore};

fn bench_island_web_ssr(c: &mut Criterion) {
    let mut store = NodeStore::new();
    let props = IslandProps {
        app: "studio".into(),
        src: "/examples/_islands/studio/0123456789abcdef/nativeview_web_shell.js".into(),
        instance: "island-studio".into(),
        config: String::new(),
        trigger: IslandTrigger::Load,
        generation: 0,
        suspended: false,
    };
    {
        let mut tx = store.tx();
        let node = tx.create();
        tx.append_child(NodeId::ROOT, node);
        props.write_to(&mut tx, node);
        tx.commit_into(&mut ChangeSet::default());
    }
    let mut web = WebBackend::new();
    let sys = IslandWebSystem::new().with_frame0(Arc::new(|app, inst| {
        Some(format!("<div data-nv-id=\"1\">{app}:{inst}</div>"))
    }));
    register_island_systems(web.renderer_mut().registry_mut(), sys);

    c.bench_function("island_web/render_ssr_with_frame0", |b| {
        b.iter(|| black_box(web.render_ssr(black_box(&store)).html));
    });
}

criterion_group!(benches, bench_island_web_ssr);
criterion_main!(benches);
