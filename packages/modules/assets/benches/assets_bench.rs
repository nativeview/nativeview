//! Criterion latency benchmark of `asset://` resolution: `BundleAssetSource::load` (on Apple
//! through the NSBundle C core, elsewhere `read_contained_file`), rejection of a traversing path,
//! global-chain dispatch, and the web `asset_web_url` mapping.

#[cfg(target_arch = "wasm32")]
fn main() {}

#[cfg(not(target_arch = "wasm32"))]
mod native {
    use std::hint::black_box;
    use std::sync::Arc;

    use criterion::{criterion_group, Criterion};
    use nativeview_assets::{asset_web_url, BundleAssetSource};
    use nativeview_resources::{AssetSource, AssetSourceChain};

    fn bench_assets(c: &mut Criterion) {
        let root = std::env::temp_dir().join(format!("nv_assets_bench_{}", std::process::id()));
        std::fs::create_dir_all(root.join("icons")).expect("bench root");
        std::fs::write(root.join("icons/logo.png"), vec![7u8; 4096]).expect("bench file");
        let source = Arc::new(BundleAssetSource::from_dir(&root));
        let chain = AssetSourceChain::with_sources([Arc::clone(&source) as Arc<dyn AssetSource>]);

        let mut g = c.benchmark_group("assets");
        g.bench_function("bundle_load_4k", |b| b.iter(|| source.load(black_box("asset://icons/logo.png"))));
        g.bench_function("bundle_reject_traversal", |b| {
            b.iter(|| source.load(black_box("asset://%2e%2e/etc/passwd")));
        });
        g.bench_function("chain_load_4k", |b| b.iter(|| chain.load(black_box("asset://icons/logo.png"))));
        g.bench_function("web_url", |b| b.iter(|| asset_web_url(black_box("asset://icons/a%20b.png"))));
        g.finish();
        let _ = std::fs::remove_dir_all(&root);
    }

    criterion_group!(benches, bench_assets);
}

#[cfg(not(target_arch = "wasm32"))]
fn main() {
    native::benches();
    criterion::Criterion::default().configure_from_args().final_summary();
}
