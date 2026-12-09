use super::*;

#[test]
fn real_tsc_and_node_verify_generated_ts_hybrid_runtime_end_to_end() {
    if !common::require_tool("node") {
        return;
    }

    let dir = temp_test_dir("hybrid_e2e");
    let hook = common::ts::prepare_offline_host_ts_pkg(&dir);
    std::fs::write(dir.join("package.json"), r#"{"type": "module"}"#).expect("write package.json");

    // 1. Generate realistic spec + edge-case specs (enum-only, struct-only, empty-props view with
    //    strict-mode reserved & helper-shadowing params, sibling Vec + FixedArray struct & method).
    let realistic = parse_hybrid_rust_spec(REALISTIC_HYBRID_SPEC).expect("parse realistic spec");
    generate_hybrid_target(&realistic, HybridTarget::TypeScript)
        .expect("generate realistic TS")
        .write_to_dir(&dir)
        .expect("write realistic TS");

    let edge_specs = [
        r#"
#[nv_hybrid_enum]
#[repr(u32)]
pub enum OnlyEnum { Alpha = 0, Beta = 7 }
"#,
        r#"
#[nv_hybrid_struct]
pub struct OnlyStruct {
    pub flag: bool,
    pub tiny: u8,
    pub small: u16,
    pub big_u: u64,
    pub big_i: i64,
    pub payload: nativeview_abi::NvValue,
}
"#,
        r#"
#[nv_hybrid_view(name = "EmptyView")]
pub trait EmptyViewSpec {
    #[method]
    fn ping(
        &self,
        default: i32,
        class: bool,
        arguments: u32,
        eval: String,
        undefined: Option<i32>,
        wasm_call_bin: i32,
        read_int_in_range: u16,
    ) -> Result<i32, String>;
}
"#,
        r#"
#[nv_hybrid_struct]
pub struct SiblingArrays {
    pub nums: Vec<i32>,
    pub tags: Vec<String>,
    pub coords: [u32; 3],
    pub flags: [bool; 2],
}

#[nv_hybrid_module(name = "Batcher", binding = "vtable")]
pub trait BatcherSpec {
    fn combine(
        &self,
        left: Vec<i32>,
        right: Vec<String>,
        coords: [u32; 3],
        flags: [bool; 2],
    ) -> SiblingArrays;
}
"#,
    ];
    for src in edge_specs {
        let wrapped = format!("#[nativeview_hybrid_spec]\npub mod ffi {{\n{src}\n}}\n");
        let parsed = parse_hybrid_rust_spec(&wrapped).expect("parse edge spec");
        generate_hybrid_target(&parsed, HybridTarget::TypeScript)
            .expect("generate edge TS")
            .write_to_dir(&dir)
            .expect("write edge TS");
    }

    // 2. End-to-end TypeScript driver exercising every codec path, sibling Vec/FixedArray block
    //    scoping, strict-mode reserved params (`arguments`, `eval`) + helper-shadowing params
    //    (`wasm_call_bin`, `read_int_in_range`), WASM memory grow, `HybridType::Value` tag
    //    preservation, `Option<Struct>`, `dispose()` idempotence, and zero WASM memory leaks.
    let driver = dir.join("e2e_driver.ts");
    std::fs::write(
        &driver,
        include_str!("../../../../fixtures/ts_runtime/e2e_driver.ts"),
    )
    .expect("write e2e_driver.ts");

    // 3. Strict `tsconfig.json` matching `host-ts` + run `tsc --noEmit`!
    std::fs::write(
        dir.join("node_ambient.d.ts"),
        r#"
declare module 'node:assert/strict' {
  interface Assert {
    (value: unknown, message?: string): asserts value;
    equal<T>(actual: unknown, expected: T, message?: string): asserts actual is T;
    deepEqual<T>(actual: unknown, expected: T, message?: string): asserts actual is T;
    ok(value: unknown, message?: string): asserts value;
    throws(fn: () => unknown, expected?: ((err: unknown) => boolean) | (abstract new (...args: never[]) => Error), message?: string): void;
  }
  const assert: Assert;
  export default assert;
}
"#,
    )
    .expect("write node_ambient.d.ts");

    let tsconfig = dir.join("tsconfig.json");
    std::fs::write(&tsconfig, common::ts::STRICT_TSCONFIG).expect("write tsconfig.json");

    common::ts::run_tsc_no_emit(&tsconfig);

    // 4. Execute the generated TypeScript directly with `node`!
    common::ts::run_node(&hook, &driver);

    let _ = std::fs::remove_dir_all(&dir);
}

