use super::*;
use std::time::Instant;

#[test]
fn macos_core_font_seed_is_fast_and_minimal() {
    let t0 = Instant::now();
    let db = seed_macos_core_fonts();
    let t_seed = t0.elapsed();
    let face_count = db.len();
    let mut fs = crate::fallback::make_font_system("en-US".to_string(), db);
    let t1 = Instant::now();
    crate::fallback::warm_font_system_fallbacks(&mut fs);
    let t_warm = t1.elapsed();
    eprintln!(
        "[apple-seed] seed={t_seed:?} warm={t_warm:?} faces={face_count} sans={:?} mono={:?} serif={:?}",
        fs.db().family_name(&fontdb::Family::SansSerif),
        fs.db().family_name(&fontdb::Family::Monospace),
        fs.db().family_name(&fontdb::Family::Serif),
    );
    assert!(
        face_count > 0 && face_count < 30,
        "expected minimal core seed (<30 faces), got {face_count}"
    );
}

#[test]
fn on_demand_coretext_resolves_css_families_and_rare_scripts() {
    use crate::cache::TextLayoutParams;
    use crate::{CosmicTextEngine, ShapedRuns, TextAlign};

    let engine = CosmicTextEngine::new();
    let initial_faces = engine.loaded_font_count();
    assert!(
        initial_faces < 150,
        "fresh engine should avoid full ~800-face macOS scan, got {initial_faces}"
    );

    // Explicit CSS font-family not in the core seed loads via CoreText on demand.
    let mut runs = ShapedRuns::default();
    let params = TextLayoutParams::new(18.0, 400, TextAlign::Left, None, 0.0);
    assert!(engine.shape_runs_with_family("Editorial", params, "Georgia, serif", &mut runs));
    assert!(!runs.glyphs.is_empty());
    assert!(runs.glyphs.iter().all(|g| g.glyph_id.raw() != 0));
    let fam = engine
        .face_family_name(runs.glyphs[0].font_id)
        .unwrap_or_default();
    assert!(
        fam.eq_ignore_ascii_case("Georgia"),
        "expected Georgia on-demand via CoreText, got {fam:?}"
    );

    // Rare script not in known_system_family_path resolves via CoreText CTFontCreateForString.
    assert!(engine.shape_runs(
        "Հայերեն ქართული",
        18.0,
        400,
        TextAlign::Left,
        None,
        0.0,
        &mut runs
    ));
    assert!(!runs.glyphs.is_empty());
    assert!(
        runs.glyphs.iter().all(|g| g.glyph_id.raw() != 0),
        "rare scripts must resolve without tofu"
    );
    assert!(engine.loaded_font_count() > initial_faces);
}

#[test]
fn unknown_family_coretext_fallback_survives_subprocess() {
    const CHILD_ENV: &str = "NV_TEXT_APPLE_UNKNOWN_FAMILY_CHILD";
    if std::env::var_os(CHILD_ENV).is_some() {
        // SAFETY: Passing null to `CfOwned::from_create` / `CfBorrowed::from_raw` is explicitly defined to return `None`.
        assert!(unsafe { CfOwned::from_create(std::ptr::null()) }.is_none());
        // SAFETY: Null pointer is rejected with `None` without dereferencing.
        assert!(unsafe { CfBorrowed::from_raw(std::ptr::null()) }.is_none());
        let paths = resolve_family_paths("UnlistedFamilyZXQ987");
        assert!(
            !paths.is_empty() && paths.iter().all(|p| p.exists()),
            "bad fallback paths: {paths:?}"
        );
        for known in ["Helvetica", "Times", "Menlo"] {
            let p = resolve_family_paths(known);
            assert!(
                !p.is_empty() && p.iter().all(|f| f.exists()),
                "missing {known}: {p:?}"
            );
        }
        let engine = crate::CosmicTextEngine::new();
        let mut runs = crate::ShapedRuns::default();
        let params = crate::TextLayoutParams::new(16.0, 400, crate::TextAlign::Left, None, 0.0);
        assert!(engine.shape_runs_with_family(
            "Fallback",
            params,
            "UnlistedFamilyZXQ987, sans-serif",
            &mut runs
        ));
        assert!(!runs.glyphs.is_empty() && runs.glyphs.iter().all(|g| g.glyph_id.raw() != 0));
        return;
    }
    let exe = std::env::current_exe().expect("current test binary path");
    let out = std::process::Command::new(exe)
        .env(CHILD_ENV, "1")
        .args([
            "--exact",
            "apple::tests::unknown_family_coretext_fallback_survives_subprocess",
        ])
        .output()
        .expect("spawn subprocess for CoreText fallback probe");
    assert!(
        out.status.success(),
        "CoreText fallback subprocess failed: {:?}\n{}",
        out.status,
        String::from_utf8_lossy(&out.stderr)
    );
}
