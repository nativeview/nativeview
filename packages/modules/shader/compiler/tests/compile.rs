use std::collections::BTreeMap;

use nativeview_abi::ColorRgba;
use nativeview_shader::{
    Shader, ShaderLanguage, ShaderPreset, ShaderSource, ShaderUniforms, ShaderView, lower_preset,
};
use nativeview_shader_compiler::{
    CompileError, CompileOptions, TargetMask, UniformFieldKind, compile_wesl_virtual, compile_wgsl,
};
use nativeview_store::{ChangeSet, FlatResource, NodeId, NodeStore};

const SIMPLE_SHADER: &str = r#"
struct Uniforms {
    iResolution: vec2<f32>,
    iTime: f32,
    iScale: f32,
    uTint: vec4<f32>,
    uGain: f32,
    uMode: i32,
};

@group(0) @binding(0) var<uniform> u: Uniforms;

@fragment
fn fs_main(@builtin(position) pos: vec4<f32>) -> @location(0) vec4<f32> {
    let uv = pos.xy / max(u.iResolution, vec2<f32>(1.0));
    let boost = select(0.0, 0.25, u.uMode == 2 && u.iScale == 1.0);
    let r = clamp(u.uTint.r * u.uGain + boost, 0.0, 1.0);
    let g = clamp(uv.x, 0.0, 1.0);
    let b = clamp(u.iTime * 0.5, 0.0, 1.0);
    return vec4<f32>(r, g, b, 1.0);
}
"#;

#[test]
fn compile_wgsl_all_six_targets_validates_and_interns_in_nodestore() {
    let compiled = compile_wgsl(SIMPLE_SHADER, &CompileOptions::default())
        .expect("simple shader must compile to all 6 targets");

    for lang in [
        ShaderLanguage::Sksl,
        ShaderLanguage::GlslEs300,
        ShaderLanguage::Wgsl,
        ShaderLanguage::Msl,
        ShaderLanguage::Hlsl,
        ShaderLanguage::Spirv,
    ] {
        assert!(
            compiled.source.has_language(lang),
            "missing target {}",
            lang.as_str()
        );
    }

    // Verify FlatResource wire encoding + validation + NodeStore interning roundtrip.
    let mut words = Vec::new();
    assert!(compiled.source.write_words(&mut words));
    assert!(ShaderSource::validate(&words));

    let mut store = NodeStore::new();
    let mut tx = store.tx();
    let node = ShaderView::custom(compiled.source.clone()).create(&mut tx);
    tx.set_children(NodeId::ROOT, &[node]);
    tx.commit_into(&mut ChangeSet::default());

    let row = store.try_row::<Shader>(node).expect("shader row");
    let view = store
        .resource::<ShaderSource>(row.source())
        .expect("interned ShaderSource");
    assert!(view.sksl().is_some());
    assert!(view.glsl_es300().is_some());
    assert!(view.wgsl().is_some());
    assert!(view.msl().is_some());
    assert!(view.hlsl().is_some());
    assert!(view.spirv_words().is_some());

    // Verify reflection accuracy and exact std140 layout.
    let refl = &compiled.reflection;
    assert_eq!(refl.entry_point, "fs_main");
    assert_eq!(refl.uniform_struct_name.as_deref(), Some("Uniforms"));
    assert_eq!(refl.uniform_binding_name.as_deref(), Some("u"));
    assert!(refl.uses_resolution);
    assert!(refl.uses_time);
    assert!(refl.uses_scale);
    assert_eq!(refl.fields.len(), 6);
    assert_eq!(refl.fields[0].name, "iResolution");
    assert_eq!(refl.fields[0].offset_bytes, 0);
    assert_eq!(refl.fields[0].size_bytes, 8);
    assert!(refl.fields[0].is_builtin);
    assert_eq!(refl.fields[1].name, "iTime");
    assert_eq!(refl.fields[1].offset_bytes, 8);
    assert!(refl.fields[1].is_builtin);
    assert_eq!(refl.fields[2].name, "iScale");
    assert_eq!(refl.fields[2].offset_bytes, 12);
    assert!(refl.fields[2].is_builtin);
    assert_eq!(refl.fields[3].name, "uTint");
    assert_eq!(refl.fields[3].kind, UniformFieldKind::Vec4);
    assert_eq!(refl.fields[3].offset_bytes, 16);
    assert!(!refl.fields[3].is_builtin);
    assert_eq!(refl.fields[4].name, "uGain");
    assert_eq!(refl.fields[4].offset_bytes, 32);
    assert_eq!(refl.fields[5].name, "uMode");
    assert_eq!(refl.fields[5].kind, UniformFieldKind::Int);
    assert_eq!(refl.fields[5].offset_bytes, 36);
    assert_eq!(refl.std140_size_bytes, 48);

    // Verify SkSL & GLSL ES 3.00 coordinate & uniform flattening conventions.
    let sksl = compiled
        .source
        .for_language(ShaderLanguage::Sksl)
        .expect("sksl");
    assert!(sksl.contains("uniform float2 iResolution;"));
    assert!(sksl.contains("uniform float iTime;"));
    assert!(sksl.contains("uniform float iScale;"));
    assert!(sksl.contains("uniform float4 uTint;"));
    assert!(sksl.contains("uniform int uMode;"));
    assert!(sksl.contains("half4 main(float2 fragCoord)"));

    let glsl = compiled
        .source
        .for_language(ShaderLanguage::GlslEs300)
        .expect("glsl");
    assert!(glsl.starts_with("#version 300 es\nprecision highp float;\n"));
    assert!(glsl.contains("out vec4 fragColor;"));
    assert!(glsl.contains("uniform vec2 iResolution;"));
    assert!(glsl.contains("vec2 _nv_fragCoord = vec2(gl_FragCoord.x, iResolution.y - gl_FragCoord.y);"));
}

#[test]
fn target_mask_subset_emits_only_selected_targets() {
    let opts = CompileOptions::new().with_targets(TargetMask::SKSL | TargetMask::MSL);
    let compiled = compile_wgsl(SIMPLE_SHADER, &opts).expect("subset compile");

    assert!(compiled.source.has_language(ShaderLanguage::Sksl));
    assert!(compiled.source.has_language(ShaderLanguage::Msl));
    assert!(!compiled.source.has_language(ShaderLanguage::GlslEs300));
    assert!(!compiled.source.has_language(ShaderLanguage::Wgsl));
    assert!(!compiled.source.has_language(ShaderLanguage::Hlsl));
    assert!(!compiled.source.has_language(ShaderLanguage::Spirv));
}

#[test]
fn pack_std140_writes_exact_bytes_for_all_types_and_sanitizes() {
    let wgsl = r#"
struct U {
    iResolution: vec2<f32>,
    iTime: f32,
    iScale: f32,
    uVec3: vec3<f32>,
    uFloat: f32,
    uTint: vec4<f32>,
    uPair: vec2<f32>,
    uSigned: i32,
    uUnsigned: u32,
};
@group(0) @binding(0) var<uniform> u: U;
@fragment
fn fs_main() -> @location(0) vec4<f32> {
    return vec4<f32>(u.uVec3 + u.uTint.rgb + vec3<f32>(u.uFloat, u.uPair.x, f32(u.uSigned + i32(u.uUnsigned))), 1.0);
}
"#;
    let compiled = compile_wgsl(wgsl, &CompileOptions::new().with_targets(TargetMask::WGSL))
        .expect("compile");
    let refl = &compiled.reflection;
    assert_eq!(refl.std140_size_bytes, 64);

    let uniforms = ShaderUniforms::new()
        .with_vec3("uVec3", [0.25, 0.5, 0.75])
        .with_float("uFloat", 2.5)
        .with_color("uTint", ColorRgba::rgba(255, 0, 128, 255))
        .with_vec2("uPair", [1.5, -3.0])
        .with_int("uSigned", -7)
        .with_int("uUnsigned", 42);
    let mut u_words = Vec::new();
    assert!(uniforms.write_words(&mut u_words));
    let validated = nativeview_store::ValidatedWords::<ShaderUniforms>::try_new(&u_words)
        .expect("valid uniform words");
    let uview = ShaderUniforms::view(validated);

    let mut short = [0u8; 32];
    assert_eq!(refl.pack_std140(100.0, 200.0, 1.5, 2.0, Some(uview), &mut short), 0);

    let mut buf = [0xAAu8; 64];
    let written = refl.pack_std140(100.0, 200.0, f32::NAN, -1.0, Some(uview), &mut buf);
    assert_eq!(written, 64);

    let read_f32 = |off: usize| f32::from_le_bytes([buf[off], buf[off + 1], buf[off + 2], buf[off + 3]]);
    let read_i32 = |off: usize| i32::from_le_bytes([buf[off], buf[off + 1], buf[off + 2], buf[off + 3]]);
    let read_u32 = |off: usize| u32::from_le_bytes([buf[off], buf[off + 1], buf[off + 2], buf[off + 3]]);

    assert_eq!(read_f32(0), 100.0);
    assert_eq!(read_f32(4), 200.0);
    assert_eq!(read_f32(8), 0.0); // NaN sanitized to 0.0
    assert_eq!(read_f32(12), 1.0); // negative scale defaults to 1.0
    assert_eq!(read_f32(16), 0.25);
    assert_eq!(read_f32(20), 0.5);
    assert_eq!(read_f32(24), 0.75);
    assert_eq!(read_f32(28), 2.5);
    assert_eq!(read_f32(32), 1.0);
    assert_eq!(read_f32(36), 0.0);
    assert!((read_f32(40) - (128.0 / 255.0)).abs() < 1e-6);
    assert_eq!(read_f32(44), 1.0);
    assert_eq!(read_f32(48), 1.5);
    assert_eq!(read_f32(52), -3.0);
    assert_eq!(read_i32(56), -7);
    assert_eq!(read_u32(60), 42);
}

#[test]
fn compile_all_builtin_preset_wgsl_shaders_to_all_six_targets() {
    for preset in ShaderPreset::BUILTINS {
        let wgsl = lower_preset(preset, ShaderLanguage::Wgsl).expect("preset wgsl");
        let compiled = compile_wgsl(wgsl, &CompileOptions::default())
            .unwrap_or_else(|e| panic!("preset {preset:?} failed: {e}"));
        assert!(compiled.source.has_language(ShaderLanguage::Sksl));
        assert!(compiled.source.has_language(ShaderLanguage::GlslEs300));
        assert!(compiled.source.has_language(ShaderLanguage::Wgsl));
        assert!(compiled.source.has_language(ShaderLanguage::Msl));
        assert!(compiled.source.has_language(ShaderLanguage::Hlsl));
        assert!(compiled.source.has_language(ShaderLanguage::Spirv));
        assert!(compiled.reflection.uses_resolution);
        assert!(compiled.reflection.uses_time);
        // Unused explicit `_pad0` fields in WGSL presets must NOT pollute SkSL/GLSL uniforms.
        let sksl = compiled.source.for_language(ShaderLanguage::Sksl).expect("sksl");
        assert!(!sksl.contains("_pad0"), "preset {preset:?} leaked _pad0 into SkSL");
    }
}

#[test]
fn compile_wesl_virtual_with_imports_and_conditional_features() {
    let mut modules = BTreeMap::new();
    modules.insert(
        "package::palette".to_owned(),
        r#"
fn accent(t: f32) -> vec3<f32> {
    @if(warm_theme)
    return vec3<f32>(0.9, clamp(t, 0.0, 1.0), 0.2);
    @if(!warm_theme)
    return vec3<f32>(0.2, clamp(t, 0.0, 1.0), 0.9);
}
"#
        .to_owned(),
    );
    modules.insert(
        "package::main".to_owned(),
        r#"
import package::palette::accent;

struct Uniforms {
    iResolution: vec2<f32>,
    iTime: f32,
};
@group(0) @binding(0) var<uniform> u: Uniforms;

@fragment
fn render_fx(@builtin(position) pos: vec4<f32>) -> @location(0) vec4<f32> {
    let uv = pos.xy / max(u.iResolution, vec2<f32>(1.0));
    let c = accent(uv.x + u.iTime * 0.1);
    return vec4<f32>(c, 1.0);
}
"#
        .to_owned(),
    );

    let warm = compile_wesl_virtual(
        "package::main",
        &modules,
        &CompileOptions::new().with_feature("warm_theme", true),
    )
    .expect("warm wesl compile");

    let cool = compile_wesl_virtual(
        "package::main",
        &modules,
        &CompileOptions::new().with_feature("warm_theme", false),
    )
    .expect("cool wesl compile");

    assert_ne!(warm.wgsl_resolved, cool.wgsl_resolved);
    assert!(warm.wgsl_resolved.contains("0.9"));
    assert!(cool.wgsl_resolved.contains("0.2"));
    // Non-standard WGSL entry point `render_fx` still produces valid HLSL (`fs_main`)!
    let hlsl = warm.source.for_language(ShaderLanguage::Hlsl).expect("hlsl");
    assert!(hlsl.contains("fs_main"));
}

#[test]
fn compile_complex_shader_all_builtins_loops_branches_structs_and_keyword_sanitization() {
    let wgsl = r#"
struct Uniforms {
    iResolution: vec2<f32>,
    iTime: f32,
    uBias: vec2<f32>,
    uWeights: vec3<f32>,
    uTint: vec4<f32>,
    uMode: i32,
    uSteps: i32,
};
@group(0) @binding(0) var<uniform> u: Uniforms;

struct Pair {
    a: f32,
    b: f32,
};

fn add_to(acc: ptr<function, f32>, delta: f32) {
    *acc = *acc + delta;
}

fn sample(v: vec2<f32>, half: f32) -> Pair {
    let m = mat2x2<f32>(1.0, 0.0, 0.0, 1.0);
    let p = m * v;
    let rem = p.x % 1.0;
    let w = fma(sin(rem), cos(p.y), half);
    return Pair(saturate(w), fract(abs(p.y)));
}

struct FragIn {
    @builtin(position) pos: vec4<f32>,
};

struct FragOut {
    @location(0) color: vec4<f32>,
};

@fragment
fn custom_entry(input: FragIn) -> FragOut {
    let res = max(u.iResolution, vec2<f32>(1.0));
    let uv = input.pos.xy / res;
    let uBias = uv + u.uBias;
    let pr = sample(uBias, 0.25);

    var acc: f32 = 0.0;
    for (var i: i32 = 0; i < 6; i = i + 1) {
        if (i == 2) {
            continue;
        }
        if (i > 4) {
            break;
        }
        add_to(&acc, 0.1 * f32(i));
    }

    var mode_scale: f32 = 1.0;
    switch (u.uMode) {
        case 0, 1: {
            mode_scale = 0.5;
        }
        case 2: {
            mode_scale = 0.75;
        }
        default: {
            mode_scale = 1.0;
        }
    }

    let arr = array<f32, 3>(0.2, 0.5, 0.8);
    let trig = sin(uv.x) + cos(uv.y) + tan(uv.x * 0.5) + asin(0.25) + acos(0.25)
        + atan(0.5) + atan2(uv.y, uv.x + 0.1) + sinh(0.2) + cosh(0.2) + tanh(0.2);
    let exp_log = exp(-uv.x) + exp2(0.5) + log(1.5) + log2(2.0) + pow(2.0, 0.5)
        + sqrt(1.0 + uv.x) + inverseSqrt(1.0 + uv.y);
    let rounding = abs(-0.3) + sign(uv.x - 0.5) + floor(uv.x * 3.0) + ceil(uv.y * 3.0)
        + round(uv.x * 2.0) + trunc(uv.y * 2.0) + fract(uv.x * 4.0);
    let geom = length(uv) + distance(uv, vec2<f32>(0.5)) + dot(u.uWeights, vec3<f32>(0.3, 0.3, 0.4))
        + cross(vec3<f32>(1.0, 0.0, 0.0), vec3<f32>(0.0, 1.0, 0.0)).z
        + length(normalize(vec3<f32>(1.0, 2.0, 3.0)))
        + reflect(vec2<f32>(0.0, -1.0), vec2<f32>(0.0, 1.0)).y
        + refract(vec2<f32>(0.0, -1.0), vec2<f32>(0.0, 1.0), 0.75).y
        + radians(45.0) + degrees(0.5);
    let cond_all = all(uv < vec2<f32>(2.0, 2.0));
    let cond_any = any(uv > vec2<f32>(0.0, 0.0));
    let mix_v = mix(arr[0], arr[2], smoothstep(0.0, 1.0, step(0.1, uv.x)));
    let chosen = select(0.1, 0.9, cond_all && cond_any);
    let total = saturate((trig + exp_log + rounding + geom) * 0.01 + acc + pr.a * mode_scale + mix_v * chosen);
    let rgb = clamp(u.uTint.rgb * total + vec3<f32>(f32(u.uSteps) * 0.01), vec3<f32>(0.0), vec3<f32>(1.0));
    return FragOut(vec4<f32>(rgb, 1.0));
}
"#;

    let compiled = compile_wgsl(wgsl, &CompileOptions::default())
        .expect("complex shader must compile cleanly to all 6 targets");
    assert_eq!(compiled.reflection.entry_point, "custom_entry");
    let sksl = compiled.source.for_language(ShaderLanguage::Sksl).expect("sksl");
    assert!(
        sksl.contains("floor(abs(") && !sksl.contains("mod("),
        "float % must lower to truncated remainder (not mod) in SkSL:\n{sksl}"
    );
    assert!(sksl.contains("atan("), "atan2 must lower to atan(y, x) in SkSL");
    assert!(!sksl.contains("atan2("), "SkSL must not emit atan2");
    assert!(!sksl.contains("switch ("), "SkSL must lower switch to if/else");
}

#[cfg(not(target_arch = "wasm32"))]
#[test]
fn compile_wesl_file_resolves_imports_features_and_exact_dependencies() {
    use nativeview_shader_compiler::compile_wesl_file;

    let dir = tempfile::tempdir().expect("tempdir");
    let root = dir.path();
    std::fs::create_dir_all(root.join("utils")).expect("mkdir utils");

    let helper_path = root.join("utils").join("color.wesl");
    std::fs::write(
        &helper_path,
        r#"
fn tint(uv: vec2<f32>) -> vec3<f32> {
    @if(invert_g)
    return vec3<f32>(uv.x, 1.0 - uv.y, 0.5);
    @if(!invert_g)
    return vec3<f32>(uv.x, uv.y, 0.5);
}
"#,
    )
    .expect("write helper");

    let entry_path = root.join("card.wesl");
    std::fs::write(
        &entry_path,
        r#"
import package::utils::color::tint;

struct Uniforms {
    iResolution: vec2<f32>,
};
@group(0) @binding(0) var<uniform> u: Uniforms;

@fragment
fn fs_main(@builtin(position) pos: vec4<f32>) -> @location(0) vec4<f32> {
    let uv = pos.xy / max(u.iResolution, vec2<f32>(1.0));
    return vec4<f32>(tint(uv), 1.0);
}
"#,
    )
    .expect("write entry");

    let out = compile_wesl_file(
        &entry_path,
        root,
        &CompileOptions::new().with_feature("invert_g", true),
    )
    .expect("compile_wesl_file");

    assert!(out.compiled.source.has_language(ShaderLanguage::Sksl));
    assert!(out.compiled.source.has_language(ShaderLanguage::Spirv));
    assert_eq!(out.dependencies.len(), 2);
    let canon_entry = std::fs::canonicalize(&entry_path).expect("canon entry");
    let canon_helper = std::fs::canonicalize(&helper_path).expect("canon helper");
    assert!(out.dependencies.contains(&canon_entry));
    assert!(out.dependencies.contains(&canon_helper));
}

#[test]
fn negative_tests_reject_invalid_and_unsupported_shaders() {
    // 1. Empty target mask
    assert!(matches!(
        compile_wgsl(SIMPLE_SHADER, &CompileOptions::new().with_targets(TargetMask::empty())),
        Err(CompileError::EmptyTargetMask)
    ));

    // 2. Syntax error
    assert!(matches!(
        compile_wgsl("@fragment fn fs_main( -> vec4<f32> {", &CompileOptions::default()),
        Err(CompileError::WgslParse(_))
    ));

    // 3. Type mismatch
    let type_mismatch = r#"
@fragment fn fs_main() -> @location(0) vec4<f32> {
    let x: f32 = vec2<f32>(1.0, 2.0);
    return vec4<f32>(x);
}
"#;
    assert!(matches!(
        compile_wgsl(type_mismatch, &CompileOptions::default()),
        Err(CompileError::WgslParse(_) | CompileError::Validation(_))
    ));

    // 4. Missing @fragment entry point (compute shader)
    let compute = r#"
@compute @workgroup_size(1) fn cs_main() {}
"#;
    assert!(matches!(
        compile_wgsl(compute, &CompileOptions::default()),
        Err(CompileError::UnsupportedContract(_))
    ));

    // 5. Multiple @fragment entry points
    let multi_frag = r#"
@fragment fn a() -> @location(0) vec4<f32> { return vec4<f32>(1.0); }
@fragment fn b() -> @location(0) vec4<f32> { return vec4<f32>(0.0); }
"#;
    assert!(matches!(
        compile_wgsl(multi_frag, &CompileOptions::default()),
        Err(CompileError::UnsupportedContract(_))
    ));

    // 6. Unsupported texture binding
    let tex_shader = r#"
@group(0) @binding(0) var t: texture_2d<f32>;
@fragment fn fs_main() -> @location(0) vec4<f32> {
    _ = textureDimensions(t);
    return vec4<f32>(1.0);
}
"#;
    assert!(matches!(
        compile_wgsl(tex_shader, &CompileOptions::default()),
        Err(CompileError::UnsupportedContract(_))
    ));

    // 7. Unsupported storage buffer binding
    let storage_shader = r#"
@group(0) @binding(0) var<storage, read> buf: array<f32>;
@fragment fn fs_main() -> @location(0) vec4<f32> {
    return vec4<f32>(buf[0], 0.0, 0.0, 1.0);
}
"#;
    assert!(matches!(
        compile_wgsl(storage_shader, &CompileOptions::default()),
        Err(CompileError::UnsupportedContract(_))
    ));

    // 8. Unsupported matrix uniform field
    let mat_uniform = r#"
struct U { m: mat4x4<f32>, };
@group(0) @binding(0) var<uniform> u: U;
@fragment fn fs_main() -> @location(0) vec4<f32> {
    return u.m[0];
}
"#;
    assert!(matches!(
        compile_wgsl(mat_uniform, &CompileOptions::default()),
        Err(CompileError::UnsupportedContract(_))
    ));

    // 9. Wrong binding index
    let wrong_binding = r#"
struct U { x: f32, };
@group(0) @binding(1) var<uniform> u: U;
@fragment fn fs_main() -> @location(0) vec4<f32> {
    return vec4<f32>(u.x, 0.0, 0.0, 1.0);
}
"#;
    assert!(matches!(
        compile_wgsl(wrong_binding, &CompileOptions::default()),
        Err(CompileError::UnsupportedContract(_))
    ));

    // 10. Unsupported fragment varying input
    let bad_input = r#"
@fragment fn fs_main(@location(0) uv: vec2<f32>) -> @location(0) vec4<f32> {
    return vec4<f32>(uv, 0.0, 1.0);
}
"#;
    assert!(matches!(
        compile_wgsl(bad_input, &CompileOptions::default()),
        Err(CompileError::UnsupportedContract(_))
    ));

    // 11. Missing WESL import
    let mut modules = BTreeMap::new();
    modules.insert(
        "package::main".to_owned(),
        r#"
import package::nonexistent::helper;
@fragment fn fs_main() -> @location(0) vec4<f32> {
    return vec4<f32>(helper(), 0.0, 0.0, 1.0);
}
"#
        .to_owned(),
    );
    assert!(matches!(
        compile_wesl_virtual("package::main", &modules, &CompileOptions::default()),
        Err(CompileError::Wesl(_))
    ));
}

#[test]
fn naga_msl_emits_padded_uniform_struct_matching_apple_metal_reflection() {
    let wgsl = r#"
struct Uniforms {
    iResolution: vec2<f32>,
    iTime: f32,
    uTint: vec4<f32>,
    uGain: f32,
};
@group(0) @binding(0) var<uniform> u: Uniforms;

@fragment
fn fs_main(@builtin(position) pos: vec4<f32>) -> @location(0) vec4<f32> {
    let uv = pos.xy / max(u.iResolution, vec2<f32>(1.0));
    let r = clamp(u.uTint.r * u.uGain, 0.0, 1.0);
    let g = clamp(uv.x, 0.0, 1.0);
    let b = clamp(u.iTime * 0.5, 0.0, 1.0);
    return vec4<f32>(r, g, b, 1.0);
}
"#;
    let compiled = compile_wgsl(wgsl, &CompileOptions::default()).expect("compile padded");
    let msl = compiled.source.for_language(ShaderLanguage::Msl).expect("msl");
    assert!(msl.contains("_pad"), "expected Naga MSL padding member in:\n{msl}");
    assert!(msl.contains("[[buffer(0)]]"), "expected buffer(0) binding in:\n{msl}");
    assert_eq!(compiled.reflection.std140_size_bytes, 48);
    assert_eq!(compiled.reflection.fields[2].name, "uTint");
    assert_eq!(compiled.reflection.fields[2].offset_bytes, 16);
    assert_eq!(compiled.reflection.fields[3].name, "uGain");
    assert_eq!(compiled.reflection.fields[3].offset_bytes, 32);
}
