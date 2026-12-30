use super::*;
use crate::{CosmicTextEngine, ShapedRuns, TextAlign};
use cosmic_text::{Attrs, Buffer, Color, Family, Metrics, Shaping, Style, Wrap};

#[test]
fn unwrapped_lines_keep_the_leading_bidi_span_and_its_advance() {
    let engine = CosmicTextEngine::shared();
    if !engine.has_system_fonts() {
        return;
    }
    for text in [
        "12 רחוב הרצל",
        "3 פריטים",
        "12 شارع",
        "1234",
        "12 שלום ABC 34",
        "12שָׁלוֹם",
    ] {
        let measured = engine.measure_text(text, 24.0, None);
        assert_eq!(measured, engine.measure_text(text, 24.0, Some(1000.0)));
        let line = engine.shape_single_line(text, 24.0, 400);
        assert!(
            line.clusters
                .iter()
                .any(|c| c.byte_start == 0 && c.x_right > c.x_left)
        );
        assert!((line.line_width - measured.0).abs() <= 2.0);

        let mut slot = engine.lock_font_system();
        let mut layout = |wrap| {
            let mut source = Buffer::new_empty(Metrics::new(24.0, 30.0));
            source.set_wrap(wrap);
            source.set_text(text, &Attrs::new(), Shaping::Advanced, None);
            let shaped = ShapedText::plain(source, &mut slot);
            let mut runs = shaped.layout_runs();
            let line = runs.next().expect("unwrapped line");
            assert!(runs.next().is_none());
            let glyphs: Vec<_> = line
                .glyphs
                .iter()
                .map(|g| (g.start, g.end, g.x, g.w))
                .collect();
            (line.line_w, glyphs)
        };
        let single = layout(Wrap::None);
        assert!(
            single.1.iter().any(|g| g.0 == 0 && g.3 > 0.0),
            "{text}: {single:?}"
        );
        assert_eq!(single, layout(Wrap::Word), "{text}");
    }
}

fn check_cluster_spacing(engine: &CosmicTextEngine, family: &str, text: &str) {
    let layout = |spacing| {
        let style = nativeview_layout::TextStyle {
            font_family: family,
            letter_spacing: spacing,
            ..nativeview_layout::TextStyle::sized(40.0)
        };
        engine.with_shaped_text(text, &style, &[], None, |buffer| {
            let run = buffer.layout_runs().next().expect("marked text");
            let mut out = Vec::new();
            for cluster in run.glyphs.chunk_by(|a, b| a.start == b.start) {
                let origin = |g: &cosmic_text::LayoutGlyph| g.x + g.x_offset * g.font_size;
                let width: f32 = cluster.iter().map(|g| g.w).sum();
                let offsets: Vec<_> = cluster
                    .iter()
                    .map(|g| origin(g) - origin(&cluster[0]))
                    .collect();
                out.push((width, offsets));
            }
            out
        })
    };
    let natural = layout(0.0);
    for spacing in [0.4, 2.0, -1.0] {
        let tracked = layout(spacing);
        assert_eq!(tracked.len(), natural.len());
        for ((w, offsets), (width, reference)) in tracked.iter().zip(&natural) {
            assert_eq!(offsets.len(), reference.len());
            assert!(
                offsets
                    .iter()
                    .zip(reference)
                    .all(|(a, b)| (a - b).abs() < 0.001)
                    && (w - width - spacing).abs() < 0.001,
                "{family} {text} at {spacing}: {w} {offsets:?} vs {width} {reference:?}"
            );
        }
    }
}

#[test]
fn cluster_tracking_preserves_offsets_in_both_paragraph_directions() {
    let engine = CosmicTextEngine::shared();
    if !engine.has_system_fonts() {
        return;
    }
    for text in ["x̂", "क्षि", "ខ្ញុំ", "سَلَام", "abc שָׁלוֹם", "שלום x̂", "abc سَلَام"]
    {
        check_cluster_spacing(&engine, "", text);
    }
    for text in ["שָׁלוֹם", "سَلَام"] {
        check_cluster_spacing(&engine, "Times", text);
    }
    check_cluster_spacing(&inter(), "", "x̂");
}

#[cfg(target_os = "macos")]
#[test]
fn cluster_tracking_preserves_aat_and_opentype_marks() {
    for file in [
        "ArialHB.ttc",
        "SFHebrew.ttf",
        "Supplemental/Arial.ttf",
        "Supplemental/Times New Roman.ttf",
        "Supplemental/Tahoma.ttf",
        "GeezaPro.ttc",
    ] {
        let mut db = fontdb::Database::new();
        let path = format!("/System/Library/Fonts/{file}");
        if !std::path::Path::new(&path).is_file() {
            continue;
        }
        db.load_font_file(path).expect("load system font");
        let family = db.faces().next().expect("system face").families[0]
            .0
            .clone();
        db.set_sans_serif_family(family.clone());
        let engine = CosmicTextEngine::with_locale_and_db("he", db);
        if !file.contains("Geeza") {
            check_cluster_spacing(&engine, &family, "בְּרֵאשִׁ֖ית");
        }
        if !file.contains("Hebrew") && !file.contains("ArialHB") {
            check_cluster_spacing(&engine, &family, "سَلَامٌ عَلَيْكُمْ");
        }
    }
}

#[cfg(target_os = "macos")]
#[test]
fn tracked_hebrew_tabs_snap_inside_a_single_shape_word() {
    let Some(engine) = hebrew_face(false) else {
        return;
    };
    for spacing in [0.0, 0.4, 2.0, -1.0] {
        let mut style = nativeview_layout::TextStyle::sized(40.0);
        style.letter_spacing = spacing;
        let step = engine.with_shaped_text("\t", &style, &[], None, |b| {
            b.layout_runs().next().expect("tab").glyphs[0].w
        });
        for text in ["שָׁלוֹם\tשלום\tx", "בְּרֵאשִׁ֖ית\tבְּרֵאשִׁ֖ית\tx"]
        {
            engine.with_shaped_text(text, &style, &[], None, |buffer| {
                let run = buffer.layout_runs().next().expect("tabbed line");
                let mut x = 0.0_f32;
                let mut tabs = 0;
                for g in run.glyphs {
                    if &text[g.start..g.end] == "\t" {
                        let stop = ((x / step).floor() + 1.0) * step;
                        assert!(
                            (x + g.w - stop).abs() < 0.001,
                            "{text} at {spacing}: {} vs {stop}",
                            x + g.w
                        );
                        tabs += 1;
                    }
                    x += g.w;
                }
                assert_eq!(tabs, 2);
            });
        }
    }
}

// JetBrains Mono uses cosmic-text's default axes. Inter also needs an optical
// size and takes the variation reshaping path.
fn tab_cluster_cases(check: impl Fn(&CosmicTextEngine)) {
    check(&bundled_font("JetBrainsMono-Variable.ttf"));
    check(&inter());
}

#[test]
fn tab_cluster_keeps_its_marks_once_and_snaps_once() {
    tab_cluster_cases(|engine| {
        // hb-shape places these zero-advance followers at the end of one
        // untracked space in both bundled faces. An ordinary space in running
        // text would introduce a word break before the combining mark.
        let base = nativeview_layout::TextStyle::sized(16.0);
        let space = engine.with_shaped_text(" ", &base, &[], None, |buffer| {
            buffer.layout_runs().next().expect("space").glyphs[0].w
        });
        for spacing in [0.0, 0.4, 2.0, -1.0] {
            let style = nativeview_layout::TextStyle {
                letter_spacing: spacing,
                ..nativeview_layout::TextStyle::sized(16.0)
            };
            let layout = |text: &str| {
                engine.with_shaped_text(text, &style, &[], None, |buffer| {
                    let line = buffer.layout_runs().next().expect("tabbed line");
                    (line.line_w, line.glyphs.to_vec())
                })
            };
            let (width, plain) = layout("x\ta");
            for suffix in ["\u{0301}", "\u{200d}", "\u{fe0f}"] {
                let text = format!("x\t{suffix}a");
                let (actual, glyphs) = layout(&text);
                assert_eq!(glyphs.len(), 4, "{text:?} at {spacing}");
                assert!(
                    (actual - width).abs() < 0.001,
                    "{text:?}: {actual} vs {width}"
                );
                assert!((glyphs[3].x - plain[2].x).abs() < 0.001);
                assert_eq!(glyphs[2].w, 0.0);
                assert_eq!((glyphs[2].start, glyphs[2].end), (1, text.len() - 1));
                let (tab, mark) = (&glyphs[1], &glyphs[2]);
                let offset = mark.x - tab.x + (mark.x_offset - tab.x_offset) * tab.font_size;
                assert!(
                    (offset - space).abs() < 0.001,
                    "{text:?} at {spacing}: {offset} vs {space}, {tab:?} {mark:?}"
                );
            }
        }
    });
}

#[test]
fn long_tab_cluster_grows_linearly() {
    tab_cluster_cases(|engine| {
        let style = nativeview_layout::TextStyle::sized(16.0);
        let layout = |text: &str| {
            engine.with_shaped_text(text, &style, &[], None, |buffer| {
                let line = buffer.layout_runs().next().expect("tab cluster");
                (line.glyphs.len(), line.line_w)
            })
        };
        let (_, tab_width) = layout("\t");
        for count in [1, 32, 1_000] {
            let text = format!("\t{}", "\u{0301}".repeat(count));
            let (glyphs, width) = layout(&text);
            assert_eq!(glyphs, count + 1);
            assert!((width - tab_width).abs() < 0.001, "{width} vs {tab_width}");
        }
    });
}

fn inter() -> CosmicTextEngine {
    bundled_font("InterVariable.ttf")
}

fn bundled_font(name: &str) -> CosmicTextEngine {
    let mut db = fontdb::Database::new();
    let dir =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tools/export-fonts/assets");
    db.load_font_file(dir.join(name))
        .expect("bundled test font");
    let family = db.faces().next().expect("bundled face").families[0]
        .0
        .clone();
    db.set_sans_serif_family(family);
    CosmicTextEngine::with_locale_and_db("en-US", db)
}

#[test]
fn shaped_glyphs_keep_their_own_spacing_color_metrics_and_synthetic_italic() {
    use cosmic_text::CacheKeyFlags;
    let engine = inter();
    let mut slot = engine.lock_font_system();
    let layout = |font_system: &mut crate::fallback::FontSystemSlot, spacing| {
        let mut buffer = Buffer::new_empty(Metrics::new(21.0, 28.0));
        let base = Attrs::new().family(Family::SansSerif).metadata(1);
        let changed = base
            .clone()
            .color(Color::rgb(20, 40, 60))
            .style(Style::Italic)
            .metrics(Metrics::new(21.0, 31.0))
            .letter_spacing(spacing);
        buffer.set_rich_text(
            [("A", base.clone()), ("B", changed)],
            &base,
            Shaping::Advanced,
            None,
        );
        let text = ShapedText::plain(buffer, font_system);
        text.layout_runs().next().unwrap().glyphs.to_vec()
    };
    let normal = layout(&mut slot, 0.0);
    let spaced = layout(&mut slot, 0.25);
    assert_eq!(spaced.len(), 2);
    assert_eq!(spaced[0].color_opt, None);
    assert_eq!(spaced[1].color_opt, Some(Color::rgb(20, 40, 60)));
    assert_eq!(spaced[1].line_height_opt, Some(31.0));
    assert!(
        spaced[1]
            .cache_key_flags
            .contains(CacheKeyFlags::FAKE_ITALIC)
    );
    assert_eq!(spaced[0].w, normal[0].w);
    assert!((spaced[1].w - normal[1].w - 5.25).abs() < 0.001);
}

#[test]
fn reordered_fallback_keeps_the_intervening_cluster_exactly_once() {
    let engine = inter();
    let mut slot = engine.lock_font_system();
    let attrs = Attrs::new();
    let input = BufferLine::new(
        "abc",
        cosmic_text::LineEnding::None,
        cosmic_text::AttrsList::new(&attrs),
        Shaping::Advanced,
    );
    let mut line = ShapeLine::new(
        &mut slot.fs,
        input.text(),
        input.attrs_list(),
        Shaping::Advanced,
        8,
    );
    let glyphs = &mut line.spans[0].words[0].glyphs;
    assert_eq!(glyphs.len(), 3);
    glyphs.swap(1, 2);
    glyphs[2].font_id = fontdb::ID::dummy();
    let crate::fallback::FontSystemSlot { fs, variations, .. } = &mut *slot;
    variations.apply(fs, &mut line, &input, 18.0, None, 8);
    let starts = line.spans[0].words[0]
        .glyphs
        .iter()
        .map(|g| g.start)
        .collect::<Vec<_>>();
    assert_eq!(starts, [0, 2, 1]);
}

#[test]
fn a_weight_change_inside_an_rtl_word_keeps_cluster_order_in_both_paragraph_directions() {
    use nativeview_layout::{StyledRange, TextStyle};
    let engine = CosmicTextEngine::shared();
    if !engine.has_system_fonts() {
        return;
    }
    for prefix in ["", "abc "] {
        let text = format!("{prefix}שלום");
        let start = prefix.len();
        let style = TextStyle::sized(16.0);
        let bold = StyledRange {
            start,
            end: start + 4,
            font_weight: 800,
            italic: false,
            monospace: false,
        };
        engine.with_shaped_text(&text, &style, &[bold], Some(200.0), |buffer| {
            let run = buffer.layout_runs().next().expect("single line");
            let mut glyphs: Vec<_> = run.glyphs.iter().filter(|g| g.start >= start).collect();
            glyphs.sort_by_key(|g| g.start);
            assert_eq!(glyphs.len(), 4);
            assert!(glyphs.windows(2).all(|pair| pair[0].x > pair[1].x), "{text}: {glyphs:?}");
        });
    }
}

#[test]
fn rtl_combining_marks_stay_with_their_base_across_font_runs() {
    use nativeview_layout::{StyledRange, TextStyle};
    let engine = CosmicTextEngine::shared();
    if !engine.has_system_fonts() {
        return;
    }
    for text in ["שָׁלוֹם", "سَلَام", "abc שָׁלוֹם", "abc سَلَام"] {
        let start = if text.starts_with("abc ") { 4 } else { 0 };
        let end = start + if text[start..].starts_with('ש') { 6 } else { 4 };
        let bold = [StyledRange { start, end, font_weight: 800, italic: false, monospace: false }];
        for ranges in [&[][..], &bold[..]] {
            engine.with_shaped_text(text, &TextStyle::sized(40.0), ranges, None, |buffer| {
                let run = buffer.layout_runs().next().expect("marked word");
                // Some Arabic fonts assign an advance to the vowel too. Both ink
                // origins must stay inside the advance of the same shaped cluster.
                let mut count = 0;
                for cluster in run.glyphs.chunk_by(|a, b| a.start == b.start) {
                    if cluster[0].start < start {
                        continue;
                    }
                    count += 1;
                    let min = cluster.iter().map(|g| g.x).fold(f32::INFINITY, f32::min);
                    let max = cluster.iter().map(|g| g.x + g.w).fold(f32::NEG_INFINITY, f32::max);
                    for g in cluster {
                        let x = g.x + g.x_offset * g.font_size;
                        assert!(x >= min - 0.5 && x <= max + 0.5, "{text} {ranges:?} at {x}: {cluster:?}");
                    }
                }
                assert!(count >= 2, "{text} should have several distinct clusters");
            });
        }
    }
}

// The Arial Hebrew reference is hb-shape's horizontal offset for qamats under
// shin with a shin dot, 70 design units in a 1000-unit em.
#[cfg(target_os = "macos")]
fn hebrew_face(opentype: bool) -> Option<CosmicTextEngine> {
    let mut font = std::fs::read("/System/Library/Fonts/ArialHB.ttc").ok()?;
    if opentype {
        // Leave kerx present while selecting the GSUB + GPOS layout path.
        for tag in font.as_chunks_mut::<4>().0 {
            if tag == b"morx" {
                tag.copy_from_slice(b"mory");
            }
        }
    }
    let mut db = fontdb::Database::new();
    db.load_font_data(font);
    db.set_sans_serif_family("Arial Hebrew");
    Some(CosmicTextEngine::with_locale_and_db("he", db))
}

#[cfg(target_os = "macos")]
#[test]
fn letter_spacing_does_not_move_hebrew_marks_off_their_base() {
    let Some(engine) = hebrew_face(false) else {
        return;
    };
    for text in ["שָׁלוֹם", "לשָׁל", "abc שָׁלוֹם"] {
        for spacing in [0.0, 0.4, 2.0, -1.0] {
            let mut style = nativeview_layout::TextStyle::sized(40.0);
            style.letter_spacing = spacing;
            engine.with_shaped_text(text, &style, &[], None, |buffer| {
                let run = buffer.layout_runs().next().expect("line");
                let start = text.find('ש').expect("shin");
                let glyphs: Vec<_> = run.glyphs.iter().filter(|g| g.start == start).collect();
                let base = glyphs.iter().find(|g| g.w > 0.0).expect("base");
                let mark = glyphs.iter().find(|g| g.w == 0.0).expect("qamats");
                let x = mark.x + mark.x_offset * mark.font_size
                    - base.x
                    - base.x_offset * base.font_size;
                assert!(
                    (x - 2.8).abs() < 0.01,
                    "{text}: spacing {spacing} put mark at {x}"
                );
            });
        }
    }
}

#[cfg(target_os = "macos")]
#[test]
fn tracking_moves_whole_hebrew_clusters_including_cantillation() {
    let Some(engine) = hebrew_face(false) else {
        return;
    };
    for text in ["בְּרֵאשִׁ֖ית", "פָֽ֝רַשְׂתִּי", "יְרוּשָׁלַ֔םִ"]
    {
        check_cluster_spacing(&engine, "Arial Hebrew", text);
    }
}

#[cfg(target_os = "macos")]
#[test]
fn opentype_positioned_clusters_are_not_reattached_by_kerx() {
    let Some(engine) = hebrew_face(true) else {
        return;
    };
    let mut slot = engine.lock_font_system();
    let input = BufferLine::new(
        "שָׁלוֹם",
        cosmic_text::LineEnding::None,
        cosmic_text::AttrsList::new(&Attrs::new()),
        Shaping::Advanced,
    );
    let mut line = ShapeLine::new(
        &mut slot.fs,
        input.text(),
        input.attrs_list(),
        Shaping::Advanced,
        8,
    );
    let glyphs = &mut line.spans[0].words[0].glyphs;
    let mark = glyphs
        .iter_mut()
        .find(|g| g.start == 0 && g.x_advance == 0.0)
        .expect("positioned mark");
    // Make any override observable even if both layout tables agree.
    mark.x_offset = 0.125;
    let crate::fallback::FontSystemSlot { fs, variations, .. } = &mut *slot;
    variations.apply(fs, &mut line, &input, 40.0, None, 8);
    assert_eq!(
        line.spans[0].words[0]
            .glyphs
            .iter()
            .find(|g| g.start == 0 && g.x_advance == 0.0)
            .expect("mark")
            .x_offset,
        0.125
    );
}

#[test]
fn a_static_tab_uses_the_updated_variable_run_advance() {
    let engine = inter();
    engine.load_font_bytes(crate::tests::build_minimal_test_ttf(
        "TabFace", 400, false, false,
    ));
    let mut slot = engine.lock_font_system();
    let mut source = Buffer::new_empty(Metrics::new(32.0, 40.0));
    source.set_wrap(Wrap::None);
    let base = Attrs::new().family(Family::SansSerif);
    let tab = Attrs::new().family(Family::Name("TabFace"));
    source.set_rich_text(
        [("AV", base.clone()), ("\tX", tab)],
        &base,
        Shaping::Advanced,
        None,
    );
    let text = ShapedText::plain(source, &mut slot);
    let line = text.layout_runs().next().unwrap();
    assert_ne!(line.glyphs[0].font_id, line.glyphs[2].font_id);
    assert!(
        (line.glyphs[3].x - 8.0 * 0.3 * 32.0).abs() < 0.001,
        "{:?}",
        line.glyphs
    );
}

#[test]
fn clearing_or_critical_trim_during_shaping_invalidates_on_the_next_lock() {
    let engine = inter();
    for critical in [true, false] {
        let mut out = ShapedRuns::default();
        engine.shape_runs("Test", 19.0, 400, TextAlign::Left, None, 0.0, &mut out);
        let slot = engine.lock_font_system();
        assert!(!slot.variations.faces.is_empty());
        if critical {
            engine.trim_memory(nativeview_resources::MemoryPressureLevel::Critical);
        } else {
            engine.clear_caches();
        }
        drop(slot);
        assert!(engine.lock_font_system().variations.faces.is_empty());
    }
}

#[test]
fn scaled_outline_hits_do_not_need_the_shaping_cache_or_font_lock() {
    let engine = inter();
    let id = engine.with_font_system(|fs| fs.db().faces().next().unwrap().id);
    let glyph = engine
        .glyph_outline_scaled(id, 1, 19.0, 400, &[])
        .unwrap()
        .0;
    assert!(engine.lock_font_system().variations.faces.is_empty());
    engine.with_font_system(|_| {
        let cached = engine
            .glyph_outline_scaled(id, 1, 19.0, 400, &[])
            .unwrap()
            .0;
        assert!(std::sync::Arc::ptr_eq(&glyph, &cached));
    });
    engine.invalidate_text_scale();
    assert_eq!(engine.outline_cache_len(), 0);
}
