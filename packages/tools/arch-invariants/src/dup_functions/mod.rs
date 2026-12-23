//! `[INV:no-duplicate-functions]`: a token-based Type-2 clone detector over every production
//! source language (Rust, C / C++ / Objective-C / Objective-C++, Swift, Kotlin, Java, TS / JS,
//! Dart, C#), without `syn`.
//!
//! Per file (in parallel): [`tokenize`] lexes with the shared [`crate::source_lexer`] (Rust:
//! `proc_macro2`), [`extract`] finds function definitions, [`bindings`] collects the names each
//! one declares, and [`fingerprint`] hashes its alpha-renamed body. Rules R1 / R2
//! ([`fingerprint`]) group the duplicates, and every duplicate group fails immediately at zero
//! tolerance.
//!
//! Scope: [`RepoIndex::is_production_source`] files (no test tooling, `#[cfg(test)]` items,
//! generated files, or codegen fixtures).

mod bindings;
mod extract;
mod fingerprint;
mod keywords;
pub mod near;
pub(crate) mod tokenize;

use std::num::NonZero;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, LazyLock};

pub use fingerprint::{DuplicateGroup, Family, FnRecord, Member, Rule, R1_MIN_TOKENS, R2_MIN_TOKENS};
pub use near::{
    check_near_duplicate_functions, evaluate_near_duplicates, find_near_duplicate_pairs,
    find_near_duplicates, NearDuplicatePair, NearDuplicateReport, NEAR_DUP_FUNCTION_ALLOWLIST,
    NEAR_DUP_MIN_TOKENS,
};

use crate::source::memo::ContentMemo;
use crate::source_lexer::Lang;
use crate::{RepoIndex, Violation, CODEGEN_FIXTURES_DIR};

use tokenize::Tokens;

#[derive(Debug, Default)]
pub struct DuplicateFunctionReport {
    /// Functions extracted from the scanned files.
    pub functions: usize,
    pub groups: Vec<DuplicateGroup>,
    /// Zero-tolerance duplicate group violations.
    pub violations: Vec<Violation>,
}

fn entry_line(members: &[(&str, &str)]) -> String {
    let items: Vec<String> = members.iter().map(|(path, name)| format!("({path:?}, {name:?})")).collect();
    format!("&[{}],", items.join(", "))
}

fn describe(group: &DuplicateGroup) -> String {
    let members: Vec<String> = group.members.iter().map(|m| format!("{}:{} `{}`", m.path, m.line, m.name)).collect();
    let what = match group.rule {
        Rule::SameBody => "Duplicate function bodies",
        Rule::SameNameFree => "Same-name free functions with identical bodies in different files",
    };
    format!(
        "{what} ({} tokens, identical after renaming parameters and locals): {} — extract one shared function",
        group.tokens,
        members.join(", ")
    )
}

/// Converts every detected duplicate group into a zero-tolerance violation.
pub fn evaluate(functions: usize, groups: Vec<DuplicateGroup>) -> DuplicateFunctionReport {
    let violations = groups
        .iter()
        .map(|group| {
            let mut key: Vec<(&str, &str)> = group.members.iter().map(|m| (m.path.as_str(), m.name.as_str())).collect();
            key.sort_unstable();
            let first = &group.members[0];
            Violation::new(&first.path, first.line, entry_line(&key), describe(group))
        })
        .collect();
    DuplicateFunctionReport { functions, groups, violations }
}

/// Every scanned file with its language.
pub fn scanned_files(idx: &RepoIndex) -> Vec<(&str, Lang)> {
    idx.tracked
        .iter()
        .filter_map(|rel| {
            let lang = Lang::of_path(rel)?;
            let scanned = idx.is_production_source(rel) && !rel.starts_with(CODEGEN_FIXTURES_DIR);
            scanned.then_some((rel.as_str(), lang))
        })
        .collect()
}

/// Duplicate groups of the workspace, enforced at zero tolerance.
pub fn check_duplicate_functions(idx: &RepoIndex) -> DuplicateFunctionReport {
    let records = parallel_records(&scanned_files(idx), |rel| idx.read_text_arc(rel));
    evaluate(records.len(), fingerprint::duplicate_groups(&records))
}

/// Duplicate groups among in-memory `(path, text)` sources, the language taken from the path.
pub fn find_duplicates(sources: &[(&str, &str)]) -> Vec<DuplicateGroup> {
    let files: Vec<(&str, Lang)> = sources.iter().filter_map(|&(rel, _)| Some((rel, Lang::of_path(rel)?))).collect();
    let records = parallel_records(&files, |rel| sources.iter().find(|s| s.0 == rel).map(|s| s.1));
    fingerprint::duplicate_groups(&records)
}

/// Path-independent per-function summary memoized across repository overlays by `(Lang, content)`.
#[derive(Clone)]
struct FnTemplate {
    name: String,
    line: usize,
    tokens: usize,
    hash: u64,
    is_free: bool,
    family: fingerprint::Family,
    near: Option<Arc<near::NearFingerprint>>,
}

static FN_RECORDS_MEMO: LazyLock<ContentMemo<Lang, Arc<[FnTemplate]>>> = LazyLock::new(ContentMemo::new);

/// The functions of one file.
///
/// # Panics
/// When a Rust file does not lex (every workspace Rust file must).
pub fn function_records(rel: &str, lang: Lang, text: &str, buf: &mut Vec<u8>) -> Vec<FnRecord> {
    let templates = FN_RECORDS_MEMO.get_or_insert(lang, text, || {
        let Some(t) = Tokens::new(lang, text) else {
            #[expect(clippy::panic, reason = "workspace Rust files must lex")]
            {
                panic!("{rel}: Rust source does not lex")
            }
        };
        let defs = extract::extract(lang, &t);
        if defs.is_empty() {
            return Arc::from([]);
        }
        let newlines: Vec<usize> = text.bytes().enumerate().filter_map(|(i, b)| (b == b'\n').then_some(i)).collect();
        let family = fingerprint::Family::of(lang);
        let mut offsets: Vec<usize> = Vec::new();
        let items: Vec<FnTemplate> = defs
            .iter()
            .map(|def| {
                let tokens = def.end - def.body + 1;
                let (hash, near_fp) = if tokens < R2_MIN_TOKENS || (!def.is_free && tokens < R1_MIN_TOKENS) {
                    (0, None)
                } else {
                    let declared = bindings::declared(lang, &t, def);
                    if tokens >= near::NEAR_DUP_MIN_TOKENS {
                        let h = fingerprint::body_hash_with_offsets(
                            lang,
                            &t,
                            def,
                            &declared,
                            buf,
                            Some(&mut offsets),
                        );
                        let fp = near::build_near_fingerprint(buf, &offsets).map(Arc::new);
                        (h, fp)
                    } else {
                        (fingerprint::body_hash(lang, &t, def, &declared, buf), None)
                    }
                };
                FnTemplate {
                    name: def.name.clone(),
                    line: newlines.partition_point(|&nl| nl < def.offset as usize) + 1,
                    tokens,
                    hash,
                    is_free: def.is_free,
                    family,
                    near: near_fp,
                }
            })
            .collect();
        Arc::from(items)
    });
    let is_cargo_build_script = rel == "build.rs" || rel.ends_with("/build.rs");
    templates
        .iter()
        .filter(|tpl| !(is_cargo_build_script && tpl.name == "main" && tpl.tokens < R1_MIN_TOKENS))
        .map(|tpl| FnRecord {
            path: rel.to_string(),
            name: tpl.name.clone(),
            line: tpl.line,
            tokens: tpl.tokens,
            hash: tpl.hash,
            is_free: tpl.is_free,
            family: tpl.family,
            near: tpl.near.clone(),
        })
        .collect()
}

/// [`function_records`] of every file, read and lexed on all cores.
fn parallel_records<T: AsRef<str>>(files: &[(&str, Lang)], read: impl Fn(&str) -> Option<T> + Sync) -> Vec<FnRecord> {
    let next = AtomicUsize::new(0);
    let workers = std::thread::available_parallelism().map_or(4, NonZero::get).min(files.len()).max(1);
    std::thread::scope(|s| {
        let handles: Vec<_> = (0..workers)
            .map(|_| {
                s.spawn(|| {
                    let (mut out, mut buf) = (Vec::new(), Vec::new());
                    while let Some(&(rel, lang)) = files.get(next.fetch_add(1, Ordering::Relaxed)) {
                        if let Some(text) = read(rel) {
                            out.extend(function_records(rel, lang, text.as_ref(), &mut buf));
                        }
                    }
                    out
                })
            })
            .collect();
        handles.into_iter().flat_map(|h| h.join().unwrap_or_else(|e| std::panic::resume_unwind(e))).collect()
    })
}
