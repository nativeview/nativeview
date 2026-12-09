use super::*;
use super::compilers::write_offline_dart_package_config;

#[test]
fn explicit_interface_id_and_fixed_layout_static_asserts_work_in_hybrid_pipeline() {
    let spec_src = r#"
#[nativeview_hybrid_spec]
pub mod ffi {
    #[repr(C, align(16))]
    #[nv_hybrid_struct(size = 16)]
    pub struct AlignedRect {
        #[offset(0)]
        pub x: f32,
        #[offset(4)]
        pub y: f32,
        #[offset(8)]
        pub w: f32,
        #[offset(12)]
        pub h: f32,
    }

    #[nv_hybrid_module(name = "FixedSurface", binding = "vtable", interface_id = 1)]
    pub trait FixedSurfaceSpec {
        fn bounds(&self) -> AlignedRect;
    }

    #[nv_hybrid_module(name = "UserAnalytics")]
    pub trait UserAnalyticsSpec {
        fn track(&self, code: u32) -> bool;
    }
}
"#;

    let spec = parse_hybrid_rust_spec(spec_src).expect("parse fixed interface_id + layout spec");
    assert_eq!(spec.modules[0].interface_id(), nativeview_codegen::schema::hybrid::InterfaceId(1));
    assert!(spec.modules[1].interface_id().raw() >= NV_HYBRID_INTERFACE_ID_BASE);
    assert_eq!(spec.structs[0].align, Some(16));
    assert_eq!(spec.structs[0].expected_size, Some(16));
    assert_eq!(spec.structs[0].fields[3].offset, Some(12));

    let cpp_out = generate_hybrid_target(&spec, HybridTarget::Cpp).unwrap();
    let abi_h = &cpp_out.files[0].content;
    assert!(abi_h.contains("#define NV_HYBRID_FIXED_SURFACE_INTERFACE_ID UINT32_C(0x00000001)"));
    assert!(abi_h.contains("NV_STATIC_ASSERT(sizeof(NvHybridAlignedRect) == 16u"));
    assert!(abi_h.contains("NV_STATIC_ASSERT(offsetof(NvHybridAlignedRect, h) == 12u"));

    // Explicit interface_id = 0 must be rejected.
    let zero_id = parse_hybrid_rust_spec(
        r#"
#[nativeview_hybrid_spec]
pub mod ffi {
    #[nv_hybrid_module(name = "InvalidZero", interface_id = 0)]
    pub trait InvalidZeroSpec {
        fn ping(&self) -> u32;
    }
}
"#,
    );
    assert!(matches!(zero_id, Err(CodegenError::Validation(_))));

    // Duplicate explicit interface_id must be rejected.
    let dup_id = parse_hybrid_rust_spec(
        r#"
#[nativeview_hybrid_spec]
pub mod ffi {
    #[nv_hybrid_module(name = "ModA", interface_id = 7)]
    pub trait ModASpec {
        fn a(&self) -> u32;
    }
    #[nv_hybrid_module(name = "ModB", interface_id = 7)]
    pub trait ModBSpec {
        fn b(&self) -> u32;
    }
}
"#,
    );
    assert!(matches!(dup_id, Err(CodegenError::Validation(_))));
}

#[test]
fn hybrid_emitters_escape_interpolation_quotes_and_newlines_across_all_6_targets() {
    let adversarial_spec = r#"
#[nativeview_hybrid_spec]
pub mod ffi {
    /// Doc line 1
    /// Doc line 2
    #[nv_hybrid_view(name = "SafeBanner")]
    pub trait SafeBannerSpec {
        #[prop(default = "$HOME/${USER}")]
        fn env_template(&self) -> String;

        #[prop(default = "it's a \\ \"quoted\" \\(swift)\nline2\r\t$price")]
        fn rich_literal(&self) -> String;

        #[prop(default = -9223372036854775808)]
        fn min_i64(&self) -> i64;

        #[event]
        fn on_banner(&self, text: String);

        #[method]
        fn echo(&self, input: &str) -> String;
    }
}
"#;

    let spec = parse_hybrid_rust_spec(adversarial_spec).expect("parse adversarial hybrid spec");
    assert_eq!(
        spec.views[0].props[2].default_value,
        Some(HybridDefaultValue::Int(i64::MIN))
    );

    let all = generate_hybrid_all(&spec, HybridTarget::ALL).expect("generate all 6 targets");
    assert_eq!(all.len(), 6);

    // 1. Kotlin: `$` must be escaped to `\$` so `$HOME`, `${USER}`, `$price` never interpolate.
    let kt_out = generate_hybrid_target(&spec, HybridTarget::Kotlin).unwrap();
    let kt_src = &kt_out.files[0].content;
    assert!(kt_src.contains("\\$HOME/\\${USER}"));
    assert!(kt_src.contains("\\$price"));
    assert!(!kt_src.replace("\\$", "").contains("$HOME"));
    assert!(!kt_src.replace("\\$", "").contains("${USER}"));

    // 2. Dart: `'`, `$`, `\`, `\n`, `\r`, `\t` must all be escaped inside single-quoted literals.
    let dart_out = generate_hybrid_target(&spec, HybridTarget::Dart).unwrap();
    let dart_src = &dart_out.files[0].content;
    assert!(dart_src.contains("'\\$HOME/\\${USER}'"));
    assert!(dart_src.contains("it\\'s a \\\\ \"quoted\" \\\\(swift)\\nline2\\r\\t\\$price"));
    assert!(!dart_src.replace("\\$", "").contains("'$HOME"));
    assert!(!dart_src.replace("\\$", "").contains("${USER}"));

    // 3. Swift: `\` must be escaped so `\(swift)` becomes `\\(swift)` (no Swift string interpolation).
    let swift_out = generate_hybrid_target(&spec, HybridTarget::Swift).unwrap();
    let swift_src = &swift_out.files[0].content;
    assert!(swift_src.contains("\\\\(swift)"));
    assert!(swift_src.contains("\\\"quoted\\\""));

    // 4. Rust + C++20: verify real compilers accept the emitted code cleanly!
    let rust_out = generate_hybrid_target(&spec, HybridTarget::Rust).unwrap();
    let cpp_out = generate_hybrid_target(&spec, HybridTarget::Cpp).unwrap();

    if common::require_tool("clang++") {
        let dir = temp_test_dir("adversarial_cpp");
        common::write_generated_c_abi_headers(&dir);
        cpp_out.write_to_dir(&dir).unwrap();
        let driver = dir.join("check.cpp");
        std::fs::write(
            &driver,
            r#"
#include <cassert>
#include "SafeBannerHybridSpec.generated.hpp"
void check() {
  nv::hybrid::SafeBannerProps p;
  assert(p.envTemplate == "$HOME/${USER}");
}
"#,
        )
        .unwrap();
        let out = Command::new("clang++")
            .args(["-std=c++20", "-Wall", "-Wextra", "-Werror", "-fsyntax-only"])
            .arg(format!("-I{}", dir.display()))
            .arg(&driver)
            .output()
            .expect("clang++ adversarial hybrid cpp");
        assert!(
            out.status.success(),
            "adversarial hybrid C++20 failed:\n{}",
            String::from_utf8_lossy(&out.stderr)
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    // Generated Swift against the static host runtime (`common::swift`); the full Swift <-> Rust
    // run lives in `hybrid_swift_runtime`.
    if common::require_tool("swiftc") {
        let dir = temp_test_dir("adversarial_swift");
        let host = common::swift::build_host_swift(&dir, &[]);
        cpp_out.write_to_dir(&dir).unwrap();
        swift_out.write_to_dir(&dir).unwrap();
        common::swift::typecheck_generated(
            &host,
            &dir.join("SafeBannerHybridAbi.generated.h"),
            &dir.join("SafeBannerHybridSpec.generated.swift"),
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    if common::require_tool("dart") {
        let dir = temp_test_dir("adversarial_dart");
        let lib_dir = dir.join("lib");
        std::fs::create_dir_all(&lib_dir).unwrap();
        dart_out.write_to_dir(&lib_dir).unwrap();
        std::fs::write(
            dir.join("pubspec.yaml"),
            "name: nv_adv_check\nenvironment:\n  sdk: '>=3.4.0 <4.0.0'\n",
        )
        .unwrap();
        write_offline_dart_package_config(&dir, "nv_adv_check");
        let out = Command::new("dart")
            .args(["analyze", "--fatal-infos"])
            .arg(&dir)
            .output()
            .expect("dart analyze adversarial hybrid dart");
        assert!(
            out.status.success(),
            "adversarial hybrid Dart failed dart analyze:\nstdout:\n{}\nstderr:\n{}",
            String::from_utf8_lossy(&out.stdout),
            String::from_utf8_lossy(&out.stderr)
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    // Real rustc verification of adversarial Rust output
    let dir = temp_test_dir("adversarial_rust");
    rust_out.write_to_dir(&dir).unwrap();
    common::rustc::Rustc::locate().build_lib(&dir, "safe_banner_hybrid", &dir.join("safe_banner_hybrid.generated.rs"));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn fuzz_hybrid_parser_never_panics_on_adversarial_and_truncated_inputs() {
    // 1. Sampled UTF-8 prefix truncations across the entire realistic hybrid spec
    let indices: Vec<usize> = REALISTIC_HYBRID_SPEC
        .char_indices()
        .map(|(i, _)| i)
        .collect();
    for (step, &byte_idx) in indices.iter().enumerate() {
        if step % 3 == 0 || byte_idx + 64 >= REALISTIC_HYBRID_SPEC.len() {
            let _ = parse_hybrid_rust_spec(&REALISTIC_HYBRID_SPEC[..byte_idx]);
        }
    }

    // 2. Deep nesting & numeric edge cases (must return Err cleanly, never panic/stack overflow)
    let edge_cases = [
        format!(
            "#[nv_hybrid_module(name = \"Deep\")] pub trait DeepSpec {{ fn f(&self) -> {}u32{}; }}",
            "Option<".repeat(256),
            ">".repeat(256)
        ),
        format!(
            "#[nv_hybrid_module(name = \"Ptr\")] pub trait PtrSpec {{ fn f(&self) -> {}u8; }}",
            "*const ".repeat(256)
        ),
        format!(
            "#[nv_hybrid_module(name = \"Ref\")] pub trait RefSpec {{ fn f(&self) -> {}u8; }}",
            "&".repeat(256)
        ),
        "#[nv_hybrid_view(name = \"V\")] pub trait VSpec { #[prop(default = -999999999999999999999999)] fn x(&self) -> i64; }".to_owned(),
        "#[nv_hybrid_enum] pub enum E { A = 4294967295, B }".to_owned(),
        "#[nv_hybrid_enum] pub enum E { A = 9999999999999999999999999 }".to_owned(),
        "#[nv_hybrid_module(name = \"M\")] #[nv_hybrid_view(name = \"V\")] pub trait Dual {}".to_owned(),
        "\"\\".to_owned(),
        "/* /* nested unclosed".to_owned(),
        "0x".to_owned(),
        "1e+".to_owned(),
        "#[".to_owned(),
        "#[a(".to_owned(),
        "pub(crate".to_owned(),
    ];
    for case in &edge_cases {
        assert!(
            parse_hybrid_rust_spec(case).is_err(),
            "must be rejected: {case}"
        );
    }

    // 3. 1,200 deterministic PRNG adversarial token streams
    let tokens: &[&str] = &[
        "#[nv_hybrid_enum]",
        "#[nv_hybrid_struct]",
        "#[nv_hybrid_union]",
        "#[nv_hybrid_module(name = \"M\")]",
        "#[nv_hybrid_view(name = \"V\")]",
        "#[nv_hybrid_const]",
        "#[nv_hybrid_alias]",
        "#[nv_hybrid_c_fn]",
        "#[prop(default = \"$HOME/${x}\")]",
        "#[prop(default = -1)]",
        "#[event]",
        "#[method]",
        "#[repr(C, align(8))]",
        "pub",
        "enum",
        "struct",
        "union",
        "trait",
        "fn",
        "const",
        "type",
        "extern",
        "\"C\"",
        "use",
        "&self",
        "&mut self",
        "Option",
        "Vec",
        "Result",
        "i32",
        "u64",
        "f32",
        "String",
        "NvValue",
        "{",
        "}",
        "(",
        ")",
        "[",
        "]",
        "<",
        ">",
        ":",
        "::",
        ";",
        ",",
        "=",
        "->",
        "&",
        "-",
        "*",
        ".",
        "!",
        "#",
        "/// doc\n",
        "/* c */",
        "'a",
        "0xFF",
        "1.5e-2",
        "\"\\n\\t\"",
        "foo",
    ];
    let mut seed: u64 = 0xD1B5_4A32_D192_ED03;
    let mut next_u64 = || {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        seed
    };

    for _ in 0..1200 {
        let len = (next_u64() as usize % 32) + 1;
        let mut s = String::with_capacity(len * 8);
        for _ in 0..len {
            s.push_str(tokens[(next_u64() as usize) % tokens.len()]);
            s.push(' ');
        }
        let _ = parse_hybrid_rust_spec(&s);
    }
}
