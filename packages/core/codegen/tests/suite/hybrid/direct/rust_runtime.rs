//! Real-`rustc` compile-and-run tests of Direct-First Hybrid FFI Rust bindings (`binding = "direct"`):
//! - Wire-free (`nativeview-abi --no-default-features`, zero `wire`/`serde`) compilation proof
//! - `impl = "rust"` stateless (`DirectMath`) & stateful (`DirectCounter`) C exports + `catch_unwind`
//! - `impl = "host"` (`SystemTheme`, `Clipboard`, `FileDialog`): `Direct*Client`, `box_*_host_ops`,
//!   `#[optional]` null slots, `#[event]` & `#[event(retained)]`
//! - Delta 1 canonical null `SurfaceToken` enforcement
//! - Delta 2.1 complete strict `(status, sink_outcome)` matrix & Delta 2.2 async duplicate/corrupt checks
//! - Delta 4 zero-waste `wire::Wire*Client` + `dispatch_*_wire` + duplicate-reply rejection.

use crate::common;

use std::path::{Path, PathBuf};
use std::process::Command;

use nativeview_codegen::{HybridTarget, generate_hybrid_target, parse_hybrid_rust_spec};
use nativeview_hybrid_spec::generate_hybrid_rust_body;

const DIRECT_SERVICES_SPEC: &str = include_str!("../../../fixtures/direct_services.rs");

fn temp_test_dir(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "nv_direct_rust_runtime_{tag}_{}",
        std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("create temp test dir");
    dir
}

#[test]
fn direct_services_rust_is_wire_free_and_hygienic() {
    let spec = parse_hybrid_rust_spec(DIRECT_SERVICES_SPEC).expect("spec parses");
    let src = generate_hybrid_rust_body(&spec).expect("Rust bindings expand");

    assert!(
        !src.contains("nativeview_abi::hybrid"),
        "direct-only generated Rust must never reference `nativeview_abi::hybrid`"
    );
    assert!(
        !src.lines().any(|l| l.starts_with("use ")),
        "generated Rust must have zero top-level `use` statements"
    );
    assert!(
        !src.contains("unwrap()") && !src.contains(".expect(") && !src.contains("panic!"),
        "generated Rust must not panic"
    );
    assert!(src.contains("pub const NV_MOD_DIRECT_MATH_SERVICE_ID"));
    assert!(src.contains("macro_rules! export_direct_math_direct"));
    assert!(src.contains("pub struct NvModSystemThemeHostOps"));
    assert!(src.contains("pub fn box_clipboard_host_ops"));
    assert!(src.contains("pub mod wire {"));

    // Prove the proc-macro expansion compiles cleanly against a wire-free (`--no-default-features`)
    // `nativeview-abi` rlib (zero `wire`, zero `serde`).
    let dir = temp_test_dir("wire_free");

    let workspace_root = Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .and_then(Path::parent)
        .and_then(Path::parent)
        .expect("workspace root");
    let wire_free_target = dir.join("wire_free_target");
    let status = Command::new("cargo")
        .current_dir(workspace_root)
        .env("CARGO_TARGET_DIR", &wire_free_target)
        .args(["build", "--locked", "-p", "nativeview-abi", "--no-default-features"])
        .status()
        .expect("cargo build wire-free nativeview-abi");
    assert!(status.success(), "cargo build nativeview-abi --no-default-features failed");

    let mut nv_abi_rlib = None;
    let mut dep_dirs = Vec::new();
    collect_rlibs(&wire_free_target.join("debug"), &mut nv_abi_rlib, &mut dep_dirs);
    let nv_abi_rlib = nv_abi_rlib.expect("found wire-free libnativeview_abi.rlib");

    let wire_free_rustc = common::rustc::Rustc::locate().with_nv_abi(nv_abi_rlib, dep_dirs);
    let _wire_free_rlib = wire_free_rustc.build_hybrid_spec_lib(
        &dir,
        "direct_services_wire_free",
        DIRECT_SERVICES_SPEC,
    );

    // Also prove a spec with `#[nv_hybrid_struct(default = false)]`, an enclosing struct,
    // `Option<NoDefault>`/`Vec<NoDefault>`, and `#[event]` payloads compiles standalone with
    // zero manual `Default` impls.
    let no_def_src = r#"
        #[nativeview_hybrid_spec]
        pub mod ffi {
            #[nv_hybrid_struct(default = false)]
            pub struct CustomLocale { pub tag: String }
            #[nv_hybrid_struct]
            pub struct WrappedLocale { pub inner: CustomLocale, pub seq: u32 }
            #[nv_hybrid_struct]
            pub struct OptionalLocale { pub maybe: Option<CustomLocale>, pub list: Vec<CustomLocale> }
            #[nv_hybrid_module(name = "NoDefCheck", binding = "direct", impl = "host")]
            pub trait NoDefCheckSpec {
                fn current(&self) -> Result<WrappedLocale, NvModStatus>;
                fn optional(&self) -> Result<OptionalLocale, NvModStatus>;
                #[event(retained)]
                fn changed(locale: CustomLocale);
                #[event]
                fn wrapped_changed(w: WrappedLocale);
            }
        }
    "#;
    let _no_def_rlib = wire_free_rustc.build_hybrid_spec_lib(&dir, "no_def_check", no_def_src);
    let _ = std::fs::remove_dir_all(&dir);
}

fn collect_rlibs(dir: &Path, found_abi: &mut Option<PathBuf>, dep_dirs: &mut Vec<PathBuf>) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    let mut has_lib = false;
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            if path
                .file_name()
                .and_then(|n| n.to_str())
                .is_some_and(|n| n.starts_with('.'))
            {
                continue;
            }
            collect_rlibs(&path, found_abi, dep_dirs);
        } else if let Some(name) = path.file_name().and_then(|n| n.to_str()) {
            if name.ends_with(".rlib") || name.ends_with(".dylib") || name.ends_with(".so") || name.ends_with(".dll") {
                has_lib = true;
            }
            if name.starts_with("libnativeview_abi") && name.ends_with(".rlib") {
                *found_abi = Some(path);
            }
        }
    }
    if has_lib {
        dep_dirs.push(dir.to_path_buf());
    }
}

#[test]
fn direct_services_e2e_rust_host_wire_and_protocol_matrix() {
    let dir = temp_test_dir("e2e");
    let rustc = common::rustc::Rustc::locate();
    let rlib = rustc.build_hybrid_spec_lib(&dir, "direct_services", DIRECT_SERVICES_SPEC);

    let main_src = include_str!("../../../fixtures/direct_rust/e2e_main.rs");

    let main_rs = dir.join("main.rs");
    std::fs::write(&main_rs, main_src).expect("write main.rs");
    let bin = dir.join(format!("direct_e2e{}", std::env::consts::EXE_SUFFIX));
    rustc.build(&dir, &[], &[("direct_services", &rlib)], &main_rs, &bin);

    let run = Command::new(&bin).output().expect("run direct e2e binary");
    assert!(
        run.status.success(),
        "direct e2e binary failed:\nstdout:\n{}\nstderr:\n{}",
        String::from_utf8_lossy(&run.stdout),
        String::from_utf8_lossy(&run.stderr)
    );
    assert!(String::from_utf8_lossy(&run.stdout).contains("direct rust e2e ok"));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn direct_codegen_preserves_substring_overlapping_type_names_across_all_targets() {
    let spec_src = r#"
#[nativeview_hybrid_spec(namespace = "mode_collision")]
pub mod ffi {
    #[nv_hybrid_enum]
    #[repr(u8)]
    pub enum Mode {
        Auto = 1,
        Manual = 2,
    }

    #[nv_hybrid_enum]
    #[repr(u8)]
    pub enum ColorMode {
        Light = 1,
        Dark = 2,
    }

    #[nv_hybrid_struct]
    #[repr(C)]
    pub struct ModePair {
        pub mode: Mode,
        pub color_mode: ColorMode,
    }

    #[nv_hybrid_module(name = "ModeRust", binding = "direct", impl = "rust", stateless = true)]
    pub trait ModeRustSpec {
        fn flip(pair: ModePair, extra: Option<ColorMode>) -> Result<ModePair, NvModStatus>;
        async fn resolve_mode(mode: Mode, color: ColorMode) -> Result<ColorMode, NvModStatus>;
    }

    #[nv_hybrid_module(name = "ModeHost", binding = "direct", impl = "host")]
    pub trait ModeHostSpec {
        fn query(&self, mode: Mode) -> Result<ColorMode, NvModStatus>;
        async fn watch(&self, pair: ModePair) -> Result<Option<ModePair>, NvModStatus>;
        #[event]
        fn on_mode(&self, pair: ModePair);
    }
}
"#;
    let spec = parse_hybrid_rust_spec(spec_src).expect("parse overlapping mode spec");
    let rust_body = generate_hybrid_rust_body(&spec).expect("expand Rust");
    assert!(
        !rust_body.contains("Color$crate::Mode") && !rust_body.contains("Colorsuper::Mode"),
        "corrupted substring qualification in Rust macro expansion"
    );
    for target in [
        HybridTarget::Cpp,
        HybridTarget::Swift,
        HybridTarget::Kotlin,
        HybridTarget::TypeScript,
        HybridTarget::Dart,
    ] {
        let out = generate_hybrid_target(&spec, target).expect("generate target");
        for file in &out.files {
            assert!(
                !file.content.contains("Color$crate::Mode")
                    && !file.content.contains("Colorsuper::Mode"),
                "corrupted substring qualification in {} ({target:?})",
                file.relative_path
            );
        }
    }

    let dir = temp_test_dir("mode_collision");
    let rustc = common::rustc::Rustc::locate();
    let _rlib = rustc.build_hybrid_spec_lib(&dir, "mode_collision", spec_src);
    let _ = std::fs::remove_dir_all(&dir);
}
