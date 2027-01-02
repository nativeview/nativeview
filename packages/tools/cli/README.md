<!-- Generated from src/lib.rs by `cargo xtask docs sync`. Do not edit manually. -->

# `nativeview-cli`

[![crates.io](https://img.shields.io/crates/v/nativeview-cli.svg)](https://crates.io/crates/nativeview-cli)
[![docs.rs](https://docs.rs/nativeview-cli/badge.svg)](https://docs.rs/nativeview-cli)
[![MIT licensed](https://img.shields.io/badge/license-MIT-blue.svg)](https://github.com/nativeview/nativeview/blob/main/LICENSE)

Part of **[Native View Engine](https://nativeview.org)** — most applications can depend on the [`nativeview`](https://crates.io/crates/nativeview) umbrella crate.

[Docs](https://nativeview.org/docs) · [API Reference](https://docs.rs/nativeview-cli) · [Repository](https://github.com/nativeview/nativeview/tree/main/packages/tools/cli)

Developer CLI (`nv`) and reusable workspace/manifest tooling for **Native View Engine**.

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="https://nativeview.org/assets/docs/arch-overview-dark.svg">
  <source media="(prefers-color-scheme: light)" srcset="https://nativeview.org/assets/docs/arch-overview-light.svg">
  <img alt="Native View Engine Architecture" src="https://nativeview.org/assets/docs/arch-overview-light.svg">
</picture>

Install the `nv` binary from crates.io to scaffold apps, run sub-second hot reload across
Skia desktop, Web WASM, iOS, and Android, manage SDKs, and generate multi-language FFI bindings:

```bash
cargo install nativeview-cli

nv new app my-app && cd my-app
nv dev --skia          # Desktop Skia GPU hot reload
nv dev --web           # Browser WASM DOM + SSR hot reload
nv doctor              # Verify local Rust, platform SDK, and toolchain setup
```

## Subcommands

Use `nv check --target ios,web --format json` to inspect Rust sources and `--fix` to
apply suggested class spellings. Set `targets` in Cargo's `[package.metadata.nativeview]`
to keep the target list in the project. Run `nv verify` with an app-owned `nv_verify`
example as described in the [test driver guide](https://docs.rs/nativeview-test-driver).

| Command | Purpose |
| :--- | :--- |
| `nv new app <name>` | Scaffold a cross-platform NativeView Rust application |
| `nv init` | Initialize `nativeview.toml` inside an existing Cargo package |
| `nv dev` | Sub-second Tier-1/Tier-2 hot-reload server (`--skia`, `--web`, `--pair`) |
| `nv pair` | Connect a remote device host over QUIC / WebTransport / WebSocket |
| `nv build` / `nv run` | Build and run native app bundles, WASM bundles, and desktop binaries |
| `nv package` | Package installers, archives, store bundles, and `package-artifacts.json` |
| `nv release` | Manage Ed25519 release keys, checksums/signatures, `NVDELTA1` deltas, and update manifests |
| `nv deploy` | Publish releases to GitHub Releases, S3/R2, App Store Connect, Google Play, and Microsoft Store |
| `nv xcframework` | Package `NvRuntime.xcframework` for Apple SwiftPM / Xcode hosts |
| `nv sdk` | Inspect or install prebuilt NativeView C++/host SDK archives |
| `nv codegen` | Generate 6-language Direct-FFI hybrid bindings (`hybrid`, `import-rn`, `export`) |
| `nv docs` | Check, build, or live-preview a `nativeview-docs` documentation site |
| `nv add <component...>` | Copy editable `recipe!`-styled UI component sources into `src/ui` |
| `nv theme import <file.css>` | Import Tailwind v4 / shadcn / Uniwind CSS themes into Rust with WCAG contrast checks |
| `nv shader` | Validate and compile portable WGSL/WESL fragment shaders across 6 targets and `.nvshader` bundles |
| `nv cache` | Inspect, configure, and pull from the remote OCI (`ghcr.io/nativeview/kache-cache`) or S3/R2 `kache` cache |
| `nv test` | Run UI and `nativeview-test-driver` suites across headless, socket, and live hosts |
| `nv lsp` | Run the NativeView stdio Language Server Protocol server |
| `nv doctor` | Diagnose local toolchains and platform host prerequisites |

## Library API

As a library, `nativeview_cli` exposes the declarative `nativeview.toml` [`manifest`](https://docs.rs/nativeview-cli/latest/nativeview_cli/?search=manifest) schema,
Cargo/SDK environment resolution in [`cargo_env`](https://docs.rs/nativeview-cli/latest/nativeview_cli/?search=cargo_env), multi-language [`codegen`](https://docs.rs/nativeview-cli/latest/nativeview_cli/?search=codegen)
orchestration, and [`pair_host`](https://docs.rs/nativeview-cli/latest/nativeview_cli/?search=pair_host) capability routing:

```rust
use nativeview_cli::manifest::AppPresenceConfig;

let presence = AppPresenceConfig::parse("accessory").expect("valid presence");
assert!(presence.requires_macos_ls_ui_element());
```

## License

Licensed under the [MIT License](https://github.com/nativeview/nativeview/blob/main/LICENSE).
