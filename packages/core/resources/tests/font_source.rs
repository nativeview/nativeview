//! Zero-alloc and functional coverage for [`FontSource`], [`FontSourceChain`], [`MemoryFontSource`],
//! and [`FontFormat`].

use std::sync::Arc;

use nativeview_resources::{
    AssetBytes, AssetError, AssetPayload, AssetSource, AssetSourceChain, FontFaceData, FontFormat,
    FontQuery, FontSource, FontSourceChain, MemoryFontSource,
};
use nativeview_test_support::{install_counting_allocator, measure_allocs};

install_counting_allocator!();

struct StaticAssetSource {
    uri: &'static str,
    bytes: Arc<[u8]>,
}

impl AssetSource for StaticAssetSource {
    fn name(&self) -> &'static str {
        "static-font-asset"
    }

    fn can_load(&self, uri: &str) -> bool {
        uri == self.uri
    }

    fn load(&self, uri: &str) -> Option<Result<AssetPayload, AssetError>> {
        (uri == self.uri).then(|| Ok(AssetPayload::new(AssetBytes::Shared(Arc::clone(&self.bytes)))))
    }
}

#[test]
fn font_format_sniff_identifies_sfnt_and_woff_headers() {
    assert_eq!(FontFormat::sniff(&[0x00, 0x01, 0x00, 0x00, 0x00]), FontFormat::TrueType);
    assert!(FontFormat::TrueType.is_sfnt());
    assert_eq!(FontFormat::sniff(b"trueXXXX"), FontFormat::TrueType);
    assert_eq!(FontFormat::sniff(b"OTTOXXXX"), FontFormat::OpenType);
    assert!(FontFormat::OpenType.is_sfnt());
    assert_eq!(FontFormat::sniff(b"wOFFXXXX"), FontFormat::Woff);
    assert!(!FontFormat::Woff.is_sfnt());
    assert_eq!(FontFormat::sniff(b"wOF2XXXX"), FontFormat::Woff2);
    assert_eq!(FontFormat::sniff(b"ttcfXXXX"), FontFormat::Collection);
    assert!(FontFormat::Collection.is_sfnt());
    assert_eq!(FontFormat::sniff(b"PNG"), FontFormat::Unknown);
    assert_eq!(FontFormat::sniff(b"????"), FontFormat::Unknown);
}

#[test]
fn font_source_chain_resolves_nearest_weight_uri_fallback_and_is_zero_alloc() {
    let mem = Arc::new(MemoryFontSource::new());
    let regular_bytes: Arc<[u8]> = Arc::from([0x00, 0x01, 0x00, 0x00, 1, 2, 3, 4].as_slice());
    let bold_bytes: Arc<[u8]> = Arc::from(b"OTTObold".as_slice());
    let italic_bytes: Arc<[u8]> = Arc::from(b"OTTOital".as_slice());

    mem.register_face(
        FontFaceData::new("Inter", AssetBytes::Shared(Arc::clone(&regular_bytes)))
            .with_weight(400),
    );
    mem.register_face(
        FontFaceData::new("Inter", AssetBytes::Shared(Arc::clone(&bold_bytes)))
            .with_weight(700),
    );
    mem.register_face(
        FontFaceData::new("Inter", AssetBytes::Shared(Arc::clone(&italic_bytes)))
            .with_weight(400)
            .with_italic(true),
    );
    mem.register_uri(
        "mem://inter-regular.ttf",
        FontFaceData::new("Inter", AssetBytes::Shared(Arc::clone(&regular_bytes))),
    );

    let chain = FontSourceChain::new();
    chain.register(Arc::clone(&mem) as Arc<dyn FontSource>);
    assert_eq!(chain.len(), 1);
    assert!(chain.contains(MemoryFontSource::DEFAULT_NAME));

    // Nearest weight + italic selection (ASCII case-insensitive family).
    let bold = chain
        .load_font(&FontQuery::new("inter").with_weight(650))
        .expect("inter bold")
        .expect("ok");
    assert_eq!(bold.weight, 700);
    assert_eq!(bold.format(), FontFormat::OpenType);

    let italic = chain
        .load_font(&FontQuery::new("INTER").with_weight(400).with_italic(true))
        .expect("inter italic")
        .expect("ok");
    assert!(italic.italic);

    // Fallback to AssetSourceChain when no FontSource claims the URI.
    let assets = AssetSourceChain::with_sources([Arc::new(StaticAssetSource {
        uri: "asset://fonts/fallback.ttf",
        bytes: Arc::clone(&regular_bytes),
    }) as Arc<dyn AssetSource>]);
    let from_asset = chain
        .load_uri_with_assets("asset://fonts/fallback.ttf", &assets)
        .expect("fallback asset")
        .expect("ok");
    assert_eq!(from_asset.format(), FontFormat::TrueType);
    assert_eq!(&*from_asset.bytes, &*regular_bytes);

    // Warm steady-state lookups (including AssetSourceChain fallback via `empty_arc_str()`)
    // allocate zero heap bytes.
    let q_hit = FontQuery::new("Inter").with_weight(700);
    let q_miss = FontQuery::new("MissingFont");
    let (_, stats) = measure_allocs(|| {
        for _ in 0..64 {
            let hit = chain.load_font(&q_hit);
            assert!(hit.is_some());
            let miss = chain.load_font(&q_miss);
            assert!(miss.is_none());
            let uri_hit = chain.load_uri_with_assets("mem://inter-regular.ttf", &assets);
            assert!(uri_hit.is_some());
            let asset_hit = chain.load_uri_with_assets("asset://fonts/fallback.ttf", &assets);
            assert!(asset_hit.is_some());
        }
    });
    assert_eq!(
        stats.allocs, 0,
        "steady-state FontSourceChain dispatch must perform 0 heap allocations, got {stats:?}"
    );

    assert!(chain.unregister(MemoryFontSource::DEFAULT_NAME));
    assert!(chain.is_empty());
}

#[test]
fn load_uri_with_assets_falls_back_when_font_source_returns_err() {
    struct AlwaysNotFoundFontSource;
    impl FontSource for AlwaysNotFoundFontSource {
        fn name(&self) -> &'static str {
            "not-found-font"
        }
        fn load_font(&self, _query: &FontQuery<'_>) -> Option<Result<FontFaceData, AssetError>> {
            None
        }
        fn load_uri(&self, _uri: &str) -> Option<Result<FontFaceData, AssetError>> {
            Some(Err(AssetError::NotFound))
        }
    }

    let bytes: Arc<[u8]> = Arc::from([0x00, 0x01, 0x00, 0x00, 9, 8, 7, 6].as_slice());
    let chain = FontSourceChain::with_sources([Arc::new(AlwaysNotFoundFontSource) as Arc<dyn FontSource>]);
    let assets = AssetSourceChain::with_sources([Arc::new(StaticAssetSource {
        uri: "asset://fonts/recovered.ttf",
        bytes: Arc::clone(&bytes),
    }) as Arc<dyn AssetSource>]);

    // P0-5: FontSource returning `Some(Err(NotFound))` must NOT short-circuit AssetSourceChain fallback.
    let recovered = chain
        .load_uri_with_assets("asset://fonts/recovered.ttf", &assets)
        .expect("asset fallback should run")
        .expect("asset fallback should succeed");
    assert_eq!(&*recovered.bytes, &*bytes);

    // When AssetSourceChain also declines, preserve the first FontSource error.
    let err = chain
        .load_uri_with_assets("asset://fonts/still-missing.ttf", &assets)
        .expect("error preserved")
        .expect_err("should fail");
    assert_eq!(err, AssetError::NotFound);
}
