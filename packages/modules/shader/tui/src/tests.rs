//! Unit tests for `nativeview-shader-tui`: all 5 built-in presets, typed uniforms, animation
//! flags, custom fallback, Kitty `U=1` + HalfBlock output, and optional `wgpu` offscreen readback.

use nativeview_abi::ColorRgba;
use nativeview_backend_tui::{RasterProtocol, TermColor, TuiBackend};
use nativeview_engine::StoreBackend;
use nativeview_shader::{
    ShaderPreset, ShaderUniforms, ShaderView, SHADER_FLAG_ANIMATE, SHADER_FLAG_PAUSED,
};
use nativeview_store::{ChangeSet, Length, NodeId, NodeStore};
use nativeview_tables::tables::Layout;

use super::*;

#[test]
fn all_five_presets_and_custom_fallback_render_colored_cells() {
    for preset in [
        ShaderPreset::MeshGradient,
        ShaderPreset::AuroraGlow,
        ShaderPreset::RippleWave,
        ShaderPreset::NoiseGrain,
        ShaderPreset::ChromaticGlass,
        ShaderPreset::Custom,
    ] {
        let mut store = NodeStore::new();
        let mut changes = ChangeSet::default();
        {
            let mut tx = store.tx();
            tx.edit::<Layout>(NodeId::ROOT)
                .width(Length::points(10.0 * 8.0))
                .height(Length::points(4.0 * 16.0));
            let node = ShaderView::preset(preset)
                .uniforms(
                    ShaderUniforms::new()
                        .with_color("uColorA", ColorRgba::rgb(220, 40, 80))
                        .with_color("uPrimary", ColorRgba::rgb(40, 200, 240)),
                )
                .time_s(0.75)
                .create(&mut tx);
            tx.set_children(NodeId::ROOT, &[node]);
            tx.edit::<Layout>(node)
                .width(Length::points(8.0 * 8.0))
                .height(Length::points(4.0 * 16.0));
            tx.commit_into(&mut changes);
        }

        let mut backend = TuiBackend::new(10, 4);
        backend.register_table_system(ShaderTuiSystem::with_fixed_time(0.75));
        backend.commit(&store, &changes).expect("commit");

        let mut colored = 0usize;
        for y in 0..4u16 {
            for x in 0..8u16 {
                let c = backend.grid().get(x, y).expect("cell");
                if matches!(c.fg, TermColor::Rgb(_, _, _))
                    || matches!(c.bg, TermColor::Rgb(_, _, _))
                {
                    colored += 1;
                }
            }
        }
        assert!(colored > 0, "expected colored cells for preset {preset:?}");
    }
}

#[test]
fn kitty_protocol_emits_u1_upload_and_placeholders_for_shader() {
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    {
        let mut tx = store.tx();
        tx.edit::<Layout>(NodeId::ROOT)
            .width(Length::points(10.0 * 8.0))
            .height(Length::points(4.0 * 16.0));
        let node = ShaderView::preset(ShaderPreset::MeshGradient)
            .time_s(0.25)
            .create(&mut tx);
        tx.set_children(NodeId::ROOT, &[node]);
        tx.edit::<Layout>(node)
            .width(Length::points(6.0 * 8.0))
            .height(Length::points(3.0 * 16.0));
        tx.commit_into(&mut changes);
    }

    let mut backend = TuiBackend::new(10, 4);
    backend.set_raster_protocol(RasterProtocol::KittyDirect);
    backend.register_table_system(ShaderTuiSystem::with_fixed_time(0.25));
    backend.commit(&store, &changes).expect("commit");

    let mut ansi = Vec::new();
    backend.flush(None, &mut ansi);
    let out = String::from_utf8_lossy(&ansi);
    assert!(out.contains("\x1b_Ga=T") && out.contains("U=1"));
    assert!(out.contains('\u{10EEEE}'));
}

#[test]
fn animated_shader_registers_time_varying_while_static_and_paused_stay_idle() {
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let node = {
        let mut tx = store.tx();
        tx.edit::<Layout>(NodeId::ROOT)
            .width(Length::points(8.0 * 8.0))
            .height(Length::points(4.0 * 16.0));
        let n = ShaderView::preset(ShaderPreset::AuroraGlow)
            .animate(true)
            .create(&mut tx);
        tx.set_children(NodeId::ROOT, &[n]);
        tx.edit::<Layout>(n)
            .width(Length::points(8.0 * 8.0))
            .height(Length::points(4.0 * 16.0));
        tx.commit_into(&mut changes);
        n
    };

    let mut backend = TuiBackend::new(8, 4);
    register_on(&mut backend);
    backend.commit(&store, &changes).expect("commit");
    assert!(
        backend.needs_next_frame(),
        "animated shader must report needs_next_frame() == true"
    );
    assert!(backend.advance_animations(&store, 0.12));

    // Pausing animation must drop needs_next_frame() back to false (0% idle CPU).
    let mut c2 = ChangeSet::default();
    {
        let mut tx = store.tx();
        tx.edit::<Shader>(node)
            .shader_flags(nativeview_shader::ShaderFlags(SHADER_FLAG_ANIMATE | SHADER_FLAG_PAUSED));
        tx.commit_into(&mut c2);
    }
    backend.commit(&store, &c2).expect("commit pause");
    assert!(
        !backend.needs_next_frame(),
        "static/paused shader must report needs_next_frame() == false"
    );

    // Fixed-time deterministic system never reports time-varying.
    let mut fixed_backend = TuiBackend::new(8, 4);
    fixed_backend.register_table_system(ShaderTuiSystem::with_fixed_time(0.5));
    let mut c3 = ChangeSet::default();
    {
        let mut tx = store.tx();
        tx.edit::<Shader>(node).shader_flags(nativeview_shader::ShaderFlags(SHADER_FLAG_ANIMATE));
        tx.commit_into(&mut c3);
    }
    fixed_backend.commit(&store, &c3).expect("fixed commit");
    assert!(!fixed_backend.needs_next_frame());
}

#[cfg(feature = "wgpu")]
#[test]
fn wgpu_offscreen_readback_matches_all_five_presets_and_custom_wgsl_with_fallback() {
    if !gpu_available() {
        return;
    }
    let w = 16u32;
    let h = 16u32;
    let mut gpu_rgba = vec![0u8; (w * h * 4) as usize];
    let mut cpu_rgba = vec![0u8; (w * h * 4) as usize];

    for preset in [
        ShaderPreset::MeshGradient,
        ShaderPreset::AuroraGlow,
        ShaderPreset::RippleWave,
        ShaderPreset::NoiseGrain,
        ShaderPreset::ChromaticGlass,
    ] {
        gpu_rgba.fill(0);
        cpu_rgba.fill(0);
        assert!(
            gpu::render_shader_wgpu(preset, None, w, h, 0.5, None, &[], &mut gpu_rgba),
            "wgpu preset {preset:?} failed"
        );
        assert!(nativeview_shader::render_preset_rgba_buffer(
            preset,
            w,
            h,
            0.5,
            None,
            &mut cpu_rgba,
        ));
        let max_diff = gpu_rgba
            .iter()
            .zip(cpu_rgba.iter())
            .map(|(&a, &b)| a.abs_diff(b))
            .max()
            .unwrap_or(0);
        assert!(
            max_diff <= 6,
            "wgpu {preset:?} diverged from CPU reference by {max_diff} channel units"
        );
    }

    // Custom WGSL reading `iScale` (= 1.0) and a custom uniform `uBoost` (= 0.5), emitting
    // premultiplied RGBA `(0.4, 0.25, 0.0, 0.5)` which must demultiply to straight `(204, 128, 0, 128)`.
    let custom_wgsl = r#"
        struct Uniforms {
            iResolution: vec2<f32>,
            iTime: f32,
            iScale: f32,
            uBoost: f32,
        }
        @group(0) @binding(0) var<uniform> u: Uniforms;
        @fragment
        fn fs_main(@builtin(position) _pos: vec4<f32>) -> @location(0) vec4<f32> {
            let a = 0.5;
            return vec4<f32>(0.8 * u.iScale * a, u.uBoost * a, 0.0, a);
        }
    "#;
    let mut store = NodeStore::new();
    let uniforms = ShaderUniforms::new().with_float("uBoost", 0.5);
    let u_id = {
        let mut tx = store.tx();
        let n = tx.create();
        tx.edit::<Shader>(n).uniforms(Some(&uniforms));
        tx.commit_into(&mut ChangeSet::default());
        store.try_row::<Shader>(n).expect("row").uniforms()
    };
    let uview = store.resource::<ShaderUniforms>(u_id);

    gpu_rgba.fill(0);
    assert!(gpu::render_shader_wgpu(
        ShaderPreset::Custom,
        Some(custom_wgsl),
        w,
        h,
        0.0,
        uview,
        &[],
        &mut gpu_rgba,
    ));
    assert!(gpu_rgba[0].abs_diff(204) <= 2, "expected demultiplied R~204, got {}", gpu_rgba[0]);
    assert!(gpu_rgba[1].abs_diff(128) <= 2, "expected demultiplied G~128, got {}", gpu_rgba[1]);
    assert_eq!(gpu_rgba[2], 0);
    assert!(gpu_rgba[3].abs_diff(128) <= 2, "expected A~128, got {}", gpu_rgba[3]);

    // Live NvParamOverride on custom WGSL uBoost -> 1.0 changes green channel to ~255.
    let boost_override = [nativeview_abi::NvParamOverride::f32(
        NodeId::new(1, 1),
        nativeview_shader::UniformNameHash::of("uBoost").0,
        1.0,
    )];
    gpu_rgba.fill(0);
    assert!(gpu::render_shader_wgpu(
        ShaderPreset::Custom,
        Some(custom_wgsl),
        w,
        h,
        0.0,
        uview,
        &boost_override,
        &mut gpu_rgba,
    ));
    assert!(gpu_rgba[1].abs_diff(255) <= 2, "expected override G~255, got {}", gpu_rgba[1]);

    // Kind mismatch falls back to authored uBoost (= 0.5 -> G~128).
    let mismatch_override = [nativeview_abi::NvParamOverride::i32(
        NodeId::new(1, 1),
        nativeview_shader::UniformNameHash::of("uBoost").0,
        7,
    )];
    gpu_rgba.fill(0);
    assert!(gpu::render_shader_wgpu(
        ShaderPreset::Custom,
        Some(custom_wgsl),
        w,
        h,
        0.0,
        uview,
        &mismatch_override,
        &mut gpu_rgba,
    ));
    assert!(gpu_rgba[1].abs_diff(128) <= 2, "expected fallback G~128, got {}", gpu_rgba[1]);

    // Invalid WGSL must fail via error scope and return false (never panic), leaving GPU alive!
    assert!(!gpu::render_shader_wgpu(
        ShaderPreset::Custom,
        Some("this is not valid wgsl @@@"),
        w,
        h,
        0.0,
        None,
        &[],
        &mut gpu_rgba,
    ));
    assert!(gpu_available(), "invalid custom WGSL must not kill shared GPU device");
}

#[cfg(feature = "wgpu")]
#[test]
fn pack_custom_wgsl_uniforms_reflects_struct_declaration_order_for_override_only_uniforms() {
    use nativeview_abi::NvParamOverride;
    use nativeview_shader::UniformNameHash;

    // Pick declaration order strictly REVERSE of xxh64 hash sort order (`hash(first) > hash(second)`).
    let h_a = UniformNameHash::of("uFirst").0;
    let h_b = UniformNameHash::of("uSecond").0;
    let (first, second) = if h_a > h_b { ("uFirst", "uSecond") } else { ("uSecond", "uFirst") };
    let h_first = UniformNameHash::of(first).0;
    let h_second = UniformNameHash::of(second).0;
    assert!(h_first > h_second, "test requires reverse hash vs WGSL declaration order");

    let wgsl = format!(
        r#"
        /* nested /* comment */ with struct Uniforms {{ fake: f32 }} */
        struct Uniforms {{
            iResolution: vec2<f32>,
            iTime: f32,
            iScale: f32,
            // First user uniform (higher xxh64 hash) at byte offset 16.
            {first}: f32,
            // Second user uniform (lower xxh64 hash) at 16-byte aligned offset 32.
            {second}: vec4f,
        }}
        @binding(0u) @group(0u) var<uniform> u: Uniforms;
        @fragment
        fn fs_main(@builtin(position) _pos: vec4<f32>) -> @location(0) vec4<f32> {{
            return vec4<f32>(u.{first}, u.{second}.y, u.{second}.z, 1.0);
        }}
    "#
    );

    let node = NodeId::new(9, 1);
    let mut overrides = [
        NvParamOverride::f32(node, h_first, 0.75),
        NvParamOverride::vec4(node, h_second, [0.1, 0.5, 0.25, 1.0]),
    ];
    overrides.sort_by_key(|o| o.key);
    assert_eq!(overrides[0].key, h_second, "overrides slice must be sorted by xxh64 hash");

    // 1. `uniforms == None` with 2 override-only uniforms packs in exact WGSL declaration order!
    let mut buf = [0u8; 1024];
    let len = gpu::pack_custom_wgsl_uniforms(&wgsl, 64.0, 32.0, 1.25, None, &overrides, &mut buf)
        .expect("pack reflected WGSL struct");
    assert_eq!(len, 48);
    let read_f32 = |b: &[u8], off: usize| f32::from_le_bytes(b[off..off + 4].try_into().unwrap());
    assert_eq!(
        (read_f32(&buf, 0), read_f32(&buf, 4), read_f32(&buf, 8), read_f32(&buf, 12)),
        (64.0, 32.0, 1.25, 1.0)
    );
    assert_eq!(read_f32(&buf, 16), 0.75, "{first} must pack at offset 16");
    assert_eq!(
        [read_f32(&buf, 32), read_f32(&buf, 36), read_f32(&buf, 40), read_f32(&buf, 44)],
        [0.1, 0.5, 0.25, 1.0],
        "{second} must pack at 16-byte aligned offset 32"
    );

    // 2. Kind mismatch on `{first}` with `uniforms == None` falls back cleanly to 0.0 without
    //    shifting `{second}`'s offset.
    let mut mismatch = [
        NvParamOverride::i32(node, h_first, 42),
        NvParamOverride::vec4(node, h_second, [0.1, 0.5, 0.25, 1.0]),
    ];
    mismatch.sort_by_key(|o| o.key);
    let len2 = gpu::pack_custom_wgsl_uniforms(&wgsl, 64.0, 32.0, 0.0, None, &mismatch, &mut buf)
        .expect("pack with kind mismatch");
    assert_eq!(len2, 48);
    assert_eq!(read_f32(&buf, 16), 0.0, "kind mismatch with uniforms=None must fall back to 0.0");
    assert_eq!(
        [read_f32(&buf, 32), read_f32(&buf, 36), read_f32(&buf, 40), read_f32(&buf, 44)],
        [0.1, 0.5, 0.25, 1.0]
    );

    // 3. Kind mismatch on `{first}` with `uniforms == Some(view)` falls back to authored uniform
    //    while override-only `{second}` still resolves from `overrides`.
    let mut store = NodeStore::new();
    let uniforms = ShaderUniforms::new().with_float(first, 0.4);
    let u_id = {
        let mut tx = store.tx();
        let n = tx.create();
        tx.edit::<Shader>(n).uniforms(Some(&uniforms));
        tx.commit_into(&mut ChangeSet::default());
        store.try_row::<Shader>(n).expect("row").uniforms()
    };
    let uview = store.resource::<ShaderUniforms>(u_id);
    let len3 = gpu::pack_custom_wgsl_uniforms(&wgsl, 64.0, 32.0, 0.0, uview, &mismatch, &mut buf)
        .expect("pack with authored fallback");
    assert_eq!(len3, 48);
    assert_eq!(read_f32(&buf, 16), 0.4, "kind mismatch must fall back to authored uniform");
    assert_eq!(
        [read_f32(&buf, 32), read_f32(&buf, 36), read_f32(&buf, 40), read_f32(&buf, 44)],
        [0.1, 0.5, 0.25, 1.0]
    );

    // 4. Live GPU readback when an adapter is available confirms shader reads exact fields.
    if gpu_available() {
        let mut rgba = vec![0u8; 4 * 4 * 4];
        assert!(gpu::render_shader_wgpu(
            ShaderPreset::Custom,
            Some(&wgsl),
            4,
            4,
            0.0,
            None,
            &overrides,
            &mut rgba,
        ));
        assert!(rgba[0].abs_diff(191) <= 2, "expected R~191 from {first}=0.75, got {}", rgba[0]);
        assert!(rgba[1].abs_diff(128) <= 2, "expected G~128 from {second}.y=0.5, got {}", rgba[1]);
        assert!(rgba[2].abs_diff(64) <= 2, "expected B~64 from {second}.z=0.25, got {}", rgba[2]);
    }
}

#[test]
fn tui_param_overrides_invalidate_cache_render_cpu_override_fallback_and_clear() {
    use nativeview_abi::NvParamOverride;
    use nativeview_compositor::{CompositorFrameHook, TargetsOf};
    use nativeview_shader::{U_COLOR_A, U_COLOR_B, U_COLOR_C, U_COLOR_D};

    struct SharedParamHook {
        state: Arc<Mutex<(Vec<NvParamOverride>, Vec<NodeId>)>>,
    }

    impl CompositorFrameHook for SharedParamHook {
        fn register_tables(&self) {}
        fn after_commit(&mut self, _: &NodeStore, _: &ChangeSet, _: TargetsOf<'_>) {}
        fn sync_nodes(&mut self, _: &NodeStore, _: &[NodeId], _: TargetsOf<'_>) {}
        fn advance(&mut self, _: f32) -> bool {
            false
        }
        fn advance_collecting(
            &mut self,
            _: f32,
            _: &mut Vec<NodeId>,
            _: &mut Vec<NodeId>,
        ) -> bool {
            !self.state.lock().unwrap().1.is_empty()
        }
        fn needs_next_frame(&self) -> bool {
            false
        }
        fn set_reduce_animations(&mut self, _: bool) -> bool {
            false
        }
        fn has_param_overrides(&self) -> bool {
            !self.state.lock().unwrap().0.is_empty()
        }
        fn collect_all_param_overrides(&self, out: &mut Vec<NvParamOverride>) {
            out.extend_from_slice(&self.state.lock().unwrap().0);
        }
        fn take_param_dirty(&mut self, out: &mut Vec<NodeId>) {
            out.append(&mut self.state.lock().unwrap().1);
        }
        fn reset(&mut self) {
            let mut g = self.state.lock().unwrap();
            g.0.clear();
            g.1.clear();
        }
    }

    let snapshot_rgb = |backend: &TuiBackend| -> Vec<(TermColor, TermColor)> {
        let mut out = Vec::new();
        for y in 0..4u16 {
            for x in 0..8u16 {
                let c = backend.grid().get(x, y).expect("cell");
                out.push((c.fg, c.bg));
            }
        }
        out
    };

    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let node = {
        let mut tx = store.tx();
        tx.edit::<Layout>(NodeId::ROOT)
            .width(Length::points(8.0 * 8.0))
            .height(Length::points(4.0 * 16.0));
        let n = ShaderView::preset(ShaderPreset::MeshGradient)
            .uniforms(
                ShaderUniforms::new()
                    .with_color("uColorA", ColorRgba::rgb(0, 0, 255))
                    .with_color("uColorB", ColorRgba::rgb(0, 0, 255))
                    .with_color("uColorC", ColorRgba::rgb(0, 0, 255))
                    .with_color("uColorD", ColorRgba::rgb(0, 0, 255)),
            )
            .time_s(0.0)
            .create(&mut tx);
        tx.set_children(NodeId::ROOT, &[n]);
        tx.edit::<Layout>(n)
            .width(Length::points(8.0 * 8.0))
            .height(Length::points(4.0 * 16.0));
        tx.commit_into(&mut changes);
        n
    };

    let hook_state = Arc::new(Mutex::new((Vec::new(), Vec::new())));
    let mut backend = TuiBackend::new(8, 4);
    backend.register_table_system(ShaderTuiSystem::with_fixed_time(0.0));
    backend.register_frame_hook(SharedParamHook {
        state: Arc::clone(&hook_state),
    });
    backend.commit(&store, &changes).expect("initial commit");
    let baseline = snapshot_rgb(&backend);
    assert!(
        baseline
            .iter()
            .any(|&(fg, bg)| matches!(fg, TermColor::Rgb(_, _, b) if b > 200)
                || matches!(bg, TermColor::Rgb(_, _, b) if b > 200)),
        "baseline must be predominantly blue: {baseline:?}"
    );

    // Push live COLOR_RGBA overrides turning all 4 corners pure red WITHOUT mutating NodeStore.
    {
        let mut g = hook_state.lock().unwrap();
        g.0 = vec![
            NvParamOverride::color_rgba(node, U_COLOR_A.0, [1.0, 0.0, 0.0, 1.0]),
            NvParamOverride::color_rgba(node, U_COLOR_B.0, [1.0, 0.0, 0.0, 1.0]),
            NvParamOverride::color_rgba(node, U_COLOR_C.0, [1.0, 0.0, 0.0, 1.0]),
            NvParamOverride::color_rgba(node, U_COLOR_D.0, [1.0, 0.0, 0.0, 1.0]),
        ];
        g.1.push(node);
    }
    assert!(!backend.advance_animations(&store, 0.016));
    let overridden = snapshot_rgb(&backend);
    assert_ne!(overridden, baseline, "override must invalidate ShaderCacheKey and repaint");
    assert!(
        overridden
            .iter()
            .any(|&(fg, bg)| matches!(fg, TermColor::Rgb(r, _, b) if r > 200 && b < 40)
                || matches!(bg, TermColor::Rgb(r, _, b) if r > 200 && b < 40)),
        "overridden cells must be predominantly red: {overridden:?}"
    );

    // Kind mismatch on uColorA..D falls back cleanly to authored blue ShaderUniforms.
    {
        let mut g = hook_state.lock().unwrap();
        g.0 = vec![
            NvParamOverride::i32(node, U_COLOR_A.0, 1),
            NvParamOverride::i32(node, U_COLOR_B.0, 2),
            NvParamOverride::i32(node, U_COLOR_C.0, 3),
            NvParamOverride::i32(node, U_COLOR_D.0, 4),
        ];
        g.1.push(node);
    }
    assert!(!backend.advance_animations(&store, 0.016));
    let mismatched = snapshot_rgb(&backend);
    assert_eq!(
        mismatched, baseline,
        "kind-mismatched overrides must fall back to authored uniforms"
    );

    // Clearing overrides restores exact baseline cells.
    {
        let mut g = hook_state.lock().unwrap();
        g.0.clear();
        g.1.push(node);
    }
    assert!(!backend.advance_animations(&store, 0.016));
    let restored = snapshot_rgb(&backend);
    assert_eq!(
        restored, baseline,
        "clearing overrides must invalidate cache and restore authored cells"
    );
}
