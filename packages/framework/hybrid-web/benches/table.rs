//! Criterion benchmark of the per-request cost of the shared async token table (`TokenTable`):
//! id, insert, take, and run the completion, as one async web host call pays it.

#[cfg(target_arch = "wasm32")]
fn main() {}

#[cfg(not(target_arch = "wasm32"))]
mod native {
    use std::hint::black_box;

    use criterion::{Criterion, criterion_group};
    use nativeview_hybrid_web::table::TokenTable;

    fn bench_token_table(c: &mut Criterion) {
        let mut table: TokenTable<u64, ()> = TokenTable::default();
        c.bench_function("hybrid_web_token_table_round_trip", |b| {
            b.iter(|| {
                let id = table.next_id();
                table.insert(id, (1, 0), Box::new(|r| {
                    black_box(r.ok());
                }));
                if let Some(done) = table.take(black_box(id)) {
                    done(Ok(id));
                }
            });
        });
    }

    criterion_group!(benches, bench_token_table);
}

#[cfg(not(target_arch = "wasm32"))]
fn main() {
    native::benches();
    criterion::Criterion::default().configure_from_args().final_summary();
}
