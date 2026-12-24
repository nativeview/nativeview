//! Type-2 body fingerprints and the two duplicate rules.
//!
//! A body (outer braces included) hashes its tokens verbatim with `nativeview_hash::xxh64`, except that
//! every declared name ([`super::bindings`]) not read as a member (`.x`, C `->x`, `::x`) becomes
//! its first-use index, so consistently renamed parameters and locals hash alike.
//!
//! - **R1** ([`Rule::SameBody`]): bodies of at least [`R1_MIN_TOKENS`] tokens with one hash in one
//!   language family, across files or under different names in one file. A same-file group of
//!   one name is an overload set (`const` / non-`const`) and is exempt.
//! - **R2** ([`Rule::SameNameFree`]): free functions of one name in different files with one hash
//!   and at least [`R2_MIN_TOKENS`] tokens (bodies of R1 size are R1's).

use std::collections::{BTreeSet, HashMap};

use nativeview_hash::xxh64;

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

    /// Whether one scope may hold several functions of one name with a body each.
    pub const fn has_overloading(self) -> bool {
        match self {
            Self::C | Self::Swift | Self::Kotlin | Self::Java | Self::CSharp => true,
            Self::Rust | Self::Script | Self::Dart => false,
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

#[derive(Clone, Copy, PartialEq, Eq)]
enum BraceKind {
    Block,
    StructOrObj,
}

#[derive(Clone, Copy)]
struct Frame {
    delim: u8,
    brace: BraceKind,
    /// Swift `{ (x: Int) in }` / `{ [weak self] (x: Int) in }` closure parameter list.
    closure_paren: bool,
    ternary_depth: u32,
    rust_ctrl_cond: bool,
    rust_let_pat: bool,
    after_ternary_colon: bool,
}

impl Frame {
    const fn new(delim: u8, brace: BraceKind, closure_paren: bool) -> Self {
        Self {
            delim,
            brace,
            closure_paren,
            ternary_depth: 0,
            rust_ctrl_cond: false,
            rust_let_pat: false,
            after_ternary_colon: false,
        }
    }

    const fn is_struct_or_obj(self) -> bool {
        self.delim == b'{' && matches!(self.brace, BraceKind::StructOrObj)
    }
}

/// Whether `{` at `k` opens a Rust struct literal or pattern (`Rect { ... }`, `Foo::<T> { ... }`).
fn is_rust_struct_brace(t: &Tokens<'_>, k: usize, parent: Option<&Frame>) -> bool {
    if parent.is_some_and(|p| p.rust_ctrl_cond && !p.rust_let_pat) {
        return false;
    }
    let Some(mut h) = k.checked_sub(1) else { return false };
    if t.is(h, ">") {
        let Some(open) = t.angle_open_back(h).and_then(|o| o.checked_sub(1)) else { return false };
        h = if t.is(open, "::") {
            let Some(prev) = open.checked_sub(1) else { return false };
            prev
        } else {
            open
        };
    }
    if !t.is_ident(h) {
        return false;
    }
    if matches!(t.prev(h), "->" | "fn" | "struct" | "enum" | "trait" | "impl" | "union" | "mod" | "where") {
        return false;
    }
    t.text(h).bytes().next().is_some_and(|b| b.is_ascii_uppercase())
}

/// Whether `{` at `k` opens a JS/TS object literal or destructuring pattern rather than a block.
fn is_script_obj_brace(t: &Tokens<'_>, k: usize, parent: Option<&Frame>, was_ternary_colon: bool) -> bool {
    let prev = t.prev(k);
    matches!(prev, "const" | "let" | "var" | "(" | "," | "=" | "?" | "[" | "return" | "&&" | "||" | "??" | "yield" | "await" | "...")
        || (prev == ":" && (was_ternary_colon || parent.is_some_and(|p| p.delim != b'{' || p.brace == BraceKind::StructOrObj)))
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum IdentHash {
    Verbatim,
    Renamed,
    /// Shorthand `{ width }`: hashes both the literal field name and the alpha-renamed binding slot.
    Shorthand,
}

fn classify_ident(lang: Lang, prev: &str, next: &str, top: Option<&Frame>) -> IdentHash {
    if is_member_access(lang, prev) {
        return IdentHash::Verbatim;
    }
    // Rust macro invocation (`vec![1]`, `foo!(...)`).
    if lang == Lang::Rust && next == "!" {
        return IdentHash::Verbatim;
    }
    // Kotlin named argument (`apply(width = width)`).
    if lang == Lang::Kotlin && next == "=" && top.is_some_and(|f| f.delim == b'(') && matches!(prev, "(" | ",") {
        return IdentHash::Verbatim;
    }
    // Labeled arguments, struct fields, JS object keys and ObjC selectors (never ternary `cond ? a : b`).
    if next == ":" && top.is_none_or(|f| f.ternary_depth == 0) {
        let is_label = match lang {
            Lang::Rust | Lang::Script => top.is_some_and(|f| f.is_struct_or_obj()) && matches!(prev, "{" | ","),
            Lang::Swift => top.is_some_and(|f| f.delim == b'(' && !f.closure_paren) && matches!(prev, "(" | ","),
            Lang::Dart | Lang::CSharp => top.is_some_and(|f| f.delim == b'(') && matches!(prev, "(" | ","),
            Lang::C | Lang::Cpp => top.is_some_and(|f| f.delim == b'['),
            Lang::Kotlin | Lang::Java => false,
        };
        if is_label {
            return IdentHash::Verbatim;
        }
    }
    // Rust / JS shorthand `{ ident }` destructuring or construction.
    if top.is_some_and(|f| f.is_struct_or_obj()) {
        let shorthand = match lang {
            Lang::Rust => matches!(prev, "{" | "," | "mut" | "ref") && matches!(next, "," | "}"),
            Lang::Script => matches!(prev, "{" | ",") && matches!(next, "," | "}" | "="),
            _ => false,
        };
        if shorthand {
            return IdentHash::Shorthand;
        }
    }
    IdentHash::Renamed
}

fn binding_slot<'a>(order: &mut Vec<&'a str>, name: &'a str) -> u32 {
    order.iter().position(|&n| n == name).unwrap_or_else(|| {
        order.push(name);
        order.len() - 1
    }) as u32
}

/// One body token as [`super::near`] shingles it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct NormToken {
    /// Hash of the text kept verbatim (a renamed binding keeps none).
    pub text: u64,
    /// The binding's first-use index in the body, or [`NO_SLOT`].
    pub slot: u32,
}

pub const NO_SLOT: u32 = u32::MAX;

/// The alpha-renamed hash of `def`'s body; `buf` is scratch space and `norm` receives one
/// [`NormToken`] per body token.
pub fn body_hash(
    lang: Lang,
    t: &Tokens<'_>,
    def: &FnDef,
    declared: &[&str],
    buf: &mut Vec<u8>,
    mut norm: Option<&mut Vec<NormToken>>,
) -> u64 {
    buf.clear();
    if let Some(norm) = norm.as_deref_mut() {
        norm.clear();
        norm.reserve(def.end - def.body + 1);
    }
    let mut order: Vec<&str> = Vec::with_capacity(declared.len());
    let mut frames: Vec<Frame> = Vec::with_capacity(8);
    for k in def.body..=def.end {
        let tok = t.toks[k];
        let prev = t.prev(k);
        let next = if k < def.end { t.text(k + 1) } else { "" };
        let mode = if tok.kind == Kind::Ident && declared.contains(&tok.text) {
            classify_ident(lang, prev, next, frames.last())
        } else {
            IdentHash::Verbatim
        };
        let slot = if mode == IdentHash::Verbatim { NO_SLOT } else { binding_slot(&mut order, tok.text) };
        match mode {
            IdentHash::Verbatim => buf.extend_from_slice(tok.text.as_bytes()),
            IdentHash::Renamed => {
                buf.push(0x01);
                buf.extend_from_slice(&slot.to_le_bytes());
            }
            IdentHash::Shorthand => {
                buf.push(0x02);
                buf.extend_from_slice(tok.text.as_bytes());
                buf.push(0x00);
                buf.extend_from_slice(&slot.to_le_bytes());
            }
        }
        if let Some(norm) = norm.as_deref_mut() {
            let text = if mode == IdentHash::Renamed { 0 } else { xxh64(tok.text.as_bytes(), 0) };
            norm.push(NormToken { text, slot });
        }
        buf.push(0x00);

        let was_ternary_colon = frames.last().is_some_and(|f| f.after_ternary_colon);
        if let Some(f) = frames.last_mut() {
            f.after_ternary_colon = false;
        }
        if tok.kind == Kind::Punct {
            match tok.text {
                "{" => {
                    let is_struct = k != def.body
                        && ((lang == Lang::Rust && is_rust_struct_brace(t, k, frames.last()))
                            || (lang == Lang::Script && is_script_obj_brace(t, k, frames.last(), was_ternary_colon)));
                    let brace = if is_struct { BraceKind::StructOrObj } else { BraceKind::Block };
                    if lang == Lang::Rust
                        && brace == BraceKind::Block
                        && let Some(parent) = frames.last_mut()
                    {
                        parent.rust_ctrl_cond = false;
                        parent.rust_let_pat = false;
                    }
                    frames.push(Frame::new(b'{', brace, false));
                }
                "(" => {
                    let closure_paren = lang == Lang::Swift
                        && (prev == "{" || (prev == "]" && t.partner(k - 1).is_some_and(|o| t.prev(o) == "{")));
                    frames.push(Frame::new(b'(', BraceKind::Block, closure_paren));
                }
                "[" => frames.push(Frame::new(b'[', BraceKind::Block, false)),
                "}" | ")" | "]" => {
                    let open = match tok.text {
                        "}" => b'{',
                        ")" => b'(',
                        _ => b'[',
                    };
                    if let Some(pos) = frames.iter().rposition(|f| f.delim == open) {
                        frames.truncate(pos);
                    }
                }
                "?" if !matches!(lang, Lang::Rust | Lang::Kotlin) => {
                    if let Some(f) = frames.last_mut() {
                        f.ternary_depth += 1;
                    }
                }
                ":" => {
                    if let Some(f) = frames.last_mut()
                        && f.ternary_depth > 0
                    {
                        f.ternary_depth -= 1;
                        f.after_ternary_colon = true;
                    }
                }
                ";" | "," => {
                    if let Some(f) = frames.last_mut() {
                        f.ternary_depth = 0;
                        if tok.text == ";" {
                            f.rust_ctrl_cond = false;
                            f.rust_let_pat = false;
                        }
                    }
                }
                "=" if lang == Lang::Rust => {
                    if let Some(f) = frames.last_mut() {
                        f.rust_let_pat = false;
                    }
                }
                "=>" if lang == Lang::Rust => {
                    if let Some(f) = frames.last_mut() {
                        f.rust_ctrl_cond = false;
                        f.rust_let_pat = false;
                    }
                }
                _ => {}
            }
        } else if lang == Lang::Rust && tok.kind == Kind::Ident {
            match tok.text {
                "if" | "while" | "for" | "match" => {
                    if let Some(f) = frames.last_mut() {
                        f.rust_ctrl_cond = true;
                        f.rust_let_pat = false;
                    }
                }
                "let" => {
                    if let Some(f) = frames.last_mut()
                        && f.rust_ctrl_cond
                    {
                        f.rust_let_pat = true;
                    }
                }
                _ => {}
            }
        }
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
