//! Criterion benchmarks for zero-allocation `DecoderChain::decode` and `AssetSourceChain::load`
//! (copy-on-write snapshot dispatch) and the `AsyncResourceState` warm hit.

use std::hint::black_box;
use std::sync::Arc;

use criterion::{criterion_group, criterion_main, Criterion};
use nativeview_abi::DurationMs;
use nativeview_resources::{
    AssetError, AssetPayload, AssetSource, AssetSourceChain, AsyncResourceState, DecodedResource,
    DecoderChain, MemoryAssetSource, ResourceClock, ResourceDecodeError, ResourceDecoder,
};

const NAMES: [&str; 12] = ["m0", "m1", "m2", "m3", "m4", "m5", "m6", "m7", "m8", "m9", "m10", "m11"];

struct MagicDecoder(&'static str, u8);

impl ResourceDecoder<u64, ()> for MagicDecoder {
    fn name(&self) -> &'static str {
        self.0
    }

    #[inline]
    fn can_decode(&self, bytes: &[u8]) -> bool {
        bytes.first() == Some(&self.1)
    }

    #[inline]
    fn decode(&self, bytes: &[u8], _params: &()) -> Option<Result<DecodedResource<u64>, ResourceDecodeError>> {
        self.can_decode(bytes).then(|| Ok(DecodedResource::new(bytes.len() as u64, 8)))
    }
}

struct Named(&'static str, MemoryAssetSource);

impl AssetSource for Named {
    fn name(&self) -> &'static str {
        self.0
    }
    fn can_load(&self, uri: &str) -> bool {
        self.1.can_load(uri)
    }
    fn load(&self, uri: &str) -> Option<Result<AssetPayload, AssetError>> {
        self.1.load(uri)
    }
}

fn bench_resource_pipeline(c: &mut Criterion) {
    let chain1: DecoderChain<u64, ()> = DecoderChain::with_decoders([Arc::new(MagicDecoder("magic", 0x42)) as Arc<dyn ResourceDecoder<u64, ()>>]);
    let chain12: DecoderChain<u64, ()> = DecoderChain::new();
    for (i, name) in NAMES.iter().enumerate().take(11) {
        chain12.push(Arc::new(MagicDecoder(name, i as u8)));
    }
    chain12.push(Arc::new(MagicDecoder("magic", 0x42)));
    let payload = [0x42u8, 1, 2, 3, 4, 5, 6, 7];
    c.bench_function("decoder_chain_decode_1_decoder", |b| b.iter(|| black_box(chain1.decode(black_box(&payload), &()))));
    c.bench_function("decoder_chain_decode_12_decoders", |b| b.iter(|| black_box(chain12.decode(black_box(&payload), &()))));

    let sources = AssetSourceChain::new();
    for name in NAMES.iter().take(7) {
        sources.push(Arc::new(Named(name, MemoryAssetSource::new())));
    }
    let mem = MemoryAssetSource::new();
    mem.insert("mem://icon", AssetPayload::new(Arc::<[u8]>::from(&b"icon-bytes"[..])));
    sources.push(Arc::new(Named("icons", mem)));
    c.bench_function("asset_source_chain_load_hit_8_sources", |b| b.iter(|| black_box(sources.load(black_box("mem://icon")))));
    c.bench_function("asset_source_chain_load_miss_8_sources", |b| b.iter(|| black_box(sources.load(black_box("mem://absent")))));

    let mut state: AsyncResourceState<u64, Arc<[u8]>> = AsyncResourceState::new(64, 64 * 1024, DurationMs(2_000), ResourceClock::manual(0));
    state.lru_mut().insert(42, Arc::from(&[7u8; 64][..]), 64);
    c.bench_function("async_resource_state_warm_hit", |b| b.iter(|| black_box(state.lru_mut().get_mut(black_box(&42)).cloned())));
}

criterion_group!(benches, bench_resource_pipeline);
criterion_main!(benches);
