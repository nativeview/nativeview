//! End-to-end integration test proving custom [`AssetSource`] + custom [`ResourceDecoder`]
//! plug cleanly into [`ImageCache`] (sync & async), preserve zero-alloc warm handle validation,
//! and trim cleanly through [`MemoryPressureHub`].

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;

use nativeview_image::{
    image_decoders, DataUriAssetSource, DecodeMode, DecodedImage, ImageCache, ImageDecodeError,
    ImageDecodeParams, ImageDecoder, ImageFit, ImageLookup, PngResourceDecoder,
};
use nativeview_resources::{
    AssetError, AssetPayload, AssetSource, AssetSourceChain, DecodedResource, DecoderChain,
    MemoryPressureHub, MemoryPressureLevel, MemoryTrimParticipant,
    ResourceDecoder,
};
use nativeview_test_support::{assert_counts_only_this_thread, count_allocs};

nativeview_test_support::install_counting_allocator!();

/// Custom raw-pixel format `"NVRAW"` + `[w, h, r, g, b, a]` decoded via [`ResourceDecoder`].
struct CustomRawImageDecoder {
    decode_calls: AtomicUsize,
}

impl ResourceDecoder<DecodedImage, ImageDecodeParams, ImageDecodeError> for CustomRawImageDecoder {
    fn name(&self) -> &'static str {
        "custom-nvraw"
    }

    fn can_decode(&self, bytes: &[u8]) -> bool {
        bytes.len() == 11 && &bytes[..5] == b"NVRAW"
    }

    fn decode(
        &self,
        bytes: &[u8],
        _params: &ImageDecodeParams,
    ) -> Option<Result<DecodedResource<DecodedImage>, ImageDecodeError>> {
        if !self.can_decode(bytes) {
            return None;
        }
        self.decode_calls.fetch_add(1, Ordering::Relaxed);
        let w = u32::from(bytes[5]);
        let h = u32::from(bytes[6]);
        let px = [bytes[7], bytes[8], bytes[9], bytes[10]];
        let mut rgba = Vec::with_capacity((w * h * 4) as usize);
        for _ in 0..(w * h) {
            rgba.extend_from_slice(&px);
        }
        let img = DecodedImage::from_rgba(w, h, rgba);
        Some(img.map(|i| {
            let cost = i.byte_len();
            DecodedResource::new(i, cost)
        }))
    }
}

/// Custom virtual scheme `custom://solid/<r>/<g>/<b>` returning `"NVRAW"` payloads.
struct CustomSchemeAssetSource {
    load_calls: AtomicUsize,
}

impl AssetSource for CustomSchemeAssetSource {
    fn name(&self) -> &'static str {
        "custom-scheme"
    }

    fn can_load(&self, uri: &str) -> bool {
        uri.starts_with("custom://")
    }

    fn load(&self, uri: &str) -> Option<Result<AssetPayload, AssetError>> {
        let rest = uri.strip_prefix("custom://")?;
        self.load_calls.fetch_add(1, Ordering::Relaxed);
        match rest {
            "red" => Some(Ok(AssetPayload::new(vec![b'N', b'V', b'R', b'A', b'W', 4, 4, 255, 0, 0, 255]))),
            "green" => Some(Ok(AssetPayload::new(vec![b'N', b'V', b'R', b'A', b'W', 8, 8, 0, 255, 0, 255]))),
            _ => Some(Err(AssetError::NotFound)),
        }
    }
}

#[test]
fn custom_asset_source_and_decoder_end_to_end_with_hub_trim() {
    assert_counts_only_this_thread();

    let source = Arc::new(CustomSchemeAssetSource {
        load_calls: AtomicUsize::new(0),
    });
    let decoder = Arc::new(CustomRawImageDecoder {
        decode_calls: AtomicUsize::new(0),
    });

    let cache = Arc::new(ImageCache::new(16, 4096));
    cache.register_asset_source(Arc::clone(&source) as Arc<dyn AssetSource>);
    cache.register_decoder(
        Arc::clone(&decoder) as Arc<ImageDecoder>,
    );

    // 1. Synchronous load + decode through custom AssetSource + custom ResourceDecoder.
    let (handle_opt, red) = cache.get_or_decode_with_handle("custom://red").unwrap();
    let handle = handle_opt.expect("resident handle");
    assert_eq!((red.width(), red.height()), (4, 4));
    assert_eq!(&red.rgba()[..4], &[255, 0, 0, 255]);
    assert_eq!(source.load_calls.load(Ordering::Relaxed), 1);
    assert_eq!(decoder.decode_calls.load(Ordering::Relaxed), 1);

    // Warm lock-free handle validation allocates 0 bytes.
    let (live, allocs) = count_allocs(|| cache.is_handle_live(handle));
    assert!(live);
    assert_eq!(allocs, 0, "warm ImageCache::is_handle_live must allocate 0 bytes");

    // 2. Async worker pool load + decode through custom AssetSource + custom ResourceDecoder.
    let wakes = Arc::new(AtomicUsize::new(0));
    let wakes_clone = Arc::clone(&wakes);
    cache.set_wake_sink(Some(Arc::new(move || {
        wakes_clone.fetch_add(1, Ordering::Relaxed);
    })));
    cache.set_decode_mode(DecodeMode::Async);

    let pending = cache.lookup_or_enqueue_for_draw("custom://green", 64.0, 64.0, ImageFit::Contain, || None);
    assert!(matches!(pending, ImageLookup::Pending { .. }));
    cache.drain_workers();
    assert_eq!(wakes.load(Ordering::Relaxed), 1);

    let hit = cache.lookup_or_enqueue_for_draw("custom://green", 64.0, 64.0, ImageFit::Contain, || None);
    let ImageLookup::Hit { image: green, .. } = hit else {
        panic!("expected cached Hit after worker drain");
    };
    assert_eq!((green.width(), green.height()), (8, 8));
    assert_eq!(&green.rgba()[..4], &[0, 255, 0, 255]);
    assert_eq!(cache.len(), 2);

    // 3. MemoryPressureHub Critical trim evicts cached entries and invalidates lock-free handle.
    let hub = MemoryPressureHub::new();
    let _reg = hub.register_scoped(Arc::clone(&cache) as Arc<dyn MemoryTrimParticipant>);
    let report = hub.notify(MemoryPressureLevel::Critical);
    assert_eq!(report.participants_notified, 1);
    assert_eq!(report.entries_evicted, 2);
    assert!(report.bytes_freed >= 4 * 4 * 4 + 8 * 8 * 4);
    assert!(cache.is_empty());
    assert!(!cache.is_handle_live(handle));
}

#[test]
fn data_uri_source_and_png_decoder_and_isolated_chains() {
    let png = nativeview_image::encode_rgba_png(2, 2, &[10, 20, 30, 255].repeat(4)).unwrap();
    let png_dec = PngResourceDecoder;
    assert!(png_dec.can_decode(&png));
    let decoded = png_dec
        .decode(&png, &ImageDecodeParams::default())
        .unwrap()
        .unwrap();
    assert_eq!((decoded.value.width(), decoded.value.height()), (2, 2));
    assert_eq!(decoded.cost_bytes, 16);

    // An isolated ImageCache only sees its explicit chains.
    let sources = AssetSourceChain::with_sources([Arc::new(DataUriAssetSource::default()) as Arc<dyn AssetSource>]);
    let decoders = DecoderChain::with_decoders([
        Arc::new(PngResourceDecoder) as Arc<ImageDecoder>,
    ]);
    let cache = ImageCache::isolated(8, 1024, sources, decoders);
    let uri = "data:image/rgba;width=1;height=1;base64,AP8A/w==";
    let img = cache.get_or_decode(uri).unwrap();
    assert_eq!((img.width(), img.height()), (1, 1));
    assert!(matches!(cache.get_or_decode("custom://red"), Err(ImageDecodeError::UnsupportedFormat(_))));
}

#[test]
fn process_wide_chains_serve_default_caches_but_not_isolated_ones() {
    struct GlobalScheme;
    impl AssetSource for GlobalScheme {
        fn name(&self) -> &'static str {
            "test-global-scheme"
        }
        fn can_load(&self, uri: &str) -> bool {
            uri.starts_with("pluggable-global://")
        }
        fn load(&self, uri: &str) -> Option<Result<AssetPayload, AssetError>> {
            self.can_load(uri).then(|| Ok(AssetPayload::new(vec![b'N', b'V', b'R', b'A', b'W', 2, 2, 1, 2, 3, 255])))
        }
    }
    AssetSourceChain::global().register(Arc::new(GlobalScheme));
    image_decoders().register(Arc::new(CustomRawImageDecoder { decode_calls: AtomicUsize::new(0) }));

    let img = ImageCache::new(4, 4096).get_or_decode("pluggable-global://x").unwrap();
    assert_eq!((img.width(), img.height(), &img.rgba()[..4]), (2, 2, &[1, 2, 3, 255][..]));
    // PNG stays decodable through the seeded built-in behind the registered decoder.
    let png = nativeview_image::encode_rgba_png(1, 1, &[9, 9, 9, 255]).unwrap();
    assert_eq!(nativeview_image::decode_encoded_bytes_scaled(&png, None).unwrap().rgba(), &[9, 9, 9, 255]);

    let isolated = ImageCache::isolated(4, 4096, AssetSourceChain::new(), DecoderChain::new());
    assert!(isolated.get_or_decode("pluggable-global://x").is_err());
    AssetSourceChain::global().unregister("test-global-scheme");
    assert!(ImageCache::new(4, 4096).get_or_decode("pluggable-global://x").is_err());
}

#[test]
fn source_errors_stay_typed_and_data_uris_are_capped() {
    let cache = ImageCache::new(4, 4096);
    cache.register_asset_source(Arc::new(CustomSchemeAssetSource { load_calls: AtomicUsize::new(0) }));
    assert_eq!(cache.get_or_decode("custom://missing").unwrap_err(), ImageDecodeError::Asset(AssetError::NotFound));
    assert_eq!(
        cache.get_or_decode("data:image/png;base64,@@@@").unwrap_err(),
        ImageDecodeError::Asset(AssetError::InvalidEncoding)
    );
    assert!(matches!(
        cache.get_or_decode("data:image/rgba;base64,AP8A/w==").unwrap_err(),
        ImageDecodeError::Asset(AssetError::InvalidUri(_))
    ));
    assert_eq!(
        cache.get_or_decode("data:text/plain;base64,AAAA").unwrap_err(),
        ImageDecodeError::Asset(AssetError::Unsupported)
    );

    let capped = DataUriAssetSource::with_max_bytes(8);
    assert!(matches!(capped.load("data:image/png;base64,AAAAAAAAAAAA"), Some(Err(AssetError::TooLarge { limit: 8, .. }))));
    let fits = capped.load("data:image/png;base64,AAAAAAAA").unwrap().unwrap();
    assert_eq!((fits.bytes.len(), fits.media_type.as_deref()), (6, Some("image/png;base64")));
}

/// Panics on `"PANIC"` payloads.
struct PanickingDecoder;

impl ResourceDecoder<DecodedImage, ImageDecodeParams, ImageDecodeError> for PanickingDecoder {
    fn name(&self) -> &'static str {
        "test-panicking"
    }
    fn can_decode(&self, bytes: &[u8]) -> bool {
        bytes == b"PANIC"
    }
    fn decode(&self, bytes: &[u8], _: &ImageDecodeParams) -> Option<Result<DecodedResource<DecodedImage>, ImageDecodeError>> {
        assert!(!self.can_decode(bytes), "decoder bug");
        None
    }
}

#[test]
fn a_panicking_decoder_fails_typed_and_enters_the_backoff() {
    let cache = ImageCache::new(4, 4096);
    cache.register_decoder(Arc::new(PanickingDecoder));
    // `UEFOSUM=` is base64 for "PANIC".
    let uri = "data:image/x-test;base64,UEFOSUM=";
    assert_eq!(cache.get_or_decode(uri).unwrap_err(), ImageDecodeError::DecoderPanicked);
    cache.set_decode_mode(DecodeMode::Sync);
    assert!(matches!(cache.lookup_or_enqueue_for_draw(uri, 8.0, 8.0, ImageFit::Contain, || None), ImageLookup::Failed));
    // Inside the backoff the decoder is not called again (no repeated panic per frame).
    assert!(matches!(cache.lookup_or_enqueue_for_draw(uri, 8.0, 8.0, ImageFit::Contain, || None), ImageLookup::Failed));
    assert_eq!(cache.decode_count(), 0);
}

#[test]
fn decoder_errors_reach_cache_callers_typed() {
    let cache = ImageCache::new(4, 4096);
    // A PNG signature followed by garbage: the built-in PNG decoder's own error, not a string.
    let uri = "data:image/png;base64,iVBORw0KGgoAAAAA";
    assert!(matches!(cache.get_or_decode(uri).unwrap_err(), ImageDecodeError::InvalidPng(_)));
    let bare = cache.get_or_decode("data:image/rgba;base64,AP8A/w==");
    assert!(matches!(bare, Err(ImageDecodeError::Asset(AssetError::InvalidUri(_)))));
}

#[cfg(not(target_arch = "wasm32"))]
#[test]
fn http_fetch_disk_cache_resize_multiplier_and_bucket_aligned_prefetch() {
    use std::io::{Read, Write};
    use std::net::TcpListener;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::thread;

    use nativeview_image::{
        clamp_resize_multiplier, compute_decode_bucket_scaled, encode_rgba_png, CachingAssetSource,
        DiskImageCache, HttpImageAssetSource, ImageCache, ImageFit, ImageLookup, SsrfPolicy,
        StdHttpTransport,
    };

    // 1. Policy multiplier clamping + bucket scaling.
    assert_eq!(clamp_resize_multiplier(f32::NAN), 1.0);
    assert_eq!(clamp_resize_multiplier(-2.0), 1.0);
    assert_eq!(clamp_resize_multiplier(0.05), 0.25);
    assert_eq!(clamp_resize_multiplier(9.0), 4.0);
    assert_eq!(compute_decode_bucket_scaled(4000, 2000, 200.0, 200.0, ImageFit::Contain, 1.0), 256);
    assert_eq!(compute_decode_bucket_scaled(4000, 2000, 200.0, 200.0, ImageFit::Contain, 2.0), 512);

    // Build a 600x400 solid-teal PNG (> SMALL_ICON_NATURAL_THRESHOLD_PX so bucket downscaling runs).
    let (nat_w, nat_h) = (600u32, 400u32);
    let mut rgba = vec![0u8; (nat_w * nat_h * 4) as usize];
    for px in rgba.as_chunks_mut::<4>().0 {
        px.copy_from_slice(&[0x10, 0xA0, 0xC8, 0xFF]);
    }
    let png = encode_rgba_png(nat_w, nat_h, &rgba).expect("encode 600x400 png");

    // 2. Real loopback HTTP/1.1 server supporting redirect, chunked encoding, HTML error, and 404.
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind loopback");
    let addr = listener.local_addr().unwrap();
    let hits = Arc::new(AtomicUsize::new(0));
    let server_hits = Arc::clone(&hits);
    let png_for_server = png.clone();
    let server = thread::spawn(move || {
        for _ in 0..5 {
            let Ok((mut stream, _)) = listener.accept() else {
                break;
            };
            let mut req_buf = [0u8; 2048];
            let n = stream.read(&mut req_buf).unwrap_or(0);
            let req = String::from_utf8_lossy(&req_buf[..n]);
            let path = req.lines().next().and_then(|l| l.split_whitespace().nth(1)).unwrap_or("/");
            match path {
                "/redirect.png" => {
                    let resp = "HTTP/1.1 302 Found\r\nLocation: /photo.png\r\nContent-Length: 0\r\nConnection: close\r\n\r\n";
                    let _ = stream.write_all(resp.as_bytes());
                }
                "/photo.png" => {
                    server_hits.fetch_add(1, Ordering::SeqCst);
                    let hdr = "HTTP/1.1 200 OK\r\nContent-Type: image/png\r\nTransfer-Encoding: chunked\r\nConnection: close\r\n\r\n";
                    let _ = stream.write_all(hdr.as_bytes());
                    let mid = png_for_server.len() / 2;
                    let _ = write!(stream, "{:x}\r\n", mid);
                    let _ = stream.write_all(&png_for_server[..mid]);
                    let _ = stream.write_all(b"\r\n");
                    let _ = write!(stream, "{:x}\r\n", png_for_server.len() - mid);
                    let _ = stream.write_all(&png_for_server[mid..]);
                    let _ = stream.write_all(b"\r\n0\r\n\r\n");
                }
                "/ssrf" => {
                    let resp = "HTTP/1.1 302 Found\r\nLocation: file:///etc/passwd\r\nContent-Length: 0\r\nConnection: close\r\n\r\n";
                    let _ = stream.write_all(resp.as_bytes());
                }
                "/error.html" => {
                    let resp = "HTTP/1.1 200 OK\r\nContent-Type: text/html; charset=utf-8\r\nContent-Length: 13\r\nConnection: close\r\n\r\n<html>no</html>";
                    let _ = stream.write_all(resp.as_bytes());
                }
                _ => {
                    let resp = "HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n";
                    let _ = stream.write_all(resp.as_bytes());
                }
            }
            let _ = stream.flush();
        }
    });

    let tmp_dir = std::env::temp_dir().join(format!(
        "nv-img-disk-test-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    let disk = Arc::new(DiskImageCache::new(&tmp_dir, 4, 2 * 1024 * 1024).expect("disk cache"));
    let http = Arc::new(HttpImageAssetSource::new(Arc::new(
        StdHttpTransport::default().with_ssrf_policy(SsrfPolicy::AllowLoopback),
    )));
    let cached_src = Arc::new(CachingAssetSource::new(Arc::clone(&disk), Arc::clone(&http) as Arc<dyn AssetSource>));

    // SSRF file:// redirect, HTML error page, and 404 are rejected cleanly.
    assert!(matches!(
        http.load(&format!("http://{addr}/ssrf")),
        Some(Err(AssetError::Unsupported))
    ));
    assert!(matches!(
        http.load(&format!("http://{addr}/error.html")),
        Some(Err(AssetError::Unsupported))
    ));
    assert!(matches!(
        http.load(&format!("http://{addr}/missing.png")),
        Some(Err(AssetError::NotFound))
    ));

    // 3. Bucket-aligned prefetch fetches over HTTP (following 302 -> chunked 200), warms disk + LRU.
    let url = format!("http://{addr}/redirect.png");
    let cache = ImageCache::with_extra_sources(16, 4 * 1024 * 1024, [Arc::clone(&cached_src) as Arc<dyn AssetSource>]);
    assert!(matches!(
        cache.prefetch(&url, 120.0, 80.0, ImageFit::Contain, 1.0),
        ImageLookup::Pending { .. }
    ));
    cache.drain_workers();
    assert_eq!(hits.load(Ordering::SeqCst), 1, "network should be hit exactly once");
    assert_eq!(disk.stats().entries, 1, "encoded PNG persisted atomically on disk");

    // Draw at same size + multiplier 1.0 is an immediate exact Hit at bucket 128!
    match cache.lookup_or_enqueue_for_draw_scaled(&url, 120.0, 80.0, ImageFit::Contain, 1.0, || None) {
        ImageLookup::Hit { image, exact, .. } => {
            assert!(exact);
            assert!(image.width() <= 128 && image.height() <= 128);
            assert_eq!(image.pixel_clamped(4, 4).g, 0xA0);
        }
        other => panic!("expected Hit after prefetch, got {other:?}"),
    }

    // Cold second ImageCache backed by the SAME disk cache serves higher-res zoom (2.0x -> bucket 256)
    // with ZERO network requests!
    let cache2 = ImageCache::with_extra_sources(16, 4 * 1024 * 1024, [Arc::clone(&cached_src) as Arc<dyn AssetSource>]);
    assert!(matches!(
        cache2.prefetch(&url, 120.0, 80.0, ImageFit::Contain, 2.0),
        ImageLookup::Pending { .. }
    ));
    cache2.drain_workers();
    assert_eq!(hits.load(Ordering::SeqCst), 1, "second cache must hit disk cache with 0 network calls");
    assert_eq!(disk.stats().hits, 1);
    match cache2.lookup_or_enqueue_for_draw_scaled(&url, 120.0, 80.0, ImageFit::Contain, 2.0, || None) {
        ImageLookup::Hit { image, exact, .. } => {
            assert!(exact);
            assert_eq!(image.width().max(image.height()), 256);
        }
        other => panic!("expected 2x zoom bucket Hit from disk cache, got {other:?}"),
    }

    // Disk cache budget eviction keeps entries <= max_entries (4).
    for i in 0..6 {
        let _ = disk.put(&format!("http://example.invalid/{i}.png"), &png, Some("image/png"));
    }
    assert!(disk.stats().entries <= 4);
    assert!(disk.clear().unwrap() <= 4);
    let _ = std::fs::remove_dir_all(&tmp_dir);
    let _ = server.join();
}

#[cfg(not(target_arch = "wasm32"))]
#[test]
fn std_http_transport_defaults_fail_closed_and_respects_custom_limits_and_timeouts() {
    use std::io::{Read, Write};
    use std::net::TcpListener;
    use std::thread;
    use std::time::{Duration, Instant};

    use nativeview_image::{HttpImageAssetSource, SsrfPolicy, StdHttpTransport};

    // Default StdHttpTransport is fail-closed (BlockNonGlobal).
    let default_transport = StdHttpTransport::default();
    assert_eq!(default_transport.ssrf_policy(), SsrfPolicy::BlockNonGlobal);
    let strict = HttpImageAssetSource::new(Arc::new(default_transport));
    assert!(matches!(
        strict.load("http://127.0.0.1:9/secret.png"),
        Some(Err(AssetError::InvalidUri(_)))
    ));
    assert!(matches!(
        strict.load("http://169.254.169.254/latest/meta-data"),
        Some(Err(AssetError::InvalidUri(_)))
    ));

    // Caller-configured max_redirects (> 5) and > 16 MiB max_bytes (17 MiB payload) are respected
    // without silently clamping to nativeview-http's 16 MiB / 5-hop Direct-FFI defaults, and
    // read_timeout triggers promptly even when connect_timeout is long.
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind loopback");
    let addr = listener.local_addr().expect("addr");
    const LARGE_LEN: usize = 17 * 1024 * 1024;
    let server = thread::spawn(move || {
        // 7 redirect hops -> /big (8 requests) + 1 stalled request = 9 accepts.
        for _ in 0..9 {
            let Ok((mut stream, _)) = listener.accept() else {
                break;
            };
            let mut req_buf = [0u8; 2048];
            let n = stream.read(&mut req_buf).unwrap_or(0);
            let req = String::from_utf8_lossy(&req_buf[..n]);
            let path = req
                .lines()
                .next()
                .and_then(|l| l.split_whitespace().nth(1))
                .unwrap_or("/");
            if let Some(rest) = path.strip_prefix("/hop/") {
                let hop: u32 = rest.parse().unwrap_or(0);
                let next = if hop >= 6 {
                    "/big".to_owned()
                } else {
                    format!("/hop/{}", hop + 1)
                };
                let resp = format!(
                    "HTTP/1.1 302 Found\r\nLocation: {next}\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
                );
                let _ = stream.write_all(resp.as_bytes());
            } else if path == "/big" {
                let hdr = format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: image/png\r\nContent-Length: {LARGE_LEN}\r\nConnection: close\r\n\r\n"
                );
                let _ = stream.write_all(hdr.as_bytes());
                let chunk = vec![0x5Au8; 64 * 1024];
                let mut rem = LARGE_LEN;
                while rem > 0 {
                    let take = rem.min(chunk.len());
                    if stream.write_all(&chunk[..take]).is_err() {
                        break;
                    }
                    rem -= take;
                }
            } else if path == "/stall" {
                thread::sleep(Duration::from_millis(600));
            }
            let _ = stream.flush();
        }
    });

    // 7 redirects + 17 MiB body succeeds under StdHttpTransport with max_redirects = 8 & default 32 MiB asset cap.
    let big_src = HttpImageAssetSource::new(Arc::new(
        StdHttpTransport::new(Duration::from_secs(5), Duration::from_secs(10), 8)
            .with_ssrf_policy(SsrfPolicy::AllowLoopback),
    ));
    let payload = big_src
        .load(&format!("http://{addr}/hop/0"))
        .expect("handles http")
        .expect("17 MiB response after 7 redirects must succeed");
    assert_eq!(payload.bytes.len(), LARGE_LEN);

    // Long connect_timeout (10s) with short read_timeout (120ms) times out promptly on a stalled read.
    let fast_read = HttpImageAssetSource::new(Arc::new(
        StdHttpTransport::new(Duration::from_secs(10), Duration::from_millis(120), 2)
            .with_ssrf_policy(SsrfPolicy::AllowLoopback),
    ));
    let t0 = Instant::now();
    let err = fast_read
        .load(&format!("http://{addr}/stall"))
        .expect("handles http")
        .expect_err("stalled read must time out");
    assert!(matches!(err, AssetError::Io(_)));
    assert!(
        t0.elapsed() < Duration::from_secs(2),
        "read_timeout should fire promptly without waiting for 10s connect_timeout, elapsed={:?}",
        t0.elapsed()
    );

    let _ = server.join();
}
