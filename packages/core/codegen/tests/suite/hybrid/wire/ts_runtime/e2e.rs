use super::*;

#[test]
fn real_tsc_and_node_verify_generated_ts_hybrid_runtime_end_to_end() {
    if !common::require_tool("node") {
        return;
    }

    let dir = temp_test_dir("hybrid_e2e");
    let hook = common::ts::prepare_offline_host_ts_pkg(&dir);
    std::fs::write(dir.join("package.json"), r#"{"type": "module"}"#).expect("write package.json");

    // 1. Generate realistic spec + edge-case specs (enum-only, struct-only, empty-props view,
    //    direct module with strict-mode reserved params and sibling Vec + FixedArray struct).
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
    fn ping(&self, value: i32) -> Result<i32, String>;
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

#[nv_hybrid_module(name = "Batcher", binding = "direct", impl = "rust")]
pub trait BatcherSpec {
    fn combine(
        &self,
        left: Vec<i32>,
        right: Vec<String>,
        coords: [u32; 3],
        flags: [bool; 2],
    ) -> SiblingArrays;
    fn ping(
        &self,
        default: i32,
        class: bool,
        arguments: u32,
        eval: String,
        undefined: Option<i32>,
    ) -> Result<i32, String>;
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

    let driver = dir.join("e2e_driver.ts");
    std::fs::write(
        &driver,
        r#"
import assert from 'node:assert/strict';
import { BinReader, BinWriter, DynamicValue, WireReader, WireWriter } from '@nativeview/host';
import {
  HashAlgorithm,
  decodeSignedPayload,
  decodeSignedPayloadWire,
  encodeSignedPayload,
  encodeSignedPayloadWire,
  type SignedPayload,
  type VideoSurfaceProps,
} from './crypto_hybrid.generated.ts';
import { OnlyEnum } from './only_enum_hybrid.generated.ts';
import { decodeOnlyStruct, encodeOnlyStruct, type OnlyStruct } from './only_struct_hybrid.generated.ts';
import {
  decodeSiblingArrays,
  decodeSiblingArraysWire,
  encodeSiblingArrays,
  encodeSiblingArraysWire,
  type SiblingArrays,
} from './batcher_hybrid.generated.ts';

assert.equal(OnlyEnum.Beta, 7);

const os: OnlyStruct = {
  flag: true,
  tiny: 255,
  small: 65535,
  bigU: 18446744073709551615n,
  bigI: -9223372036854775808n,
  payload: DynamicValue.NULL,
};
{
  const w = new BinWriter();
  encodeOnlyStruct(w, os);
  const r = new BinReader(w.bytes);
  const back = decodeOnlyStruct(r);
  r.requireEnd();
  assert.equal(back.flag, true);
  assert.equal(back.bigU, os.bigU);
  assert.equal(back.bigI, os.bigI);
  assert.equal(back.payload.isNull, true);
}

const payload: SignedPayload = {
  header: {
    algorithm: HashAlgorithm.Sha256,
    byteLen: 4,
    verified: true,
    anchor: { x: 1.5, y: -2.5 },
  },
  label: 'direct',
  digest: Uint8Array.of(1, 2, 3, 4),
  tags: ['a', 'b'],
  nonce: 99n,
};
{
  const w = new BinWriter();
  encodeSignedPayload(w, payload);
  const r = new BinReader(w.bytes);
  assert.deepEqual(decodeSignedPayload(r), payload);
  r.requireEnd();

  const ww = new WireWriter();
  encodeSignedPayloadWire(ww, payload);
  const wr = new WireReader(ww.toBytes());
  assert.deepEqual(decodeSignedPayloadWire(wr), payload);
  wr.requireEnd();
}

const sib: SiblingArrays = {
  nums: [1, -2, 3],
  tags: ['x', 'y'],
  coords: [10, 20, 30],
  flags: [true, false],
};
{
  const w = new BinWriter();
  encodeSiblingArrays(w, sib);
  const r = new BinReader(w.bytes);
  assert.deepEqual(decodeSiblingArrays(r), sib);
  r.requireEnd();

  const ww = new WireWriter();
  encodeSiblingArraysWire(ww, sib);
  const wr = new WireReader(ww.toBytes());
  assert.deepEqual(decodeSiblingArraysWire(wr), sib);
  wr.requireEnd();
}

const props: VideoSurfaceProps = {
  sourceUrl: 'https://nv.dev/v.mp4',
  drmKey: new Uint8Array(0),
  chapters: [1, 2],
  metadata: DynamicValue.NULL,
};
assert.equal(props.sourceUrl, 'https://nv.dev/v.mp4');
console.log('ts direct hybrid codecs ok');
"#,
    )
    .expect("write e2e_driver.ts");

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
    common::ts::run_node(&hook, &driver);

    let _ = std::fs::remove_dir_all(&dir);
}
