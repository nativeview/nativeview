<!-- Generated from src/lib.rs by `cargo xtask docs sync`. Do not edit manually. -->

# `nativeview-cargo`

[![crates.io](https://img.shields.io/crates/v/nativeview-cargo.svg)](https://crates.io/crates/nativeview-cargo)
[![docs.rs](https://docs.rs/nativeview-cargo/badge.svg)](https://docs.rs/nativeview-cargo)
[![MIT licensed](https://img.shields.io/badge/license-MIT-blue.svg)](https://github.com/nativeview/nativeview/blob/main/LICENSE)

Part of **[Native View Engine](https://nativeview.org)** — most applications can depend on the [`nativeview`](https://crates.io/crates/nativeview) umbrella crate.

[Docs](https://nativeview.org/docs) · [API Reference](https://docs.rs/nativeview-cargo) · [Repository](https://github.com/nativeview/nativeview/tree/main/packages/tools/cargo)

Small Cargo helpers shared by the `nv` CLI, repository tooling, and integration tests.

- [`find_workspace_root`](https://docs.rs/nativeview-cargo/latest/nativeview_cargo/?search=find_workspace_root) walks up from a file or directory to the nearest `Cargo.toml` that
  declares `[workspace]`.
- [`artifact::parse_lib_artifact`](https://docs.rs/nativeview-cargo/latest/nativeview_cargo/?search=artifact%3A%3Aparse_lib_artifact), [`artifact::parse_cdylib_artifact`](https://docs.rs/nativeview-cargo/latest/nativeview_cargo/?search=artifact%3A%3Aparse_cdylib_artifact) and
  [`artifact::parse_bin_artifact`](https://docs.rs/nativeview-cargo/latest/nativeview_cargo/?search=artifact%3A%3Aparse_bin_artifact) read the stdout of a Cargo build run with
  `--message-format=json-render-diagnostics` and return the exact files Cargo reported, so
  callers never guess `target/<profile>/lib<name>.<ext>` paths.
- [`source_path`](https://docs.rs/nativeview-cargo/latest/nativeview_cargo/?search=source_path) names a file as `core::panic::Location` names it.
- [`SourceRoots`](https://docs.rs/nativeview-cargo/latest/nativeview_cargo/?search=SourceRoots) finds the source files a running app reports, and only those.

```rust
use std::path::Path;
use std::process::Command;
use nativeview_cargo::artifact::{ArtifactOwner, parse_cdylib_artifact};

let root = nativeview_cargo::find_workspace_root(Path::new(".")).expect("inside a Cargo workspace");
let out = Command::new("cargo")
    .current_dir(&root)
    .args(["build", "-p", "my-app", "--lib", "--message-format=json-render-diagnostics"])
    .output()?;
let dylib = parse_cdylib_artifact(&out.stdout, ArtifactOwner::Name("my-app"), std::env::consts::DLL_SUFFIX)?;
println!("{}", dylib.display());
```

## License

Licensed under the [MIT License](https://github.com/nativeview/nativeview/blob/main/LICENSE).
