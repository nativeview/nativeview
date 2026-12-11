//! Unit tests for `nativeview-shader-tui`: all 5 built-in presets, typed uniforms, animation
//! flags, custom fallback, Kitty `U=1` + HalfBlock output, and optional `wgpu` offscreen readback.

use nativeview_abi::ColorRgba;
use nativeview_backend_tui::{RasterProtocol, TermColor, TuiBackend};
use nativeview_engine::StoreBackend;
use nativeview_shader::{ShaderPreset, ShaderUniforms, ShaderView};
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

#[cfg(feature = "wgpu")]
#[test]
fn wgpu_offscreen_readback_matches_cpu_preset_when_adapter_present() {
    if !gpu_available() {
        return;
    }
    let w = 16u32;
    let h = 16u32;
    let mut gpu_rgba = vec![0u8; (w * h * 4) as usize];
    let mut cpu_rgba = vec![0u8; (w * h * 4) as usize];

    assert!(gpu::render_shader_wgpu(
        ShaderPreset::MeshGradient,
        None,
        w,
        h,
        0.5,
        None,
        &mut gpu_rgba,
    ));
    assert!(render_preset_rgba_buffer(
        ShaderPreset::MeshGradient,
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
        max_diff <= 4,
        "wgpu MeshGradient diverged from CPU reference by {max_diff} channel units"
    );
}
