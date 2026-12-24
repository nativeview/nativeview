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

use std::sync::{Arc, LazyLock};

pub use fingerprint::{DuplicateGroup, Family, FnRecord, Member, Rule, R1_MIN_TOKENS, R2_MIN_TOKENS};
pub use near::{
    check_near_duplicate_functions, evaluate_near_duplicates, find_near_duplicate_pairs,
    find_near_duplicates, near_records, NearDuplicatePair, NearDuplicateReport,
    NEAR_DUP_MIN_TOKENS,
};

use crate::source::lines::LineIndex;
use crate::source::memo::ContentMemo;
use crate::source::parallel;
use crate::source_lexer::Lang;
use crate::{RepoIndex, Violation, CODEGEN_FIXTURES_DIR};

use extract::FnDef;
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
    let records = parallel_records(&scanned_files(idx), |rel| idx.read_text_arc(rel), function_records);
    evaluate(records.len(), fingerprint::duplicate_groups(&records))
}

/// Duplicate groups among in-memory `(path, text)` sources, the language taken from the path.
pub fn find_duplicates(sources: &[(&str, &str)]) -> Vec<DuplicateGroup> {
    fingerprint::duplicate_groups(&source_records(sources, function_records))
}

/// `per_file` records of in-memory `(path, text)` sources, the language taken from the path.
fn source_records<R: Send>(sources: &[(&str, &str)], per_file: PerFile<R>) -> Vec<R> {
    let files: Vec<(&str, Lang)> = sources.iter().filter_map(|&(rel, _)| Some((rel, Lang::of_path(rel)?))).collect();
    parallel_records(&files, |rel| sources.iter().find(|s| s.0 == rel).map(|s| s.1), per_file)
}

/// `summarize(tokens, function, line, body tokens)` of every function defined in one file.
///
/// # Panics
/// When a Rust file does not lex (every workspace Rust file must).
fn map_functions<R>(rel: &str, lang: Lang, text: &str, mut summarize: impl FnMut(&Tokens<'_>, &FnDef, usize, usize) -> Option<R>) -> Vec<R> {
    let Some(t) = Tokens::new(lang, text) else {
        #[expect(clippy::panic, reason = "workspace Rust files must lex")]
        {
            panic!("{rel}: Rust source does not lex")
        }
    };
    let lines = LineIndex::new(text);
    extract::extract(lang, &t)
        .iter()
        .filter_map(|def| summarize(&t, def, lines.line_of(def.offset as usize), def.end - def.body + 1))
        .collect()
}

/// Path-independent per-function summary memoized across repository overlays by `(Lang, content)`.
#[derive(Clone)]
struct FnTemplate {
    name: String,
    line: usize,
    tokens: usize,
    hash: u64,
    is_free: bool,
    family: Family,
}

static FN_RECORDS_MEMO: LazyLock<ContentMemo<Lang, Arc<[FnTemplate]>>> = LazyLock::new(ContentMemo::new);

/// The functions of one file.
///
/// # Panics
/// When a Rust file does not lex (every workspace Rust file must).
pub fn function_records(rel: &str, lang: Lang, text: &str, buf: &mut Vec<u8>) -> Vec<FnRecord> {
    let templates = FN_RECORDS_MEMO.get_or_insert(lang, text, || {
        let family = Family::of(lang);
        let items = map_functions(rel, lang, text, |t, def, line, tokens| {
            let hashed = tokens >= if def.is_free { R2_MIN_TOKENS } else { R1_MIN_TOKENS };
            let hash = if hashed { fingerprint::body_hash(lang, t, def, &bindings::declared(lang, t, def), buf, None) } else { 0 };
            Some(FnTemplate { name: def.name.clone(), line, tokens, hash, is_free: def.is_free, family })
        });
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
        })
        .collect()
}

/// The records of one file from `(path, language, text, scratch)`.
type PerFile<R> = fn(&str, Lang, &str, &mut Vec<u8>) -> Vec<R>;

/// `per_file` of every file, read and lexed on all cores (in no particular order).
fn parallel_records<T: AsRef<str>, R: Send>(
    files: &[(&str, Lang)],
    read: impl Fn(&str) -> Option<T> + Sync,
    per_file: PerFile<R>,
) -> Vec<R> {
    parallel::flat_map(files, |&(rel, lang), buf| read(rel).map_or_else(Vec::new, |text| per_file(rel, lang, text.as_ref(), buf)))
}
