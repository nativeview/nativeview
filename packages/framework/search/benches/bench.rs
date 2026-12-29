//! Every key pressed while a query is typed, over 2 000 documents with 200 words each.

use std::hint::black_box;

use criterion::{Criterion, criterion_group, criterion_main};
use nativeview_search::{
    DocumentSet, Facets, Index, IntentEntry, IntentMap, IntentScratch, Selection, excerpt,
};

const SYLLABLES: [&str; 24] = [
    "ba", "be", "ver", "ge", "ord", "nung", "licht", "zu", "stel", "lung", "an", "sicht", "wol",
    "ken", "um", "welt", "schirm", "feu", "er", "gel", "tung", "be", "schein", "haf",
];

/// Words that look like some of a compounding language; the same in every run.
fn text(seed: &mut u64, words: usize) -> String {
    let mut next = |below: usize| {
        *seed = seed
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        usize::try_from(*seed >> 33).unwrap_or(0) % below
    };
    let mut out = String::new();
    for _ in 0..words {
        for _ in 0..=next(4) {
            out.push_str(SYLLABLES[next(SYLLABLES.len())]);
        }
        out.push(' ');
    }
    out
}

fn typing(c: &mut Criterion) {
    let mut seed = 7;
    let documents: Vec<[String; 2]> = (0..2_000)
        .map(|_| [text(&mut seed, 6), text(&mut seed, 200)])
        .collect();
    let build = || {
        let mut index = Index::builder(&[4.0, 1.0]);
        for [title, body] in &documents {
            index.add(&[title, body]);
        }
        index.build()
    };
    let index = build();
    c.bench_function("search/build", |b| b.iter(|| black_box(build())));
    for (name, query) in [
        ("letter", "v"),
        ("word", "verordnung"),
        ("two_words", "umwelt wolken"),
        ("mistyped", "umwletlicht"),
    ] {
        c.bench_function(&format!("search/{name}"), |b| {
            b.iter(|| black_box(index.search(black_box(query))))
        });
    }
    let facets = Facets::builder(2_000)
        .group(12, |d| [d % 12])
        .group(80, |d| [d % 80, d % 7])
        .build();
    let (all, chosen) = (
        DocumentSet::all(2_000),
        [(0, 3), (1, 4), (1, 5)].into_iter().collect::<Selection>(),
    );
    c.bench_function("search/facets", |b| {
        b.iter(|| black_box(facets.count(black_box(&all), black_box(&chosen))))
    });
}

fn editing_and_highlighting(c: &mut Criterion) {
    let source = "🦋 U\u{308}ber Straße Office Oﬃce 京都 ".repeat(512);
    let mut builder = Index::builder(&[1.0]);
    builder.add(&[&source]);
    for n in 1..2_000 {
        builder.add(&[&format!("Title {n}")]);
    }
    let mut index = builder.build();
    let matcher = index.search("off").matcher;
    let marks = matcher.ranges(&source);
    c.bench_function("search/highlight", |b| {
        b.iter(|| black_box(matcher.ranges(black_box(&source))))
    });
    c.bench_function("search/excerpt", |b| {
        b.iter(|| black_box(excerpt(&source, &marks, source.len())))
    });
    c.bench_function("search/replace", |b| {
        b.iter(|| {
            black_box(index.replace(1, &["Updated title"]));
            black_box(index.replace(1, &["Title 1"]));
        })
    });
    let map = IntentMap::builder()
        .synonym_group(["update", "change"])
        .entry(IntentEntry::new(1).phrase("change password"))
        .build();
    let mut scratch = IntentScratch::new();
    let mut out = Vec::new();
    c.bench_function("search/intent", |b| {
        b.iter(|| {
            map.query_into(black_box("update my passw"), &mut scratch, &mut out);
            black_box(&out);
        })
    });
}

criterion_group!(benches, typing, editing_and_highlighting);
criterion_main!(benches);
