//! Direct-FFI & runtime wire-bridge tests for `nativeview-svg` (`SvgClient` / `DirectSvgEngine`).

use nativeview_abi::NvModStatus;
use nativeview_svg::spec::SvgHybrid;
use nativeview_svg::{
    register_svg_direct_service, unregister_svg_direct_service, DirectSvgEngine,
};

const SAMPLE_SVG: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24">
  <path d="M5 13l4 4L19 7" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"/>
</svg>"#;

#[test]
fn parse_inspect_validate_roundtrip() {
    let bytes = DirectSvgEngine::parse_markup(SAMPLE_SVG).expect("valid svg markup");
    assert!(!bytes.is_empty());
    assert_eq!(bytes.len() % 4, 0);
    assert!(DirectSvgEngine::validate_picture(&bytes));

    let bytes_from_slice =
        DirectSvgEngine::parse_markup_bytes(SAMPLE_SVG.as_bytes()).expect("bytes parse");
    assert_eq!(bytes, bytes_from_slice);

    let info = DirectSvgEngine::inspect_picture(&bytes).expect("inspect picture");
    assert_eq!(info.view_box_x, 0.0);
    assert_eq!(info.view_box_y, 0.0);
    assert_eq!(info.view_box_w, 24.0);
    assert_eq!(info.view_box_h, 24.0);
    assert!(info.op_count > 0);
    assert_eq!(info.word_count as usize, bytes.len() / 4);
    assert!(info.hash_lo != 0 || info.hash_hi != 0);
}

#[test]
fn invalid_inputs_return_typed_errors() {
    assert_eq!(
        DirectSvgEngine::parse_markup("<not-svg/>"),
        Err(NvModStatus::InvalidArg)
    );
    assert_eq!(
        DirectSvgEngine::parse_markup_bytes(b"\xff\xfe"),
        Err(NvModStatus::InvalidArg)
    );
    assert!(!DirectSvgEngine::validate_picture(&[]));
    assert!(!DirectSvgEngine::validate_picture(&[1, 2, 3]));
    assert_eq!(
        DirectSvgEngine::inspect_picture(&[0u8; 28]),
        Err(NvModStatus::Codec)
    );
}

#[test]
fn runtime_service_register_unregister_cycle() {
    assert_eq!(register_svg_direct_service(), NvModStatus::Ok);
    assert_eq!(unregister_svg_direct_service(), NvModStatus::Ok);
}
