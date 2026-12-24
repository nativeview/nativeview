//! Direct-FFI & runtime wire-bridge tests for `nativeview-lottie` (`LottieClient` / `DirectLottieEngine`).

use nativeview_abi::NvModStatus;
use nativeview_lottie::spec::LottieHybrid;
use nativeview_lottie::{
    register_lottie_direct_service, unregister_lottie_direct_service, DirectLottieEngine,
};

const SAMPLE_JSON: &str = r#"{
  "v": "5.9.0", "fr": 60, "ip": 0, "op": 60, "w": 120, "h": 80,
  "layers": [{
    "ty": 4, "ind": 1, "ip": 0, "op": 60,
    "ks": { "p": {"a":0,"k":[60,40]}, "a": {"a":0,"k":[0,0]}, "s": {"a":0,"k":[100,100]}, "r": {"a":0,"k":0}, "o": {"a":0,"k":100} },
    "shapes": [{
      "ty": "gr",
      "it": [
        { "ty": "el", "p": {"a":0,"k":[0,0]}, "s": {"a":0,"k":[60,60]} },
        { "ty": "fl", "c": {"a":0,"k":[0.13,0.77,0.37]}, "o": {"a":0,"k":100} },
        { "ty": "tr", "p": {"a":0,"k":[0,0]}, "a": {"a":0,"k":[0,0]}, "s": {"a":0,"k":[100,100]}, "r": {"a":0,"k":0}, "o": {"a":0,"k":100} }
      ]
    }]
  }]
}"#;

#[test]
fn parse_inspect_validate_roundtrip() {
    let bytes = DirectLottieEngine::parse_json(SAMPLE_JSON).expect("valid lottie json");
    assert!(!bytes.is_empty());
    assert_eq!(bytes.len() % 4, 0);
    assert!(DirectLottieEngine::validate_asset(&bytes));

    let bytes_from_slice =
        DirectLottieEngine::parse_json_bytes(SAMPLE_JSON.as_bytes()).expect("bytes parse");
    assert_eq!(bytes, bytes_from_slice);

    let info = DirectLottieEngine::inspect_asset(&bytes).expect("inspect asset");
    assert_eq!(info.width, 120.0);
    assert_eq!(info.height, 80.0);
    assert_eq!(info.fps, 60.0);
    assert_eq!(info.in_frame, 0.0);
    assert_eq!(info.out_frame, 60.0);
    assert!((info.duration_secs - 1.0).abs() < 1e-4);
    assert_eq!(info.layer_count, 1);
    assert_eq!(info.comp_count, 1);
    assert_eq!(info.word_count as usize, bytes.len() / 4);
    assert!(info.hash_lo != 0 || info.hash_hi != 0);
}

#[test]
fn invalid_inputs_return_typed_errors() {
    assert_eq!(
        DirectLottieEngine::parse_json("{not valid json"),
        Err(NvModStatus::InvalidArg)
    );
    assert_eq!(
        DirectLottieEngine::parse_json_bytes(b""),
        Err(NvModStatus::InvalidArg)
    );
    assert!(!DirectLottieEngine::validate_asset(&[]));
    assert!(!DirectLottieEngine::validate_asset(&[1, 2, 3]));
    assert_eq!(
        DirectLottieEngine::inspect_asset(&[0u8; 16]),
        Err(NvModStatus::Codec)
    );
}

#[test]
fn runtime_service_register_unregister_cycle() {
    assert_eq!(register_lottie_direct_service(), NvModStatus::Ok);
    assert_eq!(unregister_lottie_direct_service(), NvModStatus::Ok);
}
