//! Standalone vector SVG and `2x` OpenGraph PNG exporter for module bento grids.
//!
//! Renders the exact same `nativeview-view` bento component tree used on `nativeview.org` into
//! `<out_dir>/assets/docs/bento/`:
//! - `<id>-dark.svg` (standalone dark marketing bento via `nativeview-backend-svg`)
//! - `<id>-light.svg` (standalone light marketing bento via `nativeview-backend-svg`)
//! - `<id>.svg` (unsuffixed default for `cargo doc` / `docs.rs` rustdoc embeds)
//! - `<id>-og.png` (`2400×1260` / `1200×630 @ 2x` OpenGraph & social launch card via Skia)

use std::fs;
use std::path::Path;
use std::sync::{Arc, OnceLock};

use nativeview_abi::{FrameId, NodeId, SurfaceId};
use nativeview_backend_skia::text::CosmicTextEngine;
use nativeview_backend_skia::{PixelBuffer, SkiaBackend};
use nativeview_backend_svg::{SvgBackend, SvgExportOptions};
use nativeview_canvas_skia::CanvasSkiaSystem;
use nativeview_docs_site::bento::{
    BentoMode, BentoPalette, MODULE_BENTOS, ModuleBentoSpec, render_module_bento,
};
use nativeview_engine::{LayoutRect, StoreBackend, Viewport};
use nativeview_export_fonts::bundled_export_text_engine;
use nativeview_golden::{RgbaView, encode_png};
use nativeview_svg_skia::SvgSkiaSystem;
use nativeview_ui::{Appearance, Skin, TenantBrand, ThemeConfig, ThemeProvider};
use nativeview_view::{Node, ReactiveSurface};

const RETINA_SCALE: f32 = 2.0;
const MEASURE_HEIGHT_PT: f32 = 2200.0;
const OG_WIDTH_PT: f32 = 1200.0;
const OG_HEIGHT_PT: f32 = 630.0;

/// Emits dark, light, and default standalone SVGs plus a `2x` Retina OpenGraph PNG for all (or
/// one filtered) module bentos into `<out_dir>/assets/docs/bento/`.
pub(crate) fn emit_bento_assets(
    out_dir: &Path,
    only_module: Option<&str>,
) -> Result<Vec<(String, usize)>, String> {
    let bento_dir = out_dir.join("assets").join("docs").join("bento");
    fs::create_dir_all(&bento_dir)
        .map_err(|e| format!("create {}: {e}", bento_dir.display()))?;

    let mut summary = Vec::new();
    let mut matched = false;
    for spec in MODULE_BENTOS {
        if let Some(filter) = only_module {
            if spec.id != filter {
                continue;
            }
            matched = true;
        }
        emit_one_module(spec, &bento_dir, &mut summary)?;
    }

    if let Some(filter) = only_module
        && !matched
    {
        return Err(format!("unknown bento module '{filter}'"));
    }

    Ok(summary)
}

fn emit_one_module(
    spec: &ModuleBentoSpec,
    bento_dir: &Path,
    summary: &mut Vec<(String, usize)>,
) -> Result<(), String> {
    let dark_svg = render_bento_svg(
        spec,
        BentoMode::MarketingCard,
        Appearance::DARK,
        spec.marketing_width_pt,
        None,
    )?;
    let dark_name = format!("{}-dark.svg", spec.id);
    fs::write(bento_dir.join(&dark_name), dark_svg.as_bytes())
        .map_err(|e| format!("write {dark_name}: {e}"))?;
    summary.push((format!("docs/bento/{dark_name}"), dark_svg.len()));

    // Unsuffixed default asset for rustdoc / docs.rs verbatim image links.
    let default_name = format!("{}.svg", spec.id);
    fs::write(bento_dir.join(&default_name), dark_svg.as_bytes())
        .map_err(|e| format!("write {default_name}: {e}"))?;
    summary.push((format!("docs/bento/{default_name}"), dark_svg.len()));

    let light_svg = render_bento_svg(
        spec,
        BentoMode::MarketingCard,
        Appearance::LIGHT,
        spec.marketing_width_pt,
        None,
    )?;
    let light_name = format!("{}-light.svg", spec.id);
    fs::write(bento_dir.join(&light_name), light_svg.as_bytes())
        .map_err(|e| format!("write {light_name}: {e}"))?;
    summary.push((format!("docs/bento/{light_name}"), light_svg.len()));

    let og_bytes = render_bento_og_png(
        spec,
        BentoMode::OgSocial,
        Appearance::DARK,
        OG_WIDTH_PT,
        Some(OG_HEIGHT_PT),
    )?;
    let og_name = format!("{}-og.png", spec.id);
    fs::write(bento_dir.join(&og_name), &og_bytes)
        .map_err(|e| format!("write {og_name}: {e}"))?;
    summary.push((format!("docs/bento/{og_name}"), og_bytes.len()));

    Ok(())
}

fn export_text_engine() -> Arc<CosmicTextEngine> {
    static ENGINE: OnceLock<Arc<CosmicTextEngine>> = OnceLock::new();
    Arc::clone(ENGINE.get_or_init(bundled_export_text_engine))
}

fn build_bento_surface(
    spec: &ModuleBentoSpec,
    mode: BentoMode,
    appearance: Appearance,
) -> (ReactiveSurface, nativeview_abi::ColorRgba) {
    let theme_cfg = ThemeConfig::new(Skin::Precision).with_tenant(TenantBrand::DOCS);
    let resolved_theme = theme_cfg.resolve(appearance);
    let palette = BentoPalette::resolve(&resolved_theme, spec.accent);
    let clear_color = palette.canvas;

    let id_owned = spec.id.to_owned();
    let surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
        let content = render_module_bento(&id_owned, mode)
            .unwrap_or_else(|| nativeview_view::AnyView::new(Node::new()));
        ThemeProvider::new().theme(resolved_theme).children(content)
    });
    (surface, clear_color)
}

fn render_bento_svg(
    spec: &ModuleBentoSpec,
    mode: BentoMode,
    appearance: Appearance,
    width_pt: f32,
    fixed_height_pt: Option<f32>,
) -> Result<String, String> {
    let id = spec.id;
    let (mut surface, clear_color) = build_bento_surface(spec, mode, appearance);

    let mut backend = SvgBackend::with_text_engine(export_text_engine());
    nativeview_canvas_svg::register_on(&mut backend);
    nativeview_svg_export::register_on(&mut backend);

    let probe_h = fixed_height_pt.unwrap_or(MEASURE_HEIGHT_PT);
    backend.set_viewport(
        SurfaceId::ROOT,
        Viewport {
            width: width_pt,
            height: probe_h,
            scale_factor: 1.0,
        },
    );
    surface
        .commit_to(FrameId(1), &mut backend)
        .map_err(|e| format!("svg commit ({id}): {e}"))?;

    let final_h_pt = match fixed_height_pt {
        Some(h) => h,
        None => {
            let measured = measure_content_height(
                surface.store(),
                id,
                |store, node| backend.visual_rect_of(store, node),
            )?;
            measured.clamp(360.0, MEASURE_HEIGHT_PT).ceil()
        }
    };

    if (final_h_pt - probe_h).abs() > 0.5 {
        backend.set_viewport(
            SurfaceId::ROOT,
            Viewport {
                width: width_pt,
                height: final_h_pt,
                scale_factor: 1.0,
            },
        );
        surface
            .commit_to(FrameId(2), &mut backend)
            .map_err(|e| format!("svg re-commit ({id}): {e}"))?;
    }

    let theme_tag = if appearance == Appearance::DARK { "d" } else { "l" };
    let id_prefix = format!("{id}-{theme_tag}-");
    Ok(backend.export_svg_with_options(
        surface.store(),
        SvgExportOptions::with_clear_color(clear_color).with_id_prefix(&id_prefix),
    ))
}

fn render_bento_og_png(
    spec: &ModuleBentoSpec,
    mode: BentoMode,
    appearance: Appearance,
    width_pt: f32,
    fixed_height_pt: Option<f32>,
) -> Result<Vec<u8>, String> {
    let id = spec.id;
    let (mut surface, clear_color) = build_bento_surface(spec, mode, appearance);

    let mut backend = SkiaBackend::with_text_engine(export_text_engine());
    backend.register_table_system(CanvasSkiaSystem::new());
    backend.register_table_system(SvgSkiaSystem);

    let probe_h = fixed_height_pt.unwrap_or(MEASURE_HEIGHT_PT);
    backend.set_viewport(
        SurfaceId::ROOT,
        Viewport {
            width: width_pt,
            height: probe_h,
            scale_factor: RETINA_SCALE,
        },
    );
    surface
        .commit_to(FrameId(1), &mut backend)
        .map_err(|e| format!("skia commit ({id}): {e}"))?;

    let final_h_pt = match fixed_height_pt {
        Some(h) => h,
        None => {
            let measured = measure_content_height(
                surface.store(),
                id,
                |store, node| backend.visual_rect_of(store, node),
            )?;
            measured.clamp(360.0, MEASURE_HEIGHT_PT).ceil()
        }
    };

    if (final_h_pt - probe_h).abs() > 0.5 {
        backend.set_viewport(
            SurfaceId::ROOT,
            Viewport {
                width: width_pt,
                height: final_h_pt,
                scale_factor: RETINA_SCALE,
            },
        );
        surface
            .commit_to(FrameId(2), &mut backend)
            .map_err(|e| format!("skia re-commit ({id}): {e}"))?;
    }

    let phys_w = (width_pt * RETINA_SCALE).round() as u32;
    let phys_h = (final_h_pt * RETINA_SCALE).round() as u32;
    let mut pixels = PixelBuffer::new(phys_w, phys_h);
    backend.rasterize_with_store(surface.store(), &mut pixels, clear_color);

    encode_pixel_buffer_png(&pixels)
}

fn measure_content_height(
    store: &nativeview_store::NodeStore,
    id: &str,
    visual_rect_of: impl Fn(&nativeview_store::NodeStore, NodeId) -> Option<LayoutRect>,
) -> Result<f32, String> {
    let mut max_bottom = 0.0_f32;
    let mut stack: Vec<NodeId> = store.children(NodeId::ROOT).to_vec();
    while let Some(node) = stack.pop() {
        let is_contents = store
            .try_row::<nativeview_tables::tables::Layout>(node)
            .is_some_and(|l| l.display() == nativeview_tables::tables::Display::Contents);
        if is_contents {
            stack.extend_from_slice(store.children(node));
            continue;
        }
        if let Some(rect) = visual_rect_of(store, node) {
            max_bottom = max_bottom.max(rect.y + rect.height);
        } else {
            stack.extend_from_slice(store.children(node));
        }
    }
    if max_bottom > 10.0 {
        Ok(max_bottom)
    } else {
        Err(format!(
            "bento '{id}' rendered empty layout (measured height {max_bottom:.1}pt <= 10.0pt)"
        ))
    }
}

fn encode_pixel_buffer_png(buf: &PixelBuffer) -> Result<Vec<u8>, String> {
    let w = buf.width();
    let h = buf.height();
    let pixels = buf.pixels();
    let mut rgba = Vec::with_capacity(pixels.len() * 4);
    for &px in pixels {
        rgba.push(((px >> 16) & 0xff) as u8);
        rgba.push(((px >> 8) & 0xff) as u8);
        rgba.push((px & 0xff) as u8);
        rgba.push(255);
    }
    let view = RgbaView::tight(w, h, &rgba)
        .map_err(|e| format!("rgba view {w}x{h}: {e}"))?;
    encode_png(view).map_err(|e| format!("encode png {w}x{h}: {e}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_registered_bento_measures_and_renders_valid_svg_and_og_png() {
        for spec in MODULE_BENTOS {
            for appearance in [Appearance::DARK, Appearance::LIGHT] {
                let svg = render_bento_svg(
                    spec,
                    BentoMode::MarketingCard,
                    appearance,
                    spec.marketing_width_pt,
                    None,
                )
                .unwrap_or_else(|e| panic!("render bento SVG '{}' ({appearance:?}): {e}", spec.id));
                assert!(
                    svg.starts_with("<svg xmlns=\"http://www.w3.org/2000/svg\"")
                        && svg.ends_with("</svg>"),
                    "bento '{}' did not produce valid SVG markup",
                    spec.id
                );
                assert!(
                    !svg.contains("<text") && !svg.contains("<script") && !svg.contains("https://"),
                    "bento '{}' SVG must be self-contained vector markup with zero <text>/<script>/external URLs",
                    spec.id
                );
                let expected_use_prefix = format!(
                    "<use href=\"#{}-{}-p",
                    spec.id,
                    if appearance == Appearance::DARK { "d" } else { "l" }
                );
                assert!(
                    svg.contains(&expected_use_prefix),
                    "bento '{}' SVG must emit scoped outlined glyph <use> elements ({expected_use_prefix})",
                    spec.id
                );
            }
            let og_png = render_bento_og_png(
                spec,
                BentoMode::OgSocial,
                Appearance::DARK,
                OG_WIDTH_PT,
                Some(OG_HEIGHT_PT),
            )
            .unwrap_or_else(|e| panic!("render bento OG PNG '{}': {e}", spec.id));
            assert!(
                og_png.starts_with(&[0x89, b'P', b'N', b'G']),
                "bento '{}' did not produce valid OG PNG bytes",
                spec.id
            );
        }
    }
}
