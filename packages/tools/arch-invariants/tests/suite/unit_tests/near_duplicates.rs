//! `[INV:no-near-duplicate-functions]` detector: small edits it must see through, and what it must
//! leave alone.

use nativeview_arch_invariants::dup_functions::{
    evaluate_near_duplicates, find_near_duplicate_pairs, find_near_duplicates, near::{NearDupTable, NEAR_DUP_TABLES},
    near_records, Family, NearDuplicatePair, NEAR_DUP_MIN_TOKENS,
};
use nativeview_arch_invariants::source_lexer::Lang;

/// A body of exactly `tokens` tokens (`statements` of 5, padded) with two parameters and a local.
fn body_of(tokens: usize) -> String {
    let mut body = "let mut acc = a ;".to_string();
    let mut n = 2 + 6;
    let mut i = 0;
    while n + 6 <= tokens {
        body += &format!(" acc = step{i} ( b ) ;").replace("( b )", if i % 2 == 0 { "+ b" } else { "* a" });
        n += 6;
        i += 1;
    }
    while n < tokens {
        body += " ;";
        n += 1;
    }
    format!("{{ {body} }}")
}

fn function(name: &str, body: &str) -> String {
    format!("fn {name}(a: u32, b: u32) {body}\n")
}

/// Tokens of a flat body written with one space between tokens.
fn tokens_of(body: &str) -> usize {
    body.split_whitespace().count()
}

fn pair_of(a: &str, b: &str) -> Vec<NearDuplicatePair> {
    find_near_duplicates(&[("a/src/a.rs", a), ("b/src/b.rs", b)])
}

/// A `let` prepended to a copy shifts the first-use index of every later binding: it must not
/// change the windows it does not touch.
#[test]
fn a_prepended_let_does_not_hide_a_copy() {
    for tokens in [60, 80, 200] {
        let original = body_of(tokens);
        let extended = original.replacen('{', "{ let extra = 0 ;", 1).replacen("let mut acc = a", "let mut acc = extra", 1);
        let pairs = pair_of(&function("original", &original), &function("copy", &extended));
        assert_eq!(pairs.len(), 1, "{tokens} tokens: {pairs:#?}");
        let pure = original.replacen('{', "{ let extra = 0 ;", 1);
        let pairs = pair_of(&function("original", &original), &function("copy", &pure));
        assert!(pairs.len() == 1 && pairs[0].jaccard_bp > 8_500, "{tokens} tokens: {pairs:#?}");
    }
}

/// Swapping the first two bindings, or adding a parameter, renumbers every later slot too.
#[test]
fn swapped_bindings_do_not_hide_a_copy() {
    let tail = " p = p + one ( q ) ; q = q * two ( p ) ; three ( p , q ) ; p = four ( q ) - p ; q = five ( p , p ) ; six ( q ) ; seven ( p ) ; p = eight ( p ) ; nine ( q , q , p )";
    let a = function("original", &format!("{{ let mut p = a ; let mut q = b ;{tail} }}"));
    let b = function("copy", &format!("{{ let mut q = b ; let mut p = a ;{tail} }}"));
    assert_eq!(pair_of(&a, &b).len(), 1);
}

/// Every single interior edit of the smallest bodies in scope is found (k = 7 had a dead zone from
/// 60 to 68 tokens), whatever the token and however repetitive the body.
#[test]
fn one_edit_in_a_60_token_body_is_found_at_every_position() {
    for tokens in 60..=68 {
        let body = body_of(tokens);
        assert_eq!(tokens_of(&body), tokens, "the generated body has the length under test");
        let words: Vec<&str> = body.split(' ').collect();
        // After `{ let mut acc`: editing the declared name renames every mention of it.
        for at in 4..words.len() - 1 {
            let mut edited = words.clone();
            edited[at] = "edited";
            let pairs = pair_of(&function("original", &body), &function("copy", &edited.join(" ")));
            assert_eq!(pairs.len(), 1, "{tokens} tokens, `{}` at {at} edited", words[at]);
        }
    }
    let repetitive = format!("{{ {}}}", "push ( a ) ; ".repeat(12));
    assert_eq!(tokens_of(&repetitive), 62);
    let edited = repetitive.replacen("push ( a ) ; push ( a )", "push ( a ) ; pop ( a )", 1);
    assert_eq!(pair_of(&function("original", &repetitive), &function("copy", &edited)).len(), 1, "repeated windows count once each");
}

/// One name twice in one file is an overload set only where the language has overloading.
#[test]
fn same_name_in_one_file_is_exempt_only_with_overloading() {
    let (body, edited) = (body_of(80), body_of(80).replacen("step3", "edited", 1));
    let f = |body: &str| function("f", body);
    for source in [
        format!("mod a {{ {} }}\nmod b {{ {} }}\n", f(&body), f(&edited)),
        format!("impl One for T {{ {} }}\nimpl Two for T {{ {} }}\n", f(&body), f(&edited)),
    ] {
        let pairs = find_near_duplicates(&[("a/src/a.rs", &source)]);
        assert_eq!(pairs.len(), 1, "Rust has no overloading: {source}");
        assert_eq!(pairs[0].a.name, pairs[0].b.name);
    }
    let cxx = |body: &str, qualifier: &str| format!("int at(int a, int b) {qualifier} {}\n", body.replace("let mut acc", "int acc"));
    let overloads = format!("struct Box {{\n{}{}}};\n", cxx(&body, ""), cxx(&edited, "const"));
    assert!(find_near_duplicates(&[("a/box.hpp", &overloads)]).is_empty());
    let renamed = overloads.replacen("int at(", "int get(", 1);
    assert_eq!(find_near_duplicates(&[("a/box.hpp", &renamed)]).len(), 1);
}

/// A class of exact duplicates takes part once, so `n` copies of a body and one near copy are one
/// pair, never `n`; the result does not depend on the record order.
#[test]
fn exact_duplicates_are_one_class_and_the_order_is_irrelevant() {
    let body = body_of(80);
    let copies: Vec<(String, String)> = (0..40).map(|i| (format!("a/src/f{i:02}.rs"), function(&format!("copy{i:02}"), &body))).collect();
    let near = function("near", &body.replacen("step3", "edited", 1));
    let mut records: Vec<_> = copies
        .iter()
        .chain(&[("z/src/near.rs".to_string(), near)])
        .flat_map(|(rel, text)| near_records(rel, Lang::Rust, text, &mut Vec::new()))
        .collect();
    let pairs = find_near_duplicate_pairs(&records);
    assert_eq!(pairs.len(), 1, "{pairs:#?}");
    assert_eq!((pairs[0].a.name.as_str(), pairs[0].b.name.as_str()), ("copy00", "near"));
    records.reverse();
    assert_eq!(find_near_duplicate_pairs(&records), pairs);
}

#[test]
fn near_duplicate_detector_catches_type3_clones_and_rejects_dissimilar_or_exact() {
    let base = r#"
fn compute_layout_metrics(items: &[f32], scale: f32, pad: f32) -> (f32, f32, f32) {
    let mut sum = 0.0_f32;
    let mut sq_sum = 0.0_f32;
    let mut min_val = f32::MAX;
    let mut max_val = f32::MIN;
    let mut finite_count = 0usize;
    for &raw in items {
        if !raw.is_finite() {
            continue;
        }
        let adjusted = (raw * scale) + pad;
        sum += adjusted;
        sq_sum += adjusted * adjusted;
        finite_count += 1;
        if adjusted < min_val {
            min_val = adjusted;
        }
        if adjusted > max_val {
            max_val = adjusted;
        }
    }
    let count = finite_count.max(1) as f32;
    let mean = sum / count;
    let spread = (sq_sum / count) - (mean * mean);
    (min_val, mean + spread * 0.0, max_val)
}
"#;
    // Type-3 clone: renamed variables + tiny 1-token difference (`max(1)` -> `max(2)`) -> Jaccard >= 0.80, size ratio >= 0.70, >= 60 tokens.
    let near = r#"
fn measure_track_bounds(values: &[f32], factor: f32, margin: f32) -> (f32, f32, f32) {
    let mut total = 0.0_f32;
    let mut sq_total = 0.0_f32;
    let mut lo = f32::MAX;
    let mut hi = f32::MIN;
    let mut valid = 0usize;
    for &v in values {
        if !v.is_finite() {
            continue;
        }
        let scaled = (v * factor) + margin;
        total += scaled;
        sq_total += scaled * scaled;
        valid += 1;
        if scaled < lo {
            lo = scaled;
        }
        if scaled > hi {
            hi = scaled;
        }
    }
    let denom = valid.max(2) as f32;
    let avg = total / denom;
    let variance = (sq_total / denom) - (avg * avg);
    (lo, avg + variance * 0.0, hi)
}
"#;
    // Partial clone below 0.80 Jaccard threshold (must NOT be flagged).
    let partial = r#"
fn compute_clamped_metrics(items: &[f32], scale: f32, pad: f32) -> (f32, f32, f32) {
    let mut sum = 1.0_f32;
    let mut min_val = 0.0_f32;
    let mut max_val = 100.0_f32;
    for &raw in items {
        let adjusted = ((raw * scale) + pad).clamp(min_val, max_val);
        sum += adjusted * 2.0;
        if adjusted < min_val {
            min_val = adjusted + 1.0;
        }
        if adjusted > max_val {
            max_val = adjusted - 1.0;
        }
    }
    let count = items.len().max(1) as f32;
    (min_val, sum / count, max_val)
}
"#;
    // Different logic of similar length (must NOT be flagged).
    let different = r#"
fn parse_header_tokens(input: &str, limit: usize) -> Vec<String> {
    let mut out = Vec::new();
    for line in input.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') {
            continue;
        }
        if let Some((k, v)) = trimmed.split_once(':') {
            out.push(format!("{}={}", k.trim(), v.trim()));
            if out.len() >= limit {
                break;
            }
        }
    }
    out
}
"#;

    let pairs = find_near_duplicates(&[
        ("a/src/metrics.rs", base),
        ("b/src/tracks.rs", near),
        ("c/src/partial.rs", partial),
        ("d/src/headers.rs", different),
    ]);
    assert_eq!(pairs.len(), 1, "expected exactly 1 Type-3 near-duplicate pair: {pairs:#?}");
    assert_eq!(pairs[0].a.name, "compute_layout_metrics");
    assert_eq!(pairs[0].b.name, "measure_track_bounds");
    assert!(pairs[0].jaccard_bp >= 8_000, "Jaccard should be >= 80%: {}", pairs[0].jaccard_bp);

    // Exact Type-2 duplicate is skipped (already handled by `check_duplicate_functions`).
    let exact_pairs = find_near_duplicates(&[("a/src/a.rs", base), ("b/src/b.rs", base)]);
    assert!(exact_pairs.is_empty(), "exact Type-2 duplicates must be skipped: {exact_pairs:#?}");

    // Short functions (< 60 tokens) are out of scope.
    let short_a = "fn s1(x: i32) -> i32 { let a = x + 1; let b = a * 2; b + 3 }\n";
    let short_b = "fn s2(y: i32) -> i32 { let a = y + 1; let b = a * 2; b + 4 }\n";
    assert!(find_near_duplicates(&[("a/a.rs", short_a), ("b/b.rs", short_b)]).is_empty());

    // A pair needs a row in its own family's table; a row without its pair is stale.
    let key = pairs[0].allowlist_key();
    let rows = [(key.0.as_str(), key.1.as_str())];
    let table = |families, rows| NearDupTable { families, rows, ..NEAR_DUP_TABLES[0] };
    let check = |pairs: &[NearDuplicatePair], tables: &[NearDupTable<'_>]| evaluate_near_duplicates(3, pairs.to_vec(), tables).violations;
    assert!(check(&pairs, &[table(&[Family::Rust], &rows)]).is_empty());
    assert_eq!(check(&pairs, &[table(&[Family::Rust], &[])]).len(), 1, "unlisted");
    assert_eq!(check(&[], &[table(&[Family::Rust], &rows)]).len(), 1, "stale");
    assert_eq!(check(&pairs, &[table(&[Family::Swift], &rows)]).len(), 2, "stale there, unlisted in Rust");
}

/// Every family is ratcheted by exactly one registered table.
#[test]
fn every_family_has_one_ratcheted_table() {
    use nativeview_arch_invariants::placement::growth::RATCHET_TABLES;
    use Family::{C, CSharp, Dart, Java, Kotlin, Rust, Script, Swift};
    for family in [C, Rust, Swift, Kotlin, Java, Script, Dart, CSharp] {
        assert_eq!(NEAR_DUP_TABLES.iter().filter(|t| t.families.contains(&family)).count(), 1, "{family:?}");
    }
    for t in NEAR_DUP_TABLES {
        assert!(RATCHET_TABLES.iter().any(|r| (r.file, r.constant) == (t.baseline.file, t.baseline.constant)), "{:?}", t.baseline);
    }
}
