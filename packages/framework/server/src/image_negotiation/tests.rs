use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use bytes::Bytes;
use http::header::{ACCEPT, CACHE_CONTROL, CONTENT_TYPE, ETAG, IF_NONE_MATCH, RETRY_AFTER, VARY};
use http::{HeaderMap, HeaderValue, Method, Request, StatusCode};

use super::codec::inflate_zlib_bounded;
use super::*;
use crate::media::parse_rfc9110_qvalue;
use crate::{AnonymousAuth, CsrfPolicy, HttpRouter, RpcRegistry, Server, ServerConfig};

fn sample_png(w: u32, h: u32) -> Bytes {
    let mut rgba = Vec::with_capacity((w * h * 4) as usize);
    for y in 0..h {
        for x in 0..w {
            rgba.extend_from_slice(&[(x % 256) as u8, (y % 256) as u8, 128, 255]);
        }
    }
    Bytes::from(encode_png(&DecodedFrame { width: w, height: h, rgba }).expect("encode png"))
}

struct AvifCapableTestCodec;

impl ImageTransformCodec for AvifCapableTestCodec {
    fn supported_output_formats(&self) -> &[NegotiatedImageFormat] {
        &[
            NegotiatedImageFormat::Avif,
            NegotiatedImageFormat::Webp,
            NegotiatedImageFormat::Png,
        ]
    }

    fn decode(
        &self,
        bytes: &[u8],
        max_source_bytes: usize,
        max_dim: u32,
        max_pixels: u64,
    ) -> Result<DecodedFrame, String> {
        decode_png_strict(bytes, max_source_bytes, max_dim, max_pixels)
    }

    fn encode(
        &self,
        frame: &DecodedFrame,
        format: NegotiatedImageFormat,
        _quality: u8,
    ) -> Result<Vec<u8>, String> {
        match format {
            NegotiatedImageFormat::Avif => {
                let mut out = b"\x00\x00\x00\x10ftypavif".to_vec();
                out.extend_from_slice(&frame.width.to_be_bytes());
                out.extend_from_slice(&frame.height.to_be_bytes());
                Ok(out)
            }
            NegotiatedImageFormat::Webp => {
                let mut out = b"RIFF\x10\x00\x00\x00WEBPVP8 ".to_vec();
                out.extend_from_slice(&frame.width.to_be_bytes());
                out.extend_from_slice(&frame.height.to_be_bytes());
                Ok(out)
            }
            NegotiatedImageFormat::Png => encode_png(frame),
            other => Err(format!("unsupported {}", other.mime())),
        }
    }
}

#[test]
fn negotiates_accept_headers_and_falls_back_safely_when_accept_is_absent() {
    let variants = [
        NegotiatedImageFormat::Avif,
        NegotiatedImageFormat::Webp,
        NegotiatedImageFormat::Png,
    ];
    // Absent or empty Accept header MUST NOT blindly serve AVIF when PNG is available (P2 #12).
    assert_eq!(
        negotiate_image_accept(&HeaderMap::new(), &variants),
        Some(NegotiatedImageFormat::Png)
    );
    assert_eq!(
        negotiate_image_accept_str("", &variants),
        Some(NegotiatedImageFormat::Png)
    );

    let mut headers = HeaderMap::new();
    headers.append(ACCEPT, HeaderValue::from_static("image/png;q=0.7"));
    headers.append(
        ACCEPT,
        HeaderValue::from_static("image/avif,image/webp,*/*;q=0.8"),
    );
    let chosen = negotiate_image_accept(&headers, &variants).expect("chosen");
    assert_eq!(chosen, NegotiatedImageFormat::Avif);

    let imm = build_negotiated_image_response(
        chosen,
        Bytes::from_static(b"avif"),
        Some("\"abc\""),
        true,
    );
    assert_eq!(imm.status(), StatusCode::OK);
    assert_eq!(imm.headers().get(CONTENT_TYPE).unwrap(), "image/avif");
    assert_eq!(imm.headers().get(VARY).unwrap(), "Accept");
    assert_eq!(
        imm.headers().get(CACHE_CONTROL).unwrap(),
        "public, max-age=31536000, immutable"
    );
    assert_eq!(imm.headers().get(ETAG).unwrap(), "\"abc\"");

    let reval = build_negotiated_image_response(
        NegotiatedImageFormat::Webp,
        Bytes::new(),
        None,
        false,
    );
    assert_eq!(
        reval.headers().get(CACHE_CONTROL).unwrap(),
        "public, max-age=0, must-revalidate"
    );
    assert!(reval.headers().get(ETAG).is_none());
}

#[test]
fn enforces_specificity_q_zero_repeated_q_rejection_and_strict_qvalue() {
    let variants = [
        NegotiatedImageFormat::Jpeg,
        NegotiatedImageFormat::Webp,
        NegotiatedImageFormat::Avif,
    ];
    assert_eq!(
        negotiate_image_accept_str("image/avif;q=0, */*;q=0.8", &variants),
        Some(NegotiatedImageFormat::Webp)
    );
    assert_eq!(
        negotiate_image_accept_str("image/webp, */*", &variants),
        Some(NegotiatedImageFormat::Webp)
    );
    assert_eq!(
        negotiate_image_accept_str("image/avif;q=0.9;q=0.1, image/webp;q=0.5", &variants),
        Some(NegotiatedImageFormat::Webp)
    );
    for bad in ["1.001", "1.0000", ".9", "+0.9", "-0.5", "0.1234", "NaN"] {
        assert_eq!(parse_rfc9110_qvalue(bad), None, "must reject {bad}");
    }
    assert_eq!(parse_rfc9110_qvalue("0"), Some(0));
    assert_eq!(parse_rfc9110_qvalue("0.5"), Some(500));
    assert_eq!(parse_rfc9110_qvalue("0.075"), Some(75));
    assert_eq!(parse_rfc9110_qvalue("1.000"), Some(1000));
}

#[test]
fn negotiate_image_accept_str_rejects_crlf_control_chars_and_handles_ows_only() {
    let variants = [
        NegotiatedImageFormat::Avif,
        NegotiatedImageFormat::Webp,
        NegotiatedImageFormat::Png,
    ];
    for bad in [
        "image/webp\r\n",
        "\r\nimage/webp",
        "image/webp;q=0.9\r\n",
        "image/webp\n",
        "\r\n",
        "image/avif;q=0\r\n, */*",
    ] {
        assert_eq!(
            negotiate_image_accept_str(bad, &variants),
            None,
            "must reject CR/LF control chars in {bad:?}"
        );
    }
    assert_eq!(
        negotiate_image_accept_str(" \t ", &variants),
        Some(NegotiatedImageFormat::Png)
    );
    assert_eq!(
        negotiate_image_accept_str(" image/webp \t ; q=0.9 ", &variants),
        Some(NegotiatedImageFormat::Webp)
    );
}

#[test]
fn prebuilt_manifest_index_snaps_falls_back_across_widths_and_hardens_json_parsing() {
    let manifest_json = r#"{
      "schema_version": 1,
      "entry": { "path": "assets/app.111111111111.js", "hash": "111111111111", "raw_bytes": 10 },
      "images": {
        "images/hero.png": {
          "intrinsic_width": 1024,
          "intrinsic_height": 512,
          "original_mime": "image/png",
          "fallback_path": "assets/hero-1024w.pnghash1024.png",
          "variants": [
            { "path": "assets/hero-320w.avif320.avif", "hash": "avif320", "width": 320, "height": 160, "mime": "image/avif", "raw_bytes": 100 },
            { "path": "assets/hero-640w.webp640.webp", "hash": "webp640", "width": 640, "height": 320, "mime": "image/webp", "raw_bytes": 220 },
            { "path": "assets/hero-640w.png640.png",   "hash": "png640",  "width": 640, "height": 320, "mime": "image/png",  "raw_bytes": 400 }
          ]
        }
      }
    }"#;
    let index = ImageManifestIndex::from_asset_manifest_json(manifest_json).expect("parse manifest");
    let hero = index.get("images/hero.png").expect("hero entry");

    // 1. AVIF preferred at snapped width 320 (req=250 -> snaps to 320).
    let mut h_avif = HeaderMap::new();
    h_avif.insert(ACCEPT, HeaderValue::from_static("image/avif,image/webp,*/*"));
    let loads = AtomicUsize::new(0);
    let r1 = serve_manifest_image(&h_avif, hero, Some(250), None, |path| {
        loads.fetch_add(1, Ordering::SeqCst);
        assert_eq!(path, "assets/hero-320w.avif320.avif");
        Some(Bytes::from_static(b"avif-320-data"))
    });
    assert_eq!(r1.status(), StatusCode::OK);
    assert_eq!(r1.headers().get(CONTENT_TYPE).unwrap(), "image/avif");
    assert_eq!(r1.headers().get(VARY).unwrap(), "Accept");
    assert_eq!(
        r1.headers().get(CACHE_CONTROL).unwrap(),
        "public, max-age=31536000, immutable"
    );
    let etag = r1.headers().get(ETAG).unwrap().to_str().unwrap().to_owned();
    assert_eq!(etag, "\"avif320\"");

    // 2. If-None-Match -> 304 Not Modified with Vary: Accept without calling load_bytes.
    h_avif.insert(IF_NONE_MATCH, HeaderValue::from_str(&etag).unwrap());
    let r304 = serve_manifest_image(&h_avif, hero, Some(250), None, |_| {
        loads.fetch_add(1, Ordering::SeqCst);
        Some(Bytes::from_static(b"should-not-load"))
    });
    assert_eq!(r304.status(), StatusCode::NOT_MODIFIED);
    assert_eq!(r304.headers().get(VARY).unwrap(), "Accept");
    assert_eq!(loads.load(Ordering::SeqCst), 1);

    // 3. P2 #13: width 320 only has AVIF; client excludes AVIF (`image/avif;q=0, image/webp`) ->
    //    must fall back to nearby width 640 WebP instead of returning 406!
    let mut h_no_avif = HeaderMap::new();
    h_no_avif.insert(ACCEPT, HeaderValue::from_static("image/avif;q=0, image/webp"));
    let r_fallback = serve_manifest_image(&h_no_avif, hero, Some(300), None, |path| {
        assert_eq!(path, "assets/hero-640w.webp640.webp");
        Some(Bytes::from_static(b"webp-640"))
    });
    assert_eq!(r_fallback.status(), StatusCode::OK);
    assert_eq!(r_fallback.headers().get(CONTENT_TYPE).unwrap(), "image/webp");

    // 4. Hardened JSON manifest parser regressions (P1 #9):
    // Trailing garbage rejected.
    assert!(ImageManifestIndex::from_asset_manifest_json(r#"{"images":{}} trailing"#).is_err());
    // Non-integer width rejected.
    assert!(
        ImageManifestIndex::from_asset_manifest_json(
            r#"{"images":{"a.png":{"intrinsic_width":10.5,"intrinsic_height":10,"variants":[]}}}"#
        )
        .is_err()
    );
    // Unsafe variant path (`..`, leading `/`, `:`) and quote-injecting hash rejected.
    assert!(
        ImageManifestIndex::from_asset_manifest_json(
            r#"{"images":{"a.png":{"intrinsic_width":10,"intrinsic_height":10,"variants":[{"path":"../evil.png","hash":"abc","width":10,"height":10,"mime":"image/png"}]}}}"#
        )
        .is_err()
    );
    assert!(
        ImageManifestIndex::from_asset_manifest_json(
            r#"{"images":{"a.png":{"intrinsic_width":10,"intrinsic_height":10,"variants":[{"path":"assets/a.png","hash":"bad\"etag","width":10,"height":10,"mime":"image/png"}]}}}"#
        )
        .is_err()
    );
    // Unescaped control char and lone UTF-16 surrogate rejected; valid surrogate pair accepted.
    assert!(ImageManifestIndex::from_asset_manifest_json("{\"a\":\"\x01\"}").is_err());
    assert!(ImageManifestIndex::from_asset_manifest_json(r#"{"a":"\uD83D"}"#).is_err());
    assert!(ImageManifestIndex::from_asset_manifest_json(r#"{"a":"\uD83D\uDE00"}"#).is_ok());
}

#[test]
fn on_demand_service_resizes_dedups_post_clamp_cache_rejects_traversal_and_limits_concurrency() {
    let src_png = sample_png(80, 40); // 2:1 aspect ratio
    // Compressed PNG MUST be dramatically smaller than raw 4-BPP RGBA (80*40*4 = 12,800 bytes) (P1 #5).
    assert!(
        src_png.len() < 4_000,
        "expected genuinely compressed PNG, got {} bytes",
        src_png.len()
    );

    let svc = Arc::new(ImageTransformService::with_codec(
        ImageTransformConfig {
            allowed_widths: vec![20, 40, 160, 320],
            width_policy: ImageWidthPolicy::SnapNearest,
            max_source_bytes: 1024 * 1024,
            max_source_pixels: 100_000,
            max_output_dim: 512,
            cache_max_entries: 4,
            cache_max_bytes: 64 * 1024,
            quality: 80,
            cache_control: None,
            max_concurrent_transforms: 1,
        },
        Arc::new(AvifCapableTestCodec),
    ));

    // Path traversal, null bytes, colons, percent-encoded separators/dots, and invalid widths rejected with 400.
    let h_any = HeaderMap::new();
    for bad_path in [
        "../secret.png",
        "a/../b.png",
        "img\0.png",
        "a/%2e%2e/b.png",
        "a/%2f/b.png",
        "a\\b.png",
        "C:secret.png",
        "bad%ZZ.png",
        "",
    ] {
        let resp = svc.handle_request(bad_path, Some("w=40"), &h_any, |_| Ok(Some(src_png.clone())));
        assert_eq!(resp.status(), StatusCode::BAD_REQUEST, "must reject path {bad_path:?}");
    }
    for bad_q in ["w=0", "w=-5", "w=abc", "w=999999", "w=20&w=40"] {
        let resp = svc.handle_request("hero.png", Some(bad_q), &h_any, |_| Ok(Some(src_png.clone())));
        assert_eq!(resp.status(), StatusCode::BAD_REQUEST, "must reject query {bad_q:?}");
    }

    // Strict allowlist mode rejects unlisted width 30.
    let strict_svc = ImageTransformService::new(ImageTransformConfig {
        allowed_widths: vec![20, 40],
        width_policy: ImageWidthPolicy::StrictAllowlist,
        ..ImageTransformConfig::default()
    });
    assert_eq!(
        strict_svc
            .handle_request("hero.png", Some("w=30"), &h_any, |_| Ok(Some(src_png.clone())))
            .status(),
        StatusCode::BAD_REQUEST
    );

    // Unhashed `/_nv/image/...` URL MUST NOT emit `immutable` by default (P1 #9).
    let mut h_avif = HeaderMap::new();
    h_avif.insert(ACCEPT, HeaderValue::from_static("image/avif,image/webp,*/*"));
    let load_calls = AtomicUsize::new(0);
    let r_avif = svc.handle_request("hero.png", Some("w=30"), &h_avif, |_| {
        load_calls.fetch_add(1, Ordering::SeqCst);
        Ok(Some(src_png.clone()))
    });
    assert_eq!(r_avif.status(), StatusCode::OK);
    assert_eq!(r_avif.headers().get(CONTENT_TYPE).unwrap(), "image/avif");
    assert_eq!(r_avif.headers().get(VARY).unwrap(), "Accept");
    assert_eq!(
        r_avif.headers().get(CACHE_CONTROL).unwrap(),
        DEFAULT_IMAGE_TRANSFORM_CACHE_CONTROL
    );
    assert!(!r_avif.headers().get(CACHE_CONTROL).unwrap().to_str().unwrap().contains("immutable"));
    assert_eq!(&r_avif.body()[4..12], b"ftypavif");
    assert_eq!(u32::from_be_bytes(r_avif.body()[12..16].try_into().unwrap()), 40);
    assert_eq!(u32::from_be_bytes(r_avif.body()[16..20].try_into().unwrap()), 20);
    let avif_etag = r_avif.headers().get(ETAG).unwrap().to_str().unwrap().to_owned();
    assert_eq!(load_calls.load(Ordering::SeqCst), 1);

    // Second request hits LRU cache (zero extra source loads) and honors If-None-Match -> 304.
    let mut h_304 = h_avif.clone();
    h_304.insert(IF_NONE_MATCH, HeaderValue::from_str(&avif_etag).unwrap());
    let r_304 = svc.handle_request("hero.png", Some("w=30"), &h_304, |_| {
        load_calls.fetch_add(1, Ordering::SeqCst);
        Ok(Some(src_png.clone()))
    });
    assert_eq!(r_304.status(), StatusCode::NOT_MODIFIED);
    assert_eq!(r_304.headers().get(VARY).unwrap(), "Accept");
    assert_eq!(load_calls.load(Ordering::SeqCst), 1);

    // Post-clamp cache dedup (P1 #9): w=160 and w=320 both clamp to intrinsic 80x40 and share ONE
    // cache entry (second call must not even invoke load_source!).
    let mut h_png = HeaderMap::new();
    h_png.insert(ACCEPT, HeaderValue::from_static("image/avif;q=0, image/webp;q=0, image/png"));
    let clamp_loads = AtomicUsize::new(0);
    let r_160 = svc.handle_request("hero.png", Some("w=160"), &h_png, |_| {
        clamp_loads.fetch_add(1, Ordering::SeqCst);
        Ok(Some(src_png.clone()))
    });
    assert_eq!(r_160.status(), StatusCode::OK);
    let decoded = decode_png_strict(r_160.body(), 1024 * 1024, 512, 100_000).expect("decode out png");
    assert_eq!((decoded.width, decoded.height), (80, 40), "must never upscale beyond intrinsic width");
    let r_320 = svc.handle_request("hero.png", Some("w=320"), &h_png, |_| {
        clamp_loads.fetch_add(1, Ordering::SeqCst);
        Ok(Some(src_png.clone()))
    });
    assert_eq!(r_320.status(), StatusCode::OK);
    assert_eq!(
        clamp_loads.load(Ordering::SeqCst),
        1,
        "w=160 and w=320 > intrinsic 80 must share one post-clamp cache entry"
    );

    // Concurrency cap returns 503 + Retry-After: 1 when saturated (re-entrant check).
    let svc_nested = Arc::clone(&svc);
    let src_nested = src_png.clone();
    let h_nested = h_png.clone();
    let r_outer = svc.handle_request("other.png", Some("w=20"), &h_png, |_| {
        let r_inner = svc_nested.handle_request("third.png", Some("w=20"), &h_nested, |_| {
            Ok(Some(src_nested.clone()))
        });
        assert_eq!(r_inner.status(), StatusCode::SERVICE_UNAVAILABLE);
        assert_eq!(r_inner.headers().get(RETRY_AFTER).unwrap(), "1");
        Ok(Some(src_png.clone()))
    });
    assert_eq!(r_outer.status(), StatusCode::OK);

    // End-to-end HttpRouter mount check.
    let src_for_route = src_png.clone();
    let router = HttpRouter::default().image_transform_route("/_nv/img", Arc::clone(&svc), move |rel| {
        if rel == "hero.png" {
            Ok(Some(src_for_route.clone()))
        } else {
            Ok(None)
        }
    });
    let server = Server::new(
        (),
        RpcRegistry::<(), ()>::builder().build(),
        AnonymousAuth,
        CsrfPolicy::allow_origins(["https://app.example.com"]),
        ServerConfig::default().with_http_router(router),
    );
    let req = Request::builder()
        .method(Method::GET)
        .uri("/_nv/img/hero.png?w=20")
        .header(ACCEPT, "image/webp")
        .body(Bytes::new())
        .unwrap();
    let waker = std::task::Waker::noop();
    let mut cx = std::task::Context::from_waker(waker);
    let mut fut = std::pin::pin!(server.handle_http(req));
    let resp = match fut.as_mut().poll(&mut cx) {
        std::task::Poll::Ready(r) => r,
        std::task::Poll::Pending => panic!("sync route"),
    };
    assert_eq!(resp.status(), StatusCode::OK);
    assert_eq!(resp.headers().get(CONTENT_TYPE).unwrap(), "image/webp");
    assert_eq!(resp.headers().get(VARY).unwrap(), "Accept");
}

#[test]
fn png_zlib_hardening_rejects_bad_adler_cinfo_and_truncated_resize_and_blocks_symlink_escape() {
    // 1. Reject truncated RGBA in resize_frame instead of panicking (P1 #7).
    let truncated = DecodedFrame { width: 8, height: 8, rgba: vec![0u8; 12] };
    assert!(resize_frame(&truncated, 4, 4).is_err());

    // 2. Reject CINFO > 7 (0x88 0x1E has valid mod-31 checksum but CINFO=8 > 7).
    assert!(inflate_zlib_bounded(&[0x88, 0x1E, 0x03, 0x00, 0x00, 0x00, 0x00, 0x01], 1024).is_err());

    // 3. Reject corrupt Adler-32 checksum on valid empty fixed-Huffman deflate stream.
    let valid_empty = [0x78, 0x01, 0x03, 0x00, 0x00, 0x00, 0x00, 0x01];
    assert_eq!(inflate_zlib_bounded(&valid_empty, 1024).expect("valid empty"), Vec::<u8>::new());
    let bad_adler = [0x78, 0x01, 0x03, 0x00, 0x00, 0x00, 0x00, 0x02];
    assert!(inflate_zlib_bounded(&bad_adler, 1024).is_err());

    // 4. P1 #1 regression: legitimate 128x128, 256x256, and 512x512 solid & transparent PNGs
    //    compress at 200x-505x and MUST encode & round-trip decode cleanly without false 422!
    for &(dim, fill) in &[
        (128u32, [0u8, 0, 0, 0]),
        (256u32, [32u8, 128, 224, 255]),
        (512u32, [0u8, 0, 0, 0]),
    ] {
        let mut rgba = Vec::with_capacity((dim * dim * 4) as usize);
        for _ in 0..(dim * dim) {
            rgba.extend_from_slice(&fill);
        }
        let encoded = encode_png(&DecodedFrame { width: dim, height: dim, rgba: rgba.clone() })
            .expect("encode solid/transparent png");
        let decoded = decode_png_strict(&encoded, 16 * 1024 * 1024, 4096, 32_000_000)
            .expect("decode high-ratio solid/transparent png cleanly");
        assert_eq!((decoded.width, decoded.height), (dim, dim));
        assert_eq!(decoded.rgba, rgba);
    }

    // 5. P2 #3 regression: ImageTransformService::invalidate() and clear() evict updated sources.
    let v1 = sample_png(64, 32);
    let v2 = sample_png(48, 24);
    let svc = ImageTransformService::new(ImageTransformConfig {
        allowed_widths: vec![32, 64],
        width_policy: ImageWidthPolicy::SnapNearest,
        ..ImageTransformConfig::default()
    });
    let h = HeaderMap::new();
    let loads = AtomicUsize::new(0);
    let r1 = svc.handle_request("logo.png", Some("w=64"), &h, |_| {
        loads.fetch_add(1, Ordering::SeqCst);
        Ok(Some(v1.clone()))
    });
    assert_eq!(r1.status(), StatusCode::OK);
    assert_eq!(svc.cached_entries(), 1);
    svc.invalidate("logo.png");
    assert_eq!(svc.cached_entries(), 0);
    let r2 = svc.handle_request("logo.png", Some("w=64"), &h, |_| {
        loads.fetch_add(1, Ordering::SeqCst);
        Ok(Some(v2.clone()))
    });
    assert_eq!(r2.status(), StatusCode::OK);
    assert_eq!(loads.load(Ordering::SeqCst), 2, "invalidate must force fresh reload");
    let dec2 = decode_png_strict(r2.body(), 1024 * 1024, 512, 100_000).expect("decode v2");
    assert_eq!((dec2.width, dec2.height), (48, 24));
    svc.clear();
    assert_eq!(svc.cached_entries(), 0);
    assert_eq!(svc.cached_bytes(), 0);

    // 6. Symlink escape rejection via read_contained_image_file (P1 #9).
    let root = std::env::temp_dir().join(format!("nv-srv-img-test-{}", std::process::id()));
    let outside = root.join("outside");
    let inside = root.join("inside");
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(&outside).unwrap();
    std::fs::create_dir_all(&inside).unwrap();
    std::fs::write(outside.join("secret.png"), b"secret").unwrap();
    std::fs::write(inside.join("ok.png"), b"public").unwrap();
    #[cfg(unix)]
    {
        std::os::unix::fs::symlink(outside.join("secret.png"), inside.join("escape.png")).unwrap();
        assert_eq!(
            read_contained_image_file(&inside, "escape.png", 1024).unwrap(),
            None,
            "symlink escaping root must be rejected"
        );
    }
    assert_eq!(
        read_contained_image_file(&inside, "ok.png", 1024).unwrap(),
        Some(Bytes::from_static(b"public"))
    );
    let _ = std::fs::remove_dir_all(&root);
}
