//! Criterion micro-benchmarks for `nativeview-text-input-web`: `TextInputWebSystem` SSR emission across
//! 32 `<input>` / `<textarea>` nodes and `InputSyncTracker` / `ImeCompositionGuard` hot paths.

#[cfg(target_arch = "wasm32")]
fn main() {}

#[cfg(not(target_arch = "wasm32"))]
mod native {
    use std::hint::black_box;

    use criterion::{criterion_group, Criterion};
    use nativeview_backend_web::WebBackend;
    use nativeview_store::{ChangeSet, NodeId, NodeStore};
    use nativeview_text_input::{AutofillHint, InputKind, InputMode, TextInput};
    use nativeview_text_input_web::{ImeCompositionGuard, InputSyncTracker, TextInputWebSystem};

    fn bench_text_input_web_ssr(c: &mut Criterion) {
        let mut store = NodeStore::new();
        let mut tx = store.tx();
        let mut children = Vec::with_capacity(32);
        for i in 0..32u32 {
            let n = tx.create();
            let val = format!("Field value {i} <escaped>");
            tx.edit::<TextInput>(n)
                .value(&val)
                .placeholder("Enter text")
                .input_kind(if i % 4 == 0 {
                    InputKind::Email
                } else {
                    InputKind::Text
                })
                .input_mode(InputMode::Text)
                .autofill(Some(AutofillHint::Name))
                .multiline(i % 6 == 0);
            children.push(n);
        }
        tx.set_children(NodeId::ROOT, &children);
        let mut changes = ChangeSet::default();
        tx.commit_into(&mut changes);

        let mut web = WebBackend::new();
        web.table_registry_mut().register(TextInputWebSystem::new());

        c.bench_function("text_input_web_ssr_render_32_inputs", |b| {
            b.iter(|| {
                let html = web.render_html(black_box(&store));
                black_box(html.len())
            });
        });

        c.bench_function("text_input_web_sync_tracker_and_ime_guard", |b| {
            let mut tracker = InputSyncTracker::new();
            let ime = ImeCompositionGuard::default();
            let id = children[0];
            b.iter(|| {
                ime.on_composition_start(id);
                let during = ime.is_composing_node(id);
                ime.on_composition_end(id);
                let applied = tracker.on_backend_value_commit(id, "typed", 0, None, false, false, false);
                let change = tracker.on_change_event(id, "typed".to_owned());
                black_box((during, applied, change.is_some()))
            });
        });
    }

    criterion_group!(benches, bench_text_input_web_ssr);
}

#[cfg(not(target_arch = "wasm32"))]
fn main() {
    native::benches();
    criterion::Criterion::default()
        .configure_from_args()
        .final_summary();
}
