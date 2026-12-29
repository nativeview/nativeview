use nativeview_search::{Index, IntentEntry, IntentMap, excerpt, fold, words};

fn marks<'a>(query: &str, text: &'a str) -> Vec<&'a str> {
    let mut index = Index::builder(&[1.0]);
    index.add(&[text]);
    let results = index.build().search(query);
    let ranges = results.matcher.ranges(text);
    assert!(ranges.windows(2).all(|p| p[0].end <= p[1].start));
    let cut = excerpt(text, &ranges, text.len());
    assert_eq!(
        cut.marks
            .into_iter()
            .map(|r| r.start + cut.range.start..r.end + cut.range.start)
            .collect::<Vec<_>>(),
        ranges
    );
    ranges.into_iter().map(|r| &text[r]).collect()
}

#[test]
fn partial_highlights_keep_the_original_combining_sequence() {
    let text = "🎈ÜBER 🦋U\u{308}BER 🐈U\u{308}\u{301}ber";
    for query in ["u", "ue", "ueb"] {
        let expected = if query == "ueb" {
            ["ÜB", "U\u{308}B", "U\u{308}\u{301}b"]
        } else {
            ["Ü", "U\u{308}", "U\u{308}\u{301}"]
        };
        assert_eq!(marks(query, text), expected, "{query}");
    }
    assert_eq!(
        marks("beleuchtung", "Gru\u{308}nbeleuchtung"),
        ["beleuchtung"]
    );
    assert_eq!(marks("cafe", "cafe\u{301}teria"), ["cafe\u{301}"]);
    assert_eq!(marks("stras", "😀Straße"), ["Straß"]);
    assert_eq!(marks("ista", "𐐀İstanbul"), ["İsta"]);
}

#[test]
fn combining_marks_alone_never_open_an_empty_prefix() {
    let mut builder = Index::builder(&[1.0]);
    builder.add(&["anything"]);
    let index = builder.build();
    for q in ["\u{345}", "\u{301}\u{345}", "…!\u{345}"] {
        assert!(index.search(q).hits.is_empty(), "{q:?}");
        assert_eq!(words(q).count(), 0);
    }
}

#[test]
fn compatibility_ligatures_and_combining_marks_share_the_intent_tokenizer() {
    let text = "Oﬃce a\u{1ab0}ﬀair";
    assert_eq!(fold(text), "office affair");
    assert_eq!(marks("off", text), ["Oﬃ"]);
    assert_eq!(marks("aff", text), ["a\u{1ab0}ﬀ"]);
    let map = IntentMap::builder()
        .entry(IntentEntry::new(1).phrase(text))
        .build();
    assert_eq!(
        map.query("office affair")[0].kind,
        nativeview_search::IntentMatchKind::ExactPhrase
    );
}

#[test]
fn voiced_kana_and_final_sigma_are_canonical_in_text_and_intents() {
    for (composed, decomposed) in [
        ("がっこう", "か\u{3099}っこう"),
        ("パンダ", "ハ\u{309a}ンダ"),
        ("ヴァ", "ウ\u{3099}ァ"),
        ("バス", "ハ\u{3099}ス"),
        ("ΣΙΓΜΟΣ", "σιγμος"),
    ] {
        assert_eq!(fold(composed), fold(decomposed));
        assert_eq!(marks(composed, decomposed), [decomposed]);
        let map = IntentMap::builder()
            .entry(IntentEntry::new(0).phrase(composed))
            .build();
        assert_eq!(
            map.query(decomposed)[0].kind,
            nativeview_search::IntentMatchKind::ExactPhrase
        );
    }
    assert_ne!(fold("かき"), fold("がき"));
}

#[test]
fn every_mixed_script_prefix_and_excerpt_is_sliceable() {
    let text = "🍎Straße Œuvre U\u{308}ber e\u{301}cole ﬃeld İpek 𐐀𐐁 𠮷野家 東京 カタカナ ときと\u{3099}き";
    let mut b = Index::builder(&[1.0]);
    b.add(&[text]);
    let index = b.build();
    for word in words(text) {
        for (start, c) in word.folded.char_indices() {
            let prefix = &word.folded[..start + c.len_utf8()];
            let result = index.search(prefix);
            let ranges = result.matcher.ranges(text);
            assert!(
                ranges.iter().any(|r| r.start == word.range.start),
                "{prefix:?}"
            );
            assert!(ranges.windows(2).all(|p| p[0].end <= p[1].start));
            for size in 0..=text.len() {
                let found = excerpt(text, &ranges, size);
                let passage = &text[found.range.clone()];
                assert!(found.marks.iter().all(|m| !passage[m.clone()].is_empty()));
            }
        }
    }
}
