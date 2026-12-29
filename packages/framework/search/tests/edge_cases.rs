nativeview_test_support::install_counting_allocator!();

use nativeview_search::{
    DocumentSet, Facets, Index, IntentEntry, IntentMap, IntentMatchKind, IntentScoring,
    IntentScratch, Selection, excerpt,
};

fn ranked(index: &Index, query: &str) -> Vec<usize> {
    index
        .search(query)
        .hits
        .into_iter()
        .map(|h| h.document)
        .collect()
}

#[test]
fn short_unspaced_cjk_queries_match_the_part_inside_a_word() {
    for (text, query) in [
        ("北京市中心", "市"),
        ("東京都", "京都"),
        ("和カタカナ文", "カナ"),
        ("ひらがな", "らが"),
        ("朝𠮷野家", "𠮷野"),
        ("は\u{3099}なな", "ばな"),
        ("ハ\u{309a}ンダ", "パン"),
    ] {
        let mut builder = Index::builder(&[1.0]);
        builder.add(&[text]);
        let result = builder.build().search(query);
        assert_eq!(result.hits.len(), 1, "{query:?} in {text:?}");
        let marked = &text[result.matcher.ranges(text)[0].clone()];
        assert_eq!(
            nativeview_search::fold(marked),
            nativeview_search::fold(query)
        );
    }
}

#[test]
fn fuzzy_distance_counts_unicode_scalars_and_closed_prefixes_stay_closed() {
    for (text, typo) in [
        ("東京大学", "東𠮷京大学 "),
        ("abc𐐀d", "abcd "),
        ("αγάπη", "αγxπη "),
    ] {
        let mut builder = Index::builder(&[1.0]);
        builder.add(&[text]);
        assert_eq!(ranked(&builder.build(), typo), [0], "{typo}");
    }
    let mut builder = Index::builder(&[1.0]);
    builder.add(&["password"]);
    let index = builder.build();
    assert!(index.search("pass ").hits.is_empty());
    assert!(index.search("pass!").hits.is_empty());
    assert_eq!(ranked(&index, "pass"), [0]);
}

#[test]
fn excerpt_rejects_invalid_spans_and_coalesces_overlaps() {
    let text = "🍎 grüße yes";
    let marks = [
        usize::MAX..usize::MAX,
        1..4,
        13..16,
        5..9,
        5..9,
        7..12,
        4..4,
        0..4,
        8..usize::MAX,
    ];
    let result = excerpt(text, &marks, usize::MAX);
    assert_eq!(result.range, 0..text.len());
    assert_eq!(result.marks, [0..4, 5..12, 13..16]);
    for length in 0..=text.len() {
        let found = excerpt(text, &marks, length);
        let passage = &text[found.range];
        assert!(found.marks.windows(2).all(|p| p[0].end <= p[1].start));
        assert!(found.marks.iter().all(|m| !passage[m.clone()].is_empty()));
    }
}

#[test]
fn document_frequency_is_independent_of_repetitions_and_fields() {
    let build = |text| {
        let mut builder = Index::builder(&[1.0, 0.5]);
        builder.add(&["alpha", text]);
        builder.add(&["beta"]);
        builder.intent_phrase(1, "alpha");
        builder.build()
    };
    assert_eq!(
        build("").search("alpha").hits,
        build("alpha alpha alpha").search("alpha").hits
    );
}

#[test]
fn skewed_frequencies_and_small_weights_keep_title_prefix_intent_order() {
    let mut b = Index::builder(&[0.01]);
    b.add(&["passwordless"]);
    b.add(&["vault"]);
    b.intent_phrase(1, "password");
    for _ in 0..40 {
        b.add(&["password"]);
    }
    let hits = ranked(&b.build(), "password");
    assert_eq!(hits, (2..42).chain([0, 1]).collect::<Vec<_>>());
}

#[test]
fn malformed_weights_and_extreme_products_never_make_invalid_hits() {
    for weight in [
        f32::INFINITY,
        f32::NEG_INFINITY,
        f32::NAN,
        -1.0,
        0.0,
        f32::MAX,
    ] {
        let mut b = Index::builder(&[weight, 1.0]);
        b.add(&["search engine", "search engine"]);
        b.add(&["", ""]);
        b.intent_entry(IntentEntry::new(1).phrase("search engine").boost(f32::MAX));
        let hits = b.build().search("search engine").hits;
        assert_eq!(hits.len(), 2);
        assert!(
            hits.iter().all(|h| h.score.is_finite() && h.score > 0.0),
            "{hits:?}"
        );
    }
}

#[test]
fn intent_weights_are_validated_for_every_path_including_stop_words() {
    for bad in [
        f32::INFINITY,
        f32::NEG_INFINITY,
        f32::NAN,
        -1.0,
        0.0,
        f32::MAX,
    ] {
        let map = IntentMap::builder()
            .scoring(IntentScoring {
                exact_phrase: bad,
                contained_phrase: bad,
                token_overlap: bad,
                synonym_factor: bad,
                index_scale: bad,
            })
            .entry(
                IntentEntry::new(4)
                    .phrases(["the", "word", "change password"])
                    .boost(f32::MAX),
            )
            .build();
        for q in ["the", "word", "change", "password other"] {
            let hits = map.query(q);
            assert!(
                hits.iter().all(|h| h.score.is_finite() && h.score > 0.0),
                "{q} {hits:?}"
            );
        }
        let s = map.scoring();
        assert!(
            [
                s.exact_phrase,
                s.contained_phrase,
                s.token_overlap,
                s.index_scale
            ]
            .iter()
            .all(|x| x.is_finite() && *x >= 0.0)
        );
        assert!((0.0..=1.0).contains(&s.synonym_factor));
    }
    let mut builder = Index::builder(&[1.0]).intent_scoring(IntentScoring {
        index_scale: 0.0,
        ..Default::default()
    });
    builder.add(&["unrelated"]);
    builder.intent_phrase(0, "hello");
    assert!(builder.build().search("hello").hits.is_empty());
}

#[test]
fn unknown_neighbors_do_not_hide_contained_phrases() {
    let map = IntentMap::builder()
        .entry(IntentEntry::new(4).phrase("update password"))
        .build();
    let hits = map.query("kindly update password now");
    assert_eq!(hits[0].kind, IntentMatchKind::ContainedPhrase);
    assert_eq!(hits[0].matched_phrase, Some(0));
    assert_ne!(
        map.query("update anything password")[0].kind,
        IntentMatchKind::ContainedPhrase
    );
}

#[test]
fn directional_synonyms_never_reverse_through_groups_or_match_half_a_destination() {
    let map = IntentMap::builder()
        .synonym("passcode", "password")
        .synonym_group(["password", "credentials"])
        .synonym("night", "dark mode")
        .entry(IntentEntry::new(1).phrase("passcode"))
        .entry(IntentEntry::new(2).phrase("credentials"))
        .entry(IntentEntry::new(3).phrase("dark room"))
        .entry(IntentEntry::new(4).phrase("quiet mode"))
        .entry(IntentEntry::new(5).phrase("dark mode"))
        .build();
    let targets = |q| map.query(q).iter().map(|m| m.target).collect::<Vec<_>>();
    assert_eq!(targets("password "), [2]);
    assert_eq!(targets("passcode "), [1, 2]);
    assert_eq!(targets("night "), [5]);
}

#[test]
fn rewritten_matches_report_only_the_phrase_that_matched() {
    let map = IntentMap::builder()
        .synonym("sign out", "logout")
        .entry(IntentEntry::new(1).phrases(["other", "logout"]))
        .entry(IntentEntry::new(2).phrase("other").keyword("logout"))
        .build();
    let hits = map.query("sign out");
    assert_eq!(hits[0].matched_phrase, Some(1));
    assert_eq!(hits[1].matched_phrase, None);
}

#[test]
fn over_budget_queries_are_rejected_whole_and_clear_scratch() {
    let map = IntentMap::builder()
        .entry(IntentEntry::new(0).phrase("alpha"))
        .build();
    let mut builder = Index::builder(&[1.0]).with_intent_map(map.clone());
    builder.add(&["alpha"]);
    let index = builder.build();
    let mut scratch = IntentScratch::new();
    let mut out = map.query("alpha");
    for query in [
        "alpha ".repeat(4096),
        format!("{} alpha", "x".repeat(100_000)),
    ] {
        map.query_into(&query, &mut scratch, &mut out);
        assert!(out.is_empty());
        assert!(index.search(&query).hits.is_empty());
    }
    map.query_into("alpha", &mut scratch, &mut out);
    assert_eq!(out.len(), 1);
}

#[test]
fn facet_matches_stay_in_the_live_domain_even_with_no_filter() {
    let facets = Facets::builder(2).group(1, |_| [0]).build();
    let counts = facets.count(&DocumentSet::all(100), &Selection::default());
    assert_eq!(counts.matching.iter().collect::<Vec<_>>(), [0, 1]);
    assert_eq!(counts.of(0), [2]);
    assert!(counts.of(usize::MAX).is_empty());
    let facets = Facets::builder(2).group(1, |_| [0, usize::MAX]).build();
    assert_eq!(
        facets
            .count(&DocumentSet::all(2), &Selection::default())
            .of(0),
        [2]
    );
}

#[test]
fn document_sets_compare_membership_independent_of_capacity() {
    assert_eq!(DocumentSet::none(200), DocumentSet::default());
    let mut set = DocumentSet::none(512);
    set.insert(63);
    assert_eq!(set, [63].into_iter().collect());
}

#[test]
fn aliases_apply_to_the_entire_snapshot_and_require_real_words() {
    let mut b = Index::builder(&[1.0]);
    b.add(&["number"]);
    let mut b = b
        .alias("number", "no")
        .alias("oops", "")
        .alias("other", "two words");
    b.add(&["no"]);
    b.add(&["oops"]);
    b.add(&["unrelated"]);
    let index = b.build();
    assert_eq!(ranked(&index, "no "), [0, 1]);
    assert_eq!(ranked(&index, "number "), [0, 1]);
    assert_eq!(ranked(&index, "oops"), [2]);
}

#[test]
fn punctuation_and_unicode_digits_never_become_typo_matches() {
    let mut b = Index::builder(&[1.0]);
    b.add(&["product１２３４"]);
    assert!(b.build().search("product１２３５").hits.is_empty());
}

#[test]
fn an_exact_word_also_completes_a_longer_intent_while_typing() {
    let map = IntentMap::builder()
        .entry(IntentEntry::new(1).phrase("pass"))
        .entry(IntentEntry::new(2).phrase("password"))
        .build();
    assert_eq!(
        map.query("pass")
            .iter()
            .map(|m| m.target)
            .collect::<Vec<_>>(),
        [1, 2]
    );
    assert_eq!(map.query("pass ").len(), 1);
}

#[test]
fn short_prefix_highlights_do_not_allocate_per_character_or_per_word() {
    let text = format!("{} {}", "ü".repeat(256), "unrelated ".repeat(512));
    let mut b = Index::builder(&[1.0]);
    b.add(&[&text]);
    let result = b.build().search(&"ue".repeat(200));
    let (ranges, allocations) =
        nativeview_test_support::count_allocs(|| result.matcher.ranges(&text));
    assert_eq!(ranges.len(), 1);
    assert!(allocations <= 12, "allocated {allocations} times");
}
