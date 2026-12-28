//! Integration tests for CSS font-family stack resolution, runtime generic overrides,
//! Linux installed generic defaults, bold weight selection, and synchronous full DB loading.

use cosmic_text::fontdb::{self, Database, Family as DbFamily, Query as DbQuery, Weight as DbWeight};
use cosmic_text::Family;
use nativeview_text::fallback::apply_linux_generic_families;
use nativeview_text::{
    resolve_css_font_family, resolve_css_font_family_with_overrides, CosmicTextEngine,
    GenericFamily, GenericFamilyOverrides, ShapedRuns, TextAlign, TextLayoutParams,
};

fn build_synthetic_ttf(family: &str, weight: u16, monospaced: bool) -> Vec<u8> {
    const NUM_GLYPHS: u16 = 96; // 0=.notdef, 1..=95=ASCII 0x20..=0x7E
    fn push_u16(b: &mut Vec<u8>, v: u16) { b.extend_from_slice(&v.to_be_bytes()); }
    fn push_i16(b: &mut Vec<u8>, v: i16) { b.extend_from_slice(&v.to_be_bytes()); }
    fn push_u32(b: &mut Vec<u8>, v: u32) { b.extend_from_slice(&v.to_be_bytes()); }
    fn checksum(data: &[u8]) -> u32 {
        let mut sum = 0u32;
        for chunk in data.chunks(4) {
            let mut arr = [0u8; 4];
            arr[..chunk.len()].copy_from_slice(chunk);
            sum = sum.wrapping_add(u32::from_be_bytes(arr));
        }
        sum
    }

    let mut head = vec![0u8; 54];
    head[0..4].copy_from_slice(&0x0001_0000u32.to_be_bytes());
    head[12..16].copy_from_slice(&0x5F0F_3CF5u32.to_be_bytes());
    head[16..18].copy_from_slice(&0x000Bu16.to_be_bytes());
    head[18..20].copy_from_slice(&1000u16.to_be_bytes());
    head[40..42].copy_from_slice(&600i16.to_be_bytes());
    head[42..44].copy_from_slice(&800i16.to_be_bytes());
    head[44..46].copy_from_slice(&u16::from(weight >= 600).to_be_bytes());
    head[46..48].copy_from_slice(&8u16.to_be_bytes());

    let mut hhea = Vec::with_capacity(36);
    push_u32(&mut hhea, 0x0001_0000);
    push_i16(&mut hhea, 800);
    push_i16(&mut hhea, -200);
    push_i16(&mut hhea, 0);
    push_u16(&mut hhea, 600);
    hhea.extend_from_slice(&[0u8; 22]);
    push_u16(&mut hhea, NUM_GLYPHS);

    let mut maxp = Vec::with_capacity(32);
    push_u32(&mut maxp, 0x0001_0000);
    push_u16(&mut maxp, NUM_GLYPHS);
    push_u16(&mut maxp, 4);
    push_u16(&mut maxp, 1);
    maxp.resize(32, 0);

    let mut os2 = vec![0u8; 96];
    os2[0..2].copy_from_slice(&4u16.to_be_bytes());
    os2[2..4].copy_from_slice(&600i16.to_be_bytes());
    os2[4..6].copy_from_slice(&weight.to_be_bytes());
    os2[6..8].copy_from_slice(&5u16.to_be_bytes());
    let fs_sel: u16 = if weight >= 600 { 0x0020 } else { 0x0040 };
    os2[62..64].copy_from_slice(&fs_sel.to_be_bytes());
    os2[64..66].copy_from_slice(&0x0020u16.to_be_bytes());
    os2[66..68].copy_from_slice(&0x007Eu16.to_be_bytes());
    os2[68..70].copy_from_slice(&800i16.to_be_bytes());
    os2[70..72].copy_from_slice(&(-200i16).to_be_bytes());
    os2[74..76].copy_from_slice(&800u16.to_be_bytes());
    os2[76..78].copy_from_slice(&200u16.to_be_bytes());
    os2[86..88].copy_from_slice(&500i16.to_be_bytes());
    os2[88..90].copy_from_slice(&700i16.to_be_bytes());

    let mut hmtx = Vec::with_capacity(usize::from(NUM_GLYPHS) * 4);
    let glyph_adv = if weight >= 600 { 660 } else { 600 };
    for gid in 0..NUM_GLYPHS {
        push_u16(&mut hmtx, if gid == 1 && !monospaced { 300 } else { glyph_adv });
        push_i16(&mut hmtx, 0);
    }

    let mut fmt4 = Vec::new();
    push_u16(&mut fmt4, 4);
    push_u16(&mut fmt4, 16 + 2 * 8);
    push_u16(&mut fmt4, 0);
    push_u16(&mut fmt4, 4);
    push_u16(&mut fmt4, 4);
    push_u16(&mut fmt4, 1);
    push_u16(&mut fmt4, 0);
    push_u16(&mut fmt4, 0x007E);
    push_u16(&mut fmt4, 0xFFFF);
    push_u16(&mut fmt4, 0);
    push_u16(&mut fmt4, 0x0020);
    push_u16(&mut fmt4, 0xFFFF);
    push_i16(&mut fmt4, 1i16 - 0x0020i16);
    push_i16(&mut fmt4, 1);
    push_u16(&mut fmt4, 0);
    push_u16(&mut fmt4, 0);

    let mut cmap = Vec::new();
    push_u16(&mut cmap, 0);
    push_u16(&mut cmap, 1);
    push_u16(&mut cmap, 3);
    push_u16(&mut cmap, 1);
    push_u32(&mut cmap, 12);
    cmap.extend_from_slice(&fmt4);

    let mut glyf = Vec::new();
    push_i16(&mut glyf, 1);
    push_i16(&mut glyf, 50); push_i16(&mut glyf, 0); push_i16(&mut glyf, 550); push_i16(&mut glyf, 700);
    push_u16(&mut glyf, 3);
    push_u16(&mut glyf, 0);
    glyf.extend_from_slice(&[0x01, 0x01, 0x01, 0x01]);
    push_i16(&mut glyf, 50); push_i16(&mut glyf, 500); push_i16(&mut glyf, 0); push_i16(&mut glyf, -500);
    push_i16(&mut glyf, 0); push_i16(&mut glyf, 0); push_i16(&mut glyf, 700); push_i16(&mut glyf, 0);
    while glyf.len() % 4 != 0 { glyf.push(0); }
    let g_off = (glyf.len() / 2) as u16;
    let mut loca = Vec::with_capacity((usize::from(NUM_GLYPHS) + 1) * 2);
    push_u16(&mut loca, 0);
    for _ in 1..=NUM_GLYPHS { push_u16(&mut loca, g_off); }

    let subfam = if weight >= 600 { "Bold" } else { "Regular" };
    let entries: [(u16, &str); 4] = [(1, family), (2, subfam), (4, family), (6, family)];
    let mut name_strings = Vec::new();
    let mut name = Vec::new();
    push_u16(&mut name, 0);
    push_u16(&mut name, entries.len() as u16);
    push_u16(&mut name, 6 + (entries.len() as u16) * 12);
    for (nid, s) in entries {
        let off = name_strings.len() as u16;
        for u in s.encode_utf16() { push_u16(&mut name_strings, u); }
        let len = (name_strings.len() as u16) - off;
        push_u16(&mut name, 3);
        push_u16(&mut name, 1);
        push_u16(&mut name, 0x0409);
        push_u16(&mut name, nid);
        push_u16(&mut name, len);
        push_u16(&mut name, off);
    }
    name.extend_from_slice(&name_strings);

    let mut post = vec![0u8; 32];
    post[0..4].copy_from_slice(&0x0003_0000u32.to_be_bytes());
    if monospaced {
        post[12..16].copy_from_slice(&1u32.to_be_bytes());
    }

    let tables: [([u8; 4], Vec<u8>); 10] = [
        (*b"OS/2", os2), (*b"cmap", cmap), (*b"glyf", glyf), (*b"head", head),
        (*b"hhea", hhea), (*b"hmtx", hmtx), (*b"loca", loca), (*b"maxp", maxp),
        (*b"name", name), (*b"post", post),
    ];
    let n = tables.len() as u16;
    let mut out = Vec::new();
    push_u32(&mut out, 0x0001_0000);
    push_u16(&mut out, n);
    push_u16(&mut out, 128);
    push_u16(&mut out, 3);
    push_u16(&mut out, n * 16 - 128);

    let mut offset = 12usize + usize::from(n) * 16;
    let mut head_offset = 0usize;
    for (tag, data) in &tables {
        if tag == b"head" { head_offset = offset; }
        out.extend_from_slice(tag);
        push_u32(&mut out, checksum(data));
        push_u32(&mut out, offset as u32);
        push_u32(&mut out, data.len() as u32);
        offset += (data.len() + 3) & !3;
    }
    for (_, data) in &tables {
        out.extend_from_slice(data);
        while out.len() % 4 != 0 { out.push(0); }
    }
    let adj = 0xB1B0_AFBAu32.wrapping_sub(checksum(&out));
    out[head_offset + 8..head_offset + 12].copy_from_slice(&adj.to_be_bytes());
    out
}

#[test]
fn generic_keywords_do_not_short_circuit_later_installed_concrete_families() {
    let mut db = Database::new();
    db.load_font_data(build_synthetic_ttf("Roboto", 400, false));
    db.load_font_data(build_synthetic_ttf("DejaVu Sans", 400, false));

    // 1. When `db`'s generic default ("Arial") is NOT installed, `system-ui` must NOT short-circuit `Roboto`.
    let ui_sans = "system-ui, -apple-system, BlinkMacSystemFont, \"SF Pro Text\", \"Segoe UI\", Roboto, \"Helvetica Neue\", sans-serif";
    assert_eq!(resolve_css_font_family(&db, ui_sans), Family::Name("Roboto"));

    // 2. When `db`'s generic default IS installed (e.g. macOS "System Font" or Linux "Noto Sans"),
    //    `system-ui` wins at its CSS position ahead of later fallbacks like "Helvetica Neue".
    db.load_font_data(build_synthetic_ttf("System Font", 400, false));
    db.load_font_data(build_synthetic_ttf("Helvetica Neue", 400, false));
    db.set_sans_serif_family("System Font");
    assert_eq!(resolve_css_font_family(&db, ui_sans), Family::SansSerif);

    // Concrete families listed BEFORE `system-ui` still win left-to-right.
    assert_eq!(
        resolve_css_font_family(&db, "\"Roboto\", system-ui, sans-serif"),
        Family::Name("Roboto")
    );

    // 3. When an explicit runtime override for `system-ui` exists and is installed, it wins at `system-ui`.
    db.load_font_data(build_synthetic_ttf("Inter", 400, false));
    let mut overrides = GenericFamilyOverrides::EMPTY;
    overrides.set(GenericFamily::SystemUi, "Inter");
    assert_eq!(
        resolve_css_font_family_with_overrides(&db, &overrides, ui_sans),
        Family::Name("Inter")
    );

    // An override targeting an uninstalled family does not short-circuit later installed families.
    overrides.set(GenericFamily::SystemUi, "NotInstalledAnywhere");
    assert_eq!(
        resolve_css_font_family_with_overrides(&db, &overrides, ui_sans),
        Family::Name("Roboto")
    );

    // When no concrete family is installed and no override matches, fall back to the first generic keyword.
    let empty_db = Database::new();
    assert_eq!(
        resolve_css_font_family(&empty_db, "\"NoFontA\", ui-serif, serif"),
        Family::Serif
    );
    assert_eq!(
        resolve_css_font_family(&empty_db, "\"NoFontA\", ui-monospace, monospace"),
        Family::Monospace
    );
    assert_eq!(
        resolve_css_font_family(&empty_db, "system-ui, -apple-system, sans-serif"),
        Family::SansSerif
    );
    assert_eq!(resolve_css_font_family(&empty_db, ""), Family::SansSerif);
    assert_eq!(
        resolve_css_font_family(&empty_db, "\"MissingA\", \"MissingB\""),
        Family::SansSerif
    );
}

#[test]
fn linux_generic_defaults_pick_installed_families_in_priority_order_never_missing() {
    // 1. Minimal Ubuntu/Debian container: only DejaVu Sans + DejaVu Sans Mono + Liberation Serif.
    let mut db = Database::new();
    db.load_font_data(build_synthetic_ttf("Liberation Sans", 400, false));
    db.load_font_data(build_synthetic_ttf("DejaVu Sans", 400, false));
    db.load_font_data(build_synthetic_ttf("DejaVu Sans", 700, false));
    db.load_font_data(build_synthetic_ttf("DejaVu Sans Mono", 400, true));
    db.load_font_data(build_synthetic_ttf("Liberation Serif", 400, false));

    apply_linux_generic_families(&mut db);

    assert_eq!(db.family_name(&DbFamily::SansSerif), "DejaVu Sans");
    assert_eq!(db.family_name(&DbFamily::Monospace), "DejaVu Sans Mono");
    assert_eq!(db.family_name(&DbFamily::Serif), "Liberation Serif");

    // Bold query against SansSerif must actually resolve the weight-700 face, never regular.
    let regular_id = db
        .query(&DbQuery {
            families: &[DbFamily::SansSerif],
            weight: DbWeight(400),
            ..DbQuery::default()
        })
        .expect("regular sans");
    let bold_id = db
        .query(&DbQuery {
            families: &[DbFamily::SansSerif],
            weight: DbWeight(700),
            ..DbQuery::default()
        })
        .expect("bold sans");
    assert_ne!(regular_id, bold_id);
    assert_eq!(db.face(regular_id).unwrap().weight.0, 400);
    assert_eq!(db.face(bold_id).unwrap().weight.0, 700);

    // 2. When Noto Sans is also present, Noto Sans takes priority over DejaVu Sans.
    db.load_font_data(build_synthetic_ttf("Noto Sans", 400, false));
    apply_linux_generic_families(&mut db);
    assert_eq!(db.family_name(&DbFamily::SansSerif), "Noto Sans");

    // 3. When only unknown custom families are installed, falls back to installed faces (never missing).
    let mut custom_db = Database::new();
    custom_db.load_font_data(build_synthetic_ttf("CustomSans", 400, false));
    custom_db.load_font_data(build_synthetic_ttf("CustomMono", 400, true));
    apply_linux_generic_families(&mut custom_db);
    assert_eq!(custom_db.family_name(&DbFamily::SansSerif), "CustomSans");
    assert_eq!(custom_db.family_name(&DbFamily::Monospace), "CustomMono");
    assert!(custom_db
        .query(&DbQuery {
            families: &[DbFamily::SansSerif],
            ..DbQuery::default()
        })
        .is_some());
}

#[test]
fn engine_generic_override_selects_mapped_family_and_distinguishes_bold_weight() {
    let engine = CosmicTextEngine::new_without_system_fonts();
    assert_eq!(engine.load_font_bytes(build_synthetic_ttf("FallbackSans", 400, false)), 1);
    assert_eq!(engine.load_font_bytes(build_synthetic_ttf("Inter", 400, false)), 1);
    assert_eq!(engine.load_font_bytes(build_synthetic_ttf("Inter", 700, false)), 1);
    assert_eq!(engine.load_font_bytes(build_synthetic_ttf("JetBrains Mono", 400, true)), 1);
    assert_eq!(engine.load_font_bytes(build_synthetic_ttf("JetBrains Mono", 700, true)), 1);

    let epoch_before = engine.font_epoch();
    engine.set_generic_family(GenericFamily::SystemUi, "Inter");
    engine.set_generic_family(GenericFamily::SansSerif, "Inter");
    engine.set_generic_family(GenericFamily::Monospace, "JetBrains Mono");
    engine.set_generic_family(GenericFamily::UiMonospace, "JetBrains Mono");
    assert!(engine.font_epoch() > epoch_before);
    assert_eq!(engine.generic_family(GenericFamily::SystemUi).as_deref(), Some("Inter"));
    assert_eq!(
        engine.generic_family(GenericFamily::UiMonospace).as_deref(),
        Some("JetBrains Mono")
    );

    let ui_sans = "system-ui, -apple-system, \"FallbackSans\", sans-serif";
    let mut reg_runs = ShapedRuns::default();
    let mut bold_runs = ShapedRuns::default();
    assert!(engine.shape_runs_with_family(
        "Hello",
        TextLayoutParams::new(20.0, 400, TextAlign::Left, None, 0.0),
        ui_sans,
        &mut reg_runs,
    ));
    assert!(engine.shape_runs_with_family(
        "Hello",
        TextLayoutParams::new(20.0, 700, TextAlign::Left, None, 0.0),
        ui_sans,
        &mut bold_runs,
    ));
    assert_eq!(engine.face_family_name(reg_runs.glyphs[0].font_id).as_deref(), Some("Inter"));
    assert_eq!(engine.face_family_name(bold_runs.glyphs[0].font_id).as_deref(), Some("Inter"));
    assert_ne!(
        reg_runs.glyphs[0].font_id, bold_runs.glyphs[0].font_id,
        "weight 700 must select the bold face rather than regular"
    );
    assert!(
        bold_runs.max_line_width > reg_runs.max_line_width,
        "bold glyphs (660 UPM) must produce wider line than regular (600 UPM): bold={} reg={}",
        bold_runs.max_line_width,
        reg_runs.max_line_width
    );

    // Clearing both SystemUi and SansSerif overrides (including via empty string) restores `FallbackSans`.
    engine.clear_generic_family(GenericFamily::SystemUi);
    engine.set_generic_family(GenericFamily::SansSerif, "   ");
    assert!(engine.generic_family(GenericFamily::SystemUi).is_none());
    assert!(engine.generic_family(GenericFamily::SansSerif).is_none());
    assert!(engine.shape_runs_with_family(
        "Hello",
        TextLayoutParams::new(20.0, 400, TextAlign::Left, None, 0.0),
        ui_sans,
        &mut reg_runs,
    ));
    assert_eq!(
        engine.face_family_name(reg_runs.glyphs[0].font_id).as_deref(),
        Some("FallbackSans")
    );
}

/// The shared engine starts with a few fonts and finds the others in the background; an engine made
/// in between has all of them too, or its CJK, Arabic, and emoji text would stay empty boxes.
#[cfg(not(target_os = "macos"))]
#[test]
fn an_engine_made_during_the_font_scan_has_every_system_font() {
    let early = CosmicTextEngine::new_with_locale("ja-JP");
    let full = CosmicTextEngine::new_with_full_system_fonts();
    assert_eq!(early.loaded_font_count(), full.loaded_font_count());
}

#[test]
fn synchronous_full_system_fonts_loads_complete_db_without_async_race() {
    let engine = CosmicTextEngine::new_with_full_system_fonts();
    assert!(engine.has_system_fonts());
    assert!(engine.loaded_font_count() > 0);
    // Calling ensure_full_system_fonts_loaded on an already-full engine is a fast no-op.
    let epoch = engine.font_epoch();
    engine.ensure_full_system_fonts_loaded();
    assert_eq!(engine.font_epoch(), epoch);
    // Outlines work directly on the full engine.
    let mut runs = ShapedRuns::default();
    assert!(engine.shape_runs("Sync Export", 18.0, 700, TextAlign::Left, None, 0.0, &mut runs));
    assert!(!runs.glyphs.is_empty());
    let g = runs.glyphs.iter().find(|g| g.glyph_id.raw() != 0).expect("glyph");
    let outline = engine
        .glyph_outline(g.font_id, g.glyph_id.raw(), 700, &[])
        .expect("outline");
    assert!(outline.units_per_em > 0 && !outline.commands.is_empty());

    // On macOS, UiSans must stay on San Francisco ("System Font") in BOTH full-DB and seeded engines
    // (never hijacked by later fallback "Helvetica Neue"), `ensure_full_system_fonts_loaded` must
    // load the full OS DB on a seeded engine, and `set_generic_family` must load CoreText families on demand.
    #[cfg(target_os = "macos")]
    {
        let ui_sans = "system-ui, -apple-system, BlinkMacSystemFont, \"SF Pro Text\", \"Segoe UI\", Roboto, \"Helvetica Neue\", sans-serif";
        let params = TextLayoutParams::new(16.0, 400, TextAlign::Left, None, 0.0);
        let mut full_runs = ShapedRuns::default();
        assert!(engine.shape_runs_with_family("NativeView", params, ui_sans, &mut full_runs));
        let full_fam = engine.face_family_name(full_runs.glyphs[0].font_id);
        assert_eq!(
            full_fam.as_deref(),
            Some("System Font"),
            "macOS full DB must resolve UiSans system-ui to System Font, not Helvetica Neue"
        );

        let seeded = CosmicTextEngine::new();
        let before = seeded.loaded_font_count();
        assert!(before < 30, "expected minimal macOS seed, got {before}");
        // Runtime generic override to a non-seeded macOS family loads via CoreText on demand.
        seeded.set_generic_family(GenericFamily::SystemUi, "Georgia");
        let mut override_runs = ShapedRuns::default();
        assert!(seeded.shape_runs_with_family("Editorial", params, ui_sans, &mut override_runs));
        assert_eq!(
            seeded.face_family_name(override_runs.glyphs[0].font_id).as_deref(),
            Some("Georgia")
        );
        // `ensure_full_system_fonts_loaded` expands a seeded macOS engine and preserves overrides.
        seeded.ensure_full_system_fonts_loaded();
        assert!(
            seeded.loaded_font_count() > before + 20,
            "ensure_full_system_fonts_loaded must load full macOS font DB: before={before} after={}",
            seeded.loaded_font_count()
        );
        assert_eq!(seeded.generic_family(GenericFamily::SystemUi).as_deref(), Some("Georgia"));
    }

    let _ = fontdb::ID::dummy();
}

#[test]
fn placeholder_rtl_emergency_break_newline_space_and_overline() {
    use nativeview_layout::{paragraph_text_str, ParagraphStore, ResolvedTextStyle};
    use nativeview_store::{ChangeSet, Length, NodeId, NodeStore};
    use nativeview_tables::tables::{
        core_realization_order, register_core_tables, Direction, Display, Layout, OverflowWrap,
        TextContent, TextDecoration, Typography, WhiteSpace,
    };

    register_core_tables();
    let engine = CosmicTextEngine::new();

    // 1. RTL emergency word-breaking must produce monotonic `TextLine::start..end` (head on line 1, tail on line 2).
    let (mut store, mut paras, mut changes) = (NodeStore::new(), ParagraphStore::new(), ChangeSet::default());
    store.set_realization_order(core_realization_order());
    let (para_rtl, para_nl) = {
        let mut tx = store.tx();
        let [p_rtl, w1, t_rtl, p_nl, w2, t_nl] = [(); 6].map(|_| tx.create());
        tx.edit::<Layout>(p_rtl).direction(Direction::Rtl);
        tx.edit::<Typography>(p_rtl).font_size(16.0).overflow_wrap(OverflowWrap::Anywhere).text_decoration(TextDecoration::OVERLINE);
        tx.edit::<TextContent>(p_rtl).text("");
        tx.edit::<Layout>(w1).display(Display::InlineBlock).width(Length::points(12.0)).height(Length::points(12.0));
        tx.edit::<TextContent>(t_rtl).text("مرحبابالعالمالكبيرجدا");
        tx.set_children(p_rtl, &[t_rtl, w1]);

        tx.edit::<Typography>(p_nl).font_size(16.0).white_space(WhiteSpace::PreWrap).text_decoration(TextDecoration::OVERLINE);
        tx.edit::<TextContent>(p_nl).text("");
        tx.edit::<Layout>(w2).display(Display::InlineBlock).width(Length::points(12.0)).height(Length::points(12.0));
        tx.edit::<TextContent>(t_nl).text("hi\n  indented");
        tx.set_children(p_nl, &[t_nl, w2]);
        tx.set_children(NodeId::ROOT, &[p_rtl, p_nl]);
        tx.commit_into(&mut changes);
        (p_rtl, p_nl)
    };
    let _ = paras.recompile_paragraph(&store, para_rtl, ResolvedTextStyle::default(), true, None, None);
    let _ = paras.recompile_paragraph(&store, para_nl, ResolvedTextStyle::default(), false, None, None);

    let span_of = |owner: NodeId, v: &nativeview_abi::NvTextParagraphView| nativeview_abi::NvParagraphSpan {
        owner_node_id: owner,
        max_lines: v.max_lines,
        text_align: v.text_align,
        white_space: v.white_space,
        word_break: v.word_break,
        overflow_wrap: v.overflow_wrap,
        base_direction: v.base_direction,
        text_wrap: v.text_wrap,
        flags: v.flags,
        ..nativeview_abi::NvParagraphSpan::default()
    };

    let v_rtl = paras.paragraph_view(&store, para_rtl).expect("rtl view");
    let mut sp_rtl = nativeview_compositor::SceneParagraph::default();
    sp_rtl.update_from_view(&store, para_rtl, &v_rtl, span_of(para_rtl, &v_rtl), None, None, None, false);
    let tl_rtl = engine.paragraph_text_layout(&sp_rtl, 42.0);
    assert!(tl_rtl.lines.len() >= 2, "narrow RTL word must wrap: {:?}", tl_rtl.lines);
    assert!(
        tl_rtl.lines[0].start < tl_rtl.lines[1].start && tl_rtl.lines[0].end <= tl_rtl.lines[1].start,
        "RTL emergency break lines must be logically monotonic: {:?}",
        tl_rtl.lines
    );

    // 2. Leading spaces directly after `\n` must be preserved (not stripped as soft-wrap spaces),
    //    and `TextDecoration::OVERLINE` must emit decoration strokes on placeholder paragraphs.
    let v_nl = paras.paragraph_view(&store, para_nl).expect("nl view");
    let mut sp_nl = nativeview_compositor::SceneParagraph::default();
    sp_nl.update_from_view(&store, para_nl, &v_nl, span_of(para_nl, &v_nl), None, None, None, false);
    let tl_nl = engine.paragraph_text_layout(&sp_nl, 240.0);
    assert!(tl_nl.lines.len() >= 2, "hard break must produce >=2 lines");
    let nl_text = paragraph_text_str(&v_nl).as_bytes();
    let line2_first_nonspace = tl_nl.clusters[tl_nl.lines[1].clusters.clone()]
        .iter()
        .find(|c| nl_text.get(c.start..c.end) != Some(b" "))
        .expect("indented cluster");
    assert!(line2_first_nonspace.x > 2.0, "leading spaces after \\n must indent line 2: {line2_first_nonspace:?}");

    let mut shaped = nativeview_text::ShapedParagraph::default();
    assert!(engine.shape_paragraph(&sp_nl, 240.0, &mut shaped));
    assert!(!shaped.decor_rects.is_empty(), "TextDecoration::OVERLINE must emit decor strokes in placeholder path");
}
