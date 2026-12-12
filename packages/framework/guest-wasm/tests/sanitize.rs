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
    tx.edit::<Typography>(root).font_family(font);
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
        "FILE:///Users/secret.png",
        "nv-path://private/key.pem",
        "asset://../secret.png",
        "asset://icons/../../etc/passwd",
        "asset://%2e%2e/secret.png",
        "asset://icons/%2e%2e/secret.png",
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
        replica.try_row::<Typography>(root).expect("typo").font_family(),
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
}
