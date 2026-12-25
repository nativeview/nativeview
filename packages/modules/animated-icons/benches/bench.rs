//! Latency benchmarks for `nativeview-animated-icons`: `StaticAnimatedIconPack` O(log N)
//! word and zero-revalidation `LottieAsset` lookup, and borrowed `AnimatedIconPack::read_words_into`.

#[cfg(not(target_arch = "wasm32"))]
use std::hint::black_box;

#[cfg(not(target_arch = "wasm32"))]
use criterion::{criterion_group, criterion_main, Criterion};
#[cfg(not(target_arch = "wasm32"))]
use nativeview_animated_icons::{
    icon_key, AnimatedIconFlags, AnimatedIconPack, AnimatedIconPackBuilder, StaticAnimatedIconPack,
};
#[cfg(not(target_arch = "wasm32"))]
use nativeview_lottie::{LottieBuilder, LottieFillRule, TransformTracks};
#[cfg(not(target_arch = "wasm32"))]
use nativeview_store::Rgba;

#[cfg(not(target_arch = "wasm32"))]
fn build_512_icon_pack() -> Vec<u8> {
    let mut builder = AnimatedIconPackBuilder::new("bench").license_spdx("MIT");
    for i in 0..512u32 {
        let mut lb = LottieBuilder::new(24.0, 24.0, 60.0, 0.0, 60.0);
        let p = lb.vec2(12.0, 12.0);
        let sz = lb.vec2(8.0 + (i % 10) as f32, 8.0 + ((i / 10) % 10) as f32);
        let c = lb.color(Rgba::rgb((i % 250) as u8, 80, 200));
        let op = lb.scalar(100.0);
        lb.add_shape_layer(None, TransformTracks::default(), |sl| {
            sl.group(TransformTracks::default(), |g| {
                g.ellipse(p, sz);
                g.fill(c, op, LottieFillRule::NonZero);
            });
        });
        let asset = lb.build();
        builder
            .add_icon(format!("icon-{i:04}"), &asset, AnimatedIconFlags::NONE)
            .expect("add animated icon");
    }
    builder.build().expect("build 512 animated icon pack")
}

#[cfg(not(target_arch = "wasm32"))]
fn bench_animated_icons(c: &mut Criterion) {
    let bytes = build_512_icon_pack();
    let pack = AnimatedIconPack::parse(&bytes).expect("parse");
    let static_words = Box::leak(pack.to_words().into_boxed_slice());
    let static_pack =
        StaticAnimatedIconPack::from_static_words(static_words, "bench").expect("static");

    let target_key = icon_key("bench:icon-0255");
    let mut scratch = Vec::with_capacity(256);

    c.bench_function("animated_icons_static_pack_512_get_words", |b| {
        b.iter(|| black_box(static_pack.get_words(black_box(target_key))));
    });

    c.bench_function("animated_icons_static_pack_512_get_asset", |b| {
        b.iter(|| black_box(static_pack.get(black_box("bench:icon-0255"))));
    });

    c.bench_function("animated_icons_borrowed_pack_512_lookup_and_read", |b| {
        b.iter(|| {
            let entry = pack.lookup_entry(black_box(target_key)).expect("hit");
            let ok = pack.read_words_into(entry, &mut scratch);
            black_box((ok, scratch.len()))
        });
    });
}

#[cfg(not(target_arch = "wasm32"))]
criterion_group!(benches, bench_animated_icons);
#[cfg(not(target_arch = "wasm32"))]
criterion_main!(benches);

#[cfg(target_arch = "wasm32")]
fn main() {}
