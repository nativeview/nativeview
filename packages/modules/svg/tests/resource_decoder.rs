//! Tests for [`SvgFlatResourceDecoder`] and [`SvgMarkupResourceDecoder`] inside a
//! [`nativeview_resources::DecoderChain`].

use std::sync::Arc;

use nativeview_resources::{DecoderChain, ResourceDecodeError, ResourceDecoder};
use nativeview_store::FlatResource;
use nativeview_svg::{SvgFlatResourceDecoder, SvgPicture};
#[cfg(feature = "markup")]
use nativeview_svg::SvgMarkupResourceDecoder;

#[test]
fn flat_svg_resource_decoder_roundtrips_and_rejects_corrupt_words() {
    let pic = SvgPicture::from_paths(24.0, 24.0, &["M0 0 L24 24 Z"]);
    let mut words = Vec::new();
    assert!(pic.write_words(&mut words));
    let bytes: Vec<u8> = words.iter().flat_map(|w| w.to_le_bytes()).collect();

    let dec = SvgFlatResourceDecoder;
    assert!(dec.can_decode(&bytes));
    assert!(!dec.can_decode(b"<svg viewBox=\"0 0 24 24\"/>"));
    assert!(!dec.can_decode(&bytes[..bytes.len() - 1]));

    let decoded = dec.decode(&bytes, &()).unwrap().unwrap();
    assert_eq!(decoded.value, pic);
    assert!(decoded.cost_bytes >= bytes.len());

    // Tampered hash fails with ResourceDecodeError::Corrupt.
    let mut bad = bytes.clone();
    bad[4] ^= 0xFF;
    assert!(matches!(
        dec.decode(&bad, &()),
        Some(Err(ResourceDecodeError::Corrupt(_)))
    ));
}

#[cfg(feature = "markup")]
#[test]
fn svg_decoder_chain_handles_both_flat_and_markup() {
    let chain: DecoderChain<SvgPicture, ()> = DecoderChain::with_decoders([
        Arc::new(SvgFlatResourceDecoder) as Arc<dyn ResourceDecoder<SvgPicture, ()>>,
        Arc::new(SvgMarkupResourceDecoder) as Arc<dyn ResourceDecoder<SvgPicture, ()>>,
    ]);

    let markup = br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24"><path d="M2 2 L22 2 L22 22 Z" fill="#000"/></svg>"##;
    let from_markup = chain.decode(markup, &()).unwrap().unwrap();
    assert_eq!(from_markup.value.view_box, (0.0, 0.0, 24.0, 24.0));
    assert_eq!(from_markup.value.shapes().len(), 1);

    let mut words = Vec::new();
    assert!(from_markup.value.write_words(&mut words));
    let flat_bytes: Vec<u8> = words.iter().flat_map(|w| w.to_le_bytes()).collect();
    let from_flat = chain.decode(&flat_bytes, &()).unwrap().unwrap();
    assert_eq!(from_flat.value, from_markup.value);

    // Unrecognized payload returns None.
    assert!(chain.decode(b"not-an-svg-payload", &()).is_none());

    // Malformed XML returns Corrupt.
    assert!(matches!(
        chain.decode(b"<svg><broken", &()),
        Some(Err(ResourceDecodeError::Corrupt(_)))
    ));
}

#[test]
fn svg_picture_decode_routes_through_the_process_wide_chain() {
    let pic = SvgPicture::from_paths(24.0, 24.0, &["M0 0 L24 24 Z"]);
    let mut words = Vec::new();
    assert!(pic.write_words(&mut words));
    let bytes: Vec<u8> = words.iter().flat_map(|w| w.to_le_bytes()).collect();
    assert_eq!(SvgPicture::decode(&bytes).unwrap(), pic);
    assert_eq!(SvgPicture::decode(b"not-an-svg-payload"), Err(ResourceDecodeError::UnsupportedFormat));
    let markup = br#"<svg viewBox="0 0 24 24"><path d="M0 0 L24 24 Z"/></svg>"#;
    #[cfg(feature = "markup")]
    assert_eq!(SvgPicture::decode(markup).unwrap().view_box, (0.0, 0.0, 24.0, 24.0));
    #[cfg(not(feature = "markup"))]
    assert_eq!(SvgPicture::decode(markup), Err(ResourceDecodeError::UnsupportedFormat));
}
