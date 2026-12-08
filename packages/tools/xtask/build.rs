//! Build script for `nativeview-xtask`.
//!
//! Capability-module codegen discovery lives in `packages/tools/abi-codegen/build.rs`.

fn main() {
    // Windows MSVC defaults PE stack reserve to 1 MiB, which overflows in unoptimized debug
    // `clap::Parser::parse()` on the large `Commands` enum before subcommand dispatch.
    if std::env::var("CARGO_CFG_TARGET_ENV").as_deref() == Ok("msvc") {
        println!("cargo:rustc-link-arg-bin=nativeview-xtask=/STACK:8388608");
    }
}
