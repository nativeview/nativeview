
import assert from 'node:assert/strict';
import {
  BinCodecError,
  BinReader,
  BinTag,
  BinWriter,
  DynamicValue,
  HybridError,
  HybridStatus,
  encodeJsValue,
} from '@nativeview/host';
import {
  CryptoHybridClient,
  HashAlgorithm,
  VideoQuality,
  VideoSurfaceHybridClient,
  decodeCursor,
  decodeFramePoint,
  decodeHashAlgorithm,
  decodeSignedPayload,
  encodeCursor,
  encodeFramePoint,
  encodeSignedPayload,
} from './crypto_hybrid.generated.ts';
import type {
  CryptoWasmExports,
  Cursor,
  SignedPayload,
  VideoSurfaceWasmExports,
} from './crypto_hybrid.generated.ts';
import { OnlyEnum, decodeOnlyEnum } from './only_enum_hybrid.generated.ts';
import { decodeOnlyStruct, encodeOnlyStruct } from './only_struct_hybrid.generated.ts';
import { EmptyViewHybridClient } from './empty_view_hybrid.generated.ts';
import {
  BatcherHybridClient,
  decodeSiblingArrays,
  encodeSiblingArrays,
} from './batcher_hybrid.generated.ts';

// --- Direct struct, enum, and sibling Vec/FixedArray codec checks ---
{
  const w = new BinWriter();
  w.writeI64(BigInt(OnlyEnum.Beta));
  assert.equal(decodeOnlyEnum(new BinReader(w.bytes)), OnlyEnum.Beta);

  const badEnum = new BinWriter();
  badEnum.writeI64(99n);
  assert.throws(
    () => decodeHashAlgorithm(new BinReader(badEnum.bytes)),
    (e: unknown) => e instanceof HybridError && e.status === HybridStatus.InvalidArg,
  );
}

// Sibling Vec + FixedArray struct round-trip and FixedArray length validation on encode & decode
{
  const sample = {
    nums: [1, -2, 3],
    tags: ['a', 'b'],
    coords: [10, 20, 30],
    flags: [true, false],
  };
  const w = new BinWriter();
  encodeSiblingArrays(w, sample);
  const r = new BinReader(w.bytes);
  assert.deepEqual(decodeSiblingArrays(r), sample);
  r.requireEnd();

  // Wrong FixedArray length throws RangeError on encode
  assert.throws(
    () => encodeSiblingArrays(new BinWriter(), { ...sample, coords: [1, 2] }),
    RangeError,
  );

  // Wrong FixedArray wire length throws BinCodecError('truncated') on decode
  const badW = new BinWriter();
  const m = badW.beginMap(4);
  badW.writeMapKey('nums');
  const a1 = badW.beginArray(0);
  badW.end(a1);
  badW.writeMapKey('tags');
  const a2 = badW.beginArray(0);
  badW.end(a2);
  badW.writeMapKey('coords');
  const a3 = badW.beginArray(2); // expected 3!
  badW.writeI64(1n);
  badW.writeI64(2n);
  badW.end(a3);
  badW.writeMapKey('flags');
  const a4 = badW.beginArray(2);
  badW.writeBool(true);
  badW.writeBool(false);
  badW.end(a4);
  badW.end(m);
  assert.throws(
    () => decodeSiblingArrays(new BinReader(badW.bytes)),
    (e: unknown) => e instanceof BinCodecError && e.kind === 'truncated',
  );
}

// u64::MAX and i64::MIN round-trip losslessly (u64 stays unsigned bigint, never -1n) + DynamicValue tag check
{
  const dyn = DynamicValue.of(encodeJsValue({ k: [1, '🚀', null], big: 2n ** 60n }));
  const w = new BinWriter();
  encodeOnlyStruct(w, {
    flag: true,
    tiny: 255,
    small: 65535,
    bigU: 0xffff_ffff_ffff_ffffn,
    bigI: -(2n ** 63n),
    payload: dyn,
  });
  const inspect = new BinReader(w.bytes);
  let sawPayloadTag: BinTag | null = null;
  inspect.readMap((count) => {
    for (let i = 0; i < count; i += 1) {
      const k = inspect.readMapKey();
      if (k === 'payload') sawPayloadTag = inspect.peekTag();
      inspect.skipValue();
    }
  });
  assert.equal(sawPayloadTag, BinTag.Map, 'HybridType::Value struct field must preserve true NvValue tag');

  const decoded = decodeOnlyStruct(new BinReader(w.bytes));
  assert.equal(decoded.bigU, 0xffff_ffff_ffff_ffffn);
  assert.equal(decoded.bigI, -(2n ** 63n));
  assert.ok(decoded.payload.equals(dyn));

  // Missing required field must throw BinCodecError('truncated')
  const partial = new BinWriter();
  const pm = partial.beginMap(1);
  partial.writeMapKey('x');
  partial.writeF64(1.0);
  partial.end(pm);
  assert.throws(
    () => decodeFramePoint(new BinReader(partial.bytes)),
    (e: unknown) => e instanceof BinCodecError && e.kind === 'truncated',
  );
}

// Cursor: field names `w`, `r`, `mark`, `count`, `tag`, and nested `Vec<Vec<i32>>` (zero shadowing/TDZ)
{
  const cursor: Cursor = {
    mark: 1,
    w: Uint8Array.of(10, 20, 30),
    r: 'hello 🚀',
    count: 42,
    tag: -7,
    grid: [
      [1, 2, 3],
      [4, 5, 6],
    ],
  };
  const bw = new BinWriter();
  encodeCursor(bw, cursor);
  const br = new BinReader(bw.bytes);
  const out = decodeCursor(br);
  br.requireEnd();
  assert.deepEqual(out, cursor);
}

// --- Full mock WASM linear-memory round-trip with leak tracking and memory.grow() ---
const memory = new WebAssembly.Memory({ initial: 1, maximum: 8 });
let bump = 32;
const live = new Map<number, number>();
let growCounter = 0;

function wasmAlloc(len: number): number {
  const ptr = bump;
  bump += (len + 7) & ~7;
  live.set(ptr, len);
  return ptr;
}

function wasmFree(ptr: number, len: number): void {
  assert.equal(live.get(ptr), len, `WASM free mismatch at ptr=${ptr}`);
  live.delete(ptr);
}

function readWasmReq(ptr: number, len: number): Uint8Array {
  return new Uint8Array(memory.buffer, ptr, len).slice();
}

function writeWasmResp(outLenPtr: number, bytes: Uint8Array, growFirst = false): number {
  if (growFirst) {
    memory.grow(1);
    growCounter += 1;
  }
  const ptr = wasmAlloc(bytes.byteLength);
  new Uint8Array(memory.buffer, ptr, bytes.byteLength).set(bytes);
  new DataView(memory.buffer).setUint32(outLenPtr, bytes.byteLength, true);
  return ptr;
}

let cryptoDestroyCalls = 0;
const cryptoWasm: CryptoWasmExports = {
  memory,
  nv_hybrid_alloc: wasmAlloc,
  nv_hybrid_free: wasmFree,
  nv_hybrid_crypto_schema_hash: () => CryptoHybridClient.SCHEMA_HASH.toSignedBigInt(),
  nv_hybrid_crypto_create: () => 11,
  nv_hybrid_crypto_destroy: (h) => {
    assert.equal(h, 11);
    cryptoDestroyCalls += 1;
  },
  nv_hybrid_crypto_version_bin: (_h, reqPtr, reqLen, outLenPtr) => {
    const r = new BinReader(readWasmReq(reqPtr, reqLen));
    r.readArray((n) => assert.equal(n, 0));
    r.requireEnd();
    const w = new BinWriter();
    w.writeStr('1.0.0-ts');
    return writeWasmResp(outLenPtr, w.bytes, true);
  },
  nv_hybrid_crypto_add_bin: (_h, reqPtr, reqLen, outLenPtr) => {
    const r = new BinReader(readWasmReq(reqPtr, reqLen));
    const sum = r.readArray((n) => {
      assert.equal(n, 2);
      return r.readI64() + r.readI64();
    });
    r.requireEnd();
    const w = new BinWriter();
    w.writeI64(sum);
    return writeWasmResp(outLenPtr, w.bytes);
  },
  nv_hybrid_crypto_blake3_bin: (_h, reqPtr, reqLen, outLenPtr) => {
    const r = new BinReader(readWasmReq(reqPtr, reqLen));
    const data = r.readArray(() => r.readBytes().slice());
    const w = new BinWriter();
    w.writeBytes(data.map((b) => b ^ 0x5a));
    return writeWasmResp(outLenPtr, w.bytes);
  },
  nv_hybrid_crypto_hash_with_bin: (_h, reqPtr, reqLen, outLenPtr) => {
    const r = new BinReader(readWasmReq(reqPtr, reqLen));
    const [algo, data] = r.readArray(() => [decodeHashAlgorithm(r), r.readBytes().slice()] as const);
    r.requireEnd();
    const w = new BinWriter();
    const m = w.beginMap(4);
    w.writeMapKey('algorithm');
    w.writeI64(BigInt(algo));
    w.writeMapKey('byte_len');
    w.writeI64(BigInt(data.length));
    w.writeMapKey('verified');
    w.writeBool(true);
    w.writeMapKey('anchor');
    encodeFramePoint(w, { x: 1.5, y: -2.5 });
    w.end(m);
    return writeWasmResp(outLenPtr, w.bytes);
  },
  nv_hybrid_crypto_verify_payload_bin: (_h, reqPtr, reqLen, outLenPtr) => {
    const r = new BinReader(readWasmReq(reqPtr, reqLen));
    const payload = r.readArray(() => decodeSignedPayload(r));
    const w = new BinWriter();
    if (payload.label === '') {
      w.writeBool(false);
      w.writeStr('missing payload label');
    } else {
      w.writeBool(true);
      w.writeBool(payload.nonce === 0xffff_ffff_ffff_fffen);
    }
    return writeWasmResp(outLenPtr, w.bytes);
  },
  nv_hybrid_crypto_find_nonce_bin: (_h, reqPtr, reqLen, outLenPtr) => {
    const r = new BinReader(readWasmReq(reqPtr, reqLen));
    const [label, hint] = r.readArray(() => {
      const l = r.readStr();
      const h = r.readNull() ? null : r.readI64Bits().toBigInt();
      return [l, h] as const;
    });
    const w = new BinWriter();
    if (hint === null) w.writeNull();
    else w.writeI64(hint + BigInt(label.length));
    return writeWasmResp(outLenPtr, w.bytes);
  },
  nv_hybrid_crypto_lookup_payload_bin: (_h, reqPtr, reqLen, outLenPtr) => {
    const r = new BinReader(readWasmReq(reqPtr, reqLen));
    const id = r.readArray(() => Number(r.readI64()));
    const w = new BinWriter();
    if (id === 0) {
      w.writeNull();
    } else {
      encodeSignedPayload(w, {
        header: { algorithm: HashAlgorithm.Blake3, byteLen: id, verified: true, anchor: { x: 1, y: 2 } },
        label: `rec-${id}`,
        digest: Uint8Array.of(0xde, 0xad),
        tags: ['a', 'b'],
        nonce: 42n,
      });
    }
    return writeWasmResp(outLenPtr, w.bytes);
  },
  nv_hybrid_crypto_batch_sign_bin: (_h, reqPtr, reqLen, outLenPtr) => {
    const r = new BinReader(readWasmReq(reqPtr, reqLen));
    const [inputs, algo] = r.readArray(() => {
      const arr = r.readArray((n) => {
        const out: string[] = [];
        for (let i = 0; i < n; i += 1) out.push(r.readStr());
        return out;
      });
      return [arr, decodeHashAlgorithm(r)] as const;
    });
    const w = new BinWriter();
    w.writeBool(true);
    const am = w.beginArray(inputs.length);
    for (const label of inputs) {
      encodeSignedPayload(w, {
        header: { algorithm: algo, byteLen: label.length, verified: true, anchor: { x: 0, y: 0 } },
        label,
        digest: Uint8Array.of(1),
        tags: [],
        nonce: null,
      });
    }
    w.end(am);
    return writeWasmResp(outLenPtr, w.bytes);
  },
  nv_hybrid_crypto_inspect_dynamic_bin: (_h, reqPtr, reqLen, outLenPtr) => {
    const r = new BinReader(readWasmReq(reqPtr, reqLen));
    const raw = r.readArray((n) => {
      assert.equal(n, 1);
      assert.equal(r.peekTag(), BinTag.Map, 'inspectDynamic param must not be double-wrapped in Bytes');
      return r.readCheckedValue().slice();
    });
    r.requireEnd();
    return writeWasmResp(outLenPtr, raw);
  },
  nv_hybrid_crypto_transpose_bin: (_h, reqPtr, reqLen, outLenPtr) => {
    const r = new BinReader(readWasmReq(reqPtr, reqLen));
    const c = r.readArray(() => decodeCursor(r));
    const cols = c.grid[0]?.length ?? 0;
    const grid = Array.from({ length: cols }, (_, col) => c.grid.map((row) => row[col]!));
    const w = new BinWriter();
    encodeCursor(w, {
      mark: c.mark + 1,
      w: c.w.slice().reverse(),
      r: c.r === null ? null : c.r.toUpperCase(),
      count: c.count * 2,
      tag: c.tag === null ? null : -c.tag,
      grid,
    });
    return writeWasmResp(outLenPtr, w.bytes);
  },
  nv_hybrid_crypto_reset_cache_bin: (_h, _reqPtr, _reqLen, outLenPtr) => {
    const w = new BinWriter();
    w.writeBool(true);
    return writeWasmResp(outLenPtr, w.bytes);
  },
};

const crypto = new CryptoHybridClient(cryptoWasm);
assert.equal(crypto.version(), '1.0.0-ts');
assert.equal(growCounter, 1, 'memory.grow happened cleanly inside WASM call');
assert.equal(crypto.add(2n ** 53n, 5n), 2n ** 53n + 5n);
assert.deepEqual(crypto.blake3(Uint8Array.of(0x10, 0x20)), Uint8Array.of(0x4a, 0x7a));
assert.deepEqual(crypto.hashWith(HashAlgorithm.Sha256, Uint8Array.of(1, 2, 3)), {
  algorithm: HashAlgorithm.Sha256,
  byteLen: 3,
  verified: true,
  anchor: { x: 1.5, y: -2.5 },
});
assert.equal(crypto.findNonce('abc', 0xffff_ffff_ffff_fff0n), 0xffff_ffff_ffff_fff3n);
assert.equal(crypto.findNonce('abc', null), null);

const goodPayload: SignedPayload = {
  header: { algorithm: HashAlgorithm.Sha256, byteLen: 4, verified: true, anchor: { x: 1, y: 2 } },
  label: 'ok',
  digest: Uint8Array.of(1, 2),
  tags: ['x'],
  nonce: 0xffff_ffff_ffff_fffen,
};
assert.equal(crypto.verifyPayload(goodPayload), true);
assert.throws(
  () => crypto.verifyPayload({ ...goodPayload, label: '' }),
  (e: unknown) => e instanceof HybridError && e.status === HybridStatus.Err && e.message.includes('missing payload label'),
);
assert.equal(crypto.lookupPayload(0), null);
assert.equal(crypto.lookupPayload(3)?.label, 'rec-3');
assert.equal(crypto.batchSign(['one', 'two'], HashAlgorithm.Sha512).length, 2);
crypto.resetCache();

const meta = DynamicValue.of(encodeJsValue({ k: [1, 'x', null], f: 2.5, big: 2n ** 60n }));
assert.ok(crypto.inspectDynamic(meta).equals(meta));

const transposed = crypto.transpose({
  mark: 1,
  w: Uint8Array.of(1, 2, 3),
  r: 'ab',
  count: 4,
  tag: 9,
  grid: [
    [1, 2, 3],
    [4, 5, 6],
  ],
});
assert.deepEqual(transposed, {
  mark: 2,
  w: Uint8Array.of(3, 2, 1),
  r: 'AB',
  count: 8,
  tag: -9,
  grid: [
    [1, 4],
    [2, 5],
    [3, 6],
  ],
});

crypto.dispose();
crypto.dispose(); // idempotent: never double-destroys
assert.equal(cryptoDestroyCalls, 1);
assert.throws(
  () => crypto.version(),
  (e: unknown) => e instanceof HybridError && e.status === HybridStatus.NullHandle,
);
assert.equal(live.size, 0, 'zero WASM memory leaks across all Crypto calls');

// --- VideoSurface view: audit `setProps` `HybridType::Value` tag preservation & Option<Struct> ---
let storedMeta: DynamicValue = DynamicValue.NULL;
let lastPropTags = new Map<string, BinTag>();
let lastFocusPoint: { x: number; y: number } | null | undefined;
const videoWasm: VideoSurfaceWasmExports = {
  memory,
  nv_hybrid_alloc: wasmAlloc,
  nv_hybrid_free: wasmFree,
  nv_hybrid_video_surface_schema_hash: () => VideoSurfaceHybridClient.SCHEMA_HASH.toSignedBigInt(),
  nv_hybrid_video_surface_create: () => 22,
  nv_hybrid_video_surface_destroy: (h) => assert.equal(h, 22),
  nv_hybrid_video_surface_set_props_bin: (_h, ptr, len) => {
    const r = new BinReader(readWasmReq(ptr, len));
    lastPropTags = new Map<string, BinTag>();
    lastFocusPoint = undefined;
    r.readMap((count) => {
      for (let i = 0; i < count; i += 1) {
        const key = r.readMapKey();
        lastPropTags.set(key, r.peekTag());
        if (key === 'metadata') {
          storedMeta = DynamicValue.read(r);
        } else if (key === 'focus_point') {
          lastFocusPoint = r.readNull() ? null : decodeFramePoint(r);
        } else {
          r.skipValue();
        }
      }
    });
    r.requireEnd();
    return HybridStatus.Ok;
  },
  nv_hybrid_video_surface_seek_bin: (_h, reqPtr, reqLen, _outLenPtr) => {
    const r = new BinReader(readWasmReq(reqPtr, reqLen));
    assert.equal(r.readArray(() => r.readI64Bits().toBigInt()), 9876n);
    return 0;
  },
  nv_hybrid_video_surface_capture_frame_bin: (_h, _reqPtr, _reqLen, outLenPtr) => {
    const w = new BinWriter();
    w.writeBool(true);
    w.writeBytes(Uint8Array.of(0xca, 0xfe));
    return writeWasmResp(outLenPtr, w.bytes);
  },
  nv_hybrid_video_surface_current_metadata_bin: (_h, _reqPtr, _reqLen, outLenPtr) => {
    return writeWasmResp(outLenPtr, storedMeta.bytes);
  },
};

const video = new VideoSurfaceHybridClient(videoWasm);
video.setProps({
  sourceUrl: 'https://nv.dev/v.mp4',
  muted: true,
  quality: VideoQuality.Uhd4k,
  posterUrl: null,
  focusPoint: { x: 7.5, y: -3.25 },
  drmKey: Uint8Array.of(0xaa, 0xbb),
  chapters: [10, 20],
  metadata: meta,
});
assert.equal(lastPropTags.get('metadata'), BinTag.Map, 'setProps metadata must preserve true NvValue Map tag');
assert.equal(lastPropTags.get('poster_url'), BinTag.Null, 'explicit null optional prop must emit Null');
assert.equal(lastPropTags.get('focus_point'), BinTag.Map, 'Some(FramePoint) prop encodes as Map');
assert.deepEqual(lastFocusPoint, { x: 7.5, y: -3.25 });
assert.equal(lastPropTags.get('drm_key'), BinTag.Bytes);
assert.ok(video.currentMetadata().equals(meta));

// Explicit null clears Option<FramePoint>; omitting it skips the map key
video.setProps({
  sourceUrl: 'https://nv.dev/v.mp4',
  focusPoint: null,
  drmKey: new Uint8Array(0),
  chapters: [],
  metadata: DynamicValue.NULL,
});
assert.equal(lastPropTags.get('focus_point'), BinTag.Null);
assert.equal(lastFocusPoint, null);

for (const [sample, expectedTag] of [
  [DynamicValue.of(encodeJsValue(42)), BinTag.I64],
  [DynamicValue.of(encodeJsValue('raw-str')), BinTag.Str],
  [DynamicValue.NULL, BinTag.Null],
] as const) {
  video.setProps({
    sourceUrl: 'https://nv.dev/v.mp4',
    drmKey: new Uint8Array(0),
    chapters: [],
    metadata: sample,
  });
  assert.equal(lastPropTags.has('focus_point'), false, 'omitted optional prop must not be emitted');
  assert.equal(lastPropTags.get('metadata'), expectedTag);
  assert.ok(video.currentMetadata().equals(sample));
}

video.seek(9876n);
assert.deepEqual(video.captureFrame({ x: 1, y: 2 }), Uint8Array.of(0xca, 0xfe));
video.dispose();
assert.equal(live.size, 0, 'zero WASM memory leaks after VideoSurface calls');

// --- EmptyView with strict-mode reserved (`arguments`, `eval`) & helper-shadowing params ---
const emptyClient = new EmptyViewHybridClient({
  memory,
  nv_hybrid_alloc: wasmAlloc,
  nv_hybrid_free: wasmFree,
  nv_hybrid_empty_view_schema_hash: () => EmptyViewHybridClient.SCHEMA_HASH.toSignedBigInt(),
  nv_hybrid_empty_view_create: () => 33,
  nv_hybrid_empty_view_destroy: () => {},
  nv_hybrid_empty_view_set_props_bin: () => HybridStatus.Ok,
  nv_hybrid_empty_view_ping_bin: (_h, reqPtr, reqLen, olp) => {
    const r = new BinReader(readWasmReq(reqPtr, reqLen));
    const sum = r.readArray((n) => {
      assert.equal(n, 7);
      const a = Number(r.readI64());
      const b = r.readBool();
      const c = Number(r.readI64());
      const d = r.readStr();
      const u = r.readNull() ? 0 : Number(r.readI64());
      const e = Number(r.readI64());
      const f = Number(r.readI64());
      return a + (b ? 1 : 0) + c + d.length + u + e + f;
    });
    r.requireEnd();
    const w = new BinWriter();
    w.writeBool(true);
    w.writeI64(BigInt(sum));
    return writeWasmResp(olp, w.bytes);
  },
});
emptyClient.setProps({});
assert.equal(emptyClient.ping(1, true, 2, 'ok', 5, 10, 20), 41);
assert.equal(emptyClient.ping(1, true, 2, 'ok', null, 10, 20), 36);
emptyClient.dispose();

// --- Batcher module with sibling Vec + FixedArray parameters ---
const batcher = new BatcherHybridClient({
  memory,
  nv_hybrid_alloc: wasmAlloc,
  nv_hybrid_free: wasmFree,
  nv_hybrid_batcher_schema_hash: () => BatcherHybridClient.SCHEMA_HASH.toSignedBigInt(),
  nv_hybrid_batcher_create: () => 44,
  nv_hybrid_batcher_destroy: () => {},
  nv_hybrid_batcher_combine_bin: (_h, reqPtr, reqLen, olp) => {
    const r = new BinReader(readWasmReq(reqPtr, reqLen));
    const out = r.readArray((n) => {
      assert.equal(n, 4);
      const nums = r.readArray((c) => Array.from({ length: c }, () => Number(r.readI64())));
      const tags = r.readArray((c) => Array.from({ length: c }, () => r.readStr()));
      const coords = r.readArray((c) => Array.from({ length: c }, () => Number(r.readI64())));
      const flags = r.readArray((c) => Array.from({ length: c }, () => r.readBool()));
      return { nums, tags, coords, flags };
    });
    r.requireEnd();
    const w = new BinWriter();
    encodeSiblingArrays(w, out);
    return writeWasmResp(olp, w.bytes);
  },
});
assert.deepEqual(batcher.combine([4, 5], ['hi'], [1, 2, 3], [false, true]), {
  nums: [4, 5],
  tags: ['hi'],
  coords: [1, 2, 3],
  flags: [false, true],
});
batcher.dispose();
assert.equal(live.size, 0, 'zero WASM memory leaks after all calls');
