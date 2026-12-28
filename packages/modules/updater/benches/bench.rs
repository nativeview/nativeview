//! Criterion benchmark for `nativeview-updater` canonical signing payload and manifest verification.

use std::hint::black_box;

use criterion::{Criterion, criterion_group, criterion_main};
use nativeview_updater::crypto::{
    NATIVE_MANIFEST_DOMAIN, TrustedPublicKey, sha256_hex_bytes, sign_ed25519_domain_from_seed,
    verify_ed25519_domain,
};

fn bench_updater_crypto(c: &mut Criterion) {
    let payload = vec![0x5Au8; 64 * 1024];
    let seed = [0x42u8; 32];
    let Ok((sig_b64, public_key)) =
        sign_ed25519_domain_from_seed(&seed, NATIVE_MANIFEST_DOMAIN, &payload[..256])
    else {
        return;
    };
    let keys = [TrustedPublicKey {
        key_id: "bench-k1".into(),
        public_key: public_key.into(),
    }];
    c.bench_function("updater/sha256_hex_64k", |b| {
        b.iter(|| black_box(sha256_hex_bytes(black_box(&payload))))
    });
    c.bench_function("updater/verify_ed25519_domain", |b| {
        b.iter(|| {
            black_box(verify_ed25519_domain(
                black_box(&keys),
                Some("bench-k1"),
                NATIVE_MANIFEST_DOMAIN,
                black_box(&payload[..256]),
                black_box(&sig_b64),
            ))
        })
    });
}

criterion_group!(benches, bench_updater_crypto);
criterion_main!(benches);
