//! Real `tsc` + Node runtime verification tests for TypeScript Hybrid FFI codegen
//! (`targets/typescript/hybrid`) and Web Component codegen (`targets/typescript/web_component`)
//! backed by the static `@nativeview/host` runtime (`packages/core/host-ts`).

use crate::common;

use std::path::PathBuf;

use nativeview_codegen::{
    export_nitro_ui, export_rn, export_web_component, generate_hybrid_target,
    parse_hybrid_rust_spec, HybridTarget,
};

const REALISTIC_HYBRID_SPEC: &str = include_str!("../../../../fixtures/realistic_hybrid.rs");


fn temp_test_dir(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "nv_hybrid_ts_runtime_test_{}_{}",
        tag,
        std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("create temp test dir");
    dir
}



#[test]
fn generated_ts_hybrid_reuses_host_ts_with_erasable_syntax_and_zero_duplication() {
    let spec = parse_hybrid_rust_spec(REALISTIC_HYBRID_SPEC).expect("parse realistic spec");
    let ts_out = generate_hybrid_target(&spec, HybridTarget::TypeScript).expect("generate TS");
    assert_eq!(ts_out.files.len(), 1);
    let src = &ts_out.files[0].content;

    assert!(src.contains("import * as _nv from '@nativeview/host';"));
    assert!(src.contains("new _nv.Key64("));
    assert!(src.contains("DynamicValue"));
    assert!(src.contains("_nv.wasmCallBin("));
    assert!(src.contains("_nv.wasmSetPropsBin("));
    assert!(src.contains("_nv.wasmCreateHandle("));

    // Must never duplicate static runtime codecs or emit non-erasable TypeScript syntax.
    for banned in [
        "class NvBinWriter",
        "class NvBinReader",
        "interface NvHybridDynamicValue",
        "interface NvHybridWasmBaseExports",
        "export enum ",
        "constructor(private ",
        "JSON.parse",
        "JSON.stringify",
        "getBigInt64",
        "getBigUint64",
    ] {
        assert!(
            !src.contains(banned),
            "generated TS hybrid must not contain `{banned}`"
        );
    }

    // `HybridType::Value` must write raw NvBinValue tags via `.writeTo(...)`, never `writeBytes(...)`.
    assert!(src.contains("props.metadata.writeTo(_nv_w);"));
    assert!(src.contains("meta.writeTo(_nv_w);"));
    assert!(!src.contains("writeBytes(props.metadata"));
    assert!(!src.contains("writeBytes(meta"));
}

#[test]
fn generated_web_component_reuses_host_ts_and_emits_typed_defaults() {
    let file = parse_hybrid_rust_spec(
        r#"
#[nativeview_hybrid_spec]
pub mod ledger_defaults {
    #[nv_hybrid_view(name = "LedgerDefaults")]
    pub trait LedgerDefaultsSpec {
        #[prop(default = 1)]
        fn scale(&self) -> f64;
        #[prop(default = 9223372036854775807)]
        fn huge_max(&self) -> i64;
        #[prop(default = -9223372036854775808)]
        fn huge_min(&self) -> i64;
    }
}
"#,
    )
    .expect("parse ledger defaults");
    let out = export_web_component(&file, &file.views[0]).expect("export_web_component");
    let js = &out.element_js.content;

    assert!(js.contains("BinWriter"));
    assert!(js.contains("BinReader"));
    assert!(js.contains("from '@nativeview/web';"));
    assert!(!js.contains("attachShadow"), "must mount in Light DOM");
    // `f64` with integer default emits a JS float number literal, never a BigInt `...n`.
    assert!(js.contains("'scale': 1.0,"));
    // `i64` emits exact BigInt literals.
    assert!(js.contains("'huge_max': 9223372036854775807n,"));
    assert!(js.contains("'huge_min': -9223372036854775808n,"));

    for banned in [
        "function _encodeNvBinValue",
        "function encodeNvBinValue",
        "function decodeNvBinValue",
        "getBigInt64",
        "Number(dv.getBigInt64",
    ] {
        assert!(
            !js.contains(banned),
            "generated web component JS must not contain `{banned}`"
        );
    }
}


mod e2e;
mod web_component;
