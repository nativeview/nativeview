use super::*;

#[test]
fn six_language_golden_byte_parity_across_rust_cpp_swift_kotlin_ts_and_dart() {
    let dir = temp_test_dir("golden");
    let spec = parse_hybrid_rust_spec(BATCH_SERVICES_SPEC).expect("parse batch_services");
    for target in [
        HybridTarget::Cpp,
        HybridTarget::Swift,
        HybridTarget::Kotlin,
        HybridTarget::TypeScript,
    ] {
        generate_hybrid_target(&spec, target)
            .expect("generate batch_services")
            .write_to_dir(&dir)
            .expect("write batch_services");
    }

    // 1. Rust golden reference
    let rustc = Rustc::locate();
    let rlib = rustc.build_hybrid_spec_lib(&dir, "batch_services", BATCH_SERVICES_SPEC);
    let rust_main = dir.join("parity_main.rs");
    std::fs::write(&rust_main, RUST_PARITY_RS).unwrap();
    let rust_exe = dir.join("rust_parity");
    rustc.build(&dir, &[], &[("batch_services", rlib.as_path())], &rust_main, &rust_exe);
    let rust_run = Command::new(&rust_exe).output().expect("run rust parity");
    assert!(rust_run.status.success(), "rust parity failed:\n{}", String::from_utf8_lossy(&rust_run.stderr));
    let golden = parse_kv_lines(&String::from_utf8_lossy(&rust_run.stdout));
    assert_eq!(golden.len(), 4, "expected 4 golden keys from Rust, got {golden:?}");

    let mut checked_langs = vec!["Rust"];

    // 2. C++20
    if common::tool_available("clang++") || common::tool_available("c++") {
        let host_cxx_inc = workspace_root().join("packages/core/host-cxx/include");
        let cpp_src = dir.join("cpp_parity.cpp");
        std::fs::write(&cpp_src, CPP_PARITY_CPP).unwrap();
        let cpp_exe = dir.join("cpp_parity");
        let out = crate::common::native::cxx()
            .args(["-std=c++20", "-Wall", "-Wextra", "-Werror"])
            .arg(format!("-I{}", dir.display()))
            .arg(format!("-I{}", host_cxx_inc.display()))
            .arg(&cpp_src)
            .arg("-o")
            .arg(&cpp_exe)
            .output()
            .expect("compile cpp parity");
        assert!(out.status.success(), "cpp parity compile failed:\n{}", String::from_utf8_lossy(&out.stderr));
        let run = Command::new(&cpp_exe).output().expect("run cpp parity");
        assert!(run.status.success(), "cpp parity run failed");
        let got = parse_kv_lines(&String::from_utf8_lossy(&run.stdout));
        assert_eq!(got, golden, "C++20 byte parity mismatch vs Rust!");
        checked_langs.push("C++20");
    }

    // 3. Swift 6
    if common::tool_available("swiftc") {
        let swift_dir = dir.join("swift_build");
        std::fs::create_dir_all(&swift_dir).unwrap();
        let host = build_host_swift(&swift_dir, &[]);
        let abi_h = dir.join("BatchServicesHybridAbi.generated.h");
        let swift_gen = dir.join("BatchServicesHybridSpec.generated.swift");
        // Swift parity driver needs stub C symbols only for linker if BatchKvDirectClient references them;
        // build against our minimal Rust staticlib!
        let provider_rs = dir.join("stub_provider.rs");
        std::fs::write(
            &provider_rs,
            "use batch_services::{BatchKvHybrid, BatchRecord}; use nativeview_abi::NvModStatus;\n\
             #[derive(Default)] struct S; impl BatchKvHybrid for S {\n\
             fn put(&mut self, _: &str, _: &[u8]) -> Result<(), NvModStatus> { Ok(()) }\n\
             fn get(&mut self, _: &str) -> Result<Option<Vec<u8>>, NvModStatus> { Ok(None) }\n\
             fn inc_counter(&mut self, _: u64) -> u64 { 0 }\n\
             fn sum_vec(&mut self, _: Vec<u32>, _: [u16; 4]) -> u64 { 0 }\n\
             fn echo_record(&mut self, r: BatchRecord) -> Result<BatchRecord, NvModStatus> { Ok(r) }\n\
             fn non_batch_ping(&mut self) -> u32 { 0 }\n\
             } batch_services::export_batch_kv_direct!(S);\n",
        )
        .unwrap();
        let staticlib = dir.join("libstub_provider.a");
        rustc.build(&dir, &["--crate-type=staticlib"], &[("batch_services", rlib.as_path())], &provider_rs, &staticlib);
        let swift_main = swift_dir.join("main.swift");
        std::fs::write(&swift_main, SWIFT_PARITY_SWIFT).unwrap();
        let swift_exe = dir.join("swift_parity");
        let mut cmd = Command::new("swiftc");
        cmd.args(SWIFT_STRICT).arg("-import-objc-header").arg(&abi_h);
        host.search_args(&mut cmd);
        cmd.arg(&swift_main).arg(&swift_gen).arg(&staticlib);
        host.lib_args(&mut cmd);
        cmd.arg("-o").arg(&swift_exe);
        let out = cmd.output().expect("compile swift parity");
        assert!(out.status.success(), "swift parity compile failed:\n{}", String::from_utf8_lossy(&out.stderr));
        let run = Command::new(&swift_exe).output().expect("run swift parity");
        assert!(run.status.success(), "swift parity run failed");
        let got = parse_kv_lines(&String::from_utf8_lossy(&run.stdout));
        assert_eq!(got, golden, "Swift 6 byte parity mismatch vs Rust!");
        checked_langs.push("Swift 6");
    }

    // 4. Kotlin / JVM
    if common::tool_available("kotlinc") && common::tool_available("javac") && common::tool_available("java") {
        let host_classes = dir.join("host-java");
        let host_sources = walk_ext(&workspace_root().join("packages/core/host-java/src/main/java"), "java");
        let jc = Command::new("javac")
            .args(["--release", "11", "-Xlint:all", "-Werror", "-d"])
            .arg(&host_classes)
            .args(&host_sources)
            .output()
            .expect("javac");
        assert!(jc.status.success(), "javac failed:\n{}", String::from_utf8_lossy(&jc.stderr));
        let kt_main = dir.join("ParityMain.kt");
        std::fs::write(&kt_main, KOTLIN_PARITY_KT).unwrap();
        let jar = dir.join("parity-kt.jar");
        let kt_cp = common::kotlin_classpath(&host_classes);
        let kc = Command::new("kotlinc")
            .args(["-Werror", "-jvm-target", "11", "-cp", &kt_cp])
            .arg(dir.join("BatchServicesHybridSpec.generated.kt"))
            .arg(&kt_main)
            .args(["-include-runtime", "-d"])
            .arg(&jar)
            .output()
            .expect("kotlinc");
        assert!(kc.status.success(), "kotlinc failed:\n{}", String::from_utf8_lossy(&kc.stderr));
        let cp = format!("{}{}{}", jar.display(), if cfg!(windows) { ";" } else { ":" }, kt_cp);
        let jr = Command::new("java")
            .args(["-cp", &cp, "io.github.nativeview.hybrid.ParityMainKt"])
            .output()
            .expect("java");
        assert!(jr.status.success(), "java parity failed:\n{}", String::from_utf8_lossy(&jr.stderr));
        let got = parse_kv_lines(&String::from_utf8_lossy(&jr.stdout));
        assert_eq!(got, golden, "Kotlin byte parity mismatch vs Rust!");
        checked_langs.push("Kotlin");
    }

    // 5. TypeScript / Node
    if common::tool_available("node") {
        let hook = common::ts::prepare_offline_host_ts_pkg(&dir);
        std::fs::write(dir.join("package.json"), "{\"type\":\"module\"}\n").unwrap();
        let ts_main = dir.join("parity.ts");
        std::fs::write(&ts_main, TS_PARITY_TS).unwrap();
        let stdout = common::ts::run_node(&hook, &ts_main);
        let got = parse_kv_lines(&stdout);
        let want: BTreeMap<_, _> = golden.iter().filter(|(k, _)| k.as_str() == "KV_REQ").map(|(k, v)| (k.clone(), v.clone())).collect();
        assert_eq!(got, want, "TypeScript byte parity mismatch vs Rust!");
        checked_langs.push("TypeScript");
    }

    // 6. Dart VM
    if common::tool_available("dart") {
        let dart_dir = dir.join("dart_pkg");
        let lib_dir = dart_dir.join("lib");
        let bin_dir = dart_dir.join("bin");
        std::fs::create_dir_all(&lib_dir).unwrap();
        std::fs::create_dir_all(&bin_dir).unwrap();
        common::dart::setup_offline_dart_pkg(&dart_dir, "nv_batch_six_parity");
        generate_hybrid_target(&spec, HybridTarget::Dart)
            .expect("generate Dart")
            .write_to_dir(&lib_dir)
            .expect("write Dart");
        let dart_main = bin_dir.join("parity.dart");
        std::fs::write(&dart_main, DART_PARITY_DART).unwrap();
        let stdout = common::dart::run(&dart_dir, &dart_main, &[]);
        let got = parse_kv_lines(&stdout);
        assert_eq!(got, golden, "Dart byte parity mismatch vs Rust!");
        checked_langs.push("Dart");
    }

    // Every other toolchain must be there where the checks run; Swift needs an Apple host, and only
    // the Flutter job installs Dart. The Windows job has no Kotlin compiler.
    let expected: &[&str] = if cfg!(target_vendor = "apple") {
        &["Rust", "C++20", "Swift 6", "Kotlin", "TypeScript", "Dart"]
    } else if cfg!(windows) {
        &["Rust", "C++20", "TypeScript"]
    } else {
        &["Rust", "C++20", "Kotlin", "TypeScript"]
    };
    let missing: Vec<_> = expected.iter().filter(|lang| !checked_langs.contains(lang)).collect();
    assert!(missing.is_empty(), "not verified on this host: {missing:?}");
    let _ = std::fs::remove_dir_all(&dir);
}

