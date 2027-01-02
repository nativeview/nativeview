//! Unit & wire round-trip tests for [`Nv02Sanitizer`] covering `nv.res.image_src` and
//! `nv.typography.font_family`.

use std::borrow::Cow;

use nativeview_abi::Key64;
use nativeview_guest_wasm::{Nv02Sanitizer, Nv02SanitizerConfig, SanitizeError};
use nativeview_store::wire::{WireDecoder, WireEncoder};
use nativeview_store::{ChangeSet, FlatResource, NodeStore, NvTable, Res, ValidatedWords};
use nativeview_tables::tables::{TextContent, Typography};

/// Mirrors `nativeview_image::ImageSrc` wire layout (`Key64::of("nv.res.image_src")`) without
/// depending on `nativeview-image`.
struct TestImageSrc {
    tag: u32,
    bytes: Vec<u8>,
}

impl TestImageSrc {
    fn url(s: &str) -> Self {
        Self {
            tag: 0,
            bytes: s.as_bytes().to_vec(),
        }
    }

    fn encoded_bytes(b: &[u8]) -> Self {
        Self {
            tag: 1,
            bytes: b.to_vec(),
        }
    }
}

impl FlatResource for TestImageSrc {
    const KIND: Key64 = Key64::of("nv.res.image_src");
    type View<'a> = &'a [u32];

    fn write_words(&self, out: &mut Vec<u32>) -> bool {
        out.push(self.tag);
        out.push(self.bytes.len() as u32);
        for chunk in self.bytes.chunks(4) {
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
#[nv_table(name = "nv.test.image_host", storage = "sparse", flags = "publish")]
struct TestImageTable {
    #[effect(paint)]
    #[allow(dead_code)]
    src: Res<TestImageSrc>,
}

fn encode_frame_with_image_src(src: TestImageSrc) -> Vec<u8> {
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let mut tx = store.tx();
    let root = tx.create();
    tx.edit::<TestImageTable>(root).src(Some(&src));
    tx.edit::<TextContent>(root).text("image host");
    tx.commit_into(&mut changes);

    let mut enc = WireEncoder::default();
    let mut wire = Vec::new();
    enc.encode(&store, &changes, &mut wire);
    wire
}

fn encode_frame_with_font_family(font: &str) -> Vec<u8> {
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let mut tx = store.tx();
    let root = tx.create();
    tx.edit::<Typography>(root)
        .font_family_with(|out| nativeview_store::TextRes::write_str(out, font));
    tx.commit_into(&mut changes);

    let mut enc = WireEncoder::default();
    let mut wire = Vec::new();
    enc.encode(&store, &changes, &mut wire);
    wire
}

fn default_sanitizer() -> Nv02Sanitizer {
    Nv02Sanitizer::new(Nv02SanitizerConfig {
        asset_base: Some("https://nativeview.org/docs/".into()),
        allow_local_dev: false,
        max_data_uri_bytes: 1024,
        ..Nv02SanitizerConfig::default()
    })
    .expect("sanitizer")
}

#[test]
fn allows_https_and_inline_bytes_zero_copy() {
    let mut san = default_sanitizer();
    let wire_https = encode_frame_with_image_src(TestImageSrc::url("https://cdn.example.com/a.png"));
    let out = san.sanitize_frame(&wire_https).expect("https allowed");
    assert!(matches!(out, Cow::Borrowed(_)));

    let wire_inline = encode_frame_with_image_src(TestImageSrc::encoded_bytes(b"\x89PNG\r\n\x1a\n"));
    let out2 = san.sanitize_frame(&wire_inline).expect("inline bytes allowed");
    assert!(matches!(out2, Cow::Borrowed(_)));
}

#[test]
fn rewrites_asset_uri_against_asset_base_and_decodes_cleanly() {
    let mut san = default_sanitizer();
    let wire = encode_frame_with_image_src(TestImageSrc::url("asset://icons/logo.png"));
    let out = san.sanitize_frame(&wire).expect("asset:// rewritten");
    assert!(matches!(out, Cow::Owned(_)));

    // Decode rewritten NV02 frame into a fresh replica NodeStore and verify the rewritten URL.
    let mut replica = NodeStore::replica();
    let mut changes = ChangeSet::default();
    let mut dec = WireDecoder::default();
    let mut tx = replica.tx();
    dec.apply(&mut tx, &out).expect("rewritten NV02 must decode cleanly");
    tx.commit_into(&mut changes);

    let expected = b"https://nativeview.org/docs/icons/logo.png";
    assert!(
        out.windows(expected.len()).any(|w| w == expected),
        "rewritten frame should contain resolved asset URL"
    );
}

#[test]
fn rejects_forbidden_schemes_traversal_and_oversized_data_uris() {
    let mut san = default_sanitizer();

    let forbidden = [
        "file:///etc/passwd",
        "FILE:///var/secret.png",
        "nv-path://private/key.pem",
        "asset://../secret.png",
        "asset://icons/../../etc/passwd",
        "asset://%2e%2e/secret.png",
        "asset://icons/%2e%2e/secret.png",
        "asset://icons/bad%2",
        "asset://icons/bad%ZZ.png",
        "asset://icons/bad%FF.png",
        "asset://icons/bad%00.png",
        "asset://icons/bad%0A.png",
        "asset://icons/bad%5C.png",
        "asset:///leading/slash.png",
        "asset://back\\slash.png",
        "javascript:alert(1)",
        "content://media/external/images/1",
        "http://example.com/insecure.png",
        "https://user:pass@example.com/a.png",
        "data:text/html,<script>alert(1)</script>",
    ];

    for bad in forbidden {
        let wire = encode_frame_with_image_src(TestImageSrc::url(bad));
        let err = san
            .sanitize_frame(&wire)
            .expect_err(&format!("expected rejection for `{bad}`"));
        assert!(
            matches!(err, SanitizeError::ForbiddenUri { .. }),
            "unexpected error for `{bad}`: {err:?}"
        );
    }

    // Oversized data: URI rejected with OversizedDataUri.
    let huge_data = format!("data:image/png;base64,{}", "A".repeat(2048));
    let wire_big = encode_frame_with_image_src(TestImageSrc::url(&huge_data));
    assert!(matches!(
        san.sanitize_frame(&wire_big),
        Err(SanitizeError::OversizedDataUri { .. })
    ));

    // Small valid data:image/png allowed.
    let ok_data = "data:image/png;base64,iVBORw0KGgo=";
    let wire_ok = encode_frame_with_image_src(TestImageSrc::url(ok_data));
    assert!(san.sanitize_frame(&wire_ok).is_ok());
}

#[test]
fn sanitizes_typography_font_family_uris_while_preserving_plain_names() {
    let mut san = default_sanitizer();

    // Plain family name passes zero-copy.
    let wire_plain = encode_frame_with_font_family("Inter");
    let out = san.sanitize_frame(&wire_plain).expect("plain font allowed");
    assert!(matches!(out, Cow::Borrowed(_)));

    // `asset://fonts/inter.ttf` rewrites against asset_base and decodes cleanly.
    let wire_asset = encode_frame_with_font_family("asset://fonts/inter.ttf");
    let rewritten = san.sanitize_frame(&wire_asset).expect("asset font rewritten");
    assert!(matches!(rewritten, Cow::Owned(_)));
    let mut replica = NodeStore::replica();
    let mut changes = ChangeSet::default();
    let mut dec = WireDecoder::default();
    let mut tx = replica.tx();
    dec.apply(&mut tx, &rewritten).expect("rewritten font NV02 decodes");
    tx.commit_into(&mut changes);
    let root = replica.live_nodes().last().expect("root node");
    assert_eq!(
        replica.text_res(replica.try_row::<Typography>(root).expect("typo").font_family()),
        "https://nativeview.org/docs/fonts/inter.ttf"
    );

    // `file://` and `..` traversal in font_family are rejected.
    let wire_file = encode_frame_with_font_family("file:///System/Library/Fonts/Secret.ttf");
    assert!(san.sanitize_frame(&wire_file).is_err());

    let wire_trav = encode_frame_with_font_family("asset://../etc/passwd");
    assert!(san.sanitize_frame(&wire_trav).is_err());
}

#[test]
fn local_dev_mode_permits_loopback_http_only() {
    let mut san = Nv02Sanitizer::new(Nv02SanitizerConfig {
        asset_base: Some("http://127.0.0.1:8080/".into()),
        allow_local_dev: true,
        ..Nv02SanitizerConfig::default()
    })
    .expect("dev sanitizer");

    let ok_loopback = encode_frame_with_image_src(TestImageSrc::url("http://127.0.0.1:8080/a.png"));
    assert!(san.sanitize_frame(&ok_loopback).is_ok());

    let bad_remote_http = encode_frame_with_image_src(TestImageSrc::url("http://example.com/a.png"));
    assert!(san.sanitize_frame(&bad_remote_http).is_err());

    // Private-LAN / cloud metadata IPs stay blocked even in local dev mode!
    let bad_meta = encode_frame_with_image_src(TestImageSrc::url("https://169.254.169.254/meta.png"));
    assert!(san.sanitize_frame(&bad_meta).is_err());
    let bad_lan = encode_frame_with_image_src(TestImageSrc::url("https://10.0.0.1/internal.png"));
    assert!(san.sanitize_frame(&bad_lan).is_err());
}

#[allow(dead_code)]
#[derive(NvTable)]
#[nv_table(name = "nv.video_player", storage = "sparse", flags = "publish", priority = 120)]
struct TestVideoPlayer {
    #[effect(realize, paint)]
    #[default(0u32)]
    session_id: u32,
    #[effect(paint)]
    poster_uri: nativeview_store::Str,
    #[effect(realize, paint)]
    initial_src: nativeview_store::Str,
}

#[allow(dead_code)]
#[derive(NvTable)]
#[nv_table(name = "nv.web_view", storage = "sparse", flags = "publish", priority = 120)]
struct TestWebView {
    #[effect(realize, paint)]
    #[default(0u32)]
    session_id: u32,
    #[effect(realize, paint)]
    initial_url: nativeview_store::Str,
}

#[allow(dead_code)]
#[derive(NvTable)]
#[nv_table(name = "nv.link", storage = "sparse", flags = "publish")]
struct TestLink {
    #[effect(realize, semantics)]
    href: nativeview_store::Str,
}

#[allow(dead_code)]
#[derive(NvTable)]
#[nv_table(name = "nv.gpu_surface", storage = "sparse", flags = "publish", priority = 120)]
struct TestGpuSurface {
    #[effect(realize, paint)]
    #[default(0u32)]
    surface_id: u32,
    #[effect(paint)]
    #[default(0u32)]
    frame_rev: u32,
}

#[test]
fn p0_7_rejects_svg_data_ssrf_comma_fonts_and_sanitizes_presentation_tables() {
    use std::sync::Arc;
    use nativeview_abi::SurfaceId;
    use nativeview_codec::NvEncode;
    use nativeview_guest_wasm::policy::{OriginPolicyConfig, OriginPolicyProxy, PermissionStore, ProxyAction, SVC_VIDEO};

    let perms = Arc::new(PermissionStore::in_memory());
    let mut pcfg = OriginPolicyConfig::new("https://nativeview.org");
    pcfg.surface_id = Some(SurfaceId::new(5, 0));
    let proxy = Arc::new(OriginPolicyProxy::new(pcfg, perms));
    let empty = nativeview_video::VideoPlayerConfig {
        source_uri: String::new(),
        autoplay: false,
        muted: false,
        looping: false,
        allow_background_audio: false,
        volume: 1.0,
        playback_rate: 1.0,
        progress_interval_ms: 0,
    }
    .encode_to_vec()
    .unwrap();
    let ProxyAction::Forward { post_reply, .. } = proxy.evaluate_call(SVC_VIDEO, 2, &empty) else {
        panic!("a player without a source");
    };
    let _ = proxy.apply_post_reply(&post_reply, 0, &42u32.to_le_bytes());

    let mut san = default_sanitizer().with_policy_proxy(Arc::clone(&proxy));

    // 1. data:image/svg+xml rejected.
    let svg_wire = encode_frame_with_image_src(TestImageSrc::url(
        "data:image/svg+xml,<svg xmlns='http://www.w3.org/2000/svg'><script>alert(1)</script></svg>",
    ));
    assert!(san.sanitize_frame(&svg_wire).is_err());

    // 2. SSRF IPs & localhost rejected in non-dev mode.
    for bad_ssrf in [
        "https://127.0.0.1/secret.png",
        "https://169.254.169.254/latest/meta-data",
        "https://10.0.0.5/internal.png",
        "https://192.168.1.1/router.png",
        "https://[::1]/local.png",
        "https://localhost/local.png",
        // Other spellings of the same hosts.
        "https://localhost./local.png",
        "https://127.0.0.1./local.png",
        "https://127.1/local.png",
        "https://0177.0.0.1/local.png",
        "https://2130706433/local.png",
        "https://0x7f000001/local.png",
        "https://0X7F.0x1/local.png",
    ] {
        let w = encode_frame_with_image_src(TestImageSrc::url(bad_ssrf));
        assert!(san.sanitize_frame(&w).is_err(), "expected SSRF rejection for {bad_ssrf}");
    }
    for name in ["https://example.com/a.png", "https://1.example.com./a.png", "https://xn--bcher-kva.example/a.png"] {
        let w = encode_frame_with_image_src(TestImageSrc::url(name));
        assert!(san.sanitize_frame(&w).is_ok(), "{name} is a public name");
    }

    // 3. Hardened font_family across comma-separated CSS fallback lists & relative paths.
    assert!(matches!(
        san.sanitize_frame(&encode_frame_with_font_family("Inter, -apple-system, sans-serif")).unwrap(),
        Cow::Borrowed(_)
    ));
    for bad_font in [
        "Inter, file:///etc/passwd",
        "Inter, ./local.ttf",
        "  ../escape.ttf",
        "Inter, '/System/Library/Fonts/Secret.ttf'",
        "Inter, url(file:///etc/passwd)",
    ] {
        assert!(
            san.sanitize_frame(&encode_frame_with_font_family(bad_font)).is_err(),
            "expected font_family rejection for `{bad_font}`"
        );
    }
    let multi_asset = encode_frame_with_font_family("Inter, asset://fonts/body.woff2");
    let rewritten = san.sanitize_frame(&multi_asset).expect("rewritten comma asset font");
    assert!(matches!(rewritten, Cow::Owned(_)));
    let expected = b"Inter, https://nativeview.org/docs/fonts/body.woff2";
    assert!(rewritten.windows(expected.len()).any(|w| w == expected));

    let encode_video = |sid: u32, poster: &str, src: &str| {
        let mut s = NodeStore::new();
        let mut ch = ChangeSet::default();
        let mut tx = s.tx();
        let n = tx.create();
        tx.edit::<TestVideoPlayer>(n).session_id(sid).poster_uri(poster).initial_src(src);
        tx.commit_into(&mut ch);
        let mut enc = WireEncoder::default();
        let mut wire = Vec::new();
        enc.encode(&s, &ch, &mut wire);
        wire
    };
    assert!(san.sanitize_frame(&encode_video(42, "file:///etc/passwd", "")).is_err());
    assert!(san.sanitize_frame(&encode_video(42, "", "https://127.0.0.1/v.mp4")).is_err());
    let ok_vid = encode_video(42, "asset://thumbs/p.jpg", "https://cdn.example.com/v.mp4");
    let out_vid = san.sanitize_frame(&ok_vid).expect("valid video rewritten");
    assert!(!out_vid.windows(8).any(|w| w == b"https://"));

    let foreign_vid = encode_video(99, "", "https://cdn.example.com/v.mp4");
    let zeroed_vid = san.sanitize_frame(&foreign_vid).expect("foreign session_id zeroed");
    assert!(matches!(zeroed_vid, Cow::Owned(_)));
    let mut rep = NodeStore::replica();
    let mut ch = ChangeSet::default();
    let mut dec = WireDecoder::default();
    let mut tx = rep.tx();
    dec.apply(&mut tx, &zeroed_vid).expect("decode zeroed video frame");
    tx.commit_into(&mut ch);
    let n = rep.live_nodes().last().unwrap();
    let row = rep.try_row::<TestVideoPlayer>(n).unwrap();
    assert_eq!((row.session_id(), row.initial_src()), (0, ""));

    // Owned GpuSurface surface_id passes zero-copy; foreign surface_id is zeroed.
    let encode_gpu = |sid: u32| {
        let mut s = NodeStore::new();
        let mut ch = ChangeSet::default();
        let mut tx = s.tx();
        let n = tx.create();
        tx.edit::<TestGpuSurface>(n).surface_id(sid).frame_rev(1);
        tx.commit_into(&mut ch);
        let mut enc = WireEncoder::default();
        let mut wire = Vec::new();
        enc.encode(&s, &ch, &mut wire);
        wire
    };
    let gpu_own_wire = encode_gpu(SurfaceId::new(5, 0).raw());
    assert!(matches!(
        san.sanitize_frame(&gpu_own_wire).unwrap(),
        Cow::Borrowed(_)
    ));
    let gpu_foreign_wire = encode_gpu(SurfaceId::new(99, 0).raw());
    let zeroed_gpu = san.sanitize_frame(&gpu_foreign_wire).unwrap();
    assert!(matches!(zeroed_gpu, Cow::Owned(_)));
    let mut rep2 = NodeStore::replica();
    let mut ch2 = ChangeSet::default();
    let mut dec2 = WireDecoder::default();
    let mut tx2 = rep2.tx();
    dec2.apply(&mut tx2, &zeroed_gpu).unwrap();
    tx2.commit_into(&mut ch2);
    let n2 = rep2.live_nodes().last().unwrap();
    assert_eq!(rep2.try_row::<TestGpuSurface>(n2).unwrap().surface_id(), 0);

    let encode_wv = |url: &str| {
        let mut s = NodeStore::new();
        let mut ch = ChangeSet::default();
        let mut tx = s.tx();
        let n = tx.create();
        tx.edit::<TestWebView>(n).initial_url(url);
        tx.commit_into(&mut ch);
        let mut enc = WireEncoder::default();
        let mut wire = Vec::new();
        enc.encode(&s, &ch, &mut wire);
        wire
    };
    let unbound = encode_wv("https://example.com/embed");
    assert!(!san.sanitize_frame(&unbound).unwrap().windows(8).any(|w| w == b"https://"));
    assert!(san.sanitize_frame(&encode_wv("about:blank")).is_ok());
    assert!(san.sanitize_frame(&encode_wv("javascript:alert(1)")).is_err());
    assert!(san.sanitize_frame(&encode_wv("file:///etc/passwd")).is_err());
    assert!(san.sanitize_frame(&encode_wv("https://169.254.169.254/")).is_err());

    // nv.link href allows https/mailto/tel and safe in-app relative paths (/docs, #anchor, ?q),
    // blocks protocol-relative //, backslashes, nv://, file://, javascript:, custom://.
    let encode_link = |href: &str| {
        let mut s = NodeStore::new();
        let mut ch = ChangeSet::default();
        let mut tx = s.tx();
        let n = tx.create();
        tx.edit::<TestLink>(n).href(href);
        tx.commit_into(&mut ch);
        let mut enc = WireEncoder::default();
        let mut wire = Vec::new();
        enc.encode(&s, &ch, &mut wire);
        wire
    };
    assert!(san.sanitize_frame(&encode_link("https://nativeview.org")).is_ok());
    assert!(san.sanitize_frame(&encode_link("mailto:hello@nativeview.org")).is_ok());
    assert!(san.sanitize_frame(&encode_link("tel:+15551234567")).is_ok());
    assert!(san.sanitize_frame(&encode_link("/docs/modules/camera")).is_ok());
    assert!(san.sanitize_frame(&encode_link("#overview")).is_ok());
    assert!(san.sanitize_frame(&encode_link("?tab=ios")).is_ok());
    assert!(san.sanitize_frame(&encode_link("//evil.com/phish")).is_err());
    assert!(san.sanitize_frame(&encode_link("/\\evil.com/phish")).is_err());
    assert!(san.sanitize_frame(&encode_link("nv://pair?host=127.0.0.1")).is_err());
    assert!(san.sanitize_frame(&encode_link("file:///etc/passwd")).is_err());
    assert!(san.sanitize_frame(&encode_link("javascript:alert(1)")).is_err());
    assert!(san.sanitize_frame(&encode_link("myapp://evil")).is_err());
}

#[test]
fn text_res_sanitization_scopes_font_family_away_from_list_marker_and_overflow_token_and_enforces_max_bytes() {
    use nativeview_store::{RowPatch, TextRes, MAX_TEXT_RES_BYTES};
    use nativeview_tables::rules::{StyleRule, StyleRules};
    use nativeview_tables::tables::Responsive;
    use nativeview_tables::InteractionState;

    let mut san = default_sanitizer();

    // 1. Valid guest `list_marker` ("Step {n}: ", "{n}/{total} ") and `text_overflow_token` ("...")
    // contain `:` / `/` / `..` which `sanitize_font_family` rejects, so they MUST pass untouched!
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let mut enc = WireEncoder::default();
    {
        let mut tx = store.tx();
        let a = tx.create();
        let b = tx.create();
        tx.set_children(nativeview_abi::NodeId::ROOT, &[a, b]);
        tx.edit::<Typography>(a)
            .list_marker(Some(&TextRes::from("Step {n}: ")))
            .text_overflow_token(Some(&TextRes::from("...")));
        tx.edit::<Typography>(b)
            .list_marker(Some(&TextRes::from("{n}/{total} ")));
        tx.commit_into(&mut changes);
    }
    let mut wire = Vec::new();
    enc.encode(&store, &changes, &mut wire);
    let out = san
        .sanitize_frame(&wire)
        .expect("list_marker and text_overflow_token TextRes must pass untouched");
    assert!(matches!(out, Cow::Borrowed(_)), "clean non-font TextRes stays zero-copy");

    // 2. Malicious font_family inside a StateRules RowPatch is rejected, while `asset://` is rewritten.
    let encode_state_font = |font: &str| {
        let mut s = NodeStore::new();
        let mut ch = ChangeSet::default();
        let mut tx = s.tx();
        let n = tx.create();
        tx.with_temp_resources(|scope| {
            let id = scope.intern(&TextRes::from(font.to_string()));
            let mut p = RowPatch::new();
            p.set_res_id(Typography::FONT_FAMILY, id);
            scope.tx().edit::<Responsive>(n).style_rules(Some(&StyleRules::new(vec![
                StyleRule::state(InteractionState::HOVER, p),
            ])));
        });
        tx.commit_into(&mut ch);
        let mut e = WireEncoder::default();
        let mut w = Vec::new();
        e.encode(&s, &ch, &mut w);
        w
    };
    let mut patch_san = default_sanitizer();
    assert!(
        patch_san
            .sanitize_frame(&encode_state_font("file:///etc/passwd"))
            .is_err(),
        "malicious font_family inside StateRules must be rejected"
    );
    let asset_wire = encode_state_font("asset://fonts/mono.woff2, monospace");
    let rewritten = patch_san
        .sanitize_frame(&asset_wire)
        .expect("asset:// font_family inside StateRules must rewrite");
    assert!(matches!(rewritten, Cow::Owned(_)));
    let mut rep = NodeStore::replica();
    let mut dec = WireDecoder::default();
    let mut rch = ChangeSet::default();
    {
        let mut tx = rep.tx();
        dec.apply(&mut tx, &rewritten).expect("rewritten frame decodes");
        tx.commit_into(&mut rch);
    }
    let n = rep.live_nodes().last().unwrap();
    let sr = rep.try_row::<Responsive>(n).unwrap().style_rules();
    let rv = rep.resources().get::<StyleRules>(sr).unwrap().iter().next().unwrap();
    let ff_id = rv.patch.get_res_id(Typography::FONT_FAMILY).unwrap();
    assert_eq!(
        rep.text_res(ff_id),
        "https://nativeview.org/docs/fonts/mono.woff2, monospace"
    );

    // 3. Cross-frame aliasing attack: Frame 1 defines `list_marker = "file:///etc/passwd"` (passes),
    // Frame 2 tries to alias that same TextRes ID into `Typography::FONT_FAMILY` -> REJECTED!
    let mut alias_san = default_sanitizer();
    let mut s2 = NodeStore::new();
    let mut ch2 = ChangeSet::default();
    let mut enc2 = WireEncoder::default();
    let (node2, evil_id) = {
        let mut tx = s2.tx();
        let n = tx.create();
        tx.edit::<Typography>(n)
            .list_marker(Some(&TextRes::from("file:///etc/passwd")));
        tx.commit_into(&mut ch2);
        let id = s2.try_row::<Typography>(n).unwrap().list_marker();
        (n, id)
    };
    let mut f1 = Vec::new();
    enc2.encode(&s2, &ch2, &mut f1);
    assert!(alias_san.sanitize_frame(&f1).is_ok());
    ch2 = ChangeSet::default();
    {
        let mut tx = s2.tx();
        tx.edit::<Typography>(node2)
            .font_family(Some(&TextRes::from("file:///etc/passwd")));
        tx.commit_into(&mut ch2);
    }
    assert_eq!(s2.try_row::<Typography>(node2).unwrap().font_family(), evil_id);
    let mut f2 = Vec::new();
    enc2.encode(&s2, &ch2, &mut f2);
    assert!(
        alias_san.sanitize_frame(&f2).is_err(),
        "aliasing an unsafe list_marker TextRes ID into font_family in a later frame must be rejected"
    );

    // 4. Oversized TextRes (> MAX_TEXT_RES_BYTES) must be rejected by the sanitizer.
    let mut big_frame = Vec::new();
    let over_len = (MAX_TEXT_RES_BYTES + 4) as u32;
    let blob_len = 4 + over_len;
    let payload_words = (24 + blob_len) / 4;
    let total_words = 6 + 2 + payload_words;
    big_frame.extend_from_slice(&nativeview_store::wire::MAGIC.to_le_bytes());
    big_frame.extend_from_slice(&(nativeview_store::wire::VERSION as u32).to_le_bytes());
    big_frame.extend_from_slice(&1u64.to_le_bytes()); // frame_id
    big_frame.extend_from_slice(&1u32.to_le_bytes()); // op_count
    big_frame.extend_from_slice(&total_words.to_le_bytes()); // total_words
    let head = (nativeview_store::wire::Op::DefineResources as u32) | (1u32 << 16);
    big_frame.extend_from_slice(&head.to_le_bytes());
    big_frame.extend_from_slice(&payload_words.to_le_bytes());
    big_frame.extend_from_slice(&1u32.to_le_bytes()); // id
    big_frame.extend_from_slice(&(TextRes::KIND.0 as u32).to_le_bytes());
    big_frame.extend_from_slice(&((TextRes::KIND.0 >> 32) as u32).to_le_bytes());
    big_frame.extend_from_slice(&0u32.to_le_bytes()); // flags
    big_frame.extend_from_slice(&0u32.to_le_bytes()); // child_count
    big_frame.extend_from_slice(&blob_len.to_le_bytes()); // blob_len
    big_frame.extend_from_slice(&over_len.to_le_bytes()); // TextRes byte_len > MAX_TEXT_RES_BYTES
    big_frame.resize(big_frame.len() + over_len as usize, b'a');
    let mut size_san = default_sanitizer();
    assert!(
        matches!(
            size_san.sanitize_frame(&big_frame),
            Err(SanitizeError::MalformedResource { .. })
        ),
        "oversized TextRes blob must be rejected"
    );

    // 5. Malformed or oversized StyleRules / RowPatch resource blobs must return MalformedResource
    //    instead of silently bypassing font_family sanitization.
    for (label, kind, bad_blob) in [
        ("malformed StyleRules", nativeview_tables::rules::StyleRules::KIND, vec![0xFFu8; 12]),
        ("malformed RowPatch", nativeview_store::RowPatch::KIND, vec![0xFFu8; 12]),
        (
            "oversized StyleRules",
            nativeview_tables::rules::StyleRules::KIND,
            vec![0u8; (64 * 1024 + 4) * 4],
        ),
    ] {
        let mut frame = Vec::new();
        let blob_len = bad_blob.len() as u32;
        let payload_words = (24 + blob_len) / 4;
        let total_words = 6 + 2 + payload_words;
        frame.extend_from_slice(&nativeview_store::wire::MAGIC.to_le_bytes());
        frame.extend_from_slice(&(nativeview_store::wire::VERSION as u32).to_le_bytes());
        frame.extend_from_slice(&1u64.to_le_bytes());
        frame.extend_from_slice(&1u32.to_le_bytes());
        frame.extend_from_slice(&total_words.to_le_bytes());
        let head = (nativeview_store::wire::Op::DefineResources as u32) | (1u32 << 16);
        frame.extend_from_slice(&head.to_le_bytes());
        frame.extend_from_slice(&payload_words.to_le_bytes());
        frame.extend_from_slice(&1u32.to_le_bytes());
        frame.extend_from_slice(&(kind.0 as u32).to_le_bytes());
        frame.extend_from_slice(&((kind.0 >> 32) as u32).to_le_bytes());
        frame.extend_from_slice(&0u32.to_le_bytes());
        frame.extend_from_slice(&0u32.to_le_bytes());
        frame.extend_from_slice(&blob_len.to_le_bytes());
        frame.extend_from_slice(&bad_blob);
        let mut san = default_sanitizer();
        assert!(
            matches!(
                san.sanitize_frame(&frame),
                Err(SanitizeError::MalformedResource { .. })
            ),
            "{label} must fail with SanitizeError::MalformedResource"
        );
    }
}
