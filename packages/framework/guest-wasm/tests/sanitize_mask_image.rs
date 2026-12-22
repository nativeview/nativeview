//! Regression tests verifying [`Nv02Sanitizer`] validates and sanitizes `nv.res.mask_image`
//! (`MaskImageRes`) blobs so untrusted WASM guests cannot pass `file://` URIs, oversized `data:`
//! URIs, or malformed mask payloads while safe gradients, `data:image/png`, and `asset://` masks
//! pass cleanly.

use std::borrow::Cow;

use nativeview_guest_wasm::{Nv02Sanitizer, Nv02SanitizerConfig, SanitizeError};
use nativeview_store::wire::{Op, WireDecoder, WireEncoder, MAGIC, VERSION};
use nativeview_store::{ChangeSet, FlatResource, NodeId, NodeStore, Rgba};
use nativeview_tables::paint::GradientStop;
use nativeview_tables::tables::{MaskImage, MaskImageRes, MaskImageView, MaskMode, Visual};

fn encode_mask_frame(mask: MaskImage) -> Vec<u8> {
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    {
        let mut tx = store.tx();
        let n = tx.create();
        tx.set_children(NodeId::ROOT, &[n]);
        tx.edit::<Visual>(n).mask_image(Some(&MaskImageRes(mask)));
        tx.commit_into(&mut changes);
    }
    let mut enc = WireEncoder::default();
    let mut out = Vec::new();
    enc.encode(&store, &changes, &mut out);
    out
}

fn build_raw_mask_resource_frame(blob: &[u8]) -> Vec<u8> {
    assert_eq!(blob.len() % 4, 0);
    let blob_len = blob.len() as u32;
    let payload_words = (24 + blob_len) / 4;
    let total_words = 6 + 2 + payload_words;
    let mut frame = Vec::new();
    frame.extend_from_slice(&MAGIC.to_le_bytes());
    frame.extend_from_slice(&(VERSION as u32).to_le_bytes());
    frame.extend_from_slice(&1u64.to_le_bytes());
    frame.extend_from_slice(&1u32.to_le_bytes());
    frame.extend_from_slice(&total_words.to_le_bytes());
    let head = (Op::DefineResources as u32) | (1u32 << 16);
    frame.extend_from_slice(&head.to_le_bytes());
    frame.extend_from_slice(&payload_words.to_le_bytes());
    frame.extend_from_slice(&1u32.to_le_bytes()); // id
    frame.extend_from_slice(&(MaskImageRes::KIND.0 as u32).to_le_bytes());
    frame.extend_from_slice(&((MaskImageRes::KIND.0 >> 32) as u32).to_le_bytes());
    frame.extend_from_slice(&0u32.to_le_bytes()); // flags
    frame.extend_from_slice(&0u32.to_le_bytes()); // child_count
    frame.extend_from_slice(&blob_len.to_le_bytes());
    frame.extend_from_slice(blob);
    frame
}

fn default_sanitizer() -> Nv02Sanitizer {
    Nv02Sanitizer::new(Nv02SanitizerConfig {
        asset_base: Some("https://cdn.example.com/app/".into()),
        ..Nv02SanitizerConfig::default()
    })
    .expect("sanitizer")
}

#[test]
fn mask_image_blocks_file_schemes_and_oversized_data_uris() {
    for uri in ["file:///etc/passwd", "FILE:///C:/Windows/win.ini"] {
        let frame = encode_mask_frame(MaskImage::image(uri));
        let mut san = default_sanitizer();
        let err = san
            .sanitize_frame(&frame)
            .expect_err("file:// mask URI must be blocked");
        assert!(
            matches!(
                err,
                SanitizeError::ForbiddenUri {
                    context: "nv.res.mask_image",
                    ..
                }
            ),
            "expected ForbiddenUri for {uri}, got {err:?}"
        );
    }

    // Oversized data: URI (within MaskImageRes 4096-byte codec bound, exceeding sanitizer config).
    let oversized_data = format!("data:image/png;base64,{}", "A".repeat(256));
    let frame = encode_mask_frame(MaskImage::image(oversized_data));
    let cfg = Nv02SanitizerConfig {
        asset_base: Some("https://cdn.example.com/app/".into()),
        max_data_uri_bytes: 64,
        ..Nv02SanitizerConfig::default()
    };
    let mut san = Nv02Sanitizer::new(cfg).expect("sanitizer");
    let err = san
        .sanitize_frame(&frame)
        .expect_err("oversized data: mask URI must be blocked");
    assert!(
        matches!(err, SanitizeError::OversizedDataUri { .. }),
        "expected OversizedDataUri, got {err:?}"
    );
}

#[test]
fn mask_image_allows_safe_data_uri_gradients_and_rewrites_asset_uri() {
    let stops = [
        GradientStop {
            offset: 0.0,
            color: Rgba::new(0, 0, 0, 255).into(),
        },
        GradientStop {
            offset: 1.0,
            color: Rgba::new(0, 0, 0, 0).into(),
        },
    ];

    // 1. Safe data:image/png + Linear / Radial / Conic gradients pass zero-copy (Cow::Borrowed).
    for (label, mask) in [
        (
            "data:image/png",
            MaskImage::image("data:image/png;base64,iVBORw0KGgo="),
        ),
        ("linear gradient", MaskImage::linear(180.0, stops.as_slice())),
        (
            "radial gradient",
            MaskImage::radial(0.5, 0.5, 0.5, 0.5, stops.as_slice()),
        ),
        (
            "conic gradient",
            MaskImage::conic(0.5, 0.5, 0.0, stops.as_slice()),
        ),
    ] {
        let frame = encode_mask_frame(mask);
        let mut san = default_sanitizer();
        let out = san
            .sanitize_frame(&frame)
            .unwrap_or_else(|e| panic!("{label} mask must pass: {e:?}"));
        assert!(
            matches!(out, Cow::Borrowed(_)),
            "{label} mask should pass zero-copy"
        );
    }

    // 2. asset:// mask URI is rewritten to https:// and preserves MaskMode::Luminance.
    let asset_frame = encode_mask_frame(
        MaskImage::image("asset://masks/vignette.png").with_mode(MaskMode::Luminance),
    );
    let mut san = default_sanitizer();
    let rewritten = san
        .sanitize_frame(&asset_frame)
        .expect("asset:// mask must rewrite cleanly");
    assert!(matches!(rewritten, Cow::Owned(_)));

    let mut replica = NodeStore::replica();
    let mut dec = WireDecoder::default();
    let mut tx = replica.tx();
    dec.apply(&mut tx, &rewritten).expect("decode rewritten mask frame");
    let mut c = ChangeSet::default();
    tx.commit_into(&mut c);

    let child = replica.children(NodeId::ROOT)[0];
    let rid = replica.try_row::<Visual>(child).unwrap().mask_image();
    let view = replica.resource::<MaskImageRes>(rid).expect("mask resource");
    assert_eq!(
        view,
        MaskImageView::Image {
            mode: MaskMode::Luminance,
            uri: "https://cdn.example.com/app/masks/vignette.png",
        }
    );
}

#[test]
fn mask_image_rejects_malformed_blobs() {
    for (label, bad_blob) in [
        ("empty blob", vec![]),
        ("unknown tag", [0xFFu32, 0u32].into_iter().flat_map(u32::to_le_bytes).collect()),
        (
            "truncated image URI",
            [4u32, 32u32].into_iter().flat_map(u32::to_le_bytes).collect(),
        ),
        (
            "non-zero trailing pad bytes",
            [4u32, 1u32, u32::from_le_bytes([b'a', 1, 0, 0])]
                .into_iter()
                .flat_map(u32::to_le_bytes)
                .collect(),
        ),
    ] {
        let frame = build_raw_mask_resource_frame(&bad_blob);
        let mut san = default_sanitizer();
        let err = san
            .sanitize_frame(&frame)
            .expect_err("malformed mask blob must be rejected");
        assert!(
            matches!(err, SanitizeError::MalformedResource { .. }),
            "expected MalformedResource for {label}, got {err:?}"
        );
    }
}
