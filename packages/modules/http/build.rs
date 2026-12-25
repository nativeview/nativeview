//! Generates the bindings of `src/spec.rs`, configures dynamic linking against the shared
//! `libnv_runtime` when building `nativeview-http` as a loadable per-module `cdylib`
//! (`cargo xtask module build http`), and compiles the WinHTTP transport for the `native` feature.

fn main() {
    if !std::path::Path::new("Cargo.toml.orig").exists() {
        nativeview_codegen::build::emit_spec_bindings();
    }
    nativeview_module_build::configure_rust_module_cdylib("nativeview_http");
    println!("cargo:rerun-if-env-changed=CARGO_FEATURE_NATIVE");
    #[cfg(feature = "native")]
    if std::env::var_os("CARGO_FEATURE_NATIVE").is_some()
        && std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows")
    {
        winhttp::compile();
    }
}

#[cfg(feature = "native")]
mod winhttp {
    use std::path::Path;

    use nativeview_module_build::{core_include_dir, require_headers};

    /// Same sources, flags, and libraries as `nv_http_win` in `CMakeLists.txt`.
    pub fn compile() {
        println!("cargo:rerun-if-changed=windows");
        let core = core_include_dir();
        let generated = Path::new("cxx/include/nv/http/nv_transport_abi.generated.h");
        println!("cargo:rerun-if-changed={}", generated.display());
        let required = [
            core.join("nv/generated/nv_abi.generated.h"),
            generated.into(),
        ];
        require_headers(&required).expect("run `cargo xtask codegen abi` first");

        let mut build = cc::Build::new();
        build
            .cpp(true)
            .std("c++20")
            .files(
                ["certificates", "exchange", "keys", "session", "transport"]
                    .map(|name| format!("windows/{name}.cpp")),
            )
            .include("windows/include")
            .include("cxx/include")
            .include(core)
            .define("UNICODE", None)
            .define("WIN32_LEAN_AND_MEAN", None)
            .define("NOMINMAX", None)
            .define("_WIN32_WINNT", "0x0A00")
            .warnings_into_errors(true);
        if std::env::var("CARGO_CFG_TARGET_ENV").as_deref() == Ok("msvc") {
            build.flags(["/W4", "/utf-8", "/EHsc", "/permissive-"]);
        } else {
            build.flags(["-Wall", "-Wextra"]);
        }
        build.compile("nv_http_win");
        for lib in ["winhttp", "crypt32", "ncrypt", "bcrypt", "ws2_32"] {
            println!("cargo:rustc-link-lib={lib}");
        }
    }
}
