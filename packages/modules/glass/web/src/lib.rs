//! Web DOM & SSR adapter for `nativeview-glass` (`WebTableSystem`).
//!
//! - **Chromium (live DOM)**: attaches an invisible `<svg data-nv-decoration>` `<filter>` carrying
//!   an optical lens normal map (`feImage` + `feDisplacementMap`) computed from core
//!   [`nativeview_glass::sdf::Lens::displacement_png`], combined with `backdrop-filter:
//!   blur(...) url(#nv-glass-...) saturate(...) brightness(...)`, luminous tint wash, and dual
//!   opposing specular rim highlights.
//! - **Safari, Firefox, & SSR**: emits crisp `backdrop-filter: blur(...) saturate(...)
//!   brightness(...)` + `-webkit-backdrop-filter` + translucent tint + dual specular rim
//!   highlights without `url(#...)` so non-Chromium engines never drop backdrop blur.

#![warn(missing_docs)]

#[cfg(any(test, target_arch = "wasm32"))]
mod merge;

use core::fmt::Write as _;

use nativeview_backend_web::{WebSystemCommitCtx, WebTableCaps, WebTableSystem};
use nativeview_glass::policy::GLASS_DISPLACEMENT_MAP_DIM;
use nativeview_glass::{
    sdf, Glass, GLASS_FLAG_CONTINUOUS_CORNERS, GLASS_FLAG_INTERACTIVE,
};
use nativeview_store::{NodeId, NodeStore, NvTable, TableSlot};
use nativeview_tables::tables::{CornerCurve, Visual};

/// `WebTableSystem` plugin for [`Glass`] (`nv.glass`).
#[derive(Debug, Default, Clone, Copy)]
pub struct GlassWebSystem;

impl GlassWebSystem {
    /// Creates a new [`GlassWebSystem`].
    #[inline]
    #[must_use]
    pub const fn new() -> Self {
        Self
    }

    /// Formats the CSS inline style declarations for `node`. When `chromium_filter_id` is `Some`,
    /// chains Chromium's SVG `feDisplacementMap` filter into `backdrop-filter`.
    pub fn format_css_with_filter(
        store: &NodeStore,
        node: NodeId,
        chromium_filter_id: Option<&str>,
        out: &mut String,
    ) {
        let Some(row) = store.try_row::<Glass>(node) else {
            return;
        };
        let variant = row.variant();
        if variant.is_container() {
            out.push_str("isolation:isolate;");
            return;
        }
        let flags = row.glass_flags().bits();
        let interactive = (flags & GLASS_FLAG_INTERACTIVE) != 0;
        let optics = variant.resolve_optics(row.refraction(), row.specular(), interactive);
        let tint = variant.effective_tint(row.tint());

        // Format once into the caller's scratch buffer. Both prefixed and
        // unprefixed filters reuse the same bytes without an intermediate String.
        out.push_str("backdrop-filter:");
        let start = out.len();
        let _ = write!(out, "blur({:.2}px)", optics.blur_sigma);
        if let Some(fid) = chromium_filter_id && optics.displacement_px > 0.5 {
            let _ = write!(out, " url(#{fid})");
        }
        let _ = write!(out, " saturate({:.2}) brightness({:.2});", optics.saturation, optics.brightness);
        let end = out.len();
        out.push_str("-webkit-backdrop-filter:");
        out.extend_from_within(start..end);
        out.push_str("--nv-glass-filter:");
        out.extend_from_within(start..end);
        let _ = write!(out, "--nv-glass-rim:{:.3};", optics.specular * 0.58);
        if let Some(t) = tint {
            let _ = write!(out, "--nv-glass-wash:rgba({},{},{},{:.3});--nv-glass-dark:var(--nv-glass-wash);",
                t.r(), t.g(), t.b(), (f32::from(t.a()) / 255.).max(optics.base_tint_alpha));
        } else {
            let _ = write!(out, "--nv-glass-wash:rgba(255,255,255,{:.3});--nv-glass-dark:rgba(24,24,28,{:.3});",
                optics.base_tint_alpha, optics.base_tint_alpha);
        }
        // Keep a valid fallback declaration for engines without light-dark().
        out.push_str("background-color:var(--nv-glass-wash);background-color:light-dark(var(--nv-glass-wash),var(--nv-glass-dark));");
        let spec = optics.specular;
        if spec > 0.01 {
            let key_a = (0.58 * spec).clamp(0.0, 0.92);
            let side_a = (0.38 * spec).clamp(0.0, 0.80);
            let fill_a = (0.32 * spec).clamp(0.0, 0.72);
            let _ = write!(
                out,
                "box-shadow:inset 0 1px 0 0 rgba(255,255,255,{key_a:.3}),inset 1px 0 0 0 rgba(255,255,255,{side_a:.3}),inset 0 -1px 0 0 rgba(255,255,255,{fill_a:.3}),inset -1px 0 0 0 rgba(255,255,255,{:.3}),0 8px 28px rgba(0,0,0,0.14);",
                fill_a * 0.6
            );
        }

        if row.corner_radius().is_finite() && row.corner_radius() >= 0.0 {
            let _ = write!(out, "border-radius:{:.2}px;", row.corner_radius());
        }
        if interactive {
            out.push_str("transition:transform 180ms ease,box-shadow 180ms ease;");
        }
    }

    /// Generates the SVG `<defs><filter ...>` markup for Chromium `feDisplacementMap` lens
    /// refraction of `node`.
    #[must_use]
    pub fn build_chromium_svg_filter_markup(
        store: &NodeStore,
        node: NodeId,
        filter_id: &str,
    ) -> Option<String> {
        let row = store.try_row::<Glass>(node)?;
        if row.variant().is_container() {
            return None;
        }
        let flags = row.glass_flags().bits();
        let interactive = (flags & GLASS_FLAG_INTERACTIVE) != 0;
        let optics = row
            .variant()
            .resolve_optics(row.refraction(), row.specular(), interactive);
        if optics.displacement_px <= 0.5 {
            return None;
        }
        let visual_radius = store
            .try_row::<Visual>(node)
            .map_or(16.0, |v| v.border_radius());
        let radius = if row.corner_radius().is_finite() && row.corner_radius() >= 0.0 {
            row.corner_radius()
        } else if visual_radius.is_finite() && visual_radius > 0.0 {
            visual_radius
        } else {
            16.0
        };
        let visual_cont = store
            .try_row::<Visual>(node)
            .is_some_and(|v| v.corner_curve() == CornerCurve::Continuous);
        let continuous = visual_cont || (flags & GLASS_FLAG_CONTINUOUS_CORNERS) != 0;

        let dim = GLASS_DISPLACEMENT_MAP_DIM;
        let png = sdf::Lens {
            width: 128.0,
            height: 128.0,
            radius: radius.min(64.0),
            continuous,
            refraction: optics.refraction,
        }
        .displacement_png(dim, dim);
        let b64 = encode_base64(&png);
        let mut svg = String::with_capacity(b64.len() + 256);
        let _ = write!(
            svg,
            "<defs><filter id=\"{filter_id}\" x=\"0%\" y=\"0%\" width=\"100%\" height=\"100%\" color-interpolation-filters=\"sRGB\"><feImage href=\"data:image/png;base64,{b64}\" preserveAspectRatio=\"none\" result=\"nvmap\"/><feDisplacementMap in=\"SourceGraphic\" in2=\"nvmap\" scale=\"{:.2}\" xChannelSelector=\"R\" yChannelSelector=\"G\"/></filter></defs>",
            optics.displacement_px
        );
        Some(svg)
    }
}

#[cfg(target_arch = "wasm32")]
fn is_chromium_browser() -> bool {
    thread_local! {
        static CACHED: std::cell::Cell<Option<bool>> = const { std::cell::Cell::new(None) };
    }
    CACHED.with(|cell| {
        if let Some(v) = cell.get() {
            return v;
        }
        let detected = web_sys::window().is_some_and(|w| {
            let has_chrome = js_sys::Reflect::has(&w, &wasm_bindgen::JsValue::from_str("chrome"))
                .unwrap_or(false);
            if has_chrome {
                return true;
            }
            w.navigator()
                .user_agent()
                .ok()
                .is_some_and(|ua| ua.contains("Chrome/") || ua.contains("Chromium/") || ua.contains("Edg/"))
        });
        cell.set(Some(detected));
        detected
    })
}

#[cfg(target_arch = "wasm32")]
fn filter_id_for_node(node: NodeId, id_scope: Option<&str>) -> String {
    match id_scope {
        Some(scope) if !scope.is_empty() => format!("{scope}-nv-glass-{}", node.raw()),
        _ => format!("nv-glass-{}", node.raw()),
    }
}

impl WebTableSystem for GlassWebSystem {
    fn slot(&self) -> TableSlot {
        Glass::slot()
    }

    fn capabilities(&self) -> WebTableCaps {
        WebTableCaps::INLINE_CSS | WebTableCaps::DECORATION
    }

    fn backdrop_filter_probe(&self) -> Option<fn(&NodeStore, NodeId) -> bool> {
        Some(|store, node| {
            store.try_row::<Glass>(node).is_some_and(|row| !row.variant().is_container())
        })
    }

    fn write_inline_css(&self, store: &NodeStore, node: NodeId, out: &mut String) {
        Self::format_css_with_filter(store, node, None, out);
        // Only the live commit knows the surface's id scope. The marker supplies
        // that exact URL when it owns a standalone displacement map.
        #[cfg(target_arch = "wasm32")]
        if is_chromium_browser() && store.try_row::<Glass>(node).is_some_and(|row| !row.variant().is_container()) {
            out.push_str("backdrop-filter:var(--nv-glass-filter) var(--nv-glass-lens, );");
        }
    }

    fn commit_node(
        &self,
        ctx: &mut WebSystemCommitCtx<'_>,
        store: &NodeStore,
        node: NodeId,
        _dirty_words: u32,
    ) {
        let Some(row) = store.try_row::<Glass>(node) else {
            let _ = ctx.clear_decoration(node);
            return;
        };
        if row.variant().is_container() {
            #[cfg(target_arch = "wasm32")]
            if let Some(root) = ctx.live_element {
                merge::update_container(root, row.merge_group(), nativeview_glass::sanitize_merge_spacing(row.merge_spacing()));
            }
            let _ = ctx.clear_decoration(node);
        } else {
            #[cfg(target_arch = "wasm32")]
            {
                let interactive = row.glass_flags().contains(GLASS_FLAG_INTERACTIVE);
                let (depth, key, spacing) = merge::group(store, node);
                let lens_info = is_chromium_browser().then(|| {
                    let fid = filter_id_for_node(node, ctx.id_scope());
                    let markup = Self::build_chromium_svg_filter_markup(store, node, &fid);
                    (fid, markup)
                });
                // Zero-cost standalone fast path: skip creating a decoration element when the node is
                // outside any merge group, non-interactive, and has no Chromium displacement lens.
                if depth == 0 && !interactive && lens_info.as_ref().and_then(|(_, m)| m.as_ref()).is_none() {
                    let _ = ctx.clear_decoration(node);
                    return;
                }
                let marker = ctx.current_decoration_element(node).unwrap_or_else(merge::decoration);
                // The marker owns the lens defs as well as the group registration.
                if let Some((fid, markup)) = lens_info {
                    merge::lens(&marker, &fid, markup.as_deref().unwrap_or_default());
                }
                ctx.set_styled_decoration_element(node, "nv-glass-decoration", marker.clone(),
                    "position:absolute;width:0;height:0;overflow:hidden;pointer-events:none;");
                merge::configure(&marker, depth, key, spacing, interactive, row.merge_group() == 0);
            }
        }
    }
}

fn encode_base64(bytes: &[u8]) -> String {
    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for chunk in bytes.chunks(3) {
        let b0 = u32::from(chunk[0]);
        let b1 = if chunk.len() > 1 { u32::from(chunk[1]) } else { 0 };
        let b2 = if chunk.len() > 2 { u32::from(chunk[2]) } else { 0 };
        let triple = (b0 << 16) | (b1 << 8) | b2;
        out.push(TABLE[((triple >> 18) & 0x3F) as usize] as char);
        out.push(TABLE[((triple >> 12) & 0x3F) as usize] as char);
        out.push(if chunk.len() > 1 {
            TABLE[((triple >> 6) & 0x3F) as usize] as char
        } else {
            '='
        });
        out.push(if chunk.len() > 2 {
            TABLE[(triple & 0x3F) as usize] as char
        } else {
            '='
        });
    }
    out
}

#[cfg(test)]
mod tests {
    use nativeview_glass::GlassSpec;
    use nativeview_store::{ChangeSet, Rgba};

    use super::*;

    #[test]
    fn css_emits_backdrop_filter_specular_rim_and_chromium_displacement() {
        let mut store = NodeStore::new();
        let mut tx = store.tx();
        let n = tx.create();
        GlassSpec::tinted(Rgba::new(56, 189, 248, 80))
            .interactive(true)
            .corner_radius(20.0)
            .apply_to(&mut tx, n);
        tx.commit_into(&mut ChangeSet::default());

        let mut fallback_css = String::new();
        GlassWebSystem::format_css_with_filter(&store, n, None, &mut fallback_css);
        assert!(fallback_css.contains("backdrop-filter:blur(16.00px) saturate(1.60)"));
        assert!(fallback_css.contains("-webkit-backdrop-filter:"));
        assert!(fallback_css.contains("box-shadow:inset 0 1px 0 0 rgba(255,255,255,"));
        assert!(fallback_css.contains("border-radius:20.00px;"));
        assert!(fallback_css.contains("background-color:var(--nv-glass-wash);background-color:light-dark("));
        assert!(!fallback_css.contains("url(#"));

        let mut chromium_css = String::new();
        GlassWebSystem::format_css_with_filter(&store, n, Some("nv-glass-1"), &mut chromium_css);
        assert!(chromium_css.contains("url(#nv-glass-1)"));

        let svg = GlassWebSystem::build_chromium_svg_filter_markup(&store, n, "nv-glass-1")
            .expect("svg filter markup");
        assert!(svg.contains("<feDisplacementMap"));
        assert!(svg.contains("data:image/png;base64,iVBORw0KGgo"));
    }

    #[test]
    fn container_emits_isolation_and_no_displacement_filter() {
        let mut store = NodeStore::new();
        let mut tx = store.tx();
        let c = tx.create();
        GlassSpec::container(24.0).apply_to(&mut tx, c);
        tx.commit_into(&mut ChangeSet::default());

        let mut css = String::new();
        GlassWebSystem.write_inline_css(&store, c, &mut css);
        assert_eq!(css, "isolation:isolate;");
        assert!(GlassWebSystem::build_chromium_svg_filter_markup(&store, c, "x").is_none());
    }

    #[test]
    fn standalone_merge_group_zero_emits_clean_css_without_merge_plumbing() {
        let mut store = NodeStore::new();
        let mut tx = store.tx();
        let n = tx.create();
        GlassSpec::regular().merge_group(0).apply_to(&mut tx, n);
        tx.commit_into(&mut ChangeSet::default());

        let mut css = String::new();
        GlassWebSystem.write_inline_css(&store, n, &mut css);
        assert!(css.contains("--nv-glass-wash:"));
        assert!(css.contains("--nv-glass-filter:"));
        assert!(!css.contains("transition:"));
    }

    #[test]
    fn backdrop_filter_probe_matches_glass_leaves_and_skips_containers() {
        let mut store = NodeStore::new();
        let (leaf, container, plain) = {
            let mut tx = store.tx();
            let l = tx.create();
            let c = tx.create();
            let p = tx.create();
            GlassSpec::regular().apply_to(&mut tx, l);
            GlassSpec::container(20.0).apply_to(&mut tx, c);
            tx.commit_into(&mut ChangeSet::default());
            (l, c, p)
        };
        let probe = GlassWebSystem.backdrop_filter_probe().expect("glass backdrop probe");
        assert!(probe(&store, leaf));
        assert!(!probe(&store, container));
        assert!(!probe(&store, plain));

        let mut web = nativeview_backend_web::WebBackend::new();
        web.register_table_system(GlassWebSystem);
        assert!(nativeview_backend_web::table_system::has_registered_backdrop_probes());
        assert!(nativeview_backend_web::table_system::node_has_backdrop_filter(&store, leaf));
        assert!(!nativeview_backend_web::table_system::node_has_backdrop_filter(&store, container));
    }
}
