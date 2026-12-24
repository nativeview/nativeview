# nativeview-crdt-oracle

Compares `nativeview_crdt::TextSeq` with [`loro`](https://crates.io/crates/loro): both get the same random edits, and every character that survives in one has to survive exactly once in the other.

It is a workspace of its own, so `loro` and its dependencies stay out of the main `Cargo.lock`, the release graph, and the normal build.

```sh
cargo test --manifest-path packages/core/crdt/oracle/Cargo.toml
```
