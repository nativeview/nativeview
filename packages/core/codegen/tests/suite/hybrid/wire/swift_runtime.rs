//! Generated hybrid Swift over the static `packages/core/host-swift` runtime: shape of the emitted
//! code and real `swiftc` strict type-checking across realistic and Swift-keyword-escaping specs.

use crate::common;

use std::path::PathBuf;

use crate::common::swift::{build_host_swift, typecheck_generated};
use nativeview_codegen::{HybridTarget, generate_hybrid_target, parse_hybrid_rust_spec};

const REALISTIC_HYBRID_SPEC: &str = include_str!("../../../fixtures/realistic_hybrid.rs");

const SWIFT_EDGE_SPEC: &str = r#"
#[nativeview_hybrid_spec]
pub mod ffi {
    use nativeview_abi::NvValue;

    #[nv_hybrid_enum]
    #[repr(u32)]
    pub enum Level {
        Low = 0,
        High = 7,
    }

    #[nv_hybrid_struct]
    pub struct Keywords {
        pub init: u32,
        pub inout: i32,
        pub deinit: f32,
        pub subscript: bool,
    }

    #[nv_hybrid_struct]
    pub struct Bundle {
        pub ints: Vec<i32>,
        pub names: Vec<String>,
        pub blobs: Vec<Vec<u8>>,
        pub not_a_number: f64,
        pub min: i64,
        pub level: Level,
    }

    #[nv_hybrid_module(name = "Edge", binding = "direct", impl = "rust")]
    pub trait EdgeSpec {
        fn mix(&self, a: &str, b: &[u8], meta: NvValue, extra: NvValue) -> String;
        fn pair(&self, xs: Vec<i32>, ys: Vec<String>) -> Bundle;
        fn echo_bundle(&self, bundle: Bundle) -> Bundle;
        fn init(&self, k: Keywords) -> Keywords;
        fn level(&self, raw: u32) -> Level;
        fn fail(&self, code: i32) -> Result<(), String>;
        fn junk(&self, kind: u32) -> Bundle;
    }
}
pub use ffi::*;
"#;

fn temp_test_dir(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("nv_hybrid_swift_{tag}_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("create temp test dir");
    dir
}

#[test]
fn generated_swift_uses_the_static_host_runtime() {
    let spec = parse_hybrid_rust_spec(REALISTIC_HYBRID_SPEC).expect("parse realistic spec");
    let src = &generate_hybrid_target(&spec, HybridTarget::Swift)
        .expect("generate Swift")
        .files[0]
        .content;
    for import in [
        "#if canImport(CryptoHybridAbi)\nimport CryptoHybridAbi\n#endif",
        "import CNvAbi",
        "import NativeViewHost",
        "import NativeViewHostAbi",
    ] {
        assert!(src.contains(import), "missing `{import}`");
    }
    assert!(src.contains("public enum CryptoHybridFile {"));
    assert!(!src.contains("public let "), "no module-level globals");
    for copied in [
        "NvHybridBinWriter",
        "NvHybridBinReader",
        "NvHybridError",
        "NvHybridDynamicValue",
        "unwrapOrThrow",
        "extension Optional",
        "NativeViewSwiftUI",
        "NativeViewWatchOS",
    ] {
        assert!(!src.contains(copied), "generated Swift still contains `{copied}`");
    }
    assert!(src.contains("public enum HashAlgorithm: UInt32, HybridEnum {"));
    assert!(src.contains("public func encodeBin(into w: inout BinWriter) throws(BinError) {"));
    assert!(src.contains("public struct VideoSurfaceProps: Equatable {"));
    assert!(src.contains("public final class CryptoClient"));
}

#[test]
fn generated_swift_typechecks_realistic_and_keyword_escaping_specs() {
    if !common::require_tool("swiftc") {
        return;
    }
    let dir = temp_test_dir("typecheck");
    let host = build_host_swift(&dir, &[]);
    for (src, stem) in [(REALISTIC_HYBRID_SPEC, "Crypto"), (SWIFT_EDGE_SPEC, "Edge")] {
        let spec = parse_hybrid_rust_spec(src).expect("parse hybrid spec");
        for target in [HybridTarget::Cpp, HybridTarget::Swift] {
            generate_hybrid_target(&spec, target)
                .expect("generate hybrid target")
                .write_to_dir(&dir)
                .expect("write generated files");
        }
        typecheck_generated(
            &host,
            &dir.join(format!("{stem}HybridAbi.generated.h")),
            &dir.join(format!("{stem}HybridSpec.generated.swift")),
        );
    }
    let _ = std::fs::remove_dir_all(&dir);
}
