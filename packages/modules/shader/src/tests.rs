use super::*;
use nativeview_store::{ChangeSet, FlatResource, NodeStore, ValidatedWords};

#[test]
fn shader_uniforms_canonical_sort_sanitize_and_roundtrip() {
    let uniforms = ShaderUniforms::new()
        .with_float("uZeta", f32::NAN)
        .with_vec2("uCenter", [0.25, f32::INFINITY])
        .with_vec3("uDir", [1.0, -0.0, 0.5])
        .with_vec4("uRect", [0.0, 1.0, 2.0, f32::NEG_INFINITY])
        .with_color("uTint", ColorRgba::rgba(12, 34, 56, 200))
        .with_int("uMode", -7)
        .with_float("uAlpha", 0.75);

    assert_eq!(uniforms.len(), 7);
    assert_eq!(uniforms.get("uZeta"), Some(ShaderUniformValue::Float(0.0)));
    assert_eq!(
        uniforms.get("uCenter"),
        Some(ShaderUniformValue::Vec2([0.25, 0.0]))
    );
    assert_eq!(
        uniforms.get("uDir"),
        Some(ShaderUniformValue::Vec3([1.0, 0.0, 0.5]))
    );
    assert_eq!(
        uniforms.get("uRect"),
        Some(ShaderUniformValue::Vec4([0.0, 1.0, 2.0, 0.0]))
    );
    assert_eq!(
        uniforms.get("uTint"),
        Some(ShaderUniformValue::Color(ColorRgba::rgba(12, 34, 56, 200)))
    );
    assert_eq!(uniforms.get("uMode"), Some(ShaderUniformValue::Int(-7)));

    // Order independence: inserting in reverse yields identical flat words & hash.
    let reversed = ShaderUniforms::new()
        .with_float("uAlpha", 0.75)
        .with_int("uMode", -7)
        .with_color("uTint", ColorRgba::rgba(12, 34, 56, 200))
        .with_vec4("uRect", [0.0, 1.0, 2.0, 0.0])
        .with_vec3("uDir", [1.0, 0.0, 0.5])
        .with_vec2("uCenter", [0.25, 0.0])
        .with_float("uZeta", 0.0);

    let (mut w1, mut w2) = (Vec::new(), Vec::new());
    assert!(uniforms.write_words(&mut w1));
    assert!(reversed.write_words(&mut w2));
    assert_eq!(w1, w2);

    let vw = ValidatedWords::<ShaderUniforms>::try_new(&w1).expect("valid uniforms");
    let view = ShaderUniforms::view(vw);
    assert_eq!(view.len(), 7);
    assert_eq!(view.to_owned(), uniforms);
    assert_eq!(view.get("uMode"), Some(ShaderUniformValue::Int(-7)));
    assert_eq!(
        view.get_by_hash(UniformNameHash::of("uAlpha")),
        Some(ShaderUniformValue::Float(0.75))
    );
    assert_eq!(
        view.get_by_hash_and_name(UniformNameHash::of("uAlpha"), "uAlpha"),
        Some(ShaderUniformValue::Float(0.75))
    );
    assert_eq!(
        view.get_by_hash_and_name(UniformNameHash::of("uAlpha"), "uWrongName"),
        None
    );
    assert_eq!(view.get("uMissing"), None);
}

#[test]
fn shader_uniforms_validation_rejects_malformed_spoofed_and_neg_zero_inputs() {
    let mut full = ShaderUniforms::new();
    for i in 0..MAX_SHADER_UNIFORMS {
        assert!(full.set(format!("uVar{i}"), ShaderUniformValue::Int(i as i32)));
    }
    assert!(!full.set("uOverflow", ShaderUniformValue::Float(1.0)));
    assert!(!full.set("", ShaderUniformValue::Float(1.0)));
    assert!(!full.set("1bad", ShaderUniformValue::Float(1.0)));
    assert!(!full.set("bad-name", ShaderUniformValue::Float(1.0)));

    // Fallible builder methods report invalid name & overflow cleanly.
    assert!(ShaderUniforms::new().try_with_float("bad-name", 1.0).is_none());
    assert!(full.clone().try_with_int("uOverflow", 99).is_none());
    assert!(
        ShaderView::default()
            .try_uniform("1bad", ShaderUniformValue::Float(1.0))
            .is_none()
    );

    let mut words = Vec::new();
    assert!(full.write_words(&mut words));
    assert!(ShaderUniforms::validate(&words));

    // Spoofed hash rejected.
    let mut spoofed = words.clone();
    spoofed[0] ^= 1;
    assert!(!ShaderUniforms::validate(&spoofed));

    // Truncated rejected.
    for cut in 0..words.len() {
        assert!(!ShaderUniforms::validate(&words[..cut]), "cut={cut}");
    }

    // Trailing word rejected.
    let mut trailing = words.clone();
    trailing.push(0);
    assert!(!ShaderUniforms::validate(&trailing));

    // Non-finite float AND -0.0 (0x8000_0000) injected on wire rejected even with matching hash.
    let u = ShaderUniforms::new().with_float("uSpeed", 1.0);
    for bad_bits in [
        f32::NAN.to_bits(),
        f32::INFINITY.to_bits(),
        f32::NEG_INFINITY.to_bits(),
        (-0.0_f32).to_bits(),
    ] {
        let mut bad_f = Vec::new();
        assert!(u.write_words(&mut bad_f));
        bad_f[6] = bad_bits;
        let recomputed = nativeview_hash::xxh64_words(&bad_f[2..], ShaderUniforms::KIND.0);
        bad_f[0] = recomputed as u32;
        bad_f[1] = (recomputed >> 32) as u32;
        assert!(
            !ShaderUniforms::validate(&bad_f),
            "wire float bits 0x{bad_bits:08x} must be rejected"
        );
    }
}

#[test]
fn shader_source_comment_aware_validation_and_entry_point_boundaries() {
    // Unbalanced delimiters inside // and /* */ comments are valid.
    let with_comments = r#"
        // range [0, 1) and smiley :) { not an open brace
        /* block comment with ( and { and :) */
        half4 main(float2 p) { return half4(1.0); }
    "#;
    assert_eq!(validate_shader_text(ShaderLanguage::Sksl, with_comments), Ok(()));

    // WGSL supports nested /* /* */ */ block comments.
    let wgsl_nested = r#"
        /* outer /* inner ( { */ still in comment :) */
        @fragment
        fn fs_main() -> @location(0) vec4<f32> { return vec4<f32>(1.0); }
    "#;
    assert_eq!(validate_shader_text(ShaderLanguage::Wgsl, wgsl_nested), Ok(()));

    // Unterminated block comment rejected (including unterminated nested WGSL comment).
    assert_eq!(
        validate_shader_text(
            ShaderLanguage::Wgsl,
            "/* outer /* inner */ @fragment fn fs_main() {}"
        ),
        Err(ShaderValidationError::UnbalancedDelimiters)
    );
    assert_eq!(
        validate_shader_text(ShaderLanguage::Sksl, "/* unterminated half4 main() {}"),
        Err(ShaderValidationError::UnbalancedDelimiters)
    );

    // Entry-point tokens inside comments or as substrings of other identifiers must NOT pass.
    assert_eq!(
        validate_shader_text(
            ShaderLanguage::Sksl,
            "// half4 main(float2 p) {}\nhalf4 domain(float2 p) { return half4(1.0); }"
        ),
        Err(ShaderValidationError::MissingEntryPoint)
    );
    assert_eq!(
        validate_shader_text(
            ShaderLanguage::GlslEs300,
            "/* void main() {} */ void main_helper() {}"
        ),
        Err(ShaderValidationError::MissingEntryPoint)
    );
    assert_eq!(
        validate_shader_text(
            ShaderLanguage::Wgsl,
            "// @fragment\nfn helper() -> f32 { return 1.0; }"
        ),
        Err(ShaderValidationError::MissingEntryPoint)
    );
    assert_eq!(
        validate_shader_text(
            ShaderLanguage::Msl,
            "// [[stitchable]]\nhalf4 fragment_helper(float2 p) { return half4(1.0h); }"
        ),
        Err(ShaderValidationError::MissingEntryPoint)
    );
    assert_eq!(
        validate_shader_text(
            ShaderLanguage::Msl,
            "fragment half4 my_frag(float2 p) { return half4(1.0h); }"
        ),
        Ok(())
    );

    // Control char inside comments is still rejected.
    assert_eq!(
        validate_shader_text(ShaderLanguage::Sksl, "// \0\nhalf4 main(float2 p) {}"),
        Err(ShaderValidationError::DisallowedControlChar)
    );
}

#[test]
fn shader_source_roundtrip() {
    let src = ShaderSource::sksl("half4 main(float2 p) { return half4(1.0); }")
        .with_glsl_es300("#version 300 es\nvoid main() {}")
        .with_wgsl("@fragment fn fs_main() -> @location(0) vec4<f32> { return vec4<f32>(1.0); }")
        .with_msl("[[stitchable]] half4 f(float2 p) { return half4(1.0h); }");

    let mut words = Vec::new();
    assert!(src.write_words(&mut words));
    let vw = ValidatedWords::<ShaderSource>::try_new(&words).expect("valid source");
    let view = ShaderSource::view(vw);
    assert_eq!(view.to_owned(), src);
    assert!(view.sksl().is_some());
    assert!(view.glsl_es300().is_some());
    assert!(view.wgsl().is_some());
    assert!(view.msl().is_some());

    let mut scratch = Vec::new();
    assert!(!ShaderSource::new().write_words(&mut scratch));
    assert!(!ShaderSource::sksl("   ").write_words(&mut scratch));
    assert!(
        !ShaderSource::sksl("half4 main(float2 p) { return half4(1.0);").write_words(&mut scratch)
    );
    assert!(
        !ShaderSource::sksl("half4 main(float2 p) { return half4(1.0);\0 }")
            .write_words(&mut scratch)
    );
    assert!(!ShaderSource::sksl("half4 helper() { return half4(1.0); }").write_words(&mut scratch));
}

#[test]
fn all_builtin_presets_lower_to_all_four_targets_and_pack_wgsl_uniforms() {
    let custom_u = ShaderUniforms::new()
        .with_color("uColorA", ColorRgba::rgb(255, 0, 0))
        .with_float("uSpeed", 2.0)
        .with_float("uIntensity", 1.5)
        .with_vec2("uCenter", [0.25, 0.75]);
    let mut uwords = Vec::new();
    assert!(custom_u.write_words(&mut uwords));
    let uvw = ValidatedWords::<ShaderUniforms>::try_new(&uwords).expect("valid");
    let uview = ShaderUniforms::view(uvw);

    for preset in ShaderPreset::BUILTINS {
        for lang in [
            ShaderLanguage::Sksl,
            ShaderLanguage::GlslEs300,
            ShaderLanguage::Wgsl,
            ShaderLanguage::Msl,
        ] {
            let lowered = lower_preset(preset, lang).expect("built-in lowers");
            validate_shader_text(lang, lowered).expect("lowered source must pass validation");
        }
        let expected_size = preset_wgsl_uniform_size(preset).expect("wgsl size");
        assert_eq!(
            expected_size % 16,
            0,
            "WGSL uniform buffer for {preset:?} must be 16-byte aligned"
        );
        assert!(expected_size <= MAX_WGSL_PRESET_UNIFORM_BYTES);

        let mut buf = [0xAAu8; MAX_WGSL_PRESET_UNIFORM_BYTES];
        let written =
            pack_preset_wgsl_uniforms(preset, 320.0, 240.0, 1.5, Some(uview), &mut buf)
                .expect("packed");
        assert_eq!(written, expected_size);
        assert_eq!(f32::from_le_bytes(buf[0..4].try_into().unwrap()), 320.0);
        assert_eq!(f32::from_le_bytes(buf[4..8].try_into().unwrap()), 240.0);
        assert_eq!(f32::from_le_bytes(buf[8..12].try_into().unwrap()), 1.5);
        // Undersized buffer rejected cleanly.
        assert!(
            pack_preset_wgsl_uniforms(preset, 320.0, 240.0, 1.5, None, &mut buf[..expected_size - 1])
                .is_none()
        );

        let px_a = eval_preset_rgba(preset, 0.15, 0.25, 0.4, None);
        let px_b = eval_preset_rgba(preset, 0.85, 0.75, 0.4, None);
        assert_eq!(px_a[3], 255);
        assert_eq!(px_b[3], 255);
    }
    assert!(lower_preset(ShaderPreset::Custom, ShaderLanguage::Sksl).is_none());
    assert!(preset_wgsl_uniform_size(ShaderPreset::Custom).is_none());
    let mut buf = [0u8; MAX_WGSL_PRESET_UNIFORM_BYTES];
    assert!(pack_preset_wgsl_uniforms(ShaderPreset::Custom, 10.0, 10.0, 0.0, None, &mut buf).is_none());
}

#[test]
fn shader_table_and_view_builder_roundtrip_in_node_store() {
    let mut store = NodeStore::new();
    let mut tx = store.tx();
    let node = ShaderView::preset(ShaderPreset::AuroraGlow)
        .uniform_float("uIntensity", 1.1)
        .uniform_color("uPrimary", ColorRgba::rgb(0, 255, 180))
        .time_s(1.25)
        .animate(true)
        .clip_to_bounds(true)
        .create(&mut tx);
    tx.set_children(NodeId::ROOT, &[node]);
    tx.commit_into(&mut ChangeSet::default());

    let row = store.try_row::<Shader>(node).expect("shader row");
    assert_eq!(row.preset(), ShaderPreset::AuroraGlow);
    assert_eq!(row.time_s(), 1.25);
    let flags = ShaderFlags(row.shader_flags());
    assert!(flags.animate());
    assert!(flags.clip_to_bounds());
    assert!(!flags.paused());
    assert!(flags.is_running());

    let uview = store
        .resource::<ShaderUniforms>(row.uniforms())
        .expect("uniforms resource");
    assert_eq!(uview.len(), 2);
    assert_eq!(uview.get("uIntensity"), Some(ShaderUniformValue::Float(1.1)));
}
