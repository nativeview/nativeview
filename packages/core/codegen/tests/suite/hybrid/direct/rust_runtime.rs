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
    let out = generate_hybrid_target(&spec, HybridTarget::Rust).expect("Rust bindings generate");
    assert_eq!(out.files.len(), 1);
    let src = &out.files[0].content;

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

    // Prove the generated file compiles cleanly against a wire-free (`--no-default-features`)
    // `nativeview-abi` rlib (zero `wire`, zero `serde`).
    let dir = temp_test_dir("wire_free");
    out.write_to_dir(&dir).expect("write generated rust");
    let generated = dir.join(&out.files[0].relative_path);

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

    let mut cmd = Command::new("rustc");
    cmd.args([
        "--edition=2024",
        "-D",
        "warnings",
        "--crate-type=lib",
        "--crate-name=direct_services_wire_free",
    ]);
    for d in &dep_dirs {
        cmd.arg("-L").arg(format!("dependency={}", d.display()));
    }
    cmd.arg("--extern")
        .arg(format!("nativeview_abi={}", nv_abi_rlib.display()))
        .arg(&generated)
        .arg("-o")
        .arg(dir.join("libdirect_services_wire_free.rlib"));
    let output = cmd.output().expect("run rustc wire-free");
    assert!(
        output.status.success(),
        "wire-free rustc failed:\nstdout:\n{}\nstderr:\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );

    // Also prove a spec with `#[nv_hybrid_struct(default = false)]`, an enclosing struct,
    // `Option<NoDefault>`/`Vec<NoDefault>`, and `#[event]` payloads compiles standalone with
    // zero manual `Default` impls.
    let no_def_spec = parse_hybrid_rust_spec(
        r#"
        #[nativeview_hybrid_spec]
        pub mod ffi {
            #[nv_hybrid_struct(default = false)]
            pub struct CustomLocale { pub tag: String }
            #[nv_hybrid_struct]
            pub struct WrappedLocale { pub inner: CustomLocale, pub seq: u32 }
            #[nv_hybrid_struct]
            pub struct OptionalLocale { pub maybe: Option<CustomLocale>, pub list: Vec<CustomLocale> }
            #[nv_hybrid_module(name = "NoDefCheck", binding = "direct", impl = "host", interface_id = 0x0088)]
            pub trait NoDefCheckSpec {
                fn current(&self) -> Result<WrappedLocale, NvModStatus>;
                fn optional(&self) -> Result<OptionalLocale, NvModStatus>;
                #[event(retained)]
                fn changed(locale: CustomLocale);
                #[event]
                fn wrapped_changed(w: WrappedLocale);
            }
        }
        "#,
    )
    .expect("no_def_spec parses");
    let no_def_out =
        generate_hybrid_target(&no_def_spec, HybridTarget::Rust).expect("no_def_spec generates");
    let no_def_rs = dir.join("no_def_check.rs");
    std::fs::write(&no_def_rs, &no_def_out.files[0].content).expect("write no_def_check.rs");
    let mut no_def_cmd = Command::new("rustc");
    no_def_cmd.args([
        "--edition=2024",
        "-D",
        "warnings",
        "--crate-type=lib",
        "--crate-name=no_def_check",
    ]);
    for d in &dep_dirs {
        no_def_cmd.arg("-L").arg(format!("dependency={}", d.display()));
    }
    no_def_cmd
        .arg("--extern")
        .arg(format!("nativeview_abi={}", nv_abi_rlib.display()))
        .arg(&no_def_rs)
        .arg("-o")
        .arg(dir.join("libno_def_check.rlib"));
    let no_def_output = no_def_cmd.output().expect("run rustc no_def_check");
    assert!(
        no_def_output.status.success(),
        "standalone default=false spec failed rustc:\nstdout:\n{}\nstderr:\n{}",
        String::from_utf8_lossy(&no_def_output.stdout),
        String::from_utf8_lossy(&no_def_output.stderr)
    );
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
    let spec = parse_hybrid_rust_spec(DIRECT_SERVICES_SPEC).expect("spec parses");
    let out = generate_hybrid_target(&spec, HybridTarget::Rust).expect("Rust bindings generate");
    let dir = temp_test_dir("e2e");
    out.write_to_dir(&dir).expect("write generated rust");

    let rustc = common::rustc::Rustc::locate();
    let generated = dir.join(&out.files[0].relative_path);
    let rlib = rustc.build_lib(&dir, "direct_services", &generated);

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
    for target in [
        HybridTarget::Rust,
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
    let rust_out = generate_hybrid_target(&spec, HybridTarget::Rust).expect("generate Rust");
    rust_out.write_to_dir(&dir).expect("write Rust");
    let rustc = common::rustc::Rustc::locate();
    let gen_rs = dir.join(&rust_out.files[0].relative_path);
    let _rlib = rustc.build_lib(&dir, "mode_collision", &gen_rs);
    let _ = std::fs::remove_dir_all(&dir);
}
