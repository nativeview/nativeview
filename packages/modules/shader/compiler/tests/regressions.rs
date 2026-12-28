//! Adversarial regression tests for Slice 2 P0/P1/P2 findings across frontend, reflection,
//! HLSL, GLSL ES 3.00, SkSL/AGSL, and C-like IR lowering.

use std::collections::BTreeMap;

use nativeview_shader::{ShaderLanguage, ShaderUniforms, UniformNameHash};
use nativeview_shader_compiler::{
    CompileError, CompileOptions, TargetMask, compile_wesl_virtual, compile_wgsl,
};
use nativeview_store::{FlatResource, ValidatedWords};

#[cfg(all(unix, not(target_arch = "wasm32")))]
#[test]
fn p0_1_wesl_file_rejects_symlink_escape_outside_root() {
    use std::os::unix::fs::symlink;
    use nativeview_shader_compiler::compile_wesl_file;

    let outside = tempfile::tempdir().expect("outside dir");
    let secret = outside.path().join("secret.wesl");
    std::fs::write(&secret, "fn leak() -> f32 { return 0.5; }\n").expect("write secret");

    let root_dir = tempfile::tempdir().expect("root dir");
    let root = root_dir.path();
    symlink(&secret, root.join("secret.wesl")).expect("symlink secret");
    let entry = root.join("main.wesl");
    std::fs::write(
        &entry,
        r#"
import package::secret::leak;
@fragment fn fs_main() -> @location(0) vec4<f32> {
    return vec4<f32>(leak(), 0.0, 0.0, 1.0);
}
"#,
    )
    .expect("write main");

    let err = compile_wesl_file(&entry, root, &CompileOptions::new().with_targets(TargetMask::WGSL))
        .expect_err("symlink escaping shader root MUST be rejected");
    assert!(
        matches!(err, CompileError::Wesl(_) | CompileError::Io(_)),
        "expected Wesl/Io error on symlink escape, got: {err}"
    );
}

#[test]
fn p0_2_nested_switch_and_loop_break_continue_all_targets() {
    let wgsl = r#"
struct U { uMode: i32, };
@group(0) @binding(0) var<uniform> u: U;

@fragment
fn fs_main() -> @location(0) vec4<f32> {
    // 1. loop with continuing containing switch with both continue and break
    var acc: f32 = 0.0;
    var i: i32 = 0;
    loop {
        if (i >= 5) { break; }
        switch (i) {
            case 1: { continue; }
            case 2: { acc = acc + 0.1; break; }
            default: { acc = acc + 0.05; }
        }
        acc = acc + 0.02;
        continuing {
            i = i + 1;
        }
    }

    // 2. switch containing a loop with break (must break inner loop, not switch)
    var sw_acc: f32 = 0.0;
    switch (u.uMode) {
        case 0: {
            var j: i32 = 0;
            loop {
                if (j == 2) { break; }
                sw_acc = sw_acc + 0.2;
                if (j == 1) { continue; }
                continuing {
                    j = j + 1;
                }
            }
            sw_acc = sw_acc + 0.1;
        }
        default: {
            sw_acc = 0.5;
        }
    }
    return vec4<f32>(acc, sw_acc, 0.0, 1.0);
}
"#;
    let compiled = compile_wgsl(wgsl, &CompileOptions::default()).expect("compile nested ctrl");
    let sksl = compiled.source.for_language(ShaderLanguage::Sksl).expect("sksl");
    let glsl = compiled
        .source
        .for_language(ShaderLanguage::GlslEs300)
        .expect("glsl");
    assert!(sksl.contains("_nv_cont0"), "SkSL must propagate _nv_cont0:\n{sksl}");
    assert!(glsl.contains("_nv_cont0"), "GLSL must propagate _nv_cont0:\n{glsl}");
    assert!(sksl.contains("_nv_brk1"), "SkSL inner wrapped loop must use _nv_brk1:\n{sksl}");
    assert!(glsl.contains("_nv_brk1"), "GLSL inner wrapped loop must use _nv_brk1:\n{glsl}");
}

#[test]
fn p0_3_wrapped_loop_hoists_body_temps_for_continuing_and_break_if() {
    let wgsl = r#"
@fragment
fn fs_main() -> @location(0) vec4<f32> {
    var i: i32 = 0;
    var acc: f32 = 0.0;
    loop {
        let next_i = i + 1;
        let step_val = f32(next_i) * 0.1;
        if (i == 2) {
            continue;
        }
        acc = acc + step_val;
        continuing {
            i = next_i;
            break if next_i >= 4;
        }
    }
    return vec4<f32>(acc, 0.0, 0.0, 1.0);
}
"#;
    let compiled = compile_wgsl(wgsl, &CompileOptions::default()).expect("compile hoisted loop");
    let sksl = compiled.source.for_language(ShaderLanguage::Sksl).expect("sksl");
    let once_pos = sksl.find("_nv_once0").expect("wrapped loop");
    // Predeclared temp must appear before `_nv_once0`.
    assert!(
        sksl[..once_pos].contains("int _nv_e"),
        "baked temp used in continuing/break_if must be predeclared before _nv_once0:\n{sksl}"
    );
}

#[test]
fn p0_4_sksl_switch_case_with_default_does_not_duplicate_body() {
    let wgsl = r#"
struct U { uMode: i32, };
@group(0) @binding(0) var<uniform> u: U;

@fragment
fn fs_main() -> @location(0) vec4<f32> {
    var out_r: f32 = 0.0;
    switch (u.uMode) {
        case 1: {
            out_r = 0.25;
        }
        case 0, default: {
            let t = f32(u.uMode) * 0.1 + 0.5;
            out_r = t;
        }
    }
    return vec4<f32>(out_r, 0.0, 0.0, 1.0);
}
"#;
    let compiled = compile_wgsl(wgsl, &CompileOptions::default()).expect("compile case+default");
    let sksl = compiled.source.for_language(ShaderLanguage::Sksl).expect("sksl");
    // Ensure the default body (containing `+ (0.5)`) is emitted exactly once (in `else`).
    assert_eq!(
        sksl.matches("+ (0.5)").count(),
        1,
        "case 0, default: body must not be duplicated in SkSL:\n{sksl}"
    );
    assert!(
        !sksl.contains("_nv_sw0 == 0"),
        "case 0 merged with default should flow directly into else:\n{sksl}"
    );
}

#[test]
fn p1_7_glsl_synthesizes_iresolution_for_position_y_flip() {
    let wgsl = r#"
@fragment
fn fs_main(@builtin(position) pos: vec4<f32>) -> @location(0) vec4<f32> {
    let iResolution = pos.x * 0.01;
    return vec4<f32>(iResolution, pos.y * 0.01, 0.0, 1.0);
}
"#;
    let compiled = compile_wgsl(
        wgsl,
        &CompileOptions::new().with_targets(TargetMask::GLSL_ES300),
    )
    .expect("glsl without iResolution");
    assert!(!compiled.reflection.uses_resolution);
    let glsl = compiled
        .source
        .for_language(ShaderLanguage::GlslEs300)
        .expect("glsl");
    assert!(
        glsl.contains("uniform vec2 iResolution;"),
        "must synthesize uniform vec2 iResolution:\n{glsl}"
    );
    assert!(
        glsl.contains("vec2 _nv_fragCoord = vec2(gl_FragCoord.x, iResolution.y - gl_FragCoord.y);"),
        "must always flip Y in GLSL ES 3.00:\n{glsl}"
    );
}

#[test]
fn p1_8_sksl_rejects_es2_forbidden_constructs_and_supports_vector_ops() {
    let cases = [
        (
            "bitwise_and",
            "struct U { uMode: i32, }; @group(0) @binding(0) var<uniform> u: U; @fragment fn fs_main() -> @location(0) vec4<f32> { let a = u.uMode & 3; return vec4<f32>(f32(a), 0.0, 0.0, 1.0); }",
        ),
        (
            "bitwise_not",
            "struct U { uMode: i32, }; @group(0) @binding(0) var<uniform> u: U; @fragment fn fs_main() -> @location(0) vec4<f32> { let a = ~u.uMode; return vec4<f32>(f32(a), 0.0, 0.0, 1.0); }",
        ),
        (
            "int_modulo",
            "struct U { uMode: i32, }; @group(0) @binding(0) var<uniform> u: U; @fragment fn fs_main() -> @location(0) vec4<f32> { let a = u.uMode % 3; return vec4<f32>(f32(a), 0.0, 0.0, 1.0); }",
        ),
        (
            "non_square_matrix",
            "struct U { uGain: f32, }; @group(0) @binding(0) var<uniform> u: U; @fragment fn fs_main() -> @location(0) vec4<f32> { let m = mat2x3<f32>(vec3<f32>(u.uGain), vec3<f32>(2.0)); return vec4<f32>(m[0], 1.0); }",
        ),
        (
            "transpose",
            "struct U { uGain: f32, }; @group(0) @binding(0) var<uniform> u: U; @fragment fn fs_main() -> @location(0) vec4<f32> { let m = transpose(mat2x2<f32>(u.uGain, 2.0, 3.0, 4.0)); return vec4<f32>(m[0], 0.0, 1.0); }",
        ),
        (
            "determinant",
            "struct U { uGain: f32, }; @group(0) @binding(0) var<uniform> u: U; @fragment fn fs_main() -> @location(0) vec4<f32> { let d = determinant(mat2x2<f32>(u.uGain, 2.0, 3.0, 4.0)); return vec4<f32>(d, 0.0, 0.0, 1.0); }",
        ),
        (
            "u32_uniform_and_ops",
            "struct U { uSteps: u32, }; @group(0) @binding(0) var<uniform> u: U; @fragment fn fs_main() -> @location(0) vec4<f32> { let ok = u.uSteps > 2u; return vec4<f32>(select(0.0, 1.0, ok), 0.0, 0.0, 1.0); }",
        ),
        (
            "struct_containing_array",
            "struct Boxed { arr: array<f32, 2>, }; @fragment fn fs_main() -> @location(0) vec4<f32> { var b: Boxed; return vec4<f32>(b.arr[0], 0.0, 0.0, 1.0); }",
        ),
        (
            "nested_array",
            "@fragment fn fs_main() -> @location(0) vec4<f32> { var a: array<array<f32, 2>, 2>; return vec4<f32>(a[0][0], 0.0, 0.0, 1.0); }",
        ),
    ];

    for (label, wgsl) in cases {
        let sksl_res = compile_wgsl(wgsl, &CompileOptions::new().with_targets(TargetMask::SKSL));
        assert!(
            matches!(
                sksl_res,
                Err(CompileError::Emit {
                    language: ShaderLanguage::Sksl,
                    ..
                })
            ),
            "expected SkSL Emit error for `{label}`, got: {sksl_res:?}"
        );
        // Non-nested-array ES3 constructs must still compile to GLSL ES 3.00 + WGSL + MSL + HLSL + SPIR-V!
        if label != "nested_array" {
            compile_wgsl(
                wgsl,
                &CompileOptions::new().with_targets(TargetMask::ALL.without(TargetMask::SKSL)),
            )
            .unwrap_or_else(|e| panic!("ES3 targets should accept `{label}`: {e}"));
        } else {
            let glsl_res = compile_wgsl(
                wgsl,
                &CompileOptions::new().with_targets(TargetMask::GLSL_ES300),
            );
            assert!(
                matches!(
                    glsl_res,
                    Err(CompileError::Emit {
                        language: ShaderLanguage::GlslEs300,
                        ..
                    })
                ),
                "GLSL ES 3.00 must reject nested arrays, got: {glsl_res:?}"
            );
        }
    }

    // Verify i32::MIN in switch + vector ldexp + inverse hyperbolics + -0.0 sign bit.
    let es2_ok = r#"
struct U { uMode: i32, uPair: vec2<f32>, };
@group(0) @binding(0) var<uniform> u: U;

@fragment
fn fs_main() -> @location(0) vec4<f32> {
    var r: f32 = -0.0;
    switch (u.uMode) {
        case -2147483648: { r = 0.25; }
        default: { r = 0.5; }
    }
    let scaled = ldexp(u.uPair, vec2<i32>(1, 2));
    let hyp = asinh(0.5) + acosh(1.5) + atanh(0.25);
    return vec4<f32>(r, scaled.x, hyp * 0.1, 1.0);
}
"#;
    let compiled = compile_wgsl(es2_ok, &CompileOptions::default()).expect("compile es2_ok");
    let sksl = compiled.source.for_language(ShaderLanguage::Sksl).expect("sksl");
    let glsl = compiled
        .source
        .for_language(ShaderLanguage::GlslEs300)
        .expect("glsl");
    assert!(sksl.contains("(-2147483647 - 1)"), "SkSL must guard i32::MIN:\n{sksl}");
    assert!(glsl.contains("(-2147483647 - 1)"), "GLSL must guard i32::MIN:\n{glsl}");
    assert!(sksl.contains("-0.0"), "SkSL must preserve -0.0 sign bit:\n{sksl}");
    assert!(sksl.contains("exp2(float2("), "SkSL vector ldexp must cast to float2:\n{sksl}");
    assert!(glsl.contains("exp2(vec2("), "GLSL vector ldexp must cast to vec2:\n{glsl}");
}

#[test]
fn p1_10_hlsl_entry_point_collision_with_struct_global_const_named_fs_main() {
    let wgsl = r#"
struct fs_main {
    x: f32,
};
struct FS_MAIN {
    y: f32,
};
var<private> Fs_Main: f32 = 0.25;

@fragment
fn custom_entry() -> @location(0) vec4<f32> {
    let a = fs_main(0.5);
    let b = FS_MAIN(0.25);
    return vec4<f32>(a.x, b.y, Fs_Main, 1.0);
}
"#;
    let compiled = compile_wgsl(wgsl, &CompileOptions::default()).expect("compile hlsl collision");
    let hlsl = compiled.source.for_language(ShaderLanguage::Hlsl).expect("hlsl");
    assert!(
        hlsl.contains("fs_main("),
        "HLSL entry point must remain named `fs_main`:\n{hlsl}"
    );
}

#[test]
fn p1_11_uniform_contract_validation_and_no_double_underscore_sanitization() {
    // Reject WGSL override constants
    let override_wgsl = r#"
override kGain: f32 = 1.0;
@fragment fn fs_main() -> @location(0) vec4<f32> { return vec4<f32>(kGain, 0.0, 0.0, 1.0); }
"#;
    assert!(matches!(
        compile_wgsl(override_wgsl, &CompileOptions::default()),
        Err(CompileError::UnsupportedContract(_))
    ));

    // Reject reserved uniform names & forbidden prefixes
    for bad_name in ["half", "sample", "fragCoord", "equal", "gl_foo", "sk_bar", "_nv_baz", "a__b"]
    {
        let wgsl = format!(
            "struct U {{ {bad_name}: f32, }};\n@group(0) @binding(0) var<uniform> u: U;\n@fragment fn fs_main() -> @location(0) vec4<f32> {{ return vec4<f32>(u.{bad_name}, 0.0, 0.0, 1.0); }}"
        );
        assert!(
            matches!(
                compile_wgsl(&wgsl, &CompileOptions::default()),
                Err(CompileError::UnsupportedContract(_))
            ),
            "expected UnsupportedContract for uniform field `{bad_name}`"
        );
    }

    // Reject > MAX_SHADER_UNIFORMS (33 fields)
    let mut fields = String::new();
    for i in 0..33 {
        fields.push_str(&format!("u{i}: f32,\n"));
    }
    let too_many = format!(
        "struct U {{\n{fields}}};\n@group(0) @binding(0) var<uniform> u: U;\n@fragment fn fs_main() -> @location(0) vec4<f32> {{ return vec4<f32>(u.u0, 0.0, 0.0, 1.0); }}"
    );
    assert!(matches!(
        compile_wgsl(&too_many, &CompileOptions::default()),
        Err(CompileError::UnsupportedContract(_))
    ));

    // Verify sanitized identifiers NEVER contain `__` and reserve synthesized builtins
    let ugly_wgsl = r#"
struct _My__Box {
    _x: f32,
    a__b: f32,
    equal: f32,
};

fn _helper__fn(inversesqrt: f32, notEqual: f32, _p_: f32) -> _My__Box {
    return _My__Box(inversesqrt, notEqual, _p_);
}

@fragment
fn fs_main() -> @location(0) vec4<f32> {
    let b = _helper__fn(0.2, 0.4, 0.6);
    let ok = all(vec2<f32>(b._x, b.a__b) < vec2<f32>(1.0, 1.0));
    let inv = inverseSqrt(1.0 + b.equal);
    return vec4<f32>(select(0.0, inv, ok), b.a__b, 0.0, 1.0);
}
"#;
    let compiled = compile_wgsl(ugly_wgsl, &CompileOptions::default()).expect("compile sanitized");
    for lang in [ShaderLanguage::Sksl, ShaderLanguage::GlslEs300] {
        let code = compiled.source.for_language(lang).expect("target code");
        assert!(
            !code.contains("__"),
            "emitted {} must NEVER contain `__`:\n{code}",
            lang.as_str()
        );
    }
}

#[cfg(not(target_arch = "wasm32"))]
#[test]
fn p1_12_and_p2_15_compile_wesl_file_prefers_root_and_reports_missing_file() {
    use std::path::Path;
    use nativeview_shader_compiler::compile_wesl_file;

    let dir = tempfile::tempdir().expect("tempdir");
    let root = dir.path();
    let entry_file = root.join("entry.wesl");
    std::fs::write(
        &entry_file,
        "@fragment fn fs_main() -> @location(0) vec4<f32> { return vec4<f32>(1.0); }\n",
    )
    .expect("write entry");

    // Passing relative path resolves against root_dir first!
    let res = compile_wesl_file(
        Path::new("entry.wesl"),
        root,
        &CompileOptions::new().with_targets(TargetMask::WGSL),
    )
    .expect("relative entry under root_dir");
    assert_eq!(res.dependencies.len(), 1);

    // Nonexistent entry reports clear file-not-found Io error (not "outside shader root").
    let err = compile_wesl_file(
        Path::new("does_not_exist.wesl"),
        root,
        &CompileOptions::new().with_targets(TargetMask::WGSL),
    )
    .expect_err("missing entry must fail");
    let msg = err.to_string();
    assert!(
        matches!(err, CompileError::Io(_)) && msg.contains("not found"),
        "expected clear file-not-found Io error, got: {msg}"
    );
}

#[test]
fn p2_14_pack_std140_uses_precomputed_hash_and_safe_kind_size() {
    let wgsl = r#"
struct U { uGain: f32, uTint: vec4<f32>, };
@group(0) @binding(0) var<uniform> u: U;
@fragment fn fs_main() -> @location(0) vec4<f32> {
    return vec4<f32>(u.uTint.rgb * u.uGain, 1.0);
}
"#;
    let mut compiled = compile_wgsl(wgsl, &CompileOptions::new().with_targets(TargetMask::WGSL))
        .expect("compile");
    assert_eq!(
        compiled.reflection.fields[0].name_hash,
        UniformNameHash::of("uGain")
    );
    assert_eq!(
        compiled.reflection.fields[1].name_hash,
        UniformNameHash::of("uTint")
    );

    // Mutating `size_bytes` to an inconsistent smaller value must NEVER panic in `pack_std140`.
    compiled.reflection.fields[0].size_bytes = 1;
    compiled.reflection.fields[1].size_bytes = 2;

    let uniforms = ShaderUniforms::new().with_float("uGain", 0.5);
    let mut words = Vec::new();
    assert!(uniforms.write_words(&mut words));
    let validated = ValidatedWords::<ShaderUniforms>::try_new(&words).expect("valid");
    let uview = ShaderUniforms::view(validated);
    let mut buf = [0u8; 32];
    let written = compiled
        .reflection
        .pack_std140(10.0, 10.0, 0.0, 1.0, Some(uview), &mut buf);
    assert_eq!(written, 32);
    assert_eq!(f32::from_le_bytes([buf[0], buf[1], buf[2], buf[3]]), 0.5);
}

#[test]
fn p2_15_compile_wesl_virtual_rejects_duplicate_normalized_keys() {
    let mut modules = BTreeMap::new();
    modules.insert(
        "package::util".to_owned(),
        "fn f() -> f32 { return 1.0; }".to_owned(),
    );
    modules.insert(
        "util.wesl".to_owned(),
        "fn f() -> f32 { return 2.0; }".to_owned(),
    );
    modules.insert(
        "package::main".to_owned(),
        "import package::util::f; @fragment fn fs_main() -> @location(0) vec4<f32> { return vec4<f32>(f()); }".to_owned(),
    );
    let err = compile_wesl_virtual(
        "package::main",
        &modules,
        &CompileOptions::new().with_targets(TargetMask::WGSL),
    )
    .expect_err("duplicate normalized module keys must fail");
    assert!(
        matches!(err, CompileError::Wesl(ref m) if m.contains("duplicate")),
        "expected duplicate WESL error, got: {err}"
    );
}

#[test]
fn agsl_bounded_for_loops_emit_exact_trip_counts_not_4096() {
    let wgsl = r#"
struct U { iResolution: vec2<f32>, uLimit: i32, };
@group(0) @binding(0) var<uniform> u: U;

@fragment
fn fs_main(@builtin(position) pos: vec4<f32>) -> @location(0) vec4<f32> {
    var acc: f32 = 0.0;
    // Ascending step 1 inside conditional block (matches raymarching pattern)
    if (pos.x >= 0.0) {
        for (var i: i32 = 0; i < 22; i = i + 1) {
            acc = acc + f32(i) * 0.01;
            if (acc > 0.5) { break; }
        }
    }
    // Nested loops (re-initialized inner loop var) + step 2 inclusive + descending
    for (var y: i32 = 0; y <= 6; y = y + 2) {
        for (var x: i32 = 10; x > 0; x = x - 3) {
            acc = acc + f32(x + y) * 0.001;
        }
    }
    // Dynamic uniform bound must conservatively keep 4096 cap
    for (var k: i32 = 0; k < u.uLimit; k = k + 1) {
        acc = acc + 0.001;
    }
    // Induction variable mutated in body must conservatively keep 4096 cap
    for (var m: i32 = 0; m < 10; m = m + 1) {
        if (pos.y > 10.0) { m = m - 1; }
        acc = acc + 0.001;
    }
    return vec4<f32>(acc, 0.0, 0.0, 1.0);
}
"#;
    let compiled = compile_wgsl(
        wgsl,
        &CompileOptions::new().with_targets(TargetMask::SKSL | TargetMask::GLSL_ES300),
    )
    .expect("compile bounded loops");
    for lang in [ShaderLanguage::Sksl, ShaderLanguage::GlslEs300] {
        let code = compiled.source.for_language(lang).expect("target code");
        assert!(
            code.contains("< 22;"),
            "{} must emit tight bound `< 22;`:\n{code}",
            lang.as_str()
        );
        assert!(
            code.contains("< 4;"),
            "{} must emit tight bound `< 4;` for both `0..=6 step 2` and `10..0 step -3`:\n{code}",
            lang.as_str()
        );
        assert_eq!(
            code.matches("< 4096;").count(),
            2,
            "{} must fall back to 4096 only for the dynamic and body-mutated loops:\n{code}",
            lang.as_str()
        );
    }
}

#[test]
fn agsl_loop_bound_falls_back_on_hoisted_loads_and_i32_min_negation() {
    let wgsl = r#"
@fragment
fn fs_main(@builtin(position) pos: vec4<f32>) -> @location(0) vec4<f32> {
    var acc: f32 = 0.0;
    // 1. Hoisted guard load: `snap` is baked before the loop and stays 0 forever.
    var i: i32 = 0;
    let snap_guard = i;
    loop {
        if (snap_guard >= 10) { break; }
        acc = acc + 0.01;
        if (acc > 0.5) { break; }
        continuing {
            i = i + 1;
        }
    }
    // 2. Hoisted step load: `snap_step` stays 0 so `j` stays 1 forever.
    var j: i32 = 0;
    let snap_step = j;
    loop {
        if (j >= 10) { break; }
        acc = acc + 0.01;
        if (acc > 1.0) { break; }
        continuing {
            j = snap_step + 1;
        }
    }
    // 3. `-i32::MIN` wraps in 32-bit two's complement; must not emit `< 0;`.
    let min_i32: i32 = -2147483647 - 1;
    for (var k: i32 = 0; k > -min_i32; k = k - 1) {
        acc = acc + 0.001;
        if (acc > 1.5) { break; }
    }
    return vec4<f32>(acc, pos.x * 0.0, 0.0, 1.0);
}
"#;
    let compiled = compile_wgsl(
        wgsl,
        &CompileOptions::new().with_targets(TargetMask::SKSL | TargetMask::GLSL_ES300),
    )
    .expect("compile hoisted load and i32::MIN negation loops");
    for lang in [ShaderLanguage::Sksl, ShaderLanguage::GlslEs300] {
        let code = compiled.source.for_language(lang).expect("target code");
        assert!(
            !code.contains("< 0;"),
            "{} must never emit `< 0;` on negated i32::MIN:\n{code}",
            lang.as_str()
        );
        assert!(
            !code.contains("< 10;"),
            "{} must not underestimate loops with hoisted loads:\n{code}",
            lang.as_str()
        );
        assert_eq!(
            code.matches("< 4096;").count(),
            3,
            "{} must fall back to 4096 for all 3 unsound loops:\n{code}",
            lang.as_str()
        );
    }
}
