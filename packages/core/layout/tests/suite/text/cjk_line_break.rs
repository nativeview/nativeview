//! Unit and integration tests for table-driven CJK line breaking (UAX #14 / JIS X 4051
//! kinsoku-shori, Japanese/Chinese phrase-boundary scoring, `text-wrap: balance | pretty`,
//! mixed CJK + ASCII + punctuation, and edge-case/emoji/empty safety).

use nativeview_layout::{
    HeuristicTextMeasurer, TextMeasurer, TextStyle, break_cjk_lines, can_break_between,
    cjk_break_penalty, contains_cjk, is_cjk_char, is_inseparable_pair, is_kinsoku_no_end,
    is_kinsoku_no_start,
};
use nativeview_tables::tables::TextWrap;

fn line_strs(text: &str, max_chars: usize, wrap: TextWrap) -> Vec<&str> {
    let lines = break_cjk_lines(text, max_chars as f32, wrap, 0, |_| 1.0);
    lines.into_iter().map(|l| &text[l.start..l.end]).collect()
}

fn assert_kinsoku_clean(lines: &[&str], context: &str) {
    for (idx, line) in lines.iter().enumerate() {
        if idx > 0
            && let Some(first) = line.chars().next()
        {
            assert!(
                !is_kinsoku_no_start(first),
                "{context}: line {idx} (`{line}`) starts with forbidden kinsoku char `{first}` in {lines:?}"
            );
        }
        if idx + 1 < lines.len()
            && let Some(last) = line.chars().next_back()
        {
            assert!(
                !is_kinsoku_no_end(last),
                "{context}: line {idx} (`{line}`) ends with forbidden kinsoku char `{last}` in {lines:?}"
            );
        }
    }
}

#[test]
fn kinsoku_tables_classify_forbidden_start_end_and_inseparable_pairs() {
    for ch in ['、', '。', '）', '」', '』', '】', '！', '？', '・', 'ー', 'っ', 'ゃ', 'ゅ', 'ょ', 'ッ', 'ャ', 'ュ', 'ョ'] {
        assert!(is_kinsoku_no_start(ch), "expected gyoto kinsoku for `{ch}`");
        assert!(!can_break_between('漢', ch), "must not break before `{ch}`");
    }
    for ch in ['（', '「', '『', '【', '《', '〈', '(', '['] {
        assert!(is_kinsoku_no_end(ch), "expected gyomatsu kinsoku for `{ch}`");
        assert!(!can_break_between(ch, '漢'), "must not break after `{ch}`");
    }
    assert!(is_inseparable_pair('…', '…'));
    assert!(is_inseparable_pair('—', '—'));
    assert!(!can_break_between('…', '…'));
    assert!(!can_break_between('—', '—'));
    assert!(!can_break_between('A', 'B'), "ASCII word stays intact");
    assert!(can_break_between('の', '漢'));
    assert!(is_cjk_char('漢'));
    assert!(is_cjk_char('あ'));
    assert!(is_cjk_char('ア'));
    assert!(is_cjk_char('한'));
    assert!(is_cjk_char('\u{20000}'), "CJK Extension B ideograph");
    assert!(!contains_cjk("Hello, World! 12345"));
    assert!(contains_cjk("Hello 日本語"));
}

#[test]
fn phrase_penalty_prefers_japanese_bunsetsu_and_chinese_particles_over_mid_word_splits() {
    let ja = "美しいデザインを開発する";
    let after_okurigana = ja.find("デザイン").expect("idx");
    let mid_okurigana = ja.find("しい").expect("idx");
    let mid_katakana = ja.find("ザイン").expect("idx");
    let after_particle = ja.find("開発").expect("idx");
    let before_particle = ja.find("を開発").expect("idx");

    let p_okuri_end = cjk_break_penalty(ja, after_okurigana).expect("legal");
    let p_mid_okuri = cjk_break_penalty(ja, mid_okurigana).expect("legal");
    let p_mid_kata = cjk_break_penalty(ja, mid_katakana).expect("legal");
    let p_after_wo = cjk_break_penalty(ja, after_particle).expect("legal");
    let p_before_wo = cjk_break_penalty(ja, before_particle).expect("legal");

    assert!(p_okuri_end < p_mid_okuri, "break after 美しい ({p_okuri_end}) must beat mid-okurigana ({p_mid_okuri})");
    assert!(p_okuri_end < p_mid_kata, "break before katakana word ({p_okuri_end}) must beat mid-katakana ({p_mid_kata})");
    assert!(p_after_wo < p_before_wo, "break after を ({p_after_wo}) must beat before を ({p_before_wo})");

    let zh = "简洁的设计和高效的布局引擎";
    let after_de = zh.find("设计和").expect("idx");
    let mid_sheji = zh.find("计和").expect("idx");
    let after_he = zh.find("高效").expect("idx");
    let p_de = cjk_break_penalty(zh, after_de).expect("legal");
    let p_mid = cjk_break_penalty(zh, mid_sheji).expect("legal");
    let p_he = cjk_break_penalty(zh, after_he).expect("legal");
    assert!(p_de < p_mid, "break after 的 ({p_de}) must beat mid-compound 设计 ({p_mid})");
    assert!(p_he < p_mid, "break after 和 ({p_he}) must beat mid-compound ({p_mid})");
}

#[test]
fn japanese_kinsoku_and_mixed_ascii_wrapping_keep_punctuation_and_words_intact() {
    let cases = [
        ("日本語のレイアウトは、とても美しい。", 10),
        ("「ネイティブ表示」と（高速な描画）を両立します！", 11),
        ("アプリ「NativeView」のバージョン2026が公開されました。", 12),
        ("ゆっくりとしたモーション……それが心地よい。", 10),
        ("レイアウト・エンジンの設計について説明します。", 10),
    ];
    for (text, width) in cases {
        for wrap in [TextWrap::Wrap, TextWrap::Balance, TextWrap::Pretty] {
            let lines = line_strs(text, width, wrap);
            assert!(!lines.is_empty());
            assert_eq!(lines.concat(), text, "lossless reconstruction for `{text}` ({wrap:?})");
            assert_kinsoku_clean(&lines, &format!("{text} ({wrap:?})"));
        }
    }

    // Mixed ASCII token ("NativeView", "2026") must not split mid-word when it fits on the next line.
    let mixed = "新しいNativeViewの設計です";
    let lines = line_strs(mixed, 12, TextWrap::Wrap);
    assert!(
        lines.iter().any(|l| l.contains("NativeView")),
        "ASCII word NativeView must stay intact: {lines:?}"
    );
    assert_kinsoku_clean(&lines, "mixed ASCII");
}

#[test]
fn balanced_cjk_headings_keep_phrases_intact_and_equalize_line_lengths() {
    // 14-char Japanese heading in width 10: greedy might put ~10 + 4, while Balance picks a clean
    // bunsetsu boundary near the midpoint (~7 + 7) without splitting a word!
    let heading = "美しいデザインと高速な描画";
    let balanced = line_strs(heading, 10, TextWrap::Balance);
    assert_eq!(balanced.len(), 2, "expected 2 balanced lines: {balanced:?}");
    assert_eq!(balanced.concat(), heading);
    assert_kinsoku_clean(&balanced, "balanced JA heading");
    // Should break cleanly at `デザインと|高速な描画` or `美しい|デザインと高速な描画` — not mid-katakana!
    assert!(
        balanced.iter().any(|l| l.contains("デザイン")),
        "katakana loanword デザイン must remain intact under Balance: {balanced:?}"
    );
    let len0 = balanced[0].chars().count();
    let len1 = balanced[1].chars().count();
    assert!(
        len0.abs_diff(len1) <= 4,
        "balanced lines should be close in length: {balanced:?} ({len0} vs {len1})"
    );

    // Chinese heading in width 9: breaks cleanly after `的` / `和` with balanced lengths.
    let zh_heading = "简洁的界面设计与高性能渲染";
    let zh_bal = line_strs(zh_heading, 9, TextWrap::Balance);
    assert_eq!(zh_bal.len(), 2, "expected 2 balanced Chinese lines: {zh_bal:?}");
    assert_eq!(zh_bal.concat(), zh_heading);
    let z0 = zh_bal[0].chars().count();
    let z1 = zh_bal[1].chars().count();
    assert!(z0.abs_diff(z1) <= 3, "Chinese balanced lines should be even: {zh_bal:?}");
}

#[test]
fn pretty_wrap_avoids_single_char_cjk_orphans_without_adding_lines() {
    // 11 chars in width 10: greedy would leave a 1-2 char widow on line 2; Pretty pulls a phrase
    // onto line 2 so the final line is substantial while staying at 2 lines!
    let text = "新しいレイアウトの設計書";
    let greedy = line_strs(text, 10, TextWrap::Wrap);
    let pretty = line_strs(text, 10, TextWrap::Pretty);
    assert_eq!(pretty.concat(), text);
    assert_eq!(pretty.len(), greedy.len(), "Pretty must not add extra lines: {pretty:?}");
    assert_kinsoku_clean(&pretty, "pretty JA");
    let last_chars = pretty.last().map_or(0, |l| l.chars().count());
    assert!(last_chars >= 3, "Pretty should avoid 1-2 char CJK orphan on last line: {pretty:?}");
}

#[test]
fn heuristic_measurer_and_text_layout_agree_on_cjk_lines_and_never_panic_on_edge_inputs() {
    let style = TextStyle::<&str> {
        font_size: 16.0,
        text_wrap: TextWrap::Balance,
        ..Default::default()
    };
    let text = "日本語のテキスト描画は、とても綺麗です。";
    let char_w = 16.0 * HeuristicTextMeasurer::CHAR_WIDTH_FACTOR;
    let max_w = char_w * 10.0;
    let (_, mh) = HeuristicTextMeasurer.measure(text, &style, Some(max_w));
    let tl = HeuristicTextMeasurer.text_layout(text, &style, &[], Some(max_w));
    let lh = tl.lines.last().map_or(0.0, |l| l.y + l.height);
    assert!((mh - lh).abs() < 1e-4, "measure ({mh}) and text_layout ({lh}) heights must match");
    let extracted: Vec<&str> = tl.lines.iter().map(|l| &text[l.start..l.end]).collect();
    assert_kinsoku_clean(&extracted, "HeuristicTextMeasurer CJK");

    // Edge cases: empty, newlines, CRLF, emoji ZWJ, combining marks, CJK Ext B, tiny/NaN/neg width.
    let edge_inputs = [
        "",
        "\n",
        "あ\r\nい\n",
        "👨‍👩‍👧‍👦日本語🇯🇵テスト✨",
        "が\u{3099}か\u{3099}っー。）」",
        "（（（（（（",
        "。。。。。。",
        "\u{20000}\u{20001}の\u{20002}\u{20003}。",
        "Supercalifragilisticexpialidocious日本語",
    ];
    for input in edge_inputs {
        for mw in [0.0f32, -10.0, f32::NAN, f32::INFINITY, 1.0, 5.0, 100.0] {
            for wrap in [TextWrap::Wrap, TextWrap::NoWrap, TextWrap::Balance, TextWrap::Pretty] {
                let s = TextStyle::<&str> { font_size: 16.0, text_wrap: wrap, max_lines: 3, ..Default::default() };
                let (w, h) = HeuristicTextMeasurer.measure(input, &s, Some(mw));
                assert!(w.is_finite() && h.is_finite(), "non-finite for `{input}` mw={mw} wrap={wrap:?}");
                let tl = HeuristicTextMeasurer.text_layout(input, &s, &[], Some(mw));
                for l in &tl.lines {
                    assert!(input.is_char_boundary(l.start) && input.is_char_boundary(l.end) && l.start <= l.end);
                }
            }
        }
    }
}

#[test]
fn cjk_variation_selectors_and_combining_marks_preserve_kinsoku_and_script_boundaries() {
    // Variation selector after opening bracket must keep gyomatsu kinsoku forbidden!
    let vs_paren = "（\u{FE00}漢字";
    let after_vs_paren = vs_paren.find('漢').expect("idx");
    assert_eq!(
        cjk_break_penalty(vs_paren, after_vs_paren),
        None,
        "must not break after （ + VS1"
    );

    let vs_quote = "「\u{FE01}テスト";
    let after_vs_quote = vs_quote.find('テ').expect("idx");
    assert_eq!(
        cjk_break_penalty(vs_quote, after_vs_quote),
        None,
        "must not break after 「 + VS2"
    );

    // Combining dakuten on hiragana particle `か\u{3099}` (が) keeps bunsetsu score (10), not Other (30).
    let voiced_ka = "か\u{3099}漢";
    let after_voiced = voiced_ka.find('漢').expect("idx");
    assert_eq!(cjk_break_penalty(voiced_ka, after_voiced), Some(10));

    // Combining acute on Latin `A\u{0301}` before CJK keeps Latin->Kanji boundary score (15)
    // and keeps accented Latin words `A\u{0301}B` unbroken!
    let accented_cjk = "A\u{0301}日本語";
    let after_accented = accented_cjk.find('日').expect("idx");
    assert_eq!(cjk_break_penalty(accented_cjk, after_accented), Some(15));
    let accented_word = "A\u{0301}B";
    let after_a_accent = accented_word.find('B').expect("idx");
    assert_eq!(cjk_break_penalty(accented_word, after_a_accent), None);
}

#[test]
fn cjk_steady_state_measurement_allocates_zero_times_and_tracks_soft_wrap_capitalize_and_trailing_space() {
    use nativeview_tables::tables::TextTransform;
    use nativeview_test_support::count_allocs;

    // 1. 0-alloc steady-state measurement across Wrap, Balance, and Pretty!
    let text = "美しいレイアウトと高速な描画を実現する。新しいテキスト処理エンジンは、日本語と中国語の句読点と禁則処理を守りながら自然に折り返します。";
    let char_w = 16.0 * HeuristicTextMeasurer::CHAR_WIDTH_FACTOR;
    for wrap in [TextWrap::Wrap, TextWrap::Balance, TextWrap::Pretty] {
        let style = TextStyle::<&str> { font_size: 16.0, text_wrap: wrap, ..Default::default() };
        // Warm thread-local scratch once.
        let _ = HeuristicTextMeasurer.measure_metrics(text, &style, Some(char_w * 12.0));
        let ((), allocs) = count_allocs(|| {
            for _ in 0..8 {
                let m = HeuristicTextMeasurer.measure_metrics(text, &style, Some(char_w * 12.0));
                assert!(m.width > 0.0 && m.height > 0.0);
            }
        });
        assert_eq!(allocs, 0, "steady-state CJK measure ({wrap:?}) must allocate 0 times");
    }

    // 2. `soft_wrapped` tracks `\r`, `\r\n`, and `max_lines == 1` truncation accurately:
    //    `HeuristicTextMeasurer::measure` returns `mw` when `soft_wrapped == true`, else `max_line_w`.
    let cr_mw = char_w * 20.0;
    let (cr_w, _) = HeuristicTextMeasurer.measure("日本語\rテスト", &TextStyle::sized(16.0), Some(cr_mw));
    assert!(
        (cr_w - char_w * 3.0).abs() < 1e-3,
        "pure hard CR break must NOT report soft_wrapped (expected {}, got {cr_w})",
        char_w * 3.0
    );
    let style_one = TextStyle::<&str> { font_size: 16.0, max_lines: 1, ..Default::default() };
    let clip_mw = char_w * 5.0;
    let (clip_w, _) = HeuristicTextMeasurer.measure("日本語のとても長いテキストです", &style_one, Some(clip_mw));
    assert!(
        (clip_w - clip_mw).abs() < 1e-3,
        "max_lines == 1 truncation of wrapping CJK text MUST report soft_wrapped (expected {clip_mw}, got {clip_w})"
    );

    // 3. `TextTransform::Capitalize` resets on hard breaks (`\n`/`\r`), never on soft wrap!
    // Use `ß` -> `SS` (2 scalars when capitalized, 1 scalar otherwise) to detect mid-word reset!
    let cap_style = TextStyle::<&str> {
        font_size: 16.0,
        text_transform: TextTransform::Capitalize,
        ..Default::default()
    };
    let soft_word = "日本語abßcd";
    let tl = HeuristicTextMeasurer.text_layout(soft_word, &cap_style, &[], Some(char_w * 5.0));
    // First char after 日本語 is `a` (word_start true -> 1 scalar), `b` (false), `ß` (false -> 1 scalar).
    let ss_cluster = tl.clusters.iter().find(|c| &soft_word[c.start..c.end] == "ß").expect("ß cluster");
    assert!(
        (ss_cluster.width - char_w).abs() < 1e-4,
        "mid-word ß must NOT be capitalized after soft wrap (got {} vs {char_w})",
        ss_cluster.width
    );
    let hard_word = "日本語\nßa";
    let tl_hard = HeuristicTextMeasurer.text_layout(hard_word, &cap_style, &[], Some(char_w * 20.0));
    let ss_hard = tl_hard.clusters.iter().find(|c| &hard_word[c.start..c.end] == "ß").expect("ß after newline");
    assert!(
        (ss_hard.width - char_w * 2.0).abs() < 1e-4,
        "ß after hard newline MUST capitalize to SS (2*char_w), got {}",
        ss_hard.width
    );

    // 4. Trailing ASCII soft space at wrapped line end is collapsed from visual line width.
    let spaced = "日本語 テスト";
    let lines = break_cjk_lines(spaced, 3.0, TextWrap::Wrap, 0, |_| 1.0);
    assert_eq!(lines.len(), 2, "trailing space must not push `日本語 ` to wrap early: {lines:?}");
    assert_eq!(&spaced[lines[0].start..lines[0].end], "日本語 ");
    assert!((lines[0].width - 3.0).abs() < 1e-5, "trailing soft space width must collapse: {:?}", lines[0]);
}

#[test]
fn styled_inline_paragraph_enforces_kinsoku_across_run_boundaries() {
    use nativeview_engine::Viewport;
    use nativeview_layout::{LaidOutScene, TaffyStoreLayout};
    use nativeview_store::{ChangeSet, Length, NodeId, NodeStore};
    use nativeview_tables::tables::{Display, Layout, TextContent, Typography};

    // Real multi-run inline paragraphs:
    // 1. `「` + `<b>重要</b>` + `」` (3 styled inline runs) at max_width = 1.5 chars:
    //    cross-run kinsoku glues `「`+`重` and `要`+`」` into 2 lines instead of 3-4 lines!
    // 2. `<b>重要</b>` + `。` (2 styled inline runs) at max_width = 2.1 chars:
    //    `重` (1) + `要。` (2) -> 2 lines (2*line_h), and at max_width = 1.5 chars:
    //    `重` (1) / `要。` (2) -> 2 lines (NOT 3 lines `重`/`要`/`。`)!
    let fs = 16.0f32;
    let char_w = fs * HeuristicTextMeasurer::CHAR_WIDTH_FACTOR;
    let line_h = fs * HeuristicTextMeasurer::LINE_HEIGHT_FACTOR;

    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let (para_quotes, para_period) = {
        let mut tx = store.tx();
        let para_quotes = tx.create();
        let [s1, s2, s3] = [(); 3].map(|_| tx.create());
        tx.edit::<TextContent>(para_quotes).text("");
        tx.edit::<Typography>(para_quotes).font_size(fs);
        tx.edit::<Layout>(para_quotes).width(Length::points(char_w * 1.5));
        tx.edit::<Layout>(s1).display(Display::Inline);
        tx.edit::<TextContent>(s1).text("「");
        tx.edit::<Layout>(s2).display(Display::Inline);
        tx.edit::<Typography>(s2).font_weight(700);
        tx.edit::<TextContent>(s2).text("重要");
        tx.edit::<Layout>(s3).display(Display::Inline);
        tx.edit::<TextContent>(s3).text("」");
        tx.set_children(para_quotes, &[s1, s2, s3]);

        let para_period = tx.create();
        let [p1, p2] = [(); 2].map(|_| tx.create());
        tx.edit::<TextContent>(para_period).text("");
        tx.edit::<Typography>(para_period).font_size(fs);
        tx.edit::<Layout>(para_period).width(Length::points(char_w * 1.5));
        tx.edit::<Layout>(p1).display(Display::Inline);
        tx.edit::<Typography>(p1).font_weight(700);
        tx.edit::<TextContent>(p1).text("重要");
        tx.edit::<Layout>(p2).display(Display::Inline);
        tx.edit::<TextContent>(p2).text("。");
        tx.set_children(para_period, &[p1, p2]);

        tx.set_children(NodeId::ROOT, &[para_quotes, para_period]);
        tx.commit_into(&mut changes);
        (para_quotes, para_period)
    };

    let mut scene = LaidOutScene::new(TaffyStoreLayout::new());
    scene.set_viewport(Viewport { width: 400.0, height: 400.0, scale_factor: 1.0 });
    scene.commit_frame(&store, &changes);
    let view_q = scene
        .paragraphs()
        .expect("paragraphs")
        .layout_paragraph_view(&store, para_quotes)
        .expect("multi-run quote paragraph view");
    assert_eq!(view_q.run_count, 3, "expected 3 inline runs");
    let (_w, hq) = HeuristicTextMeasurer.measure_paragraph(&view_q, Some(char_w * 1.5));
    assert!(
        (hq - 2.0 * line_h).abs() < 1e-3,
        "cross-run kinsoku must glue 「+重 and 要+」 into 2 lines (expected {}, got {hq})",
        2.0 * line_h
    );

    let view_p = scene
        .paragraphs()
        .expect("paragraphs")
        .layout_paragraph_view(&store, para_period)
        .expect("multi-run period paragraph view");
    assert_eq!(view_p.run_count, 2, "expected 2 inline runs");
    let (_w, hp) = HeuristicTextMeasurer.measure_paragraph(&view_p, Some(char_w * 1.5));
    assert!(
        (hp - 2.0 * line_h).abs() < 1e-3,
        "cross-run kinsoku must glue 要+。 into 2 lines (`重`/`要。`, expected {}, got {hp})",
        2.0 * line_h
    );
}
