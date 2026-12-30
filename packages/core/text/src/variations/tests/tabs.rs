//! Tab stops, including marks and advancing followers sharing a tab's cluster.

use super::*;
use nativeview_layout::TextStyle;

#[test]
fn half_a_space_is_enough_but_a_smaller_gap_skips_a_stop() {
    assert_eq!(tab_advance(15.0, 2.0, 8), 1.0);
    assert_eq!(tab_advance(15.25, 2.0, 8), 16.75);
    assert_eq!(tab_advance(16.0, 2.0, 8), 16.0);
    assert_eq!(tab_advance(-0.25, 2.0, 8), 16.25);
    assert_eq!(tab_advance(1.0, 0.0, 8), 0.0);
    assert_eq!(tab_advance(1.0, -0.5, 8), 0.0);
    assert_eq!(tab_advance(1.0, 2.0, 0), 0.0);
}

fn tab_faces(check: impl Fn(&str, &CosmicTextEngine)) {
    check(
        "JetBrains Mono",
        &font_from_file("JetBrainsMono-Variable.ttf"),
    );
    check("Inter", &inter());
    #[cfg(target_os = "macos")]
    for name in [
        "/System/Library/Fonts/Menlo.ttc",
        "/System/Library/Fonts/Supplemental/Courier New.ttf",
        "/System/Library/Fonts/Supplemental/Arial.ttf",
    ] {
        if std::path::Path::new(name).is_file() {
            check(name, &font_from_file(name));
        }
    }
}

fn tab_styles(check: impl Fn(&str, &CosmicTextEngine, &TextStyle<&str>, f32)) {
    tab_faces(|name, engine| {
        for size in [12.0, 13.0, 14.0, 16.0] {
            for spacing in [0.0, 0.2, 0.4, 2.0, -1.0] {
                let style = TextStyle {
                    letter_spacing: spacing,
                    ..TextStyle::sized(size)
                };
                let space = engine.with_shaped_text(" ", &style, &[], None, |b| {
                    b.layout_runs().next().expect("space").glyphs[0].w
                });
                check(name, engine, &style, space);
            }
        }
    });
}

#[test]
fn tab_stops_after_one_to_160_columns_leave_at_least_half_a_space() {
    tab_styles(|name, engine, style, space| {
        let step = 8.0 * space;
        for n in 1..=160 {
            let text = format!("{}\tX", "x".repeat(n));
            engine.with_shaped_text(&text, style, &[], None, |b| {
                let line = b.layout_runs().next().expect("tabbed line");
                let tab = &line.glyphs[n];
                let end = line.glyphs[n + 1].x;
                let tolerance = 0.005;
                assert!(
                    tab.w + tolerance >= space * 0.5
                        && tab.w <= step + space * 0.5 + tolerance
                        && (end - (end / step).round() * step).abs() < tolerance,
                    "{name} size {} spacing {} after {n}: tab {}..{end} step {step}",
                    style.font_size,
                    style.letter_spacing,
                    tab.x
                );
            });
        }
    });
}

#[test]
fn consecutive_tabs_reach_all_64_stops() {
    let text = "\t".repeat(64);
    tab_styles(|name, engine, style, space| {
        engine.with_shaped_text(&text, style, &[], None, |b| {
            let line = b.layout_runs().next().expect("tabs");
            assert_eq!(line.glyphs.len(), 64);
            for (i, glyph) in line.glyphs.iter().enumerate() {
                let stop = (i + 1) as f32 * 8.0 * space;
                assert!(
                    (glyph.x + glyph.w - stop).abs() < 0.01,
                    "{name} size {} spacing {} at tab {}: {} vs {stop}",
                    style.font_size,
                    style.letter_spacing,
                    i + 1,
                    glyph.x + glyph.w
                );
            }
        });
    });
}

fn check_tab_followers(engine: &CosmicTextEngine, family: &str, prefix: &str, suffix: &str) {
    for spacing in [0.0, 0.4, 2.0, -1.0] {
        let style = TextStyle {
            font_family: family,
            letter_spacing: spacing,
            ..TextStyle::sized(16.0)
        };
        let text = format!("{prefix}\t{suffix}a\tX");
        let stop = engine.with_shaped_text("\t", &style, &[], None, |b| {
            b.layout_runs().next().expect("one tab").line_w
        });
        engine.with_shaped_text(&text, &style, &[], None, |b| {
            let line = b.layout_runs().next().expect("tab and follower");
            let mut cluster = line.glyphs.iter().filter(|g| g.start == prefix.len());
            let tab = cluster.next().expect("tab space");
            let end = if line.rtl {
                line.line_w - tab.x
            } else {
                tab.x + tab.w
            };
            assert!(
                (end - stop).abs() < 0.001,
                "{family} {text:?} tracking {spacing}: {end} vs {stop}, {:?}",
                line.glyphs
            );
            let mut advancing = 0;
            for g in cluster.filter(|g| g.w > 0.0) {
                advancing += 1;
                let start = if line.rtl {
                    line.line_w - g.x - g.w
                } else {
                    g.x
                };
                assert!(start + 0.001 >= stop, "{text:?}: {g:?} before {stop}");
            }
            if suffix.ends_with('😀') {
                assert_eq!(advancing, 1, "{text:?} should have one advancing emoji");
            }
            let second = line
                .glyphs
                .iter()
                .find(|g| g.start == text.len() - 2)
                .expect("second tab");
            let pen = if line.rtl {
                line.line_w - second.x - second.w
            } else {
                second.x
            };
            let expected = ((pen + stop / 16.0) / stop).ceil() * stop;
            assert!(
                (pen + second.w - expected).abs() < 0.001,
                "{text:?}: {pen} + {} vs {expected}",
                second.w
            );
        });
    }
}

#[test]
fn advancing_followers_start_after_the_tab_gap() {
    let engine = CosmicTextEngine::shared();
    if !engine.has_system_fonts() {
        return;
    }
    for prefix in ["x", "א"] {
        for suffix in ["\u{200d}😀", "\u{20e3}", "\u{093e}"] {
            check_tab_followers(&engine, "", prefix, suffix);
        }
    }
}

#[cfg(target_os = "macos")]
#[test]
fn fallback_marks_use_the_original_tab_face() {
    check_tab_followers(&CosmicTextEngine::shared(), "Menlo", "x", "\u{05b8}");
    if let Some(engine) = hebrew_face(false) {
        check_tab_followers(&engine, "", "x", "\u{0301}");
    }
}

#[test]
fn missing_glyph_advances_do_not_change_the_tab_step() {
    for engine in [inter(), font_from_file("JetBrainsMono-Variable.ttf")] {
        check_tab_followers(&engine, "", "x", "\u{093e}");
    }
}

#[cfg(target_os = "macos")]
#[test]
fn tracked_hebrew_tabs_snap_inside_a_single_shape_word() {
    let Some(engine) = hebrew_face(false) else {
        return;
    };
    for spacing in [0.0, 0.4, 2.0, -1.0] {
        let mut style = TextStyle::sized(40.0);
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
                        // Default tabs span eight spaces. The next eligible
                        // stop is at least half a space past the pen.
                        let stop = ((x + step / 16.0) / step).ceil() * step;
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
    check(&font_from_file("JetBrainsMono-Variable.ttf"));
    check(&inter());
}

#[test]
fn tab_cluster_keeps_its_marks_once_and_snaps_once() {
    tab_cluster_cases(|engine| {
        // hb-shape places these zero-advance followers at the end of one
        // untracked space in both bundled faces. An ordinary space in running
        // text would introduce a word break before the combining mark.
        let base = TextStyle::sized(16.0);
        let space = engine.with_shaped_text(" ", &base, &[], None, |buffer| {
            buffer.layout_runs().next().expect("space").glyphs[0].w
        });
        for spacing in [0.0, 0.4, 2.0, -1.0] {
            let style = TextStyle {
                letter_spacing: spacing,
                ..TextStyle::sized(16.0)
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
        let style = TextStyle::sized(16.0);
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
