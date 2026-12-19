//! Kotlin / JNI hybrid target compilation checks over realistic and Kotlin-keyword-escaping specs:
//! - compiles generated Kotlin with `kotlinc -Werror` against `io.github.nativeview.host` (`javac --release 11 -Werror`)
//! - verifies `NvBinValue` round-trips, sparse `u32` enums, Kotlin hard-keyword escaping (`object`,
//!   `val`, `is`, `when`), boundary integer prop defaults (`i64::MIN`, `i32::MIN`, `u32::MAX`),
//!   and C++20 JNI glue compilation (`clang++ -std=c++20 -Werror`).

use crate::common;

use std::path::{Path, PathBuf};
use std::process::Command;

use nativeview_codegen::{
    GeneratedFile, HybridFileSpec, HybridTarget, generate_hybrid_target, parse_hybrid_rust_spec,
};

const REALISTIC_HYBRID_SPEC: &str = include_str!("../../../fixtures/realistic_hybrid.rs");
const FAKE_JNI_H: &str = include_str!("../../../fixtures/fake_jni.h");

const KOTLIN_EDGE_SPEC: &str = r#"
#[nativeview_hybrid_spec]
pub mod ffi {
    use nativeview_abi::NvValue;

    #[nv_hybrid_enum]
    #[repr(u32)]
    pub enum OverlayKind {
        Caption = 0,
        Chapter = 3,
        Ad = 7,
        Max = 4294967295,
    }

    #[nv_hybrid_struct]
    pub struct Keywords {
        pub object: u32,
        pub val: Option<String>,
        pub is: Vec<bool>,
        pub when: u32,
        pub kind: OverlayKind,
        pub extra: NvValue,
    }

    #[nv_hybrid_module(name = "Edge", binding = "direct", impl = "rust")]
    pub trait EdgeSpec {
        fn shift(&self, handle: u32, object: Option<i32>) -> u32;
        fn keywords(&self, when: Keywords) -> Keywords;
    }

    #[nv_hybrid_view(name = "EdgeView")]
    pub trait EdgeViewSpec {
        #[prop(default = -9223372036854775808)]
        fn min_long(&self) -> i64;
        #[prop(default = -2147483648)]
        fn min_int(&self) -> i32;
        #[prop(default = 7)]
        fn size(&self) -> usize;
        #[prop(default = 4294967295)]
        fn max_u32(&self) -> u32;
        #[prop(default = OverlayKind::Chapter)]
        fn kind(&self) -> OverlayKind;
    }
}
pub use ffi::*;
"#;

fn workspace_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../..")
}

fn temp_test_dir(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("nv_kotlin_hybrid_{tag}_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("create temp test dir");
    dir
}

fn generate(spec: &HybridFileSpec, target: HybridTarget, dir: &Path) -> Vec<GeneratedFile> {
    let out = generate_hybrid_target(spec, target).expect("hybrid codegen");
    out.write_to_dir(dir).expect("write generated files");
    out.files
}

fn run(cmd: &mut Command, what: &str) -> String {
    let out = cmd.output().expect("start the command");
    assert!(
        out.status.success(),
        "{what} failed:\nstdout:\n{}\nstderr:\n{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8_lossy(&out.stdout).into_owned()
}

fn walk(dir: &Path, ext: &str) -> Vec<PathBuf> {
    let mut out = Vec::new();
    for entry in std::fs::read_dir(dir).expect("read dir").flatten() {
        let path = entry.path();
        if path.is_dir() {
            out.extend(walk(&path, ext));
        } else if path.extension().and_then(|e| e.to_str()) == Some(ext) {
            out.push(path);
        }
    }
    out.sort();
    out
}

#[test]
fn generated_kotlin_and_jni_compile_cleanly_for_realistic_and_keyword_edge_specs() {
    let specs = [
        parse_hybrid_rust_spec(REALISTIC_HYBRID_SPEC).expect("realistic spec parses"),
        parse_hybrid_rust_spec(KOTLIN_EDGE_SPEC).expect("edge spec parses"),
    ];
    let dir = temp_test_dir("compile");
    let kt_dir = dir.join("kotlin");
    for spec in &specs {
        for file in generate(spec, HybridTarget::Kotlin, &kt_dir) {
            if file.relative_path.ends_with(".kt") {
                assert!(!file.content.contains("class NvBin"), "{} copies a codec", file.relative_path);
                assert!(file.content.contains("import io.github.nativeview.host.BinWriter"));
            }
        }
    }

    if common::require_tool("clang++") {
        common::write_generated_c_abi_headers(&kt_dir);
        std::fs::write(kt_dir.join("jni.h"), FAKE_JNI_H).expect("write fake jni.h");
        for spec in &specs {
            generate(spec, HybridTarget::Cpp, &kt_dir);
        }
        for cpp in walk(&kt_dir, "cpp") {
            run(
                Command::new("clang++")
                    .args(["-std=c++20", "-Wall", "-Wextra", "-Werror", "-fsyntax-only"])
                    .arg(format!("-I{}", kt_dir.display()))
                    .arg(&cpp),
                &format!("clang++ {}", cpp.display()),
            );
        }
    }

    if common::require_tool("kotlinc")
        && common::require_tool("javac")
        && common::require_tool("java")
    {
        let host_classes = dir.join("host-java");
        let host_sources = walk(&workspace_root().join("packages/core/host-java/src/main/java"), "java");
        run(
            Command::new("javac")
                .args(["--release", "11", "-Xlint:all", "-Werror", "-d"])
                .arg(&host_classes)
                .args(&host_sources),
            "javac host-java",
        );

        let driver = kt_dir.join("Main.kt");
        std::fs::write(
            &driver,
            r#"
package io.github.nativeview.hybrid
import io.github.nativeview.host.BinReader
import io.github.nativeview.host.BinWriter
import io.github.nativeview.host.HybridRuntime.DynamicValue

fun main() {
    val kw = Keywords(
        `object` = 42,
        `val` = "ok",
        `is` = listOf(true, false),
        `when` = -1,
        kind = OverlayKind.Max,
        extra = DynamicValue.NULL,
    )
    val w = BinWriter()
    kw.encodeBin(w)
    val r = BinReader(w.toByteArray())
    val back = Keywords.decodeBin(r)
    r.expectEnd()
    check(back == kw) { "Keywords roundtrip mismatch: $back" }

    val view = EdgeViewProps()
    check(view.minLong == Long.MIN_VALUE)
    check(view.minInt == Int.MIN_VALUE)
    check(view.size == 7L)
    check(view.maxU32 == -1)
    check(view.kind == OverlayKind.Chapter)
    println("KOTLIN_DIRECT_EDGE_OK")
}
"#,
        )
        .expect("write Kotlin driver");

        let jar = dir.join("kotlin-hybrid.jar");
        let kt_sources = walk(&kt_dir, "kt");
        run(
            Command::new("kotlinc")
                .args(["-Werror", "-jvm-target", "11", "-cp"])
                .arg(&host_classes)
                .args(&kt_sources)
                .args(["-include-runtime", "-d"])
                .arg(&jar),
            "kotlinc realistic + edge specs",
        );
        let cp = format!(
            "{}{}{}",
            jar.display(),
            if cfg!(windows) { ";" } else { ":" },
            host_classes.display()
        );
        let stdout = run(
            Command::new("java").args(["-cp", &cp, "io.github.nativeview.hybrid.MainKt"]),
            "java kotlin edge driver",
        );
        assert!(stdout.contains("KOTLIN_DIRECT_EDGE_OK"), "unexpected output:\n{stdout}");
    }

    let _ = std::fs::remove_dir_all(&dir);
}
