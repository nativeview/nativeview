//! Latency benchmarks for `nativeview-icons`: static `IconDef`, 1,500-icon `StaticIconPack`
//! O(log N) lookup, and borrowed `IconPack::read_words_into`.

#[cfg(not(target_arch = "wasm32"))]
use std::hint::black_box;

#[cfg(not(target_arch = "wasm32"))]
use criterion::{criterion_group, criterion_main, Criterion};
#[cfg(not(target_arch = "wasm32"))]
use nativeview_icons::{icon_key, IconFlags, IconPack, IconPackBuilder, StaticIconPack};
#[cfg(not(target_arch = "wasm32"))]
use nativeview_svg::SvgPicture;

#[cfg(not(target_arch = "wasm32"))]
fn build_1500_icon_pack() -> Vec<u8> {
    let mut builder = IconPackBuilder::new("bench").license_spdx("MIT");
    for i in 0..1500u32 {
        let d = format!("M{} 2 L22 {} L12 22 Z", (i % 10) + 1, (i % 15) + 3);
        let pic = SvgPicture::from_paths(24.0, 24.0, &[&d]);
        builder
            .add_icon(format!("icon-{i:04}"), &pic, IconFlags::NONE)
            .expect("add icon");
    }
    builder.build().expect("build 1500 pack")
}

#[cfg(not(target_arch = "wasm32"))]
fn bench_icons(c: &mut Criterion) {
    let bytes = build_1500_icon_pack();
    let pack = IconPack::parse(&bytes).expect("parse");
    let words_vec: Vec<u32> = bytes
        .as_chunks::<4>()
        .0
        .iter()
        .map(|w| u32::from_le_bytes(*w))
        .collect();
    let static_words: &'static [u32] = Box::leak(words_vec.into_boxed_slice());
    let static_pack = StaticIconPack::from_static_words(static_words, "bench").expect("static");

    let target_key = icon_key("bench:icon-0749");
    let mut scratch = Vec::with_capacity(64);

    c.bench_function("icons_static_pack_1500_get_words", |b| {
        b.iter(|| black_box(static_pack.get_words(black_box(target_key))));
    });

    c.bench_function("icons_static_pack_1500_get_picture", |b| {
        b.iter(|| black_box(static_pack.get(black_box("bench:icon-0749"))));
    });

    c.bench_function("icons_borrowed_pack_1500_lookup_and_read", |b| {
        b.iter(|| {
            let entry = pack.lookup_entry(black_box(target_key)).expect("hit");
            let ok = pack.read_words_into(entry, &mut scratch);
            black_box((ok, scratch.len()))
        });
    });
}

#[cfg(not(target_arch = "wasm32"))]
criterion_group!(benches, bench_icons);
#[cfg(not(target_arch = "wasm32"))]
criterion_main!(benches);

#[cfg(target_arch = "wasm32")]
fn main() {}
