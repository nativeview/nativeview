//! Incremental edits are compared with independently built snapshots.
use nativeview_search::{DocumentSet, Facets, Index, IntentEntry, IntentMap, Selection};

#[test]
fn replacing_a_document_retracts_all_its_old_postings_and_intents() {
    let prebuilt = IntentMap::builder()
        .entry(IntentEntry::new(0).phrase("obsolete"))
        .entry(IntentEntry::new(1).phrase("shortcut"))
        .build();
    let mut b = Index::builder(&[4.0, 1.0])
        .alias("number", "no")
        .with_intent_map(prebuilt);
    b.add(&["old old", "obsolete old"]);
    b.intent_phrase(0, "discarded");
    b.add(&["unrelated"]);
    let mut index = b.build();
    let before = index.clone();
    assert!(!index.replace(usize::MAX, &["wrong"]));
    assert!(!index.replace(0, &["too", "many", "fields"]));
    assert_eq!(index.search("old").hits, before.search("old").hits);
    assert!(index.replace(0, &["new number", "new"]));
    for q in ["old", "obsolete", "discarded"] {
        assert!(index.search(q).hits.is_empty(), "{q}");
        assert!(!before.search(q).hits.is_empty(), "{q}");
    }
    assert_eq!(index.search("shortcut").hits[0].document, 1);
    assert_eq!(index.search("new no").hits[0].document, 0);
    assert!(
        index
            .intents()
            .is_some_and(|map| map.query("obsolete").is_empty())
    );
    assert_eq!(index.len(), 2);
}

#[test]
fn removals_preserve_ids_recalibrate_and_never_resurrect_stale_hits() {
    let mut b = Index::builder(&[1.0]);
    for title in ["shared", "shared shared", "keeper"] {
        b.add(&[title]);
    }
    b.intent_phrase(0, "trash");
    b.intent_phrase(2, "shared");
    let mut index = b.build();
    assert!(!index.remove(3));
    assert!(index.remove(0));
    assert!(!index.remove(0));
    assert!(!index.replace(0, &["resurrect"]));
    assert!(index.search("trash").hits.is_empty());
    assert_eq!(index.len(), 2);
    let mut clean = Index::builder(&[1.0]);
    clean.add(&["shared"]);
    clean.add(&["keeper"]);
    clean.intent_phrase(1, "shared");
    let clean = clean.build();
    let hits = index.search("shared").hits;
    assert_eq!(hits.iter().map(|h| h.document).collect::<Vec<_>>(), [1, 2]);
    assert_eq!(
        hits.iter().map(|h| h.score).collect::<Vec<_>>(),
        clean
            .search("shared")
            .hits
            .iter()
            .map(|h| h.score)
            .collect::<Vec<_>>()
    );
    assert!(index.remove(1));
    let only = index.search("shared");
    assert_eq!(only.hits.len(), 1);
    assert_eq!(only.hits[0].document, 2);
    assert!(only.hits[0].score.is_finite() && only.hits[0].score > 0.0);
    assert!(only.matcher.is_empty());
    assert!(index.remove(2));
    assert!(index.is_empty());
    assert!(index.search("shared").hits.is_empty());
    assert!(index.intents().is_none_or(IntentMap::is_empty));
}

#[test]
fn facet_replacement_and_removal_change_counts_even_without_a_selection() {
    let mut facets = Facets::builder(66)
        .group(2, |d| [d % 2])
        .group(3, |d| [d % 3])
        .build();
    let all = DocumentSet::all(100);
    assert!(!facets.replace(65, &[&[0], &[3]]));
    assert!(!facets.replace(65, &[&[0]]));
    assert_eq!(facets.count(&all, &Selection::default()).of(0), [33, 33]);
    assert!(facets.replace(65, &[&[0, 0], &[0, 1]]));
    assert!(facets.remove(64));
    assert!(!facets.remove(64));
    assert!(!facets.replace(64, &[&[1], &[0]]));
    assert!(!facets.remove(usize::MAX));
    let counts = facets.count(&all, &Selection::default());
    assert_eq!(counts.matching.len(), 65);
    assert!(!counts.matching.contains(64));
    assert_eq!(counts.of(0), [33, 32]);
    assert_eq!(counts.of(1), [23, 22, 21]);
    let filtered = facets.count(&all, &[(1, 0)].into_iter().collect());
    assert_eq!(filtered.of(0), [12, 11]);
    assert_eq!(filtered.of(1), counts.of(1));
}

#[test]
fn replacing_the_intent_map_only_exposes_live_documents() {
    let mut b = Index::builder(&[1.0]);
    b.add(&["one"]);
    b.add(&["two"]);
    b.intent_phrase(1, "old");
    b.intent_phrase(usize::MAX, "invalid");
    let mut index = b.build();
    assert_eq!(index.intents().map(IntentMap::len), Some(1));
    assert!(index.remove(0));
    index.replace_intents(
        IntentMap::builder()
            .entry(IntentEntry::new(0).phrase("deleted"))
            .entry(IntentEntry::new(1).phrase("new"))
            .entry(IntentEntry::new(2).phrase("missing"))
            .build(),
    );
    assert_eq!(index.intents().map(IntentMap::len), Some(1));
    assert_eq!(index.search("new").hits[0].document, 1);
    for q in ["old", "missing", "deleted"] {
        assert!(index.search(q).hits.is_empty());
    }
}

#[test]
fn many_edits_match_rebuilding_only_live_documents() {
    let choices = [
        "alpha alpha beta",
        "number",
        "🎈Café Straße",
        "東京大学",
        "beta alpha",
        "alphabet",
        "",
    ];
    let mut fields = [Some("initial"); 70];
    let mut b = Index::builder(&[1.0]).alias("number", "no");
    for title in fields.into_iter().flatten() {
        b.add(&[title]);
    }
    let mut index = b.build();
    for step in 0..210 {
        let doc = (step * 13) % fields.len();
        if step >= 140 {
            fields[doc] = None;
            assert!(index.remove(doc));
        } else {
            let new = choices[(step / 3) % choices.len()];
            fields[doc] = Some(new);
            assert!(index.replace(doc, &[new]));
        }
        let mut clean = Index::builder(&[1.0]).alias("number", "no");
        let mut ids = Vec::new();
        for (id, title) in fields.iter().enumerate() {
            if let Some(title) = title {
                ids.push(id);
                clean.add(&[title]);
            }
        }
        let clean = clean.build();
        assert_eq!(index.len(), ids.len());
        for q in [
            "initial",
            "alpha",
            "alpha beta",
            "alhpa",
            "number",
            "no",
            "cafe",
            "strass",
            "大学",
        ] {
            let mut expected = clean.search(q);
            for h in &mut expected.hits {
                h.document = ids[h.document];
            }
            let actual = index.search(q);
            assert_eq!(actual.hits, expected.hits, "step {step}, {q}");
            assert_eq!(actual.matcher, expected.matcher, "step {step}, {q}");
        }
    }
}
