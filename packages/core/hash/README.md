<!-- Generated from src/lib.rs by `cargo xtask docs sync`. Do not edit manually. -->

# `nativeview-hash`

[![crates.io](https://img.shields.io/crates/v/nativeview-hash.svg)](https://crates.io/crates/nativeview-hash)
[![docs.rs](https://docs.rs/nativeview-hash/badge.svg)](https://docs.rs/nativeview-hash)
[![MIT licensed](https://img.shields.io/badge/license-MIT-blue.svg)](https://github.com/nativeview/nativeview/blob/main/LICENSE)

Part of **[Native View Engine](https://nativeview.org)** — most applications can depend on the [`nativeview`](https://crates.io/crates/nativeview) umbrella crate.

[Docs](https://nativeview.org/docs) · [API Reference](https://docs.rs/nativeview-hash) · [Repository](https://github.com/nativeview/nativeview/tree/main/packages/core/hash)

Zero-dependency, `no_std`, 100% safe **XXH64** hashing and compile-time identity keys shared
across every Native View Engine crate and foreign-language host.

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="https://nativeview.org/assets/docs/nodestore-layout-dark.svg">
  <source media="(prefers-color-scheme: light)" srcset="https://nativeview.org/assets/docs/nodestore-layout-light.svg">
  <img alt="NodeStore Data-Oriented Layout" src="https://nativeview.org/assets/docs/nodestore-layout-light.svg">
</picture>

Most applications depend on the [`nativeview`](https://crates.io/crates/nativeview) umbrella
crate (which re-exports this crate as `nativeview::hash`). Depend on `nativeview-hash` directly
when building low-level schema tables, binary wire protocols, or host bindings that need
deterministic 64-bit identities at compile time.

## Quick Start

Compute deterministic `const` table/schema keys and stream runtime digests with identical
Cyan4973 XXH64 output:

```rust
use nativeview_hash::{const_id, xxh64, AnchorKey, Key64, Xxh64Hasher};

// Compile-time identity keys (resolved once at build time):
const VISUAL_TABLE: Key64 = Key64::of("nv.visual");
const RAW_ID: u64 = const_id("nv.visual");
assert_eq!(VISUAL_TABLE.0, RAW_ID);

// Split into 32-bit halves for 53-bit JavaScript / Dart-web hosts:
assert_eq!(Key64::from_halves(VISUAL_TABLE.lo(), VISUAL_TABLE.hi()), VISUAL_TABLE);

// Streaming hasher produces the exact same digest as one-shot `xxh64`:
let mut hasher = Xxh64Hasher::new(0);
hasher.update(b"native");
hasher.update(b"view");
assert_eq!(hasher.digest(), xxh64(b"nativeview", 0));

// Cross-platform AST anchor key for hot-reload patching:
let a = AnchorKey::compute("./src\\app.rs", 0, &[1, 2]);
let b = AnchorKey::compute("src/app.rs", 0, &[1, 2]);
assert_eq!(a, b);
assert!(a.is_some());
```

## Architecture & Key Types

- [`xxh64`](https://docs.rs/nativeview-hash/latest/nativeview_hash/?search=xxh64) & [`const_id`](https://docs.rs/nativeview-hash/latest/nativeview_hash/?search=const_id) — `const fn` Cyan4973-compatible 64-bit XXH64 over `&[u8]` and `&str`.
- [`Key64`](https://docs.rs/nativeview-hash/latest/nativeview_hash/?search=Key64) — `#[repr(transparent)]` 64-bit identity key with [`Key64::lo`](https://docs.rs/nativeview-hash/latest/nativeview_hash/?search=Key64%3A%3Alo) / [`Key64::hi`](https://docs.rs/nativeview-hash/latest/nativeview_hash/?search=Key64%3A%3Ahi)
  32-bit halves so 53-bit JavaScript and Dart-web runtimes compare keys without `BigInt`.
- [`AnchorKey`](https://docs.rs/nativeview-hash/latest/nativeview_hash/?search=AnchorKey) — Collision-free 64-bit AST site anchor normalized across Windows/POSIX paths
  (`0` maps to `1`; [`AnchorKey::NONE`](https://docs.rs/nativeview-hash/latest/nativeview_hash/?search=AnchorKey%3A%3ANONE) marks unkeyed patches).
- [`Xxh64Hasher`](https://docs.rs/nativeview-hash/latest/nativeview_hash/?search=Xxh64Hasher) — Streaming `const`-capable hasher implementing [`core::hash::Hasher`](https://doc.rust-lang.org/core/?search=hash%3A%3AHasher) with
  canonical float hashing ([`Xxh64Hasher::update_f32`](https://docs.rs/nativeview-hash/latest/nativeview_hash/?search=Xxh64Hasher%3A%3Aupdate_f32)).
- `is_sha256_hex`, `hex_lower` (feature `alloc`) and `sha256_bytes` / `sha256_hex` (feature
  `sha256`) — the one lowercase-hex encoder and SHA-256 entry point for content-addressed bytes.

## License

Licensed under the [MIT License](https://github.com/nativeview/nativeview/blob/main/LICENSE).
