//! `[INV:no-near-duplicate-functions]`: Type-3 structural clone detector over every production
//! source language, built on `dup_functions`'s existing lexer, extractor, binding collector, and
//! alpha-renamed token stream.
//!
//! Algorithm (O(N) candidate generation + exact Jaccard verification):
//! - Scope: production functions with `>= 60` normalized tokens (exact Type-2 duplicates already
//!   caught by `check_duplicate_functions`, and same-file same-name overloads, are skipped).
//! - Shingling: 7-grams (`k = 7`) over the alpha-renamed token stream hashed with
//!   `nativeview_hash::xxh64` (zero FNV-1a `[INV:zero-fnv1a]`).
//! - MinHash: 64 independent universal permutations seeded via `const fn xxh64`.
//! - LSH banding: 16 bands × 4 rows to find candidate pairs within the same [`Family`].
//! - Verification: exact Jaccard similarity over sorted unique k-gram sets (`>= 0.80`) with size
//!   ratio `>= 0.70`.
//! - Enforcement: shrink-only [`NEAR_DUP_FUNCTION_ALLOWLIST`] registered in `RATCHET_TABLES` with
//!   stale-entry enforcement.

pub mod baseline;

use std::collections::{BTreeMap, BTreeSet, HashMap};

use nativeview_hash::xxh64;

use super::fingerprint::{Family, FnRecord, Member};
use super::{parallel_records, scanned_files};
use crate::{RepoIndex, Violation};

pub use baseline::{NEAR_DUP_BASELINE_FILE, NEAR_DUP_FUNCTION_ALLOWLIST};

/// Minimum normalized body token count for Type-3 near-duplicate detection.
pub const NEAR_DUP_MIN_TOKENS: usize = 60;
/// Shingle window length (`k`-grams over the alpha-renamed token stream).
pub const NEAR_DUP_SHINGLE_K: usize = 7;
/// Number of MinHash rows per function signature.
pub const NEAR_DUP_MINHASH_LEN: usize = 64;
/// Number of LSH bands.
pub const NEAR_DUP_LSH_BANDS: usize = 16;
/// Rows per LSH band (`NEAR_DUP_LSH_BANDS * NEAR_DUP_LSH_ROWS == NEAR_DUP_MINHASH_LEN`).
pub const NEAR_DUP_LSH_ROWS: usize = 4;

/// Minimum exact Jaccard similarity (`80 / 100 = 0.80`).
pub const NEAR_DUP_JACCARD_NUM: usize = 80;
pub const NEAR_DUP_JACCARD_DEN: usize = 100;

/// Minimum token-count size ratio (`70 / 100 = 0.70`).
pub const NEAR_DUP_SIZE_RATIO_NUM: usize = 70;
pub const NEAR_DUP_SIZE_RATIO_DEN: usize = 100;

const _: () = assert!(NEAR_DUP_LSH_BANDS * NEAR_DUP_LSH_ROWS == NEAR_DUP_MINHASH_LEN);

const fn minhash_coeffs() -> ([u64; NEAR_DUP_MINHASH_LEN], [u64; NEAR_DUP_MINHASH_LEN]) {
    let mut a = [0u64; NEAR_DUP_MINHASH_LEN];
    let mut b = [0u64; NEAR_DUP_MINHASH_LEN];
    let mut i = 0;
    while i < NEAR_DUP_MINHASH_LEN {
        let ka = (i as u64).wrapping_mul(2).wrapping_add(1).to_le_bytes();
        let kb = (i as u64).wrapping_mul(2).wrapping_add(2).to_le_bytes();
        a[i] = xxh64(&ka, 0x517C_C1B7_2722_0A95) | 1;
        b[i] = xxh64(&kb, 0x94D0_49BB_1331_11EB);
        i += 1;
    }
    (a, b)
}

const MINHASH_A: [u64; NEAR_DUP_MINHASH_LEN] = minhash_coeffs().0;
const MINHASH_B: [u64; NEAR_DUP_MINHASH_LEN] = minhash_coeffs().1;

/// Precomputed sorted unique k-gram shingles and 64-row MinHash signature of one function body.
#[derive(Clone, Debug)]
pub struct NearFingerprint {
    pub shingles: Box<[u64]>,
    pub minhash: [u64; NEAR_DUP_MINHASH_LEN],
}

/// Computes sorted unique 7-gram XXH64 shingles and a 64-row MinHash signature from the
/// alpha-renamed byte buffer and token start offsets (`offsets.len() == tokens + 1`).
pub fn build_near_fingerprint(buf: &[u8], offsets: &[usize]) -> Option<NearFingerprint> {
    let token_count = offsets.len().checked_sub(1)?;
    if token_count < NEAR_DUP_MIN_TOKENS || token_count < NEAR_DUP_SHINGLE_K {
        return None;
    }
    let count = token_count - NEAR_DUP_SHINGLE_K + 1;
    let mut shingles = Vec::with_capacity(count);
    for i in 0..count {
        let start = offsets[i];
        let end = offsets[i + NEAR_DUP_SHINGLE_K];
        shingles.push(xxh64(&buf[start..end], 0));
    }
    shingles.sort_unstable();
    shingles.dedup();

    let mut minhash = [u64::MAX; NEAR_DUP_MINHASH_LEN];
    for &s in &shingles {
        for ((slot, &a), &b) in minhash.iter_mut().zip(&MINHASH_A).zip(&MINHASH_B) {
            let x = a.wrapping_mul(s).wrapping_add(b);
            let mixed = x ^ (x >> 32);
            if mixed < *slot {
                *slot = mixed;
            }
        }
    }
    Some(NearFingerprint {
        shingles: shingles.into_boxed_slice(),
        minhash,
    })
}

/// One detected Type-3 near-duplicate pair, canonically ordered (`a <= b`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NearDuplicatePair {
    pub family: Family,
    pub a: Member,
    pub b: Member,
    pub tokens_a: usize,
    pub tokens_b: usize,
    /// Exact Jaccard similarity in basis points (`0..=10_000`, e.g. `8421` = `84.21%`).
    pub jaccard_bp: u32,
}

impl NearDuplicatePair {
    /// Canonical allowlist key `(left_id, right_id)` formatted as `"path::name"`.
    pub fn allowlist_key(&self) -> (String, String) {
        let ka = format!("{}::{}", self.a.path, self.a.name);
        let kb = format!("{}::{}", self.b.path, self.b.name);
        if ka <= kb { (ka, kb) } else { (kb, ka) }
    }
}

/// Exact Jaccard `(intersection, union)` of two strictly sorted unique shingle slices.
pub fn sorted_jaccard_counts(a: &[u64], b: &[u64]) -> (usize, usize) {
    let (mut i, mut j, mut inter) = (0, 0, 0);
    while i < a.len() && j < b.len() {
        match a[i].cmp(&b[j]) {
            std::cmp::Ordering::Equal => {
                inter += 1;
                i += 1;
                j += 1;
            }
            std::cmp::Ordering::Less => i += 1,
            std::cmp::Ordering::Greater => j += 1,
        }
    }
    let union = a.len() + b.len() - inter;
    (inter, union)
}

fn size_ratio_ok(ta: usize, tb: usize) -> bool {
    let (lo, hi) = if ta <= tb { (ta, tb) } else { (tb, ta) };
    lo * NEAR_DUP_SIZE_RATIO_DEN >= hi * NEAR_DUP_SIZE_RATIO_NUM
}

/// Finds all Type-3 near-duplicate pairs among `records`, deterministic and sorted.
pub fn find_near_duplicate_pairs(records: &[FnRecord]) -> Vec<NearDuplicatePair> {
    // Index only eligible functions (>= 60 tokens with a precomputed NearFingerprint).
    let eligible: Vec<usize> = records
        .iter()
        .enumerate()
        .filter_map(|(idx, r)| (r.tokens >= NEAR_DUP_MIN_TOKENS && r.near.is_some()).then_some(idx))
        .collect();
    if eligible.len() < 2 {
        return Vec::new();
    }

    // LSH banding: 16 bands × 4 rows, partitioned by language family.
    let mut candidates: Vec<(usize, usize)> = Vec::new();
    let mut buckets: HashMap<(Family, [u64; NEAR_DUP_LSH_ROWS]), Vec<usize>> =
        HashMap::with_capacity(eligible.len());

    for band in 0..NEAR_DUP_LSH_BANDS {
        buckets.clear();
        let start = band * NEAR_DUP_LSH_ROWS;
        for &rec_idx in &eligible {
            let rec = &records[rec_idx];
            let Some(fp) = rec.near.as_deref() else {
                continue;
            };
            let key: [u64; NEAR_DUP_LSH_ROWS] = [
                fp.minhash[start],
                fp.minhash[start + 1],
                fp.minhash[start + 2],
                fp.minhash[start + 3],
            ];
            buckets.entry((rec.family, key)).or_default().push(rec_idx);
        }
        for group in buckets.values() {
            if group.len() < 2 {
                continue;
            }
            for x in 0..group.len() {
                for y in (x + 1)..group.len() {
                    let (i, j) = if group[x] < group[y] {
                        (group[x], group[y])
                    } else {
                        (group[y], group[x])
                    };
                    candidates.push((i, j));
                }
            }
        }
    }

    candidates.sort_unstable();
    candidates.dedup();

    let mut pairs = Vec::new();
    for (i, j) in candidates {
        let ra = &records[i];
        let rb = &records[j];
        if ra.family != rb.family {
            continue;
        }
        // Skip exact Type-2 duplicates (handled by `[INV:no-duplicate-functions]`).
        if ra.hash == rb.hash && ra.tokens == rb.tokens {
            continue;
        }
        // Skip same-file same-name overloads (e.g. C++ `const` / non-`const` overloads).
        if ra.path == rb.path && ra.name == rb.name {
            continue;
        }
        if !size_ratio_ok(ra.tokens, rb.tokens) {
            continue;
        }
        let (Some(fa), Some(fb)) = (ra.near.as_deref(), rb.near.as_deref()) else {
            continue;
        };
        let (inter, union) = sorted_jaccard_counts(&fa.shingles, &fb.shingles);
        if union == 0 || inter * NEAR_DUP_JACCARD_DEN < union * NEAR_DUP_JACCARD_NUM {
            continue;
        }
        let jaccard_bp = ((inter * 10_000) / union) as u32;
        let ma = Member {
            path: ra.path.clone(),
            line: ra.line,
            name: ra.name.clone(),
        };
        let mb = Member {
            path: rb.path.clone(),
            line: rb.line,
            name: rb.name.clone(),
        };
        let (a, tokens_a, b, tokens_b) = if ma <= mb {
            (ma, ra.tokens, mb, rb.tokens)
        } else {
            (mb, rb.tokens, ma, ra.tokens)
        };
        pairs.push(NearDuplicatePair {
            family: ra.family,
            a,
            b,
            tokens_a,
            tokens_b,
            jaccard_bp,
        });
    }

    pairs.sort_by(|x, y| (&x.a, &x.b).cmp(&(&y.a, &y.b)));
    pairs
}

/// Near-duplicate pairs among in-memory `(path, text)` sources.
pub fn find_near_duplicates(sources: &[(&str, &str)]) -> Vec<NearDuplicatePair> {
    let files: Vec<(&str, crate::source_lexer::Lang)> = sources
        .iter()
        .filter_map(|&(rel, _)| Some((rel, crate::source_lexer::Lang::of_path(rel)?)))
        .collect();
    let records = parallel_records(&files, |rel| sources.iter().find(|s| s.0 == rel).map(|s| s.1));
    find_near_duplicate_pairs(&records)
}

#[derive(Debug, Default)]
pub struct NearDuplicateReport {
    pub functions: usize,
    pub pairs: Vec<NearDuplicatePair>,
    pub violations: Vec<Violation>,
}

/// Evaluates `pairs` against a shrink-only `allowlist`, failing on any unlisted pair, unsorted or
/// duplicate allowlist entry, or stale allowlist entry.
pub fn evaluate_near_duplicates(
    functions: usize,
    pairs: Vec<NearDuplicatePair>,
    allowlist: &[(&str, &str)],
) -> NearDuplicateReport {
    let mut violations = Vec::new();
    let mut allowed: BTreeSet<(&str, &str)> = BTreeSet::new();

    for window in allowlist.windows(2) {
        if window[0] > window[1] {
            violations.push(Violation::new(
                NEAR_DUP_BASELINE_FILE,
                0,
                format!("({:?}, {:?}) > ({:?}, {:?})", window[0].0, window[0].1, window[1].0, window[1].1),
                "NEAR_DUP_FUNCTION_ALLOWLIST must stay sorted alphabetically ([INV:no-near-duplicate-functions])",
            ));
        }
    }
    for &entry in allowlist {
        if entry.0 > entry.1 {
            violations.push(Violation::new(
                NEAR_DUP_BASELINE_FILE,
                0,
                format!("({:?}, {:?})", entry.0, entry.1),
                "NEAR_DUP_FUNCTION_ALLOWLIST pair must be canonically ordered (left <= right) ([INV:no-near-duplicate-functions])",
            ));
        }
        if !allowed.insert(entry) {
            violations.push(Violation::new(
                NEAR_DUP_BASELINE_FILE,
                0,
                format!("({:?}, {:?})", entry.0, entry.1),
                "duplicate NEAR_DUP_FUNCTION_ALLOWLIST entry ([INV:no-near-duplicate-functions])",
            ));
        }
    }

    let mut active_by_key: BTreeMap<(String, String), &NearDuplicatePair> = BTreeMap::new();
    for pair in &pairs {
        active_by_key.entry(pair.allowlist_key()).or_insert(pair);
    }

    for (key, pair) in &active_by_key {
        if !allowed.contains(&(key.0.as_str(), key.1.as_str())) {
            violations.push(Violation::new(
                &pair.a.path,
                pair.a.line,
                format!("({:?}, {:?}),", key.0, key.1),
                format!(
                    "Type-3 near-duplicate functions (Jaccard {}.{:02}%, {} vs {} tokens): {}:{} `{}` and {}:{} `{}` — factor out a shared helper ([INV:no-near-duplicate-functions])",
                    pair.jaccard_bp / 100,
                    pair.jaccard_bp % 100,
                    pair.tokens_a,
                    pair.tokens_b,
                    pair.a.path,
                    pair.a.line,
                    pair.a.name,
                    pair.b.path,
                    pair.b.line,
                    pair.b.name,
                ),
            ));
        }
    }

    for &(left, right) in allowlist {
        if !active_by_key.contains_key(&(left.to_string(), right.to_string())) {
            violations.push(Violation::new(
                NEAR_DUP_BASELINE_FILE,
                0,
                format!("({left:?}, {right:?})"),
                format!(
                    "stale NEAR_DUP_FUNCTION_ALLOWLIST entry `({left}, {right})`: pair is no longer a near-duplicate; delete this row ([INV:no-near-duplicate-functions])"
                ),
            ));
        }
    }

    NearDuplicateReport {
        functions,
        pairs,
        violations,
    }
}

/// Live `[INV:no-near-duplicate-functions]` guard over `idx`.
pub fn check_near_duplicate_functions(idx: &RepoIndex) -> NearDuplicateReport {
    let records = parallel_records(&scanned_files(idx), |rel| idx.read_text_arc(rel));
    let pairs = find_near_duplicate_pairs(&records);
    evaluate_near_duplicates(records.len(), pairs, NEAR_DUP_FUNCTION_ALLOWLIST)
}
