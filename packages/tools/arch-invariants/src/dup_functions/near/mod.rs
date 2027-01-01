//! `[INV:no-near-duplicate-functions]`: a Type-3 clone detector (copies with small edits) over
//! every production source language, on the lexer, extractor and binding collector of
//! [`super`].
//!
//! - Scope: functions of at least [`NEAR_DUP_MIN_TOKENS`] body tokens.
//! - Shingles: every [`NEAR_DUP_SHINGLE_K`]-token window hashed with `nativeview_hash::xxh64`
//!   (`[INV:zero-fnv1a]`). A declared name becomes its first-use index *within the window*, so an
//!   inserted `let` changes only the windows it touches, never the rest of the body. The n-th
//!   occurrence of one window is its own shingle, so similarity is a multiset Jaccard and one
//!   edited token costs at most `k` shingles even in a repetitive body: a single edit in the
//!   smallest body in scope still scores `51 / 61 = 0.836`.
//! - Candidates: [`NEAR_DUP_MINHASH_LEN`] MinHash rows in [`NEAR_DUP_LSH_BANDS`] LSH bands of
//!   [`NEAR_DUP_LSH_ROWS`], one representative per class of exact (Type-2) duplicates.
//! - Verdict: exact Jaccard `>= 0.80` and token count ratio `>= 0.70`.
//!
//! Exact duplicates are `[INV:no-duplicate-functions]`'s, and one name twice in one file is an
//! overload set where the language has overloading ([`Family::has_overloading`]). Existing pairs
//! are the shrink-only [`NEAR_DUP_TABLES`].

pub mod baseline;

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::sync::{Arc, LazyLock};

use nativeview_hash::xxh64;

use super::fingerprint::{body_hash, Family, Member, NormToken, NO_SLOT};
use super::{bindings, map_functions, parallel_records, scanned_files, source_records};
use crate::source::memo::ContentMemo;
use crate::source::parallel;
use crate::source_lexer::Lang;
use crate::{RepoIndex, Violation};

pub use baseline::{NearDupTable, NEAR_DUP_TABLES};

/// Minimum body token count.
pub const NEAR_DUP_MIN_TOKENS: usize = 60;
/// Shingle window length in tokens.
pub const NEAR_DUP_SHINGLE_K: usize = 5;
/// MinHash rows per function.
pub const NEAR_DUP_MINHASH_LEN: usize = NEAR_DUP_LSH_BANDS * NEAR_DUP_LSH_ROWS;
pub const NEAR_DUP_LSH_BANDS: usize = 16;
pub const NEAR_DUP_LSH_ROWS: usize = 4;

/// Minimum Jaccard similarity, in percent.
const MIN_JACCARD_PCT: usize = 80;
/// Minimum token count ratio of the shorter to the longer body, in percent.
const MIN_SIZE_RATIO_PCT: usize = 70;

// One edited token replaces `k` of the `tokens - k + 1` shingles: it must stay detectable in the
// smallest body in scope.
const _: () = {
    let shingles = NEAR_DUP_MIN_TOKENS - NEAR_DUP_SHINGLE_K + 1;
    assert!((shingles - NEAR_DUP_SHINGLE_K) * 100 >= (shingles + NEAR_DUP_SHINGLE_K) * MIN_JACCARD_PCT);
};

/// The `(multiplier, increment)` of every MinHash row.
const MINHASH_ROWS: [(u64, u64); NEAR_DUP_MINHASH_LEN] = {
    let mut rows = [(0, 0); NEAR_DUP_MINHASH_LEN];
    let mut i = 0;
    while i < NEAR_DUP_MINHASH_LEN {
        let seed = (i as u64).to_le_bytes();
        rows[i] = (xxh64(&seed, 1) | 1, xxh64(&seed, 2));
        i += 1;
    }
    rows
};

/// The shingles of one body and their MinHash signature.
#[derive(Clone, Debug)]
pub struct NearFingerprint {
    /// Strictly sorted.
    pub shingles: Box<[u64]>,
    pub minhash: [u64; NEAR_DUP_MINHASH_LEN],
}

/// One window with its bindings renumbered by first use inside it.
fn window_hash(window: &[NormToken]) -> u64 {
    let mut bytes = [0u8; NEAR_DUP_SHINGLE_K * 9];
    let mut slots = [NO_SLOT; NEAR_DUP_SHINGLE_K];
    let mut bound = 0;
    for (tok, out) in window.iter().zip(bytes.as_chunks_mut::<9>().0) {
        out[..8].copy_from_slice(&tok.text.to_le_bytes());
        if tok.slot != NO_SLOT {
            let local = slots[..bound].iter().position(|&s| s == tok.slot).unwrap_or_else(|| {
                slots[bound] = tok.slot;
                bound += 1;
                bound - 1
            });
            out[8] = local as u8 + 1;
        }
    }
    xxh64(&bytes, 0)
}

fn fingerprint(tokens: &[NormToken]) -> NearFingerprint {
    let mut shingles: Vec<u64> = tokens.windows(NEAR_DUP_SHINGLE_K).map(window_hash).collect();
    shingles.sort_unstable();
    let (mut previous, mut occurrence) = (None, 0u64);
    for s in &mut shingles {
        let window = *s;
        occurrence = if previous == Some(window) { occurrence + 1 } else { 0 };
        previous = Some(window);
        if occurrence > 0 {
            *s = xxh64(&window.to_le_bytes(), occurrence);
        }
    }
    shingles.sort_unstable();
    shingles.dedup();

    let mut minhash = [u64::MAX; NEAR_DUP_MINHASH_LEN];
    for &s in &shingles {
        for (row, &(a, b)) in minhash.iter_mut().zip(&MINHASH_ROWS) {
            let x = a.wrapping_mul(s).wrapping_add(b);
            *row = (*row).min(x ^ (x >> 32));
        }
    }
    NearFingerprint { shingles: shingles.into_boxed_slice(), minhash }
}

/// One function in scope, without its path (memoized by file content).
#[derive(Debug)]
struct NearFn {
    name: String,
    line: usize,
    tokens: usize,
    hash: u64,
    print: NearFingerprint,
}

/// One function of at least [`NEAR_DUP_MIN_TOKENS`] tokens.
#[derive(Clone, Debug)]
pub struct NearRecord {
    path: String,
    family: Family,
    function: Arc<NearFn>,
}

impl NearRecord {
    fn member(&self) -> Member {
        Member { path: self.path.clone(), line: self.function.line, name: self.function.name.clone() }
    }

    fn order(&self) -> (&str, usize, &str) {
        (&self.path, self.function.line, &self.function.name)
    }

    fn is_overload_of(&self, other: &Self) -> bool {
        self.family.has_overloading() && self.path == other.path && self.function.name == other.function.name
    }
}

/// Fingerprints apart from [`super::function_records`]'s memo: only this guard pays for them.
static NEAR_MEMO: LazyLock<ContentMemo<Lang, Arc<[Arc<NearFn>]>>> = LazyLock::new(ContentMemo::new);

/// The functions of one file in scope of the near-duplicate guard.
///
/// # Panics
/// When a Rust file does not lex (every workspace Rust file must).
pub fn near_records(rel: &str, lang: Lang, text: &str, buf: &mut Vec<u8>) -> Vec<NearRecord> {
    let functions = NEAR_MEMO.get_or_insert(lang, text, || {
        let mut norm = Vec::new();
        Arc::from(map_functions(rel, lang, text, |t, def, line, tokens| {
            if tokens < NEAR_DUP_MIN_TOKENS {
                return None;
            }
            let hash = body_hash(lang, t, def, &bindings::declared(lang, t, def), buf, Some(&mut norm));
            Some(Arc::new(NearFn { name: def.name.clone(), line, tokens, hash, print: fingerprint(&norm) }))
        }))
    });
    let family = Family::of(lang);
    functions.iter().map(|f| NearRecord { path: rel.to_string(), family, function: Arc::clone(f) }).collect()
}

/// One near-duplicate pair, `a` before `b`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NearDuplicatePair {
    pub family: Family,
    pub a: Member,
    pub b: Member,
    pub tokens_a: usize,
    pub tokens_b: usize,
    /// Jaccard similarity in basis points (`8421` = `84.21%`).
    pub jaccard_bp: usize,
}

impl NearDuplicatePair {
    /// The allowlist row: both `path::name`, sorted.
    pub fn allowlist_key(&self) -> (String, String) {
        let a = format!("{}::{}", self.a.path, self.a.name);
        let b = format!("{}::{}", self.b.path, self.b.name);
        if a <= b { (a, b) } else { (b, a) }
    }
}

/// `(intersection, union)` of two strictly sorted slices.
fn jaccard(a: &[u64], b: &[u64]) -> (usize, usize) {
    let (mut i, mut j, mut shared) = (0, 0, 0);
    while i < a.len() && j < b.len() {
        let (x, y) = (a[i], b[j]);
        shared += usize::from(x == y);
        i += usize::from(x <= y);
        j += usize::from(y <= x);
    }
    (shared, a.len() + b.len() - shared)
}

/// The near-duplicate pairs among `records`, sorted, whatever the order of `records`. A class of
/// exact duplicates takes part once, by its first member that is no overload of the other side.
pub fn find_near_duplicate_pairs(records: &[NearRecord]) -> Vec<NearDuplicatePair> {
    let mut sorted: Vec<&NearRecord> = records.iter().collect();
    sorted.sort_by_key(|r| r.order());
    let mut class_at: HashMap<(Family, u64, usize), usize> = HashMap::with_capacity(sorted.len());
    let mut classes: Vec<Vec<&NearRecord>> = Vec::with_capacity(sorted.len());
    for r in sorted {
        let at = *class_at.entry((r.family, r.function.hash, r.function.tokens)).or_insert(classes.len());
        if at == classes.len() {
            classes.push(Vec::new());
        }
        classes[at].push(r);
    }

    let bands: Vec<usize> = (0..NEAR_DUP_LSH_BANDS).collect();
    let candidates: HashSet<(usize, usize)> = parallel::flat_map(&bands, |band, _| {
        let mut buckets: HashMap<(Family, &[u64]), Vec<usize>> = HashMap::with_capacity(classes.len());
        for (at, class) in classes.iter().enumerate() {
            let rows = &class[0].function.print.minhash[band * NEAR_DUP_LSH_ROWS..][..NEAR_DUP_LSH_ROWS];
            buckets.entry((class[0].family, rows)).or_default().push(at);
        }
        let pairs = |bucket: &Vec<usize>| -> Vec<(usize, usize)> {
            bucket.iter().enumerate().flat_map(|(i, &x)| bucket[i + 1..].iter().map(move |&y| (x, y))).collect()
        };
        buckets.values().flat_map(pairs).collect()
    })
    .into_iter()
    .collect();

    let mut pairs: Vec<NearDuplicatePair> = candidates
        .into_iter()
        .filter_map(|(x, y)| {
            let (fx, fy) = (&classes[x][0].function, &classes[y][0].function);
            let (short, long) = (fx.tokens.min(fy.tokens), fx.tokens.max(fy.tokens));
            if short * 100 < long * MIN_SIZE_RATIO_PCT {
                return None;
            }
            let (shared, union) = jaccard(&fx.print.shingles, &fy.print.shingles);
            if shared * 100 < union * MIN_JACCARD_PCT {
                return None;
            }
            let (a, b) = classes[x]
                .iter()
                .flat_map(|a| classes[y].iter().map(move |b| (a, b)))
                .find(|(a, b)| !a.is_overload_of(b))?;
            let (a, b) = if a.order() <= b.order() { (a, b) } else { (b, a) };
            Some(NearDuplicatePair {
                family: a.family,
                a: a.member(),
                b: b.member(),
                tokens_a: a.function.tokens,
                tokens_b: b.function.tokens,
                jaccard_bp: shared * 10_000 / union,
            })
        })
        .collect();
    pairs.sort_by(|p, q| (&p.a, &p.b).cmp(&(&q.a, &q.b)));
    pairs
}

/// Near-duplicate pairs among in-memory `(path, text)` sources.
pub fn find_near_duplicates(sources: &[(&str, &str)]) -> Vec<NearDuplicatePair> {
    find_near_duplicate_pairs(&source_records(sources, near_records))
}

#[derive(Debug, Default)]
pub struct NearDuplicateReport {
    /// Functions in scope.
    pub functions: usize,
    pub pairs: Vec<NearDuplicatePair>,
    pub violations: Vec<Violation>,
}

/// `pairs` against the shrink-only `tables`: a pair missing from its family's table and unsorted,
/// duplicate, misordered or stale rows fail.
pub fn evaluate_near_duplicates(functions: usize, pairs: Vec<NearDuplicatePair>, tables: &[NearDupTable<'_>]) -> NearDuplicateReport {
    let mut live: BTreeMap<(String, String), &NearDuplicatePair> = BTreeMap::new();
    for pair in &pairs {
        live.entry(pair.allowlist_key()).or_insert(pair);
    }
    let mut violations = Vec::new();
    let mut allowed: BTreeSet<(Family, &str, &str)> = BTreeSet::new();
    for table in tables {
        let rows: BTreeSet<(&str, &str)> = live
            .iter()
            .filter(|(_, pair)| table.families.contains(&pair.family))
            .map(|((left, right), _)| (left.as_str(), right.as_str()))
            .collect();
        violations.extend(table.baseline.check(table.rows, |row| rows.contains(row)));
        allowed.extend(table.families.iter().flat_map(|&family| table.rows.iter().map(move |&(left, right)| (family, left, right))));
    }
    for ((left, right), pair) in &live {
        let NearDuplicatePair { family, a, b, tokens_a, tokens_b, jaccard_bp } = pair;
        if !allowed.contains(&(*family, left.as_str(), right.as_str())) {
            violations.push(Violation::new(
                &a.path,
                a.line,
                format!("({left:?}, {right:?}),"),
                format!(
                    "near-duplicate functions ({}.{:02}% similar, {tokens_a} vs {tokens_b} tokens): {}:{} `{}` and {}:{} `{}`; extract one shared helper ([INV:no-near-duplicate-functions])",
                    jaccard_bp / 100, jaccard_bp % 100, a.path, a.line, a.name, b.path, b.line, b.name,
                ),
            ));
        }
    }
    NearDuplicateReport { functions, pairs, violations }
}

/// Live `[INV:no-near-duplicate-functions]` guard over `idx`.
pub fn check_near_duplicate_functions(idx: &RepoIndex) -> NearDuplicateReport {
    let records = parallel_records(&scanned_files(idx), |rel| idx.read_text_arc(rel), near_records);
    let pairs = find_near_duplicate_pairs(&records);
    evaluate_near_duplicates(records.len(), pairs, NEAR_DUP_TABLES)
}
