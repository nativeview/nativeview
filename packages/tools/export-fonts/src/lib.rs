//! Bundled Inter (v4.1, SIL OFL 1.1) and JetBrains Mono (v2.304, SIL OFL 1.1) variable fonts for
//! deterministic cross-OS marketing SVG and PNG exports.
//!
//! Call [`load_bundled_export_fonts`] on a [`CosmicTextEngine`] (or construct a standalone
//! font-isolated engine via [`bundled_export_text_engine`]) so `system-ui` / `sans-serif` always
//! shape with Inter and `monospace` / `ui-monospace` always shape with JetBrains Mono with full
//! weight fidelity (100–900) on macOS, Linux CI, and Windows.

#![cfg_attr(doctest, doc = include_str!("../README.md"))]
#![warn(missing_docs)]

use std::sync::Arc;

use nativeview_text::{CosmicTextEngine, GenericFamily};

/// Raw TrueType bytes of Inter v4.1 Variable (`InterVariable.ttf`, SIL OFL 1.1).
pub const INTER_VARIABLE_TTF: &[u8] = include_bytes!("../assets/InterVariable.ttf");

/// Raw TrueType bytes of JetBrains Mono v2.304 Variable (`JetBrainsMono[wght].ttf`, SIL OFL 1.1).
pub const JETBRAINS_MONO_VARIABLE_TTF: &[u8] =
    include_bytes!("../assets/JetBrainsMono-Variable.ttf");

/// SIL Open Font License 1.1 text for Inter.
pub const INTER_OFL_LICENSE: &str = include_str!("../assets/Inter-OFL.txt");

/// SIL Open Font License 1.1 text for JetBrains Mono.
pub const JETBRAINS_MONO_OFL_LICENSE: &str = include_str!("../assets/JetBrainsMono-OFL.txt");

/// Registered `fontdb` family name for the bundled Inter variable font.
pub const INTER_FONT_FAMILY: &str = "Inter Variable";

/// Registered `fontdb` family name for the bundled JetBrains Mono variable font.
pub const JETBRAINS_MONO_FONT_FAMILY: &str = "JetBrains Mono";

/// Loads the bundled Inter and JetBrains Mono variable fonts into `engine` and binds
/// `system-ui` / `sans-serif` to Inter and `monospace` / `ui-monospace` to JetBrains Mono.
///
/// Returns the total number of faces added to `engine`.
pub fn load_bundled_export_fonts(engine: &CosmicTextEngine) -> usize {
    let added_inter = engine.load_font_bytes(INTER_VARIABLE_TTF.to_vec());
    let added_mono = engine.load_font_bytes(JETBRAINS_MONO_VARIABLE_TTF.to_vec());
    engine.set_generic_family(GenericFamily::SystemUi, INTER_FONT_FAMILY);
    engine.set_generic_family(GenericFamily::SansSerif, INTER_FONT_FAMILY);
    engine.set_generic_family(GenericFamily::Monospace, JETBRAINS_MONO_FONT_FAMILY);
    engine.set_generic_family(GenericFamily::UiMonospace, JETBRAINS_MONO_FONT_FAMILY);
    added_inter + added_mono
}

/// Creates a standalone [`CosmicTextEngine`] containing **only** the bundled Inter and JetBrains
/// Mono export fonts (zero host OS font dependencies) with generic families mapped for
/// bit-for-bit identical glyph IDs, advances, and outlines across macOS, Linux, and Windows.
pub fn bundled_export_text_engine() -> Arc<CosmicTextEngine> {
    let engine = Arc::new(CosmicTextEngine::new_without_system_fonts());
    let _ = load_bundled_export_fonts(&engine);
    engine
}

#[cfg(test)]
mod tests {
    use super::*;
    use nativeview_text::{GlyphId, ShapedRuns, TextAlign, TextLayoutParams};

    #[test]
    fn bundled_fonts_register_expected_families_and_include_ofl_licenses() {
        assert!(INTER_OFL_LICENSE.contains("SIL OPEN FONT LICENSE"));
        assert!(JETBRAINS_MONO_OFL_LICENSE.contains("SIL OPEN FONT LICENSE"));

        let engine = CosmicTextEngine::new_without_system_fonts();
        let added = load_bundled_export_fonts(&engine);
        assert_eq!(added, 2, "expected Inter + JetBrains Mono variable faces");

        let mut families = Vec::new();
        engine.with_font_system(|fs| {
            for face in fs.db().faces() {
                for (name, _) in &face.families {
                    families.push(name.clone());
                }
            }
        });
        assert!(
            families.iter().any(|f| f == INTER_FONT_FAMILY),
            "expected {INTER_FONT_FAMILY:?} in {families:?}"
        );
        assert!(
            families.iter().any(|f| f == JETBRAINS_MONO_FONT_FAMILY),
            "expected {JETBRAINS_MONO_FONT_FAMILY:?} in {families:?}"
        );
    }

    #[test]
    fn bundled_export_fonts_match_all_weights_and_produce_distinct_outlines_and_widths() {
        let engine = bundled_export_text_engine();
        let ui_sans = "system-ui, -apple-system, BlinkMacSystemFont, \"SF Pro Text\", \"Segoe UI\", Roboto, \"Helvetica Neue\", sans-serif";
        let mono_stack = "\"JetBrains Mono\", \"Geist Mono\", ui-monospace, \"SF Mono\", Menlo, Consolas, monospace";

        let mut sans_widths = Vec::new();
        let mut sans_outline_keys = Vec::new();
        let mut sans_first_cmds = Vec::new();
        for weight in [400u16, 500, 600, 700] {
            let mut runs = ShapedRuns::default();
            assert!(engine.shape_runs_with_family(
                "Camera Capture 1080p",
                TextLayoutParams::new(24.0, weight, TextAlign::Left, None, 0.0),
                ui_sans,
                &mut runs,
            ));
            assert!(!runs.glyphs.is_empty());
            for g in &runs.glyphs {
                assert_ne!(g.glyph_id, GlyphId::NOTDEF, "unexpected .notdef glyph at weight {weight}");
                assert_eq!(
                    engine.face_family_name(g.font_id).as_deref(),
                    Some(INTER_FONT_FAMILY),
                    "UiSans must resolve to Inter at weight {weight}"
                );
            }
            sans_widths.push(runs.max_line_width);
            let g0 = runs.glyphs[0];
            let outline = engine
                .glyph_outline(g0.font_id, g0.glyph_id.raw(), weight, &[])
                .expect("Inter glyph outline");
            assert!(!outline.commands.is_empty());
            sans_outline_keys.push(outline.key);
            sans_first_cmds.push(outline.commands.clone());
        }

        // Bold (700) must be wider than Regular (400) and produce distinct variable outlines.
        assert!(
            sans_widths[3] > sans_widths[0] + 1.0,
            "Inter Bold (700) must be wider than Regular (400): {sans_widths:?}"
        );
        assert_ne!(sans_outline_keys[0], sans_outline_keys[2]);
        assert_ne!(sans_outline_keys[0], sans_outline_keys[3]);
        assert_ne!(
            sans_first_cmds[0], sans_first_cmds[3],
            "Inter Regular and Bold outlines must differ along wght axis"
        );

        // JetBrains Mono resolves cleanly across weights 400/500/700 and outlines vary with weight.
        let mut mono_cmds = Vec::new();
        for weight in [400u16, 500, 700] {
            let mut runs = ShapedRuns::default();
            assert!(engine.shape_runs_with_family(
                "nv_camera_capture()",
                TextLayoutParams::new(14.0, weight, TextAlign::Left, None, 0.0),
                mono_stack,
                &mut runs,
            ));
            assert!(!runs.glyphs.is_empty());
            for g in &runs.glyphs {
                assert_ne!(g.glyph_id, GlyphId::NOTDEF);
                assert_eq!(
                    engine.face_family_name(g.font_id).as_deref(),
                    Some(JETBRAINS_MONO_FONT_FAMILY)
                );
            }
            let g0 = runs.glyphs[0];
            let outline = engine
                .glyph_outline(g0.font_id, g0.glyph_id.raw(), weight, &[])
                .expect("JetBrains Mono glyph outline");
            assert!(!outline.commands.is_empty());
            mono_cmds.push(outline.commands.clone());
        }
        assert_ne!(
            mono_cmds[0], mono_cmds[2],
            "JetBrains Mono Regular and Bold outlines must differ along wght axis"
        );
    }

    #[test]
    fn bundled_export_fonts_are_deterministic_regardless_of_host_os_fonts() {
        // An isolated export engine loads strictly the 2 bundled variable faces (zero host OS
        // leakage) and produces identical glyph IDs/positions to an engine with extra OS fonts.
        let isolated = bundled_export_text_engine();
        assert_eq!(isolated.loaded_font_count(), 2, "isolated export engine must load only bundled fonts");
        let with_os = CosmicTextEngine::new_with_full_system_fonts();
        load_bundled_export_fonts(&with_os);

        let ui_sans = "system-ui, -apple-system, BlinkMacSystemFont, \"SF Pro Text\", \"Segoe UI\", Roboto, \"Helvetica Neue\", sans-serif";
        let mono_stack = "ui-monospace, Menlo, Consolas, monospace";

        // Every non-ASCII symbol used across docs bento cards must shape with zero `.notdef`
        // purely from the bundled fonts (no silent OS symbol fallback).
        let bento_symbols = "· × é ζ σ – — “ ” … → ↔";
        for stack in [ui_sans, mono_stack] {
            let mut runs = ShapedRuns::default();
            let params = TextLayoutParams::new(16.0, 400, TextAlign::Left, None, 0.0);
            assert!(isolated.shape_runs_with_family(bento_symbols, params, stack, &mut runs));
            assert!(
                !runs.glyphs.is_empty() && runs.glyphs.iter().all(|g| g.glyph_id != GlyphId::NOTDEF),
                "isolated bundled fonts had .notdef for bento symbols under stack={stack:?}"
            );
        }

        for (stack, text, weight) in [
            (ui_sans, "NativeView Camera Module · 4K 60fps × 2", 400u16),
            (ui_sans, "NativeView Camera Module — ProRAW", 600u16),
            (ui_sans, "Pro camera capture. One Rust API.", 700u16),
            (mono_stack, "(0.50, 0.44) ↔ (0.44, 0.50) · f/1.78", 400u16),
            (mono_stack, "let frame = camera.capture();", 700u16),
        ] {
            let params = TextLayoutParams::new(16.0, weight, TextAlign::Left, None, 0.0);
            let (mut r_iso, mut r_os) = (ShapedRuns::default(), ShapedRuns::default());
            assert!(isolated.shape_runs_with_family(text, params, stack, &mut r_iso));
            assert!(with_os.shape_runs_with_family(text, params, stack, &mut r_os));
            assert!(
                r_iso.glyphs.iter().all(|g| g.glyph_id != GlyphId::NOTDEF),
                "isolated bundled fonts had .notdef glyph for {text:?}"
            );
            let sig = |r: &ShapedRuns| -> Vec<(GlyphId, i32, i32)> {
                r.glyphs
                    .iter()
                    .map(|g| (g.glyph_id, (g.x * 100.0).round() as i32, (g.y * 100.0).round() as i32))
                    .collect()
            };
            assert_eq!(
                sig(&r_iso),
                sig(&r_os),
                "bundled export shaping must be OS-independent for stack={stack:?} weight={weight}"
            );
            assert!(
                (r_iso.max_line_width - r_os.max_line_width).abs() < 0.01,
                "max_line_width diverged: iso={} os={}",
                r_iso.max_line_width,
                r_os.max_line_width
            );
        }
    }
}
