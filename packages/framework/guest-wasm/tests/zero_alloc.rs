//! Zero-allocation steady-state guards (`CountingAlloc`) for `WasmGuestApp` idle tick /
//! `tick_demand` / `poll_async_work` and `Nv02Sanitizer` clean-frame fast path.

#[cfg(any(
    feature = "engine-wasmi",
    feature = "engine-wasmtime",
    all(feature = "engine-jsc", target_vendor = "apple", not(target_os = "watchos"))
))]
#[path = "e2e_fixture/alloc.rs"]
mod runner;

use nativeview_guest_wasm::{Nv02Sanitizer, Nv02SanitizerConfig};
use nativeview_store::wire::WireEncoder;
use nativeview_store::NodeStore;
use nativeview_tables::tables::TextContent;
use nativeview_test_support::measure_allocs;

nativeview_test_support::install_counting_allocator!();

#[test]
fn sanitizer_clean_frame_fast_path_is_zero_alloc() {
    let mut store = NodeStore::new();
    let mut changes = nativeview_store::ChangeSet::default();
    let mut tx = store.tx();
    let root = tx.create();
    tx.edit::<TextContent>(root).text("Hello Native View");
    tx.commit_into(&mut changes);

    let mut enc = WireEncoder::default();
    let mut wire = Vec::new();
    enc.encode(&store, &changes, &mut wire);

    let mut san = Nv02Sanitizer::new(Nv02SanitizerConfig {
        asset_base: Some("https://nativeview.org/".into()),
        ..Nv02SanitizerConfig::default()
    })
    .expect("sanitizer");

    // Warm up table slot tracking.
    let _ = san.sanitize_frame(&wire).expect("warmup sanitize");

    let ((), stats) = measure_allocs(|| {
        for _ in 0..50 {
            let res = san.sanitize_frame(&wire).expect("clean frame");
            assert!(matches!(res, std::borrow::Cow::Borrowed(_)));
        }
    });
    assert_eq!(
        stats.allocs, 0,
        "clean NV02 frame sanitization must allocate 0 times (got {stats:?})"
    );
}

#[test]
fn sanitizer_https_image_src_and_font_family_fast_path_is_zero_alloc() {
    use nativeview_abi::Key64;
    use nativeview_store::{FlatResource, NvTable, Res, ValidatedWords};
    use nativeview_tables::tables::Typography;

    struct TestImgUrl(&'static str);
    impl FlatResource for TestImgUrl {
        const KIND: Key64 = Key64::of("nv.res.image_src");
        type View<'a> = &'a [u32];
        fn write_words(&self, out: &mut Vec<u32>) -> bool {
            let bytes = self.0.as_bytes();
            out.push(0);
            out.push(bytes.len() as u32);
            for chunk in bytes.chunks(4) {
                let mut buf = [0u8; 4];
                buf[..chunk.len()].copy_from_slice(chunk);
                out.push(u32::from_le_bytes(buf));
            }
            true
        }
        fn validate(words: &[u32]) -> bool {
            words.len() >= 2
        }
        fn view(words: ValidatedWords<'_, Self>) -> Self::View<'_> {
            words.as_slice()
        }
    }

    #[derive(NvTable)]
    #[nv_table(name = "nv.test.zero_alloc_img", storage = "sparse", flags = "publish")]
    struct TestImgTable {
        #[effect(paint)]
        #[allow(dead_code)]
        src: Res<TestImgUrl>,
    }

    let mut store = NodeStore::new();
    let mut changes = nativeview_store::ChangeSet::default();
    let mut tx = store.tx();
    let root = tx.create();
    tx.edit::<TestImgTable>(root).src(Some(&TestImgUrl("https://cdn.example.com/hero.png")));
    tx.edit::<Typography>(root)
        .font_family(Some(&nativeview_store::TextRes::from("Inter, -apple-system, sans-serif")));
    tx.commit_into(&mut changes);

    let mut enc = WireEncoder::default();
    let mut wire = Vec::new();
    enc.encode(&store, &changes, &mut wire);

    let mut san = Nv02Sanitizer::new(Nv02SanitizerConfig {
        asset_base: Some("https://nativeview.org/".into()),
        ..Nv02SanitizerConfig::default()
    })
    .expect("sanitizer");

    // Warm up table slot tracking.
    let _ = san.sanitize_frame(&wire).expect("warmup image frame");

    let ((), stats) = measure_allocs(|| {
        for _ in 0..50 {
            let res = san.sanitize_frame(&wire).expect("clean https image frame");
            assert!(matches!(res, std::borrow::Cow::Borrowed(_)));
        }
    });
    assert_eq!(
        stats.allocs, 0,
        "https:// ImageSrc + plain font_family sanitization must allocate 0 times (got {stats:?})"
    );
}
