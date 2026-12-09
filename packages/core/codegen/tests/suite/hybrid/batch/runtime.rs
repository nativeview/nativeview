//! Real bidirectional Rust + C11 + C++20 (`-std=c++20 -Werror -fsanitize=address,undefined` +
//! Qt macros) compile-and-run tests and §9.3 adversarial fuzz matrix for Direct-First Phase 5
//! (`#[batchable]` command-buffer codegen).

use std::path::{Path, PathBuf};
use std::process::Command;

use crate::common::rustc::Rustc;
use nativeview_codegen::{HybridTarget, generate_hybrid_target, parse_hybrid_rust_spec};

const BATCH_SERVICES_SPEC: &str = include_str!("../../../fixtures/batch_services.rs");

fn temp_test_dir(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "nv_hybrid_batch_runtime_{tag}_{}",
        std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("create temp test dir");
    dir
}

fn workspace_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../..")
}

fn find_cpp_compiler() -> Option<String> {
    for cc in ["clang++", "g++", "c++"] {
        if Command::new(cc).arg("--version").output().is_ok_and(|o| o.status.success()) {
            return Some(cc.to_owned());
        }
    }
    None
}

fn find_c_compiler() -> Option<String> {
    for cc in ["clang", "gcc", "cc"] {
        if Command::new(cc).arg("--version").output().is_ok_and(|o| o.status.success()) {
            return Some(cc.to_owned());
        }
    }
    None
}

const RUST_ADVERSARIAL_MAIN_RS: &str = include_str!("../../../fixtures/batch_runtime/adversarial_main.rs");
const RUST_CPP_BRIDGE_STATICLIB_RS: &str = include_str!("../../../fixtures/batch_runtime/cpp_bridge_staticlib.rs");
const CPP20_BATCH_MAIN_CPP: &str = include_str!("../../../fixtures/batch_runtime/cpp20_main.cpp");

#[test]
fn rust_batch_bidirectional_wire_and_adversarial_fuzz() {
    let dir = temp_test_dir("rust");
    let spec = parse_hybrid_rust_spec(BATCH_SERVICES_SPEC).expect("parse batch_services");
    let out = generate_hybrid_target(&spec, HybridTarget::Rust).expect("generate rust");
    out.write_to_dir(&dir).expect("write rust");

    let rustc = Rustc::locate();
    let gen_rs = dir.join(&out.files[0].relative_path);
    let rlib = dir.join("libbatch_services.rlib");
    rustc.build(
        &dir,
        &["--crate-type=lib", "--crate-name=batch_services", "-C", "opt-level=2"],
        &[],
        &gen_rs,
        &rlib,
    );

    let main_rs = dir.join("batch_adv_main.rs");
    std::fs::write(&main_rs, RUST_ADVERSARIAL_MAIN_RS).unwrap();
    let exe = dir.join("batch_adv_bin");
    rustc.build(
        &dir,
        &["--crate-type=bin", "-C", "opt-level=2"],
        &[("batch_services", rlib.as_path())],
        &main_rs,
        &exe,
    );

    let run = Command::new(&exe).output().expect("run rust batch adversarial test");
    assert!(
        run.status.success()
            && String::from_utf8_lossy(&run.stdout).contains("RUST_BATCH_ADVERSARIAL_OK"),
        "rust batch adversarial test failed:\nstdout:\n{}\nstderr:\n{}",
        String::from_utf8_lossy(&run.stdout),
        String::from_utf8_lossy(&run.stderr)
    );
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn cpp20_asan_ubsan_batch_bidirectional_lifecycle_and_fuzz() {
    let Some(cxx) = find_cpp_compiler() else {
        return;
    };
    let Some(cc) = find_c_compiler() else {
        return;
    };
    let dir = temp_test_dir("cpp");
    let spec = parse_hybrid_rust_spec(BATCH_SERVICES_SPEC).expect("parse batch_services");
    let rust_out = generate_hybrid_target(&spec, HybridTarget::Rust).expect("gen rust");
    let cpp_out = generate_hybrid_target(&spec, HybridTarget::Cpp).expect("gen cpp");
    rust_out.write_to_dir(&dir).expect("write rust");
    cpp_out.write_to_dir(&dir).expect("write cpp");

    let root = workspace_root();
    let host_cxx_inc = root.join("packages/core/host-cxx/include");

    // 1. Strict C11 + Qt keyword macro compile check on BatchServicesHybridAbi.generated.h
    let c11_src = dir.join("c11_check.c");
    std::fs::write(
        &c11_src,
        "#include \"BatchServicesHybridAbi.generated.h\"\nint main(void) { return 0; }\n",
    )
    .unwrap();
    let c11_obj = dir.join("c11_check.o");
    let c11_out = Command::new(&cc)
        .args([
            "-std=c11",
            "-Wall",
            "-Wextra",
            "-Werror",
            "-Demit=",
            "-Dslots=",
            "-Dsignals=",
            "-Dforeach=",
            "-c",
        ])
        .arg(format!("-I{}", dir.display()))
        .arg(format!("-I{}", host_cxx_inc.display()))
        .arg(&c11_src)
        .arg("-o")
        .arg(&c11_obj)
        .output()
        .expect("run c11 compile");
    assert!(
        c11_out.status.success(),
        "C11 header compile failed:\n{}",
        String::from_utf8_lossy(&c11_out.stderr)
    );

    // 2. Compile Rust rlib + staticlib exporting BatchKv + rust_drive_cpp_hosts
    let rustc = Rustc::locate();
    let gen_rs = dir.join(&rust_out.files[0].relative_path);
    let rlib = dir.join("libbatch_services.rlib");
    rustc.build(
        &dir,
        &["--crate-type=lib", "--crate-name=batch_services", "-C", "opt-level=2"],
        &[],
        &gen_rs,
        &rlib,
    );
    let bridge_rs = dir.join("bridge_staticlib.rs");
    std::fs::write(&bridge_rs, RUST_CPP_BRIDGE_STATICLIB_RS).unwrap();
    let staticlib = dir.join("libbatch_bridge.a");
    rustc.build(
        &dir,
        &["--crate-type=staticlib", "--crate-name=batch_bridge", "-C", "opt-level=2"],
        &[("batch_services", rlib.as_path())],
        &bridge_rs,
        &staticlib,
    );

    // 3. Compile & link C++20 test harness with ASan + UBSan + Qt macros
    let main_cpp = dir.join("main.cpp");
    std::fs::write(&main_cpp, CPP20_BATCH_MAIN_CPP).unwrap();
    let exe = dir.join("cpp_batch_test");
    let mut cmd = Command::new(&cxx);
    cmd.args([
        "-std=c++20",
        "-Wall",
        "-Wextra",
        "-Werror",
        "-fsanitize=address,undefined",
        "-fno-omit-frame-pointer",
        "-Demit=",
        "-Dslots=",
        "-Dsignals=",
        "-Dforeach=",
    ])
    .arg(format!("-I{}", dir.display()))
    .arg(format!("-I{}", host_cxx_inc.display()))
    .arg(&main_cpp)
    .arg(&staticlib)
    .arg("-o")
    .arg(&exe);
    #[cfg(target_os = "linux")]
    cmd.args(["-lpthread", "-ldl", "-lm"]);
    let cpp_build = cmd.output().expect("compile C++20 batch test");
    assert!(
        cpp_build.status.success(),
        "C++20 batch test compile failed:\n{}",
        String::from_utf8_lossy(&cpp_build.stderr)
    );

    let run = Command::new(&exe).output().expect("run C++20 ASan/UBSan batch test");
    assert!(
        run.status.success(),
        "C++20 ASan/UBSan batch test failed:\nstdout:\n{}\nstderr:\n{}",
        String::from_utf8_lossy(&run.stdout),
        String::from_utf8_lossy(&run.stderr)
    );
    let _ = std::fs::remove_dir_all(&dir);
}
