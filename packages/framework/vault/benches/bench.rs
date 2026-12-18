//! Criterion benchmarks for `nativeview-vault`: keychain-key AEAD seal/open (HKDF-SHA256 subkey +
//! XChaCha20-Poly1305) across payload sizes, and the Argon2id portable bundle at interactive cost.

#[cfg(target_arch = "wasm32")]
fn main() {}

#[cfg(not(target_arch = "wasm32"))]
mod native {
    use std::hint::black_box;

    use criterion::{criterion_group, BenchmarkId, Criterion, Throughput};
    use nativeview_vault::{
        open_portable, open_with_key, seal_portable, seal_with_key, KdfParams, MasterKey,
    };

    const DOMAIN: &str = "bench.notes";
    const AAD: &[u8] = b"record:42";

    fn bench_keyed_envelope(c: &mut Criterion) {
        let key = MasterKey::from_bytes([7u8; 32]);
        let mut group = c.benchmark_group("vault_keyed_envelope");
        for size in [64usize, 4 * 1024, 64 * 1024] {
            let plaintext = vec![0xA5u8; size];
            let sealed = seal_with_key(&key, DOMAIN, AAD, &plaintext).expect("seal");
            group.throughput(Throughput::Bytes(size as u64));
            group.bench_with_input(BenchmarkId::new("seal", size), &plaintext, |b, pt| {
                b.iter(|| seal_with_key(&key, DOMAIN, black_box(AAD), black_box(pt)).expect("seal"));
            });
            group.bench_with_input(BenchmarkId::new("open", size), &sealed, |b, env| {
                b.iter(|| open_with_key(&key, DOMAIN, black_box(AAD), black_box(env)).expect("open"));
            });
        }
        group.finish();
    }

    fn bench_portable_bundle(c: &mut Criterion) {
        let plaintext = vec![0x5Au8; 1024];
        let params = KdfParams::interactive();
        let sealed = seal_portable("correct horse battery staple", AAD, &plaintext, params)
            .expect("seal portable");
        let mut group = c.benchmark_group("vault_portable_interactive");
        group.sample_size(10);
        group.bench_function("open_1kib", |b| {
            b.iter(|| {
                open_portable("correct horse battery staple", AAD, black_box(&sealed))
                    .expect("open portable")
            });
        });
        group.finish();
    }

    criterion_group!(benches, bench_keyed_envelope, bench_portable_bundle);
}

#[cfg(not(target_arch = "wasm32"))]
fn main() {
    native::benches();
    criterion::Criterion::default()
        .configure_from_args()
        .final_summary();
}
