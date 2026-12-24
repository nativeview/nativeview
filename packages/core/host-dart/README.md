# nativeview_host (Dart)

Zero-dependency pure-Dart NV host runtime for the VM, Flutter, and Dart-web. Its main library
(`nativeview_host.dart`) imports no `dart:ffi` and no `dart:io`; the generated native `dart:ffi` structs
live behind the separate `ffi.dart`.

**64-bit rule:** every 64-bit value is a `Key64(lo, hi)` of unsigned 32-bit halves:

- XXH64, `i64` / `u64` wire fields, schema hashes, and frame ids all use it.
- All arithmetic stays below 2^53, and every bitwise result is masked to 32 bits.
- No integer literal exceeds 2^53 (`avoid_js_rounded_ints: error`).
- `ByteData.getInt64` / `getUint64` are never called; they throw on the web.

The same suite therefore passes bit-identically on the Dart VM and compiled to JavaScript.

Strings follow Rust `&str` semantics:

- A leading U+FEFF is preserved. `dart:convert` would strip it; `decodeUtf8PreserveBom` restores it.
- A lone surrogate is rejected with `invalidUtf8`; it is never encoded as U+FFFD.
- Writers and `constId` encode in place without building a temporary list.

Counts are checked by division, never by multiplying, so a hostile value cannot wrap the 64-bit VM `int`.
Container marks are `BinMark` extension types holding the generation and offset, so a stale or
already-closed mark is rejected, and a rejected write leaves no bytes.

| File | Contents |
|---|---|
| `src/key64.dart`, `src/u64_math.dart` | `Key64` with exact `int` conversion guards per platform, and the wrapping u64 math |
| `src/utf8.dart` | Strict `isValidUtf8`, `decodeUtf8PreserveBom`, in-place encoding that rejects lone surrogates |
| `src/xxh64.dart` | `Xxh64Hasher`, `xxh64`, `constId`: canonical XXH64, bit-identical to Rust `nativeview-hash` |
| `src/bin_codec.dart` | `BinReader` / `BinWriter`, the `NvBinValue` format (`readI64Bits` exact, `readI64` guarded), `isValidUtf8` |
| `src/table_reader.dart` | `FieldKind`, `FieldSpec`, `LengthValue`, `Rgba`, `TableReader` |
| `src/scene_reader.dart` | `SceneReader` over slabs or over wasm32 linear memory via a generated `SceneLayout` |
| `src/scene/field_write.dart` | `FieldWrite` on `FieldSpec`: `write`, `writeF32`, `writeLength`, `writeI64`, `writeSpan`, `writeOpt` (the inverse of the `TableReader` getters) |
| `src/scene/builder.dart` | `SceneBuilder` / `TableShape`: builds a validated `SceneReader` frame in memory (previews, showcase stages, host tests) |
| `src/hybrid_runtime.dart` | `HybridStatus`, `HostStatus`, `HybridException`, `DynamicValue` |
| `src/ffi/hybrid.dart` | Native `dart:ffi` `HybridArena` bump arena and Direct-FFI helpers (`ffi.dart`) |
| `src/ffi/value_tree.dart` | Native `NvValueTree` FFI tree builder (`ffi.dart`) |

## Generated data

`nv codegen abi` writes `lib/src/generated/nv_abi_const.generated.dart` and `nv_tables.generated.dart` (web-safe, exported by `nativeview_host.dart`), `nv_abi_ffi.generated.dart` (`dart:ffi` structs, exported by `ffi.dart`), and `test/src/hash_vectors.generated.dart` (all gitignored).

## Verify

`scripts/host-runtimes.sh dart` runs this suite. `scripts/check-all.sh` runs it too (`--only host-dart` for this one alone).

```bash
cd packages/core/host-dart
dart pub get --offline && dart analyze --fatal-infos
dart run test/host_test.dart
dart compile js -O2 -o "$TMPDIR/nv_host_web.js" test/web_parity_entry.dart && node "$TMPDIR/nv_host_web.js"
```

The suites are plain programs, not `package:test` tests, so they run offline and compile to JavaScript. Run them with `dart run`: each prints its counts and throws when a check failed. `dart test` finds no `test()` in them and reports "No tests ran" even when they passed.
