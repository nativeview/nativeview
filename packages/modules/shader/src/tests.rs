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

    // HLSL accepts `main` or `fs_main` outside comments, rejects comment-only / substring matches.
    assert_eq!(
        validate_shader_text(
            ShaderLanguage::Hlsl,
            "// main() {\n/* fs_main ( */\nfloat4 fs_main(float4 p : SV_Position) : SV_Target { return float4(1,0,0,1); }"
        ),
        Ok(())
    );
    assert_eq!(
        validate_shader_text(
            ShaderLanguage::Hlsl,
            "float4 main(float4 p : SV_Position) : SV_Target { return float4(1.0); }"
        ),
        Ok(())
    );
    assert_eq!(
        validate_shader_text(
            ShaderLanguage::Hlsl,
            "// float4 main() {}\n/* float4 fs_main() {} */\nfloat4 fs_main_helper() { return float4(1.0); }"
        ),
        Err(ShaderValidationError::MissingEntryPoint)
    );
    assert_eq!(
        validate_shader_text(ShaderLanguage::Hlsl, "float4 main() { return float4(1.0);"),
        Err(ShaderValidationError::UnbalancedDelimiters)
    );

    // Binary SPIR-V target rejected cleanly by text validator.
    assert_eq!(
        validate_shader_text(ShaderLanguage::Spirv, "void main() {}"),
        Err(ShaderValidationError::BinaryTargetNotText)
    );

    // Control char inside comments is still rejected.
    assert_eq!(
        validate_shader_text(ShaderLanguage::Sksl, "// \0\nhalf4 main(float2 p) {}"),
        Err(ShaderValidationError::DisallowedControlChar)
    );
}

#[test]
fn shader_source_roundtrip_all_six_targets_and_spirv_validation() {
    let spirv_words: [u32; 7] = [
        SHADER_SPIRV_MAGIC,
        0x0001_0300,
        0x0008_0001,
        0x0000_0007,
        0x0000_0000,
        0x0002_0011,
        0x0000_0001,
    ];
    let src = ShaderSource::sksl("half4 main(float2 p) { return half4(1.0); }")
        .with_glsl_es300("#version 300 es\nvoid main() {}")
        .with_wgsl("@fragment fn fs_main() -> @location(0) vec4<f32> { return vec4<f32>(1.0); }")
        .with_msl("[[stitchable]] half4 f(float2 p) { return half4(1.0h); }")
        .with_hlsl("float4 fs_main(float4 pos : SV_Position) : SV_Target { return float4(1.0, 0.0, 0.0, 1.0); }")
        .with_spirv(spirv_words.to_vec());

    for lang in [
        ShaderLanguage::Sksl,
        ShaderLanguage::GlslEs300,
        ShaderLanguage::Wgsl,
        ShaderLanguage::Msl,
        ShaderLanguage::Hlsl,
        ShaderLanguage::Spirv,
    ] {
        assert!(src.has_language(lang), "expected {lang:?}");
    }
    assert_eq!(src.spirv_words(), Some(spirv_words.as_slice()));
    assert_eq!(src.for_language(ShaderLanguage::Spirv), None);
    assert!(src.for_language(ShaderLanguage::Hlsl).is_some());

    let mut words = Vec::new();
    assert!(src.write_words(&mut words));
    let vw = ValidatedWords::<ShaderSource>::try_new(&words).expect("valid 6-target source");
    let view = ShaderSource::view(vw);
    assert_eq!(words.len(), 90);
    assert_eq!(view.content_hash(), 0xCA10_76BE_EC3A_0C3A);
    assert_eq!(view.to_owned(), src);
    assert!(view.sksl().is_some());
    assert!(view.glsl_es300().is_some());
    assert!(view.wgsl().is_some());
    assert!(view.msl().is_some());
    assert!(view.hlsl().is_some());
    assert_eq!(view.spirv_words(), Some(spirv_words.as_slice()));
    assert_eq!(view.for_language(ShaderLanguage::Hlsl), view.hlsl());
    assert_eq!(view.for_language(ShaderLanguage::Spirv), None);
    for lang in [
        ShaderLanguage::Sksl,
        ShaderLanguage::GlslEs300,
        ShaderLanguage::Wgsl,
        ShaderLanguage::Msl,
        ShaderLanguage::Hlsl,
        ShaderLanguage::Spirv,
    ] {
        assert!(view.has(lang), "view missing {lang:?}");
    }

    // SPIR-V-only source roundtrips cleanly via both `spirv` and `spirv_bytes`.
    let spirv_le_bytes: Vec<u8> = spirv_words.iter().flat_map(|w| w.to_le_bytes()).collect();
    assert_eq!(validate_spirv_words(&spirv_words), Ok(()));
    assert_eq!(validate_spirv_bytes(&spirv_le_bytes), Ok(()));
    let from_bytes = ShaderSource::spirv_bytes(&spirv_le_bytes).expect("valid spirv bytes");
    assert_eq!(from_bytes, ShaderSource::spirv(spirv_words.to_vec()));
    assert!(from_bytes.has_language(ShaderLanguage::Spirv));
    assert!(!from_bytes.has_language(ShaderLanguage::Sksl));
    let mut spv_only_words = Vec::new();
    assert!(from_bytes.write_words(&mut spv_only_words));
    let spv_view = ShaderSource::view(
        ValidatedWords::<ShaderSource>::try_new(&spv_only_words).expect("spirv-only valid"),
    );
    assert_eq!(spv_view.spirv_words(), Some(spirv_words.as_slice()));
    assert_eq!(spv_view.sksl(), None);
    assert_eq!(spv_view.hlsl(), None);

    // SPIR-V validation edge cases.
    assert_eq!(validate_spirv_words(&[]), Err(ShaderValidationError::Empty));
    assert_eq!(validate_spirv_bytes(&[]), Err(ShaderValidationError::Empty));
    assert_eq!(
        validate_spirv_words(&[SHADER_SPIRV_MAGIC, 0x0001_0000, 0, 1]),
        Err(ShaderValidationError::InvalidSpirv)
    );
    assert_eq!(
        validate_spirv_words(&[0xDEAD_BEEF, 0x0001_0000, 0, 1, 0]),
        Err(ShaderValidationError::InvalidSpirv)
    );
    assert_eq!(
        validate_spirv_words(&[SHADER_SPIRV_MAGIC, 0x0001_0000, 0, 0, 0]),
        Err(ShaderValidationError::InvalidSpirv)
    );
    assert_eq!(
        validate_spirv_words(&[SHADER_SPIRV_MAGIC, 0x0001_0000, 0, 1, 1]),
        Err(ShaderValidationError::InvalidSpirv)
    );
    // Unaligned byte length rejected.
    assert_eq!(
        validate_spirv_bytes(&spirv_le_bytes[..spirv_le_bytes.len() - 1]),
        Err(ShaderValidationError::InvalidSpirv)
    );
    assert!(ShaderSource::spirv_bytes(&spirv_le_bytes[..19]).is_none());
    // Oversize SPIR-V (> 256 KiB = 65536 words) rejected.
    let mut huge = vec![0u32; (MAX_SHADER_SPIRV_BYTES / 4) + 1];
    huge[0] = SHADER_SPIRV_MAGIC;
    huge[3] = 1;
    assert_eq!(validate_spirv_words(&huge), Err(ShaderValidationError::TooLarge));
    let huge_bytes = vec![0u8; MAX_SHADER_SPIRV_BYTES + 4];
    assert_eq!(validate_spirv_bytes(&huge_bytes), Err(ShaderValidationError::TooLarge));

    // Malformed wire buffers rejected cleanly.
    let rehash = |buf: &mut [u32]| {
        let h = nativeview_hash::xxh64_words(&buf[2..], ShaderSource::KIND.0);
        buf[0] = h as u32;
        buf[1] = (h >> 32) as u32;
    };

    // Corrupted content hash rejected.
    let mut bad_hash = words.clone();
    bad_hash[0] ^= 1;
    assert!(!ShaderSource::validate(&bad_hash));

    // Every truncation rejected.
    for cut in 0..words.len() {
        assert!(!ShaderSource::validate(&words[..cut]), "cut={cut}");
    }

    // Trailing word rejected even with valid hash.
    let mut trailing = words.clone();
    trailing.push(0);
    rehash(&mut trailing);
    assert!(!ShaderSource::validate(&trailing));

    // Non-zero spirv_word_count when BIT_SPIRV is unset rejected even with valid hash.
    let mut text_only = Vec::new();
    assert!(ShaderSource::hlsl("float4 main() { return float4(1.0); }").write_words(&mut text_only));
    assert_eq!(text_only[3], 0);
    let mut bad_spv_wc = text_only.clone();
    bad_spv_wc[3] = 5;
    rehash(&mut bad_spv_wc);
    assert!(!ShaderSource::validate(&bad_spv_wc));

    // BIT_SPIRV cleared while SPIR-V words remain rejected even with valid hash.
    let mut cleared_spv_bit = words.clone();
    cleared_spv_bit[2] &= !(1 << 5);
    rehash(&mut cleared_spv_bit);
    assert!(!ShaderSource::validate(&cleared_spv_bit));

    // Corrupted SPIR-V magic / bound / schema on wire rejected even with valid hash.
    for (word_idx, bad_val) in [(4usize, 0x1234_5678u32), (7usize, 0u32), (8usize, 99u32)] {
        let mut corrupt = words.clone();
        corrupt[word_idx] = bad_val;
        rehash(&mut corrupt);
        assert!(
            !ShaderSource::validate(&corrupt),
            "corrupt SPIR-V word[{word_idx}]=0x{bad_val:08x} must be rejected"
        );
    }

    // Invalid builders rejected.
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
    assert!(!ShaderSource::hlsl("float4 helper() { return float4(1.0); }").write_words(&mut scratch));
    assert!(!ShaderSource::spirv(vec![SHADER_SPIRV_MAGIC, 0, 0, 0, 0]).write_words(&mut scratch));
}

#[test]
fn all_builtin_presets_lower_to_all_six_targets_and_pack_wgsl_uniforms() {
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
            ShaderLanguage::Hlsl,
        ] {
            let lowered = lower_preset(preset, lang).expect("built-in lowers");
            validate_shader_text(lang, lowered).expect("lowered source must pass validation");
            assert_eq!(PortableShader::resolve_source(preset, None, lang), Some(lowered));
        }
        assert_eq!(lower_preset(preset, ShaderLanguage::Spirv), None);
        let spirv = lower_preset_spirv(preset).expect("built-in lowers to SPIR-V");
        validate_spirv_words(spirv).expect("lowered SPIR-V must pass validation");
        assert_eq!(PortableShader::resolve_spirv(preset, None), Some(spirv));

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
    assert!(lower_preset(ShaderPreset::Custom, ShaderLanguage::Hlsl).is_none());
    assert!(lower_preset_spirv(ShaderPreset::Custom).is_none());
    assert!(PortableShader::resolve_spirv(ShaderPreset::Custom, None).is_none());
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

#[test]
fn css_fallback_is_transparent_for_custom_and_gradient_for_builtins() {
    let mut custom_css = String::new();
    ShaderPreset::Custom.write_css_fallback(None, &mut custom_css);
    assert_eq!(custom_css, "transparent");

    for preset in ShaderPreset::BUILTINS {
        let mut css = String::new();
        preset.write_css_fallback(None, &mut css);
        assert!(
            css.contains("gradient("),
            "expected gradient CSS fallback for {preset:?}, got: {css}"
        );
    }
}
