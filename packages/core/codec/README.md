<!-- Generated from src/lib.rs by `cargo xtask docs sync`. Do not edit manually. -->

# `nativeview-codec`

[![crates.io](https://img.shields.io/crates/v/nativeview-codec.svg)](https://crates.io/crates/nativeview-codec)
[![docs.rs](https://docs.rs/nativeview-codec/badge.svg)](https://docs.rs/nativeview-codec)
[![MIT licensed](https://img.shields.io/badge/license-MIT-blue.svg)](https://github.com/nativeview/nativeview/blob/main/LICENSE)

Part of **[Native View Engine](https://nativeview.org)** — most applications can depend on the [`nativeview`](https://crates.io/crates/nativeview) umbrella crate.

[Docs](https://nativeview.org/docs) · [API Reference](https://docs.rs/nativeview-codec) · [Repository](https://github.com/nativeview/nativeview/tree/main/packages/core/codec)

Zero-unsafe, zero-runtime-dependency Tier-2 little-endian binary codec primitives,
stack-first transport writers, and `#[derive(NvCodec)]`.

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="https://nativeview.org/assets/docs/nodestore-layout-dark.svg">
  <source media="(prefers-color-scheme: light)" srcset="https://nativeview.org/assets/docs/nodestore-layout-light.svg">
  <img alt="NodeStore Data-Oriented Layout" src="https://nativeview.org/assets/docs/nodestore-layout-light.svg">
</picture>

Most applications depend on the [`nativeview`](https://crates.io/crates/nativeview) umbrella
crate (which re-exports this crate as `nativeview::codec`). Depend on `nativeview-codec`
directly when building bounds-checked binary wire formats, IPC transports, or flat word-op
stream codecs without pulling in `serde` or `unsafe` code.

## Quick Start

Derive [`NvCodec`](https://docs.rs/nativeview-codec/latest/nativeview_codec/?search=NvCodec) for automatic little-endian [`NvEncode`](https://docs.rs/nativeview-codec/latest/nativeview_codec/?search=NvEncode) / [`NvDecode`](https://docs.rs/nativeview-codec/latest/nativeview_codec/?search=NvDecode) or use
[`ByteWriter`](https://docs.rs/nativeview-codec/latest/nativeview_codec/?search=ByteWriter) / [`ByteReader`](https://docs.rs/nativeview-codec/latest/nativeview_codec/?search=ByteReader) directly:

```rust
use nativeview_codec::{ByteReader, ByteWriter, NvCodec, NvDecode, NvEncode};

#[derive(Debug, PartialEq, NvCodec)]
struct Point {
    x: f32,
    y: f32,
    label: String,
}

let point = Point { x: 12.5, y: -4.0, label: "origin".into() };
let bytes = point.encode_to_vec().expect("encode");
let decoded = Point::decode_exact(&bytes).expect("decode");
assert_eq!(decoded, point);

// Low-level streaming reader/writer with strict bounds checks:
let mut w = ByteWriter::new();
w.write_u32(42);
w.write_str("nv").expect("write str");
let mut r = ByteReader::new(w.as_slice());
assert_eq!(r.read_u32().unwrap(), 42);
assert_eq!(r.read_str(64).unwrap(), "nv");
r.finish().unwrap();
```

## Architecture & Key Types

- [`ByteReader`](https://docs.rs/nativeview-codec/latest/nativeview_codec/?search=ByteReader) — Strictly bounds-checked, DoS-hardened little-endian reader with nesting
  depth limits ([`DEFAULT_MAX_DEPTH`](https://docs.rs/nativeview-codec/latest/nativeview_codec/?search=DEFAULT_MAX_DEPTH)) and zero-byte amplification budgets.
- [`ByteSink`](https://docs.rs/nativeview-codec/latest/nativeview_codec/?search=ByteSink), [`ByteWriter`](https://docs.rs/nativeview-codec/latest/nativeview_codec/?search=ByteWriter), [`SliceWriter`](https://docs.rs/nativeview-codec/latest/nativeview_codec/?search=SliceWriter), and [`StackWriter`](https://docs.rs/nativeview-codec/latest/nativeview_codec/?search=StackWriter) — Shared writing trait
  covering heap buffers, fixed-size stack slices ([`write_fixed`](https://docs.rs/nativeview-codec/latest/nativeview_codec/?search=write_fixed)), and stack-first spill
  writers ([`with_stack_writer`](https://docs.rs/nativeview-codec/latest/nativeview_codec/?search=with_stack_writer)).
- [`NvEncode`](https://docs.rs/nativeview-codec/latest/nativeview_codec/?search=NvEncode), [`NvDecode`](https://docs.rs/nativeview-codec/latest/nativeview_codec/?search=NvDecode), and [`NvCodec`](https://docs.rs/nativeview-codec/latest/nativeview_codec/?search=NvCodec) — Deterministic binary serialization traits and
  derive macro (canonicalizing `-0.0` and `NaN` floats via [`canonical_f32_bits`](https://docs.rs/nativeview-codec/latest/nativeview_codec/?search=canonical_f32_bits) /
  [`canonical_f64_bits`](https://docs.rs/nativeview-codec/latest/nativeview_codec/?search=canonical_f64_bits)).
- [`transport`](https://docs.rs/nativeview-codec/latest/nativeview_codec/?search=transport) — Framework-agnostic [`ByteTransport`](https://docs.rs/nativeview-codec/latest/nativeview_codec/?search=ByteTransport) trait and [`TransportError`](https://docs.rs/nativeview-codec/latest/nativeview_codec/?search=TransportError).
- [`FlatOpStreamDesc`](https://docs.rs/nativeview-codec/latest/nativeview_codec/?search=FlatOpStreamDesc) & `flat_op_str` helpers — Schema descriptors and 4-byte-aligned word
  string codecs for flat `u32` operation streams.
- [`FlatRecordDesc`](https://docs.rs/nativeview-codec/latest/nativeview_codec/?search=FlatRecordDesc) — Schema descriptor of flat `u32` records that are read by field,
  [`FlatRecordRules`](https://docs.rs/nativeview-codec/latest/nativeview_codec/?search=FlatRecordRules), its validator resolved at compile time, and [`resource_uri_allowed`](https://docs.rs/nativeview-codec/latest/nativeview_codec/?search=resource_uri_allowed), the
  rule for URI strings in them.
- [`cbor`](https://docs.rs/nativeview-codec/latest/nativeview_codec/?search=cbor) — Iterative, zero-allocation RFC 8949 CBOR byte-slice ingress validator
  ([`cbor::validate_cbor`](https://docs.rs/nativeview-codec/latest/nativeview_codec/?search=cbor%3A%3Avalidate_cbor), [`cbor::CborLimits`](https://docs.rs/nativeview-codec/latest/nativeview_codec/?search=cbor%3A%3ACborLimits), [`cbor::CborValidationError`](https://docs.rs/nativeview-codec/latest/nativeview_codec/?search=cbor%3A%3ACborValidationError)).
- [`json`](https://docs.rs/nativeview-codec/latest/nativeview_codec/?search=json) — Strict, bounded RFC 8259 JSON pull scanner ([`json::JsonScanner`](https://docs.rs/nativeview-codec/latest/nativeview_codec/?search=json%3A%3AJsonScanner)) and string
  escaper ([`json::push_string`](https://docs.rs/nativeview-codec/latest/nativeview_codec/?search=json%3A%3Apush_string)) for the small JSON text formats the engine reads and writes
  (Connect error bodies, manifests).
- [`percent`](https://docs.rs/nativeview-codec/latest/nativeview_codec/?search=percent) — Single RFC 3986 percent-encoding and `application/x-www-form-urlencoded`
  decoder with typed [`percent::PercentDecodeError`](https://docs.rs/nativeview-codec/latest/nativeview_codec/?search=percent%3A%3APercentDecodeError) and zero-allocation borrowing when the
  input requires no decoding.

## License

Licensed under the [MIT License](https://github.com/nativeview/nativeview/blob/main/LICENSE).
