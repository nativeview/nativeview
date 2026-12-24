//! `TextSeq` against `RgaList<char>`: typing, loading, and random edits.

use std::hint::black_box;

use criterion::{BatchSize, Criterion, criterion_group, criterion_main};
use nativeview_crdt::{OpId, PeerId, RgaList, TextSeq, VersionVector};

const ME: PeerId = PeerId(1);
const TYPED: usize = 10_000;
const LOADED: usize = 100 * 1024;
const EDITS: usize = 1_000;

fn next(seed: &mut u64, bound: usize) -> usize {
    *seed ^= *seed << 13;
    *seed ^= *seed >> 7;
    *seed ^= *seed << 17;
    (*seed as usize) % bound
}

fn text_of(len: usize) -> String {
    "The quick brown fox jumps over the lazy dog. "
        .chars()
        .cycle()
        .take(len)
        .collect()
}

fn loaded_seq(text: &str) -> TextSeq {
    let mut seq = TextSeq::new();
    seq.insert(0, text, OpId::new(ME, 1)).expect("insert");
    seq
}

fn loaded_rga(text: &str) -> RgaList<char> {
    let mut list = RgaList::new();
    list.apply_batch(|batch| {
        let mut after = None;
        for (i, c) in text.chars().enumerate() {
            let id = OpId::new(ME, i as u64 + 1);
            batch.insert_after(after, id, c);
            after = Some(id);
        }
    });
    list
}

/// Alternates one-character inserts and deletes at random places.
fn edit_seq(seq: &mut TextSeq) {
    let mut seed = 0x2545_F491_4F6C_DD1D;
    for i in 0..EDITS {
        let id = OpId::new(ME, (LOADED + 1 + i) as u64);
        let at = next(&mut seed, seq.len() - 1);
        if i % 2 == 0 {
            seq.insert(at, "x", id).expect("insert");
        } else {
            seq.delete(at..at + 1, id).expect("delete");
        }
    }
}

fn edit_rga(list: &mut RgaList<char>) {
    let mut seed = 0x2545_F491_4F6C_DD1D;
    for i in 0..EDITS {
        let id = OpId::new(ME, (LOADED + 1 + i) as u64);
        let at = next(&mut seed, list.visible_len() - 1);
        if i % 2 == 0 {
            list.insert_at_index(at, id, 'x');
        } else {
            let target = list.visible_ids()[at];
            list.delete_with_op(target, id);
        }
    }
}

fn bench(c: &mut Criterion) {
    let typed = text_of(TYPED);
    let text = text_of(LOADED);

    let mut group = c.benchmark_group("text/type_10k_chars");
    group.sample_size(20);
    group.bench_function("TextSeq", |b| {
        b.iter(|| {
            let mut seq = TextSeq::new();
            let mut buf = [0u8; 4];
            for (i, c) in typed.chars().enumerate() {
                seq.insert(i, c.encode_utf8(&mut buf), OpId::new(ME, i as u64 + 1))
                    .expect("insert");
            }
            black_box(seq.len())
        });
    });
    group.bench_function("RgaList<char>", |b| {
        b.iter(|| {
            let mut list = RgaList::new();
            for (i, c) in typed.chars().enumerate() {
                list.push_back(OpId::new(ME, i as u64 + 1), c);
            }
            black_box(list.visible_len())
        });
    });
    group.finish();

    let mut group = c.benchmark_group("text/load_100kb");
    group.sample_size(20);
    let ops = loaded_seq(&text).delta_since(&VersionVector::new());
    group.bench_function("TextSeq", |b| {
        b.iter(|| {
            let mut seq = TextSeq::new();
            let mut changes = Vec::new();
            for op in &ops {
                seq.apply(op, &mut changes).expect("apply");
            }
            black_box(seq.as_str().len())
        });
    });
    let mut fragmented = loaded_seq(&text);
    edit_seq(&mut fragmented);
    let ops = fragmented.delta_since(&VersionVector::new());
    group.bench_function("TextSeq after 1000 random edits", |b| {
        b.iter(|| {
            let mut seq = TextSeq::new();
            let mut changes = Vec::new();
            for op in &ops {
                seq.apply(op, &mut changes).expect("apply");
            }
            black_box(seq.as_str().len())
        });
    });
    group.bench_function("RgaList<char>", |b| {
        b.iter(|| {
            let list = loaded_rga(&text);
            black_box(
                list.iter_visible()
                    .map(|n| n.value)
                    .collect::<String>()
                    .len(),
            )
        });
    });
    group.finish();

    let mut group = c.benchmark_group("text/1000_random_edits_in_100kb");
    group.sample_size(10);
    let seq = loaded_seq(&text);
    group.bench_function("TextSeq", |b| {
        b.iter_batched(
            || seq.clone(),
            |mut seq| {
                edit_seq(&mut seq);
                seq
            },
            BatchSize::LargeInput,
        );
    });
    let list = loaded_rga(&text);
    group.bench_function("RgaList<char>", |b| {
        b.iter_batched(
            || list.clone(),
            |mut list| {
                edit_rga(&mut list);
                list
            },
            BatchSize::LargeInput,
        );
    });
    group.finish();
}

criterion_group!(text_benches, bench);
criterion_main!(text_benches);
