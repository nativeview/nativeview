//! Type-2 body fingerprints and the two duplicate rules.
//!
//! A body (outer braces included) hashes its tokens verbatim with `nve_hash::xxh64`, except that
//! every declared name ([`super::bindings`]) not read as a member (`.x`, C `->x`, `::x`) becomes
//! its first-use index, so consistently renamed parameters and locals hash alike.
//!
//! - **R1** ([`Rule::SameBody`]): bodies of at least [`R1_MIN_TOKENS`] tokens with one hash in one
//!   language family, across files or under different names in one file. A same-file group of
//!   one name is an overload set (`const` / non-`const`) and is exempt.
//! - **R2** ([`Rule::SameNameFree`]): free functions of one name in different files with one hash
//!   and at least [`R2_MIN_TOKENS`] tokens (bodies of R1 size are R1's).

use std::collections::{BTreeSet, HashMap};

use nve_hash::xxh64;

use crate::source_lexer::Lang;

use super::extract::FnDef;
use super::tokenize::{Kind, Tokens};

pub const R1_MIN_TOKENS: usize = 30;
pub const R2_MIN_TOKENS: usize = 10;

/// Languages whose bodies can be compared: C, C++, Objective-C and Objective-C++ share one.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Family {
    C,
    Rust,
    Swift,
    Kotlin,
    Java,
    Script,
    Dart,
    CSharp,
}

impl Family {
    pub const fn of(lang: Lang) -> Self {
        match lang {
            Lang::C | Lang::Cpp => Self::C,
            Lang::Rust => Self::Rust,
            Lang::Swift => Self::Swift,
            Lang::Kotlin => Self::Kotlin,
            Lang::Java => Self::Java,
            Lang::Script => Self::Script,
            Lang::Dart => Self::Dart,
            Lang::CSharp => Self::CSharp,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Rule {
    SameBody,
    SameNameFree,
}

/// One extracted function.
#[derive(Clone, Debug)]
pub struct FnRecord {
    pub path: String,
    pub name: String,
    /// 1-based line of the name.
    pub line: usize,
    /// Body tokens, outer braces included.
    pub tokens: usize,
    pub hash: u64,
    pub is_free: bool,
    pub family: Family,
}

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Member {
    pub path: String,
    pub line: usize,
    pub name: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DuplicateGroup {
    pub rule: Rule,
    pub family: Family,
    pub tokens: usize,
    /// Sorted by path, then line.
    pub members: Vec<Member>,
}

/// Whether a name after `prev` is read as a member (or a Rust lifetime), never as a declared name.
fn is_member_access(lang: Lang, prev: &str) -> bool {
    match prev {
        "." | "::" | "?." => true,
        // A C-family pointer member; a lambda / return arrow elsewhere.
        "->" => matches!(lang, Lang::C | Lang::Cpp),
        "'" => lang == Lang::Rust,
        _ => false,
    }
}

/// The alpha-renamed hash of `def`'s body; `buf` is scratch space.
pub fn body_hash(lang: Lang, t: &Tokens<'_>, def: &FnDef, declared: &[&str], buf: &mut Vec<u8>) -> u64 {
    buf.clear();
    let mut order: Vec<&str> = Vec::with_capacity(declared.len());
    for k in def.body..=def.end {
        let tok = t.toks[k];
        let renamed = tok.kind == Kind::Ident && declared.contains(&tok.text) && !is_member_access(lang, t.prev(k));
        if renamed {
            let index = order.iter().position(|&n| n == tok.text).unwrap_or_else(|| {
                order.push(tok.text);
                order.len() - 1
            });
            buf.push(0x01);
            buf.extend_from_slice(&(index as u32).to_le_bytes());
        } else {
            buf.extend_from_slice(tok.text.as_bytes());
        }
        buf.push(0x00);
    }
    xxh64(buf, 0)
}

fn group(rule: Rule, records: &[FnRecord], ids: &[usize]) -> DuplicateGroup {
    let first = &records[ids[0]];
    let mut members: Vec<Member> =
        ids.iter().map(|&k| Member { path: records[k].path.clone(), line: records[k].line, name: records[k].name.clone() }).collect();
    members.sort();
    DuplicateGroup { rule, family: first.family, tokens: first.tokens, members }
}

fn distinct<'r>(records: &'r [FnRecord], ids: &[usize], key: impl Fn(&'r FnRecord) -> &'r str) -> usize {
    ids.iter().map(|&k| key(&records[k])).collect::<BTreeSet<_>>().len()
}

/// The R1 and R2 groups among `records`, sorted by first member.
pub fn duplicate_groups(records: &[FnRecord]) -> Vec<DuplicateGroup> {
    let mut by_body: HashMap<(Family, u64), Vec<usize>> = HashMap::new();
    let mut by_name: HashMap<(Family, &str, u64), Vec<usize>> = HashMap::new();
    for (k, r) in records.iter().enumerate() {
        if r.tokens >= R1_MIN_TOKENS {
            by_body.entry((r.family, r.hash)).or_default().push(k);
        } else if r.tokens >= R2_MIN_TOKENS && r.is_free {
            by_name.entry((r.family, r.name.as_str(), r.hash)).or_default().push(k);
        }
    }
    let mut groups: Vec<DuplicateGroup> = by_body
        .values()
        .filter(|ids| ids.len() > 1)
        .filter(|ids| distinct(records, ids, |r| &r.path) > 1 || distinct(records, ids, |r| &r.name) > 1)
        .map(|ids| group(Rule::SameBody, records, ids))
        .collect();
    groups.extend(
        by_name.values().filter(|ids| distinct(records, ids, |r| &r.path) > 1).map(|ids| group(Rule::SameNameFree, records, ids)),
    );
    groups.sort_by(|a, b| a.members.cmp(&b.members));
    groups
}
