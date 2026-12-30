//! Comprehensive tests for intent & synonym matching (`IntentMap` and `Index` integration).

use nativeview_search::{
    Index, IntentEntry, IntentMap, IntentMatchKind, IntentScoring, IntentScratch,
};

fn build_settings_index() -> Index {
    let mut builder = Index::builder(&[4.0, 1.0])
        .synonym_group(["change", "update", "reset", "modify", "aendern"])
        .synonym_group(["password", "passphrase", "credentials", "passwort"])
        .synonym_group(["dark", "night"])
        .synonym_group(["turn on", "enable", "activate"])
        .synonym("sign out", "logout")
        .synonym("passcode", "password");

    let pwd = builder.add(&["Password", "Manage sign-in security and two-factor keys"]);
    let theme = builder.add(&["Appearance", "Color scheme and contrast settings"]);
    let logout = builder.add(&["Log out", "End the active session on this device"]);
    let notif = builder.add(&["Notifications", "Alerts and desktop badges"]);

    builder.intent_phrases(pwd, ["change my password", "reset credentials", "forgot login"]);
    builder.intent_phrases(theme, ["turn on dark mode", "switch theme", "dark appearance"]);
    builder.intent_entry(
        IntentEntry::new(logout)
            .phrases(["logout", "sign out of account"])
            .keyword("disconnect"),
    );
    builder.intent_phrases(notif, ["enable notifications", "mute alerts"]);
    builder.build()
}

#[test]
fn natural_language_intents_match_settings_and_commands() {
    let index = build_settings_index();

    // "change my password" matches the Password setting despite "change" and "my" not in doc text.
    let res = index.search("change my password");
    assert_eq!(res.hits.first().map(|h| h.document), Some(0));

    // Action verb synonym + stop words ("update my passphrase").
    let res2 = index.search("how do I update my passphrase?");
    assert_eq!(res2.hits.first().map(|h| h.document), Some(0));

    // Directional synonym ("passcode" -> "password").
    let res3 = index.search("reset passcode");
    assert_eq!(res3.hits.first().map(|h| h.document), Some(0));

    // Multi-word natural-language intent ("turn on dark mode") beats "enable notifications".
    let res4 = index.search("turn on dark mode");
    assert_eq!(res4.hits.first().map(|h| h.document), Some(1));

    // Multi-word directional phrase synonym ("sign out" -> "logout").
    let res5 = index.search("sign out");
    assert_eq!(res5.hits.first().map(|h| h.document), Some(2));

    // Unicode / German umlaut folding ("Passwort ändern").
    let res6 = index.search("Passwort ändern");
    assert_eq!(res6.hits.first().map(|h| h.document), Some(0));
}

#[test]
fn ranking_tier_order_exact_title_gt_prefix_gt_intent_gt_fuzzy() {
    let mut builder = Index::builder(&[4.0, 1.0]);
    let exact_title_doc = builder.add(&["Password", "Direct settings page"]);
    let prefix_title_doc = builder.add(&["Passwordless", "WebAuthn passkeys"]);
    let intent_only_doc = builder.add(&["Security Vault", "Hardware keys"]);

    builder.intent_phrase(intent_only_doc, "password");
    let index = builder.build();

    // Query "password": exact title > prefix title > intent phrase match.
    let hits: Vec<usize> = index.search("password").hits.iter().map(|h| h.document).collect();
    let pos = |doc: usize| hits.iter().position(|&d| d == doc);
    assert!(pos(exact_title_doc) < pos(prefix_title_doc), "hits={hits:?}");
    assert!(pos(prefix_title_doc) < pos(intent_only_doc), "hits={hits:?}");

    // Query with typo matching fuzzy doc vs exact intent phrase on another doc:
    // intent phrase match beats fuzzy fallback!
    let mut b2 = Index::builder(&[4.0, 1.0]);
    let fuzzy_target = b2.add(&["Security", "System preferences"]);
    let intent_target = b2.add(&["Vault", "Account keys"]);
    b2.intent_phrase(intent_target, "securty");
    let idx2 = b2.build();
    let hits2: Vec<usize> = idx2.search("securty").hits.iter().map(|h| h.document).collect();
    assert_eq!(hits2[0], intent_target, "exact intent must outrank fuzzy typo: {hits2:?}");
    assert!(hits2.contains(&fuzzy_target));
}

#[test]
fn directional_vs_bidirectional_synonyms_and_overlapping_phrases() {
    let mut builder = IntentMap::builder()
        .synonym("passcode", "password")
        .synonym_group(["dark", "night"]);
    builder.add_entry(
        IntentEntry::new(0)
            .phrases(["change password", "change my password", "password"])
            .boost(1.0),
    );
    builder.add_entry(IntentEntry::new(1).phrase("set passcode"));
    builder.add_entry(IntentEntry::new(2).phrase("night mode"));
    let map = builder.build();

    // Overlapping phrases on target 0 deduplicate to one hit picking the exact phrase.
    let hits = map.query("change my password");
    assert_eq!(hits.iter().filter(|m| m.target == 0).count(), 1);
    assert_eq!(hits[0].target, 0);
    assert_eq!(hits[0].kind, IntentMatchKind::ExactPhrase);
    assert_eq!(hits[0].matched_phrase, Some(1));

    // Directional: "passcode" matches target 0 ("password"), but "password" does NOT match target 1 ("passcode").
    let from_hits = map.query("passcode");
    assert!(from_hits.iter().any(|m| m.target == 0));
    assert!(from_hits.iter().any(|m| m.target == 1));
    let reverse_hits = map.query("password");
    assert!(reverse_hits.iter().any(|m| m.target == 0));
    assert!(!reverse_hits.iter().any(|m| m.target == 1));

    // Bidirectional: "dark" matches "night mode" and "night" matches "night mode".
    assert_eq!(map.query("dark mode")[0].target, 2);
    assert_eq!(map.query("night mode")[0].target, 2);
}

#[test]
fn edge_cases_empty_punctuation_stop_words_unicode_and_custom_scoring() {
    let mut builder = IntentMap::builder().scoring(IntentScoring {
        exact_phrase: 2.0,
        ..IntentScoring::default()
    });
    builder.add_entry(IntentEntry::new(10).phrase("Überweisung senden").boost(1.5));
    builder.add_entry(IntentEntry::new(11).phrase("change my password"));
    let map = builder.build();

    // Empty, whitespace, punctuation-only, emoji-only, and stop-word-only queries return empty.
    for q in ["", "   ", "?!—…", "🔑🔒", "how do i my to the"] {
        assert!(map.query(q).is_empty(), "query {q:?} should not match");
    }

    // Unicode + umlaut + punctuation normalization.
    let mut scratch = IntentScratch::new();
    let mut out = Vec::new();
    map.query_into("  UEBERWEISUNG, senden!! ", &mut scratch, &mut out);
    assert_eq!(out.len(), 1);
    assert_eq!(out[0].target, 10);
    assert_eq!(out[0].kind, IntentMatchKind::ExactPhrase);
    assert!((out[0].score - 3.0).abs() < 1e-4, "2.0 * 1.5 boost = 3.0, got {}", out[0].score);

    // Unfinished prefix word on the last token ("change my passw") still finds password intent.
    map.query_into("change my passw", &mut scratch, &mut out);
    assert_eq!(out.first().map(|m| m.target), Some(11));
}

#[test]
fn multi_doc_100_corpus_preserves_exact_gt_prefix_gt_intent_gt_fuzzy() {
    // P1 #7: 100-doc corpus where both "password" and "passwordless" occur across 20 docs each.
    let mut builder = Index::builder(&[4.0, 1.0]);
    let exact_title_doc = builder.add(&["Password", "Primary account password setting"]);
    let prefix_title_doc = builder.add(&["Passwordless", "Primary passkey login setting"]);
    let intent_only_doc = builder.add(&["Security Vault", "Hardware token storage"]);
    for i in 0..19 {
        let body = format!("Reference note {i} mentioning password and passwordless migration");
        builder.add(&["General Reference", &body]);
    }
    for i in 0..78 {
        let title = format!("Other Setting {i}");
        builder.add(&[&title, "Unrelated configuration option"]);
    }
    builder.intent_phrase(intent_only_doc, "password");
    let index = builder.build();
    assert_eq!(index.len(), 100);

    let hits: Vec<usize> = index.search("password").hits.iter().map(|h| h.document).collect();
    let pos = |doc: usize| hits.iter().position(|&d| d == doc);
    assert!(
        pos(exact_title_doc) < pos(prefix_title_doc),
        "exact title must outrank prefix in 100-doc corpus: {hits:?}"
    );
    assert!(
        pos(prefix_title_doc) < pos(intent_only_doc),
        "prefix title must outrank intent in 100-doc corpus: {hits:?}"
    );

    // Fuzzy typo in a 100-doc corpus: exact intent still outranks fuzzy typo fallback.
    let mut b2 = Index::builder(&[4.0, 1.0]);
    let fuzzy_doc = b2.add(&["Security", "System preferences"]);
    let intent_doc = b2.add(&["Vault", "Account keys"]);
    for i in 0..19 {
        let body = format!("Audit log {i} covering security checks");
        b2.add(&["Logs", &body]);
    }
    for i in 0..79 {
        let title = format!("Item {i}");
        b2.add(&[&title, "Misc"]);
    }
    b2.intent_phrase(intent_doc, "securty");
    let idx2 = b2.build();
    let hits2: Vec<usize> = idx2.search("securty").hits.iter().map(|h| h.document).collect();
    assert_eq!(hits2[0], intent_doc, "exact intent must outrank fuzzy in 100-doc corpus: {hits2:?}");
    assert!(hits2.contains(&fuzzy_doc));
}

#[test]
fn verbatim_outranks_directional_and_bidirectional_synonyms_and_nfd_merge_work() {
    // P1 #8: Verbatim token (1.0) > directional synonym (0.92) == bidirectional synonym (0.92)
    // and prefix completions also apply `synonym_factor`.
    let mut builder = IntentMap::builder()
        .synonym("passcode", "password")
        .synonym_group(["secret", "password"]);
    builder.add_entry(IntentEntry::new(0).phrase("change password"));
    builder.add_entry(IntentEntry::new(1).phrase("change passcode"));
    let map = builder.build();

    let verbatim = map.query("update password"); // "update" unknown, "password" verbatim on 0
    let directional = map.query("update passcode"); // "passcode" verbatim on 1, directional syn on 0
    let bidirectional = map.query("update secret"); // "secret" bidirectional syn on 0
    let prefix = map.query("update passw"); // "passw" prefix on 0

    let score_for = |list: &[nativeview_search::IntentMatch], target: usize| {
        list.iter().find(|m| m.target == target).map(|m| m.score)
    };
    let s_verb = score_for(&verbatim, 0).expect("verbatim hit");
    let s_dir = score_for(&directional, 0).expect("directional hit");
    let s_bi = score_for(&bidirectional, 0).expect("bidirectional hit");
    let s_pre = score_for(&prefix, 0).expect("prefix hit");

    assert!(s_verb > s_dir, "verbatim {s_verb} must outrank directional synonym {s_dir}");
    assert!((s_dir - s_bi).abs() < 1e-6, "directional {s_dir} must equal bidirectional {s_bi}");
    assert!(s_verb > s_pre, "verbatim {s_verb} must outrank prefix completion {s_pre}");

    // P2 #13: NFD combining mark at query end still enables open-word prefix completion,
    // invalid NaN/negative boosts are ignored, and `with_intent_map` merges with builder intents.
    let mut b_nfd = IntentMap::builder();
    b_nfd.add_entry(IntentEntry {
        target: 0,
        phrases: vec!["réinitialiser".into()],
        keywords: Vec::new(),
        boost: f32::NAN,
    });
    let nfd_map = b_nfd.build();
    let nfd_hits = nfd_map.query("re\u{301}ini");
    assert_eq!(nfd_hits.first().map(|m| m.target), Some(0));
    assert!(nfd_hits[0].score.is_finite());

    let mut prebuilt = IntentMap::builder();
    prebuilt.add_phrase(0, "prebuilt intent");
    let mut idx_b = Index::builder(&[4.0]).with_intent_map(prebuilt.build());
    let d0 = idx_b.add(&["Alpha"]);
    let d1 = idx_b.add(&["Beta"]);
    idx_b.intent_phrase(d1, "builder intent");
    let idx = idx_b.build();
    assert_eq!(idx.search("prebuilt intent").hits.first().map(|h| h.document), Some(d0));
    assert_eq!(idx.search("builder intent").hits.first().map(|h| h.document), Some(d1));
}

#[test]
fn a_rewrite_cannot_claim_a_slot_already_matched_verbatim() {
    let hits = build_settings_index().search("turn on notifications").hits;
    assert_eq!(hits.iter().map(|h| h.document).collect::<Vec<_>>(), [3, 1]);
    assert!(hits[0].score > hits[1].score);
}

#[test]
fn an_all_stop_word_rewrite_must_cover_the_whole_raw_query() {
    let map = IntentMap::builder()
        .synonym("do it", "execute")
        .entry(IntentEntry::new(0).phrase("execute"))
        .entry(IntentEntry::new(1).phrase("change password"))
        .build();
    assert_eq!(map.query("do it")[0].target, 0);
    for query in ["do it password", "password do it"] {
        let hits = map.query(query);
        assert_eq!(hits.iter().map(|h| h.target).collect::<Vec<_>>(), [1]);
    }
    assert!(map.query("please do it").is_empty());
}

#[test]
fn repeated_and_overlapping_rewrites_credit_each_position_once() {
    let map = IntentMap::builder()
        .synonym("red blue", "alpha")
        .synonym("blue green", "beta")
        .entry(IntentEntry::new(1).keywords(["alpha", "beta"]))
        .build();
    let weights = map.scoring();
    for query in [
        "red blue green",
        "red blue red blue",
        "red blue please blue green",
    ] {
        let hit = map.query(query)[0];
        assert_eq!(hit.kind, IntentMatchKind::TokenIntent);
        assert!((hit.score - weights.token_overlap * weights.synonym_factor * 1.18).abs() < 1e-6);
    }
    let partial = map.query("red blue green unrelated")[0];
    assert!((partial.score - weights.token_overlap * weights.synonym_factor * 0.75).abs() < 1e-6);
}

#[test]
fn directional_phrase_destinations_inherit_group_membership_in_either_order() {
    let group = ["turn on", "enable", "activate"];
    for builder in [
        IntentMap::builder()
            .synonym_group(group)
            .synonym("switch on", "turn on"),
        IntentMap::builder()
            .synonym("switch on", "turn on")
            .synonym_group(group),
    ] {
        let map = builder
            .entry(IntentEntry::new(1).phrase("enable notifications"))
            .entry(IntentEntry::new(2).phrase("turn on notifications"))
            .entry(IntentEntry::new(3).phrase("switch on"))
            .build();
        for query in ["switch on", "switch on notifications"] {
            let hits = map.query(query);
            let scores: Vec<_> = hits
                .iter()
                .filter(|h| h.target != 3)
                .map(|h| h.score)
                .collect();
            assert_eq!(scores.len(), 2, "{query}: {hits:?}");
            assert_eq!(scores[0], scores[1], "{query}: {hits:?}");
        }
        for reverse in ["turn on", "enable", "activate"] {
            assert!(map.query(reverse).iter().all(|h| h.target != 3));
        }
    }
}

#[test]
fn disabling_exact_phrases_still_allows_token_scores() {
    let map = IntentMap::builder()
        .scoring(IntentScoring {
            exact_phrase: 0.0,
            ..Default::default()
        })
        .entry(IntentEntry::new(1).phrase("reset password"))
        .entry(IntentEntry::new(2).keyword("password"))
        .build();
    let hits = map.query("reset password");
    assert_eq!(hits.len(), 2);
    assert!(
        hits.iter()
            .all(|h| h.kind == IntentMatchKind::TokenIntent && h.score > 0.0)
    );
}

#[test]
fn intent_completion_requires_three_folded_scalars() {
    let map = IntentMap::builder()
        .entry(IntentEntry::new(1).phrase("東京都庁"))
        .entry(IntentEntry::new(2).phrase("𐐀𐐁𐐂𐐃"))
        .build();
    for short in ["東", "東京", "𐐀", "𐐀𐐁"] {
        assert!(map.query(short).is_empty(), "{short}");
    }
    for prefix in ["東京都", "𐐀𐐁𐐂"] {
        assert_eq!(map.query(prefix).len(), 1);
    }
}

#[test]
fn custom_stop_words_follow_the_query_tokenizer() {
    let map = IntentMap::builder()
        .without_stop_words()
        .stop_word(" …KÍNDLY! ")
        .stop_word("?!")
        .entry(IntentEntry::new(0).phrase("reset password"))
        .build();
    assert_eq!(
        map.query("kindly reset password")[0].kind,
        IntentMatchKind::ExactPhrase
    );
}
