//! Generated C ABI per data model: a real C11 / C++20 compile of every generated header, record
//! layouts against `rustc` on ILP32 / i386 / 64-bit targets, and the single `CNvAbi` module.

use crate::common;

use std::process::Command;

use crate::common::table_desc::table;

use nativeview_abi::table::TableDesc;
use nativeview_codegen::generate_table_files;

/// Compiles every generated C header (ABI, tables, XXH64 vectors) strictly as C11 and C++20 for
/// every data model: the layout asserts are checked by the compiler, not just rendered. A missing
/// `clang` skips, unless `CI` or `NV_REQUIRE_CLANG` is set.
#[test]
fn generated_c_headers_compile_on_every_data_model() {
    if !common::tool_available("clang") || !common::tool_available("clang++") {
        assert!(
            std::env::var_os("CI").is_none() && std::env::var_os("NV_REQUIRE_CLANG").is_none(),
            "clang is required (CI / NV_REQUIRE_CLANG)"
        );
        eprintln!("SKIP: clang not found");
        return;
    }
    let dir = std::env::temp_dir().join(format!("nv_abi_codegen_matrix_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    common::write_generated_c_abi_headers(&dir);
    let src = dir.join("check.c");
    std::fs::write(
        &src,
        "#include <nv/generated/nv_abi.generated.h>\n#include <nv/generated/nv_tables.generated.h>\n\
         #include \"hash_vectors.generated.h\"\n\
         int f(void) { NvModule m = nv_resolve_module(0); return (int)sizeof m + (int)NV_TABLE_COUNT\n\
         + (int)NV_HASH_VECTOR_COUNT + NV_TABLE_TEXT_TEXT.word; }\n",
    )
    .expect("write C check");
    // Degenerate table sets render valid C too: no tables at all, and a table without fields.
    static EMPTY: TableDesc = table("nv.empty", &[0, 0, 0], &[]);
    for (name, tables) in [("zero_tables", &[][..]), ("zero_fields", &[&EMPTY][..])] {
        let files = generate_table_files(tables).expect("degenerate table set");
        let header = files
            .iter()
            .find(|f| f.relative_path.ends_with(".h"))
            .expect("tables header");
        let sub = dir.join(name).join("nv/generated");
        std::fs::create_dir_all(&sub).expect("degenerate dir");
        // The header includes the runtime relative to itself (`../host/table_word.h`), which
        // in turn includes `../generated/nv_abi.generated.h`.
        common::copy_tree(
            &common::workspace_root().join("packages/core/host-cxx/include/nv/host"),
            &dir.join(name).join("nv/host"),
        );
        std::fs::copy(
            dir.join("nv/generated/nv_abi.generated.h"),
            sub.join("nv_abi.generated.h"),
        )
        .expect("copy nv_abi.generated.h");
        std::fs::write(sub.join("nv_tables.generated.h"), &header.content)
            .expect("degenerate header");
        std::fs::write(
            dir.join(name).join("check.c"),
            "#include <nv/generated/nv_tables.generated.h>\nint f(void) { return (int)NV_TABLE_COUNT; }\n",
        )
        .expect("degenerate check");
    }
    let targets = [
        None,
        Some("i386-unknown-none"),
        Some("i686-linux-android"),
        Some("i686-pc-windows-msvc"),
        Some("x86_64-pc-windows-msvc"),
        Some("armv7-none-eabi"),
        Some("arm64_32-apple-watchos"),
        Some("wasm32-unknown-unknown"),
        Some("aarch64-none-elf"),
    ];
    // The export macro's three spellings: consumer (default), the library itself, and a DLL import.
    let variants: [(&std::path::Path, &[&str]); 5] = [
        (&dir, &[]),
        (&dir, &["-DNV_BUILDING_LIBRARY"]),
        (&dir, &["-DNV_IMPORTING_LIBRARY"]),
        (&dir.join("zero_tables"), &[]),
        (&dir.join("zero_fields"), &[]),
    ];
    for (target, (include, defines)) in targets
        .iter()
        .flat_map(|t| variants.iter().map(move |v| (*t, *v)))
    {
        let src = include.join("check.c");
        for (driver, std) in [("clang", "-std=c11"), ("clang++", "-std=c++20")] {
            let mut cmd = Command::new(driver);
            cmd.args(defines);
            if let Some(t) = target {
                // A macOS `SDKROOT` would otherwise be applied to the cross target.
                cmd.env_remove("SDKROOT");
                cmd.arg(format!("--target={t}"))
                    .args(["-ffreestanding", "-Wno-incompatible-sysroot"]);
            }
            if driver == "clang++" {
                cmd.args(["-x", "c++"]);
                if target.is_some() {
                    // Freestanding: clang's own C headers, not the host SDK's libc++ wrappers.
                    cmd.arg("-nostdinc++");
                }
            }
            let out = cmd
                .args([
                    std,
                    "-fsyntax-only",
                    "-Wall",
                    "-Wextra",
                    "-Werror",
                    "-pedantic",
                    "-I",
                ])
                .arg(include)
                .arg(&src)
                .output()
                .expect("run clang");
            assert!(
                out.status.success(),
                "{driver} {std} {target:?} {defines:?} {} rejected the generated headers:\n{}",
                include.display(),
                String::from_utf8_lossy(&out.stderr)
            );
        }
    }
    let _ = std::fs::remove_dir_all(&dir);
}

/// The C layouts codegen computes for every data model are exactly what `rustc` lays out on a
/// real target of that model: i686 Android (i386 System V), armv7 Android and wasm32 (ILP32), and
/// the 64-bit host. Each target compiles `const` asserts of every record's size, alignment, and
/// field offsets against `nativeview-abi`. A missing Rust target skips that target, unless `CI` or
/// `NV_REQUIRE_CROSS` is set.
#[test]
fn record_layouts_match_rustc_on_every_data_model() {
    use nativeview_codegen::abi::layout::Model;
    let model = nativeview_codegen::abi::abi_model().expect("ABI model");
    let runtime = nativeview_codegen::abi::runtime_abi_model(&model).expect("runtime ABI model");
    let required =
        std::env::var_os("CI").is_some() || std::env::var_os("NV_REQUIRE_CROSS").is_some();
    let rustc = Command::new("rustc")
        .arg("-vV")
        .output()
        .expect("run rustc -vV");
    let rustc = String::from_utf8_lossy(&rustc.stdout).into_owned();
    let host = rustc
        .lines()
        .find_map(|l| l.strip_prefix("host: "))
        .expect("rustc host triple")
        .to_owned();
    let targets = [
        ("i686-linux-android", Model::I386),
        ("armv7-linux-androideabi", Model::P32),
        ("wasm32-unknown-unknown", Model::P32),
        (host.as_str(), Model::host()),
    ];
    let installed = Command::new("rustup")
        .args(["target", "list", "--installed"])
        .output();
    let installed = installed
        .map(|o| String::from_utf8_lossy(&o.stdout).into_owned())
        .unwrap_or_default();
    let installed = format!("{installed}\n{host}");
    // A per-run crate (parallel runs never share sources) with a shared, incremental target dir.
    let base = common::workspace_root().join("target/nv-abi-layout-check");
    let dir = base.join(format!("run-{}", std::process::id()));
    // Removed however the test ends (a failed assert included), so runs never leave crates behind.
    struct RemoveOnDrop(std::path::PathBuf);
    impl Drop for RemoveOnDrop {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }
    let _cleanup = RemoveOnDrop(dir.clone());
    std::fs::create_dir_all(dir.join("src")).expect("check crate dir");
    // The workspace lockfile pins `nativeview-abi`'s dependencies to the versions the workspace uses.
    // (`--locked` cannot apply: Cargo prunes the workspace's other packages from this root's lock.)
    std::fs::copy(common::workspace_root().join("Cargo.lock"), dir.join("Cargo.lock")).expect("copy Cargo.lock");
    let abi = common::workspace_root().join("packages/core/abi");
    std::fs::write(
        dir.join("Cargo.toml"),
        format!(
            "[package]\nname = \"nv-abi-layout-check\"\nversion = \"0.0.0\"\nedition = \"2024\"\npublish = false\n\n\
             [dependencies]\nnativeview-abi = {{ path = {:?} }}\n\n[workspace]\n",
            abi.display().to_string()
        ),
    )
    .expect("write Cargo.toml");
    let mut checked = 0;
    for (target, data_model) in targets {
        if !installed.lines().any(|l| l.trim() == target) {
            assert!(
                !required,
                "Rust target {target} is not installed (CI / NV_REQUIRE_CROSS)"
            );
            eprintln!("SKIP: Rust target {target} not installed");
            continue;
        }
        let mut asserts = String::from(
            "#![no_std]\n#![allow(unused_imports)]\nuse nativeview_abi::*;\nuse nativeview_abi::runtime::*;\nuse nativeview_abi::table::NvTableView;\n\
             use nativeview_abi::{KeyboardInsets as NvKeyboardInsets, SafeAreaInsets as NvSafeAreaInsets};\n",
        );
        for r in model.records.iter().chain(&runtime.records) {
            let rust_align = r.align.at(data_model).max(r.slab_align.unwrap_or(1));
            asserts += &format!(
                "const _: () = assert!(core::mem::size_of::<{0}>() == {1} && core::mem::align_of::<{0}>() == {2}, \"{0} size/align\");\n",
                r.name,
                r.size.at(data_model),
                rust_align
            );
            for f in &r.fields {
                asserts += &format!(
                    "const _: () = assert!(core::mem::offset_of!({0}, {1}) == {2}, \"{0}.{1}\");\n",
                    r.name,
                    f.name(),
                    f.offset.at(data_model)
                );
            }
        }
        std::fs::write(dir.join("src/lib.rs"), asserts).expect("write asserts");
        let out = Command::new(env!("CARGO"))
            .args([
                "check",
                "--offline",
                "--quiet",
                "--target",
                target,
                "--manifest-path",
            ])
            .arg(dir.join("Cargo.toml"))
            .env("CARGO_TARGET_DIR", base.join("target"))
            .output()
            .expect("run cargo check");
        assert!(
            out.status.success(),
            "C layouts for {target} ({data_model:?}) differ from rustc:\n{}",
            String::from_utf8_lossy(&out.stderr)
        );
        checked += 1;
    }
    assert!(checked > 0 || !required, "no data model was checked");
}

/// `CNvAbi` is defined once (host-cxx's module map; host-swift's only refers to it), so Swift
/// imports it with both header directories on the search path, as an app linking the SwiftPM
/// package and an `nv xcframework --xcframework` framework does.
#[test]
fn cnveabi_module_is_defined_once() {
    if !common::tool_available("swiftc") {
        assert!(
            std::env::var_os("NV_REQUIRE_SWIFT").is_none(),
            "swiftc is required (NV_REQUIRE_SWIFT)"
        );
        eprintln!("SKIP: swiftc not found");
        return;
    }
    let cxx = common::workspace_root().join("packages/core/host-cxx/include");
    let swift = common::workspace_root().join("packages/core/host-swift/Sources/CNvAbi/include");
    assert!(
        cxx.join("nv/generated/nv_abi.generated.h").exists(),
        "run `cargo run --locked -p nativeview-cli -- codegen abi` first"
    );
    for (dir, expected) in [(&cxx, 1), (&swift, 0)] {
        let map = dir.join("module.modulemap");
        let text = std::fs::read_to_string(&map).expect("module map");
        let definitions = text
            .lines()
            .filter(|l| l.trim_start().starts_with("module CNvAbi"))
            .count();
        assert_eq!(
            definitions,
            expected,
            "{} defines `CNvAbi` {definitions} times",
            map.display()
        );
    }
    let scratch = std::env::temp_dir().join(format!("nv_cnveabi_once_{}", std::process::id()));
    std::fs::create_dir_all(&scratch).expect("scratch dir");
    let src = scratch.join("m.swift");
    std::fs::write(
        &src,
        "import CNvAbi\nlet version: UInt32 = NV_ABI_VERSION\n",
    )
    .expect("swift source");
    // The real maps, in both search orders: whichever Clang finds first, `CNvAbi` is one module.
    for (first, second) in [(&cxx, &swift), (&swift, &cxx)] {
        let out = Command::new("swiftc")
            .args(["-typecheck", "-module-cache-path"])
            .arg(scratch.join("module-cache"))
            .arg("-I")
            .arg(first)
            .arg("-I")
            .arg(second)
            .arg(&src)
            .output()
            .expect("run swiftc");
        assert!(
            out.status.success(),
            "swiftc -I {} -I {} rejected the two maps:\n{}",
            first.display(),
            second.display(),
            String::from_utf8_lossy(&out.stderr)
        );
    }
    let _ = std::fs::remove_dir_all(&scratch);
}
