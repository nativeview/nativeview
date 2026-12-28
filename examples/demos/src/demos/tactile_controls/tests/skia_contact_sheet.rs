use nativeview_abi::{FrameId, NodeId, SurfaceId};
use nativeview_shader::{
    NodeShaderExt, Shader, ShaderLanguage, ShaderPreset, ShaderSource, ShaderUniforms, ShaderView,
};
use nativeview_shader_skia::{MAX_PACKED_UNIFORM_BYTES, ShaderEffectCache};
use nativeview_view::{Node, ReactiveSurface};
use skia_safe::{Color, Data, EncodedImageFormat, Paint, PaintStyle, Rect, surfaces};

use super::super::shaders::{
    AnalogClockParams, AnalogClockShader, KnurledKnobParams, KnurledKnobShader,
    MechanicalToggleParams, MechanicalToggleShader, MixerFaderParams, MixerFaderShader,
    PillSwitchParams, PillSwitchShader, TactileStudioParams, ThermostatDialParams,
    ThermostatDialShader,
};

fn assert_all_six_targets(name: &str, src: &ShaderSource) {
    assert!(
        src.validate_targets().is_ok(),
        "{name} ShaderSource failed validation: {:?}",
        src.validate_targets().err()
    );
    for lang in [
        ShaderLanguage::Sksl,
        ShaderLanguage::GlslEs300,
        ShaderLanguage::Wgsl,
        ShaderLanguage::Msl,
        ShaderLanguage::Hlsl,
    ] {
        let code = src.for_language(lang);
        assert!(
            code.is_some_and(|s| !s.trim().is_empty()),
            "{name} missing or empty target {lang:?}"
        );
    }
    let spirv = src.spirv_words();
    assert!(
        spirv.is_some_and(|w| w.len() > 16),
        "{name} missing or tiny SPIR-V target"
    );
}

fn render_tile_png_rgba(
    cache: &ShaderEffectCache,
    name: &str,
    sksl: &str,
    uniforms: &ShaderUniforms,
    tile_w: i32,
    tile_h: i32,
) -> (skia_safe::Image, Vec<u8>) {
    let direct_check = skia_safe::RuntimeEffect::make_for_shader(sksl, None);
    assert!(
        direct_check.is_ok(),
        "{name} SkSL failed to compile in Skia RuntimeEffect: {:?}\n{sksl}",
        direct_check.err()
    );
    let compiled = cache
        .get_or_compile(sksl, ShaderPreset::Custom)
        .expect("compiled shader effect");
    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, {
        let uniforms = uniforms.clone();
        move || {
            Node::new().shader(ShaderView::preset(ShaderPreset::MeshGradient).uniforms(uniforms.clone()))
        }
    });
    let _ = surface.reconcile(FrameId(1));
    let node = surface.store().children(NodeId::ROOT)[0];
    let row = surface.store().try_row::<Shader>(node).expect("shader row");
    let uview = surface.store().resource::<ShaderUniforms>(row.uniforms());

    let mut packed = [0u8; MAX_PACKED_UNIFORM_BYTES];
    let len = compiled
        .pack_uniforms(tile_w as f32, tile_h as f32, 0.0, uview, &[], &mut packed)
        .expect("pack Skia uniforms");
    let data = Data::new_copy(&packed[..len]);
    let shader = compiled
        .effect()
        .make_shader(data, &[], None)
        .expect("RuntimeEffect::make_shader");

    let mut tile_surf =
        surfaces::raster_n32_premul((tile_w, tile_h)).expect("allocate tile raster surface");
    tile_surf.canvas().clear(Color::TRANSPARENT);
    let mut paint = Paint::default();
    paint
        .set_anti_alias(true)
        .set_style(PaintStyle::Fill)
        .set_shader(shader);
    tile_surf.canvas().draw_rect(
        Rect::from_xywh(0.0, 0.0, tile_w as f32, tile_h as f32),
        &paint,
    );

    let mut pixels = vec![0u8; (tile_w * tile_h * 4) as usize];
    let info = skia_safe::ImageInfo::new(
        (tile_w, tile_h),
        skia_safe::ColorType::RGBA8888,
        skia_safe::AlphaType::Premul,
        None,
    );
    assert!(
        tile_surf.read_pixels(&info, &mut pixels, (tile_w * 4) as usize, (0, 0)),
        "{name} read_pixels failed"
    );
    let img = tile_surf.image_snapshot();
    (img, pixels)
}

#[test]
fn all_six_tactile_shaders_compile_for_all_targets_and_render_skia_contact_sheet() {
    let sources: [(&str, ShaderSource, &str); 6] = [
        (
            "analog_clock",
            AnalogClockShader::source(),
            AnalogClockShader::SKSL.expect("analog_clock SKSL"),
        ),
        (
            "knurled_knob",
            KnurledKnobShader::source(),
            KnurledKnobShader::SKSL.expect("knurled_knob SKSL"),
        ),
        (
            "mixer_fader",
            MixerFaderShader::source(),
            MixerFaderShader::SKSL.expect("mixer_fader SKSL"),
        ),
        (
            "thermostat_dial",
            ThermostatDialShader::source(),
            ThermostatDialShader::SKSL.expect("thermostat_dial SKSL"),
        ),
        (
            "mechanical_toggle",
            MechanicalToggleShader::source(),
            MechanicalToggleShader::SKSL.expect("mechanical_toggle SKSL"),
        ),
        (
            "pill_switch",
            PillSwitchShader::source(),
            PillSwitchShader::SKSL.expect("pill_switch SKSL"),
        ),
    ];

    for (name, src, _) in &sources {
        assert_all_six_targets(name, src);
    }

    let cache = ShaderEffectCache::new(32, 4 * 1024 * 1024);
    let tile_w = 300i32;
    let tile_h = 400i32;
    let sheet_w = tile_w * 6;
    let sheet_h = tile_h * 3;
    let mut sheet = surfaces::raster_n32_premul((sheet_w, sheet_h))
        .expect("allocate contact sheet surface");

    let s_row1 = TactileStudioParams {
        tilt: 0.0,
        dark: 0.0,
        ..TactileStudioParams::default()
    };
    let s_row2 = TactileStudioParams {
        tilt: 1.0,
        dark: 0.0,
        ..TactileStudioParams::default()
    };
    let s_row3 = TactileStudioParams {
        tilt: 0.85,
        dark: 1.0,
        ..TactileStudioParams::default()
    };

    let rows: [(Color, [ShaderUniforms; 6]); 3] = [
        (
            Color::from_rgb(252, 252, 253),
            [
                AnalogClockParams {
                    studio: s_row1,
                    hours: 12.16,
                    minutes: 1.9,
                    seconds: 12.2,
                }
                .uniforms(),
                KnurledKnobParams::from_ratio(s_row1, 0.72).uniforms(),
                MixerFaderParams {
                    studio: s_row1,
                    value: 0.84,
                }
                .uniforms(),
                ThermostatDialParams::from_ratio(s_row1, 0.86).uniforms(),
                MechanicalToggleParams {
                    studio: s_row1,
                    progress: 1.0,
                }
                .uniforms(),
                PillSwitchParams {
                    studio: s_row1,
                    progress: 1.0,
                }
                .uniforms(),
            ],
        ),
        (
            Color::from_rgb(252, 252, 253),
            [
                AnalogClockParams {
                    studio: s_row2,
                    hours: 1.52,
                    minutes: 31.4,
                    seconds: 13.8,
                }
                .uniforms(),
                KnurledKnobParams::from_ratio(s_row2, 0.24).uniforms(),
                MixerFaderParams {
                    studio: s_row2,
                    value: 0.50,
                }
                .uniforms(),
                ThermostatDialParams::from_ratio(s_row2, 0.48).uniforms(),
                MechanicalToggleParams {
                    studio: s_row2,
                    progress: 0.0,
                }
                .uniforms(),
                PillSwitchParams {
                    studio: s_row2,
                    progress: 0.0,
                }
                .uniforms(),
            ],
        ),
        (
            Color::from_rgb(17, 19, 24),
            [
                AnalogClockParams {
                    studio: s_row3,
                    hours: 10.18,
                    minutes: 10.6,
                    seconds: 38.4,
                }
                .uniforms(),
                KnurledKnobParams::from_ratio(s_row3, 0.78).uniforms(),
                MixerFaderParams {
                    studio: s_row3,
                    value: 0.74,
                }
                .uniforms(),
                ThermostatDialParams::from_ratio(s_row3, 0.82).uniforms(),
                MechanicalToggleParams {
                    studio: s_row3,
                    progress: 1.0,
                }
                .uniforms(),
                PillSwitchParams {
                    studio: s_row3,
                    progress: 1.0,
                }
                .uniforms(),
            ],
        ),
    ];

    let mut bg_paint = Paint::default();
    bg_paint.set_style(PaintStyle::Fill);

    for (row_idx, (bg_color, row_uniforms)) in rows.iter().enumerate() {
        let y0 = (row_idx as i32) * tile_h;
        bg_paint.set_color(*bg_color);
        sheet.canvas().draw_rect(
            Rect::from_xywh(0.0, y0 as f32, sheet_w as f32, tile_h as f32),
            &bg_paint,
        );

        for (col_idx, (name, _, sksl)) in sources.iter().enumerate() {
            let x0 = (col_idx as i32) * tile_w;
            let (tile_img, rgba) =
                render_tile_png_rgba(&cache, name, sksl, &row_uniforms[col_idx], tile_w, tile_w);

            let center_idx = ((tile_w / 2) * tile_w + (tile_w / 2)) as usize * 4;
            let corner_alpha = rgba[3];
            let opaque_pixels = rgba
                .as_chunks::<4>()
                .0
                .iter()
                .filter(|px| px[3] > 200)
                .count();
            assert!(
                opaque_pixels > 4_000,
                "row {row_idx} {name} rendered too few opaque pixels ({opaque_pixels})"
            );
            assert!(
                corner_alpha < 8,
                "row {row_idx} {name} clipped shadow at outer corner (alpha={corner_alpha})"
            );
            let center_sum = u32::from(rgba[center_idx])
                + u32::from(rgba[center_idx + 1])
                + u32::from(rgba[center_idx + 2])
                + u32::from(rgba[center_idx + 3]);
            assert!(
                center_sum > 0,
                "row {row_idx} {name} center pixel is completely transparent/blank"
            );

            let y_pad = (tile_h - tile_w) / 2;
            sheet
                .canvas()
                .draw_image(tile_img, (x0 as f32, (y0 + y_pad) as f32), None);
        }
    }

    let mut div_paint = Paint::default();
    div_paint.set_style(PaintStyle::Stroke);
    div_paint.set_stroke_width(1.0);
    div_paint.set_color(Color::from_argb(26, 128, 134, 148));
    for r in 1..3 {
        let y = (r * tile_h) as f32 + 0.5;
        sheet
            .canvas()
            .draw_line((0.0, y), (sheet_w as f32, y), &div_paint);
    }
    for c in 1..6 {
        let x = (c * tile_w) as f32 + 0.5;
        sheet
            .canvas()
            .draw_line((x, 0.0), (x, sheet_h as f32), &div_paint);
    }

    if let Some(out_path) = std::env::var_os("NV_TACTILE_CONTACT_SHEET") {
        let snapshot = sheet.image_snapshot();
        let png = snapshot
            .encode(None, EncodedImageFormat::PNG, None)
            .expect("encode contact sheet PNG");
        if let Some(parent) = std::path::Path::new(&out_path).parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        std::fs::write(&out_path, png.as_bytes()).expect("write contact sheet PNG");
    }
}
