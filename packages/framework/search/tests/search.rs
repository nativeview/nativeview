//! What somebody types and what they find.

use nativeview_search::{Index, excerpt};

/// Title, author and text.
const LIBRARY: [[&str; 3]; 7] = [
    [
        "Building regulations § 47 (3) No. 6b",
        "City of Köln",
        "Rules for scaffolding, fire protection and noise.",
    ],
    [
        "Building regulations § 4",
        "City of Köln",
        "Definitions. Section 47 names the fines.",
    ],
    [
        "Bicycle repair at home",
        "Zoë Müller",
        "Brakes, chains and tyres. A repair manual with 47 pictures.",
    ],
    [
        "Handbuch der Straßenbeleuchtung",
        "Jörg Weiß",
        "Laternen, Masten und Verkehrssicherungspflicht.",
    ],
    [
        "The fire station",
        "Emil Koenig",
        "A story about a fire engine.",
    ],
    ["Noise", "D. Kahneman", "A flaw in human judgement."],
    ["", "", ""],
];

fn index() -> Index {
    let mut index = Index::builder(&[4.0, 2.0, 1.0])
        .alias("number", "no")
        .alias("section", "s");
    for fields in &LIBRARY {
        index.add(fields);
    }
    index.build()
}

#[test]
fn queries_and_what_they_find() {
    let index = index();
    let mut wrong = Vec::new();
    for (query, wanted) in [
        // Order and signs do not matter; the title counts more than the text.
        ("§ 47 building", &[0, 1][..]),
        ("building 47", &[0, 1]),
        ("BUILDING §47", &[0, 1]),
        ("47", &[0, 1, 2]),
        // Figures are what they are, but the last word may be unfinished.
        ("4 building", &[1]),
        ("building 4", &[1, 0]),
        ("6 building", &[]),
        ("no 6b", &[0]),
        ("number 6b", &[0]),
        ("6b numb", &[0]),
        // Umlauts and accents, written in any way.
        ("köln", &[0, 1]),
        ("koeln", &[0, 1]),
        ("koln", &[0, 1, 4]),
        ("König", &[4]),
        ("strassenbeleuchtung", &[3]),
        ("zoe muller", &[2]),
        // While somebody types, and inside compound words.
        ("bicy", &[2]),
        ("b", &[2, 0, 1]),
        ("beleuchtung", &[3]),
        ("sicherung", &[3]),
        // Typing errors, but not for a word that exists.
        ("bycicle", &[2]),
        ("reguations 47", &[0, 1]),
        ("scafolding", &[0]),
        ("scaffloding", &[0]),
        ("nosie", &[5, 0]),
        ("fire engine", &[4]),
        ("fira", &[4, 0]),
        // Nothing.
        ("", &[]),
        ("   ", &[]),
        ("§§ –", &[]),
        ("fire bicycle", &[]),
        ("quantum", &[]),
        ("💥", &[]),
    ] {
        let found: Vec<usize> = index
            .search(query)
            .hits
            .iter()
            .map(|hit| hit.document)
            .collect();
        if found != wanted {
            wrong.push(format!("{query:?} finds {found:?} instead of {wanted:?}"));
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

#[test]
fn a_space_closes_the_last_word() {
    let index = index();
    assert_eq!(index.search("fir").hits.len(), 2);
    assert!(index.search("fir ").hits.is_empty());
    assert_eq!(index.search("4 ").hits.len(), 1);
}

#[test]
fn words_that_stand_together_come_first() {
    let mut index = Index::builder(&[1.0]);
    index.add(&["cup of tea, milk of the glass"]);
    index.add(&["the tea of a cup about glass milk"]);
    let index = index.build();
    assert_eq!(index.search("glass milk ").hits[0].document, 1);
    assert_eq!(index.search("cup of ").hits[0].document, 0);
}

#[test]
fn what_was_found_is_marked_in_any_text() {
    let index = index();
    let marked = |query: &str, text: &str| -> Vec<String> {
        index
            .search(query)
            .matcher
            .ranges(text)
            .into_iter()
            .map(|r| text[r].to_owned())
            .collect()
    };
    assert_eq!(
        marked("koeln 47", "§ 47 der Kölner Bauordnung, Köln"),
        ["47", "Köln"]
    );
    // Only the part that was typed.
    assert_eq!(
        marked("beleuchtung", "Handbuch der Straßenbeleuchtung"),
        ["beleuchtung"]
    );
    assert_eq!(
        marked("strassen", "Handbuch der Straßenbeleuchtung"),
        ["Straßen"]
    );
    assert_eq!(marked("regu", "Building regulations"), ["regu"]);
    // The whole word if it was mistyped or named otherwise.
    assert_eq!(marked("bycicle", "Bicycle repair"), ["Bicycle"]);
    assert_eq!(marked("number", "No. 6b"), ["No"]);
    assert_eq!(marked("num", "No. 6b, Number 7"), ["No", "Number"]);
    assert!(marked("", "Building").is_empty() && marked("quantum", "Building").is_empty());
}

#[test]
fn marks_never_overlap_and_lie_between_letters() {
    let index = index();
    let texts: Vec<&str> = LIBRARY.iter().flatten().copied().collect();
    let everything = texts.join(" · ");
    for word in everything
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
    {
        for cut in word
            .char_indices()
            .map(|(at, _)| at)
            .skip(1)
            .chain([word.len()])
        {
            let results = index.search(&word[..cut]);
            assert!(!results.hits.is_empty(), "{}", &word[..cut]);
            let ranges = results.matcher.ranges(&everything);
            assert!(ranges.windows(2).all(|pair| pair[0].end <= pair[1].start));
            assert!(ranges.iter().all(|r| !everything[r.clone()].is_empty()));
            let passage = excerpt(&everything, &ranges, 80);
            assert!(
                !passage.marks.is_empty()
                    && passage
                        .marks
                        .iter()
                        .all(|m| everything[passage.range.clone()].get(m.clone()).is_some())
            );
        }
    }
}

#[test]
fn an_empty_index_finds_nothing() {
    let index = Index::builder(&[]).build();
    assert!(
        index.is_empty()
            && index.search("x").hits.is_empty()
            && index.search("letters").hits.is_empty()
    );
}

#[test]
fn extreme_field_weights_keep_exact_ahead_of_prefix_before_rounding() {
    for (weight, fillers) in [(f32::MAX, 6), (f32::from_bits(1), 0)] {
        let mut b = Index::builder(&[weight]);
        b.add(&["passwordless"]);
        b.add(&["password"]);
        for _ in 0..fillers {
            b.add(&["unrelated"]);
        }
        let hits = b.build().search("password").hits;
        assert_eq!(hits.iter().map(|h| h.document).collect::<Vec<_>>(), [1, 0]);
        assert!(hits.iter().all(|h| h.score.is_finite() && h.score > 0.0));
    }
}

#[test]
fn closed_prefixes_find_and_mark_the_first_later_occurrence_even_when_overlapping() {
    for (text, query, expected) in [
        ("passpass", "pass ", 4..8),
        ("ababab", "abab!", 2..6),
        ("αβγδαβγδ", "αβγδ ", 8..16),
    ] {
        let mut b = Index::builder(&[1.0]);
        b.add(&[text]);
        let result = b.build().search(query);
        assert_eq!(result.hits.len(), 1, "{query}");
        assert_eq!(result.matcher.ranges(text), [expected]);
    }
}

#[test]
fn greek_tonos_vowels_fold_equally_in_both_normalizations() {
    assert_eq!(
        nativeview_search::fold("Ελλάδα"),
        nativeview_search::fold("Ελλα\u{301}δα")
    );
    assert_eq!(nativeview_search::fold("ΆΈΉΊΌΎΏ"), "αεηιουω");
}
