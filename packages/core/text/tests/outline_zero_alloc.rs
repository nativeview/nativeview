//! Zero-allocation guard for [`CosmicTextEngine::glyph_outline`] and
//! [`CosmicTextEngine::glyph_outline_scaled`] cache hits using `CountingAlloc`.

use std::hint::black_box;

use nativeview_abi::NvFontSetting;
use nativeview_test_support::count_allocs;
use nativeview_text::{glyph_outline_key, CosmicTextEngine, OutlineCommand, ShapedRuns, TextAlign};

nativeview_test_support::install_counting_allocator!();

#[test]
fn glyph_outline_cache_hit_allocates_zero_bytes() {
    // Positive control: CountingAlloc must detect a real heap allocation.
    let (_, probe) = count_allocs(|| {
        let v: Vec<u8> = black_box(vec![7u8; 64]);
        black_box(v);
    });
    assert!(probe >= 1, "CountingAlloc positive control must detect heap allocation");

    let engine = CosmicTextEngine::shared();
    assert!(engine.has_system_fonts(), "expected host system fonts");

    let mut runs = ShapedRuns::default();
    assert!(engine.shape_runs("NativeView 0123", 24.0, 600, TextAlign::Left, None, 0.0, &mut runs));
    assert!(!runs.glyphs.is_empty());

    let glyph = runs
        .glyphs
        .iter()
        .find(|g| g.glyph_id.raw() != 0)
        .expect("non-.notdef glyph");

    // Cold lookup extracts outline via skrifa and populates the cache.
    let (cold, cold_scale) = engine
        .glyph_outline_scaled(glyph.font_id, glyph.glyph_id.raw(), 24.0, 600, &[])
        .expect("vector outline for Latin glyph");
    assert!(cold.units_per_em > 0);
    assert!(cold_scale > 0.0);
    assert!(
        cold.commands.iter().any(|c| matches!(c, OutlineCommand::MoveTo { .. })),
        "expected non-empty vector contour commands"
    );
    // Verify Y-up OpenType font-unit coordinates for capital 'N' (top above baseline > 0).
    let max_y = cold
        .commands
        .iter()
        .filter_map(|c| match *c {
            OutlineCommand::MoveTo { y, .. }
            | OutlineCommand::LineTo { y, .. }
            | OutlineCommand::QuadTo { y, .. }
            | OutlineCommand::CurveTo { y, .. } => Some(y),
            OutlineCommand::Close => None,
        })
        .fold(f32::NEG_INFINITY, f32::max);
    assert!(
        max_y > f32::from(cold.units_per_em) * 0.4,
        "expected Y-up outline coordinates for capital glyph: max_y={max_y}, upm={}",
        cold.units_per_em
    );
    assert!(engine.outline_cache_len() >= 1);

    // Warm each design location. Sizes sharing an optical coordinate reuse an outline.
    let sizes = [12.0f32, 16.0, 24.0, 36.0, 48.0];
    let keys = sizes.map(|size| engine.glyph_outline_scaled(
        glyph.font_id, glyph.glyph_id.raw(), size, 600, &[],
    ).unwrap().0.key);
    let ((), allocs) = count_allocs(|| {
        for (size, key) in sizes.into_iter().zip(keys) {
            let (hit, scale) = engine
                .glyph_outline_scaled(glyph.font_id, glyph.glyph_id.raw(), size, 600, &[])
                .expect("cached outline hit");
            assert_eq!(hit.key, key);
            assert_eq!(hit.units_per_em, cold.units_per_em);
            assert!((scale - size / f32::from(cold.units_per_em)).abs() < 1e-6);
            black_box(hit);
        }
    });
    assert_eq!(
        allocs, 0,
        "glyph_outline_scaled cache hit must allocate 0 times, got {allocs}"
    );

    // `-0.0` / `+0.0` and `NaN` variation entries canonicalize to identical keys and hit with 0 allocs.
    let pos_zero = [NvFontSetting { tag: u32::from_be_bytes(*b"slnt"), value: 0.0 }];
    let neg_zero_with_nan = [
        NvFontSetting { tag: u32::from_be_bytes(*b"slnt"), value: -0.0 },
        NvFontSetting { tag: u32::from_be_bytes(*b"wdth"), value: f32::NAN },
    ];
    assert_eq!(
        glyph_outline_key(glyph.font_id, glyph.glyph_id.raw(), 600, &pos_zero),
        glyph_outline_key(glyph.font_id, glyph.glyph_id.raw(), 600, &neg_zero_with_nan),
        "-0.0 and NaN variations must canonicalize to the same outline key"
    );
    let warm_var = engine
        .glyph_outline(glyph.font_id, glyph.glyph_id.raw(), 600, &pos_zero)
        .expect("outline with variation");
    let ((), var_allocs) = count_allocs(|| {
        for _ in 0..8 {
            let hit = engine
                .glyph_outline(glyph.font_id, glyph.glyph_id.raw(), 600, &neg_zero_with_nan)
                .expect("canonical variation cache hit");
            assert_eq!(hit.key, warm_var.key);
            black_box(hit);
        }
    });
    assert_eq!(
        var_allocs, 0,
        "canonicalized -0.0/NaN variation cache hit must allocate 0 bytes, got {var_allocs}"
    );

    // An explicit finite `wght` axis overrides `font_weight`, so the weight must not split keys.
    let wght_700 = [NvFontSetting { tag: u32::from_be_bytes(*b"wght"), value: 700.0 }];
    let key_400 = glyph_outline_key(glyph.font_id, glyph.glyph_id.raw(), 400, &wght_700);
    assert_eq!(key_400, glyph_outline_key(glyph.font_id, glyph.glyph_id.raw(), 700, &wght_700));
    assert_ne!(key_400, glyph_outline_key(glyph.font_id, glyph.glyph_id.raw(), 400, &[]));
    let wght_nan = [NvFontSetting { tag: u32::from_be_bytes(*b"wght"), value: f32::NAN }];
    assert_ne!(
        glyph_outline_key(glyph.font_id, glyph.glyph_id.raw(), 400, &wght_nan),
        glyph_outline_key(glyph.font_id, glyph.glyph_id.raw(), 700, &wght_nan),
        "a non-finite wght axis is ignored, so font_weight must still distinguish keys"
    );
    let warm_wght = engine
        .glyph_outline(glyph.font_id, glyph.glyph_id.raw(), 400, &wght_700)
        .expect("outline with explicit wght");
    let ((), wght_allocs) = count_allocs(|| {
        let hit = engine
            .glyph_outline(glyph.font_id, glyph.glyph_id.raw(), 700, &wght_700)
            .expect("explicit wght cache hit across font_weight");
        assert_eq!(hit.key, warm_wght.key);
        black_box(hit);
    });
    assert_eq!(wght_allocs, 0, "explicit wght must hit the cache regardless of font_weight");
}

#[test]
fn scaled_outline_hits_remain_allocation_free_after_the_shapers_face_limit() {
    use cosmic_text::{fontdb, skrifa::{FontRef, MetadataProvider}};
    use std::sync::Arc;

    let bytes = Arc::new(std::fs::read(concat!(
        env!("CARGO_MANIFEST_DIR"), "/../../tools/export-fonts/assets/InterVariable.ttf"
    )).unwrap());
    let glyph = FontRef::from_index(&bytes, 0).unwrap().charmap().map('A').unwrap().to_u32() as u16;
    let mut db = fontdb::Database::new();
    for _ in 0..40 {
        db.load_font_source(fontdb::Source::Binary(bytes.clone()));
    }
    let ids = db.faces().map(|f| f.id).collect::<Vec<_>>();
    assert_eq!(ids.len(), 40);
    let engine = CosmicTextEngine::with_locale_and_db("en-US", db);
    let warm = ids.iter().map(|&id| engine.glyph_outline_scaled(id, glyph, 24.0, 400, &[]).unwrap().0)
        .collect::<Vec<_>>();
    let (_, allocs) = count_allocs(|| {
        for (&id, outline) in ids.iter().zip(&warm) {
            let (hit, _) = engine.glyph_outline_scaled(id, glyph, 24.0, 400, &[]).unwrap();
            assert!(Arc::ptr_eq(&hit, outline));
        }
    });
    assert_eq!(allocs, 0);
}
