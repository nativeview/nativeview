//! Shrink-only, mechanically: every placement table is compared with its own source at the base
//! commit, and growth fails unless a commit since the base (or, for an uncommitted run, the
//! `NVE_PLACEMENT_GROWTH` environment variable) justifies it with a trailer
//!
//! ```text
//! Placement-Growth: <CONSTANT> <row key>: <reason of at least 24 characters>
//! ```
//!
//! Growth is a new row, a row whose grade changed (an allowlist kind, an exception made
//! permanent), a raised size (LOC ceiling, Pending `loc`, baseline count), or, for grow-only
//! tables (capability tokens, the policy manifest), a removed row. Both sides are parsed from
//! source with `syn`, so the comparison needs no build of the base. The working tree is the head,
//! so an uncommitted change is checked too.
//!
//! The base is `NVE_PLACEMENT_BASE` when set (CI sets the pull request's base commit), else
//! `git merge-base HEAD origin/main`. Outside a git checkout, without `origin/main`, or when the
//! base commit is not fetched (shallow clone), the check is skipped with a note: CI's Linux job
//! checks out full history so it never skips there. A table or row absent at the base is new and
//! compared from the next commit on; a size absent at the base (a column added later) is not
//! compared.

use std::collections::BTreeMap;
use std::path::Path;
use std::process::Command;

use super::MIN_WHY_CHARS;
use crate::Violation;

/// One literal of a table row, in source order (`why` fields and struct names excluded).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Atom {
    Str(String),
    Int(u64),
    Ident(String),
}

/// A row reduced to what may only shrink.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Row {
    pub key: String,
    /// A change of grade is growth (e.g. `pending` → `glue`).
    pub grade: String,
    pub size: Option<u64>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Direction {
    /// Rows may be deleted, sizes lowered.
    ShrinkOnly,
    /// Rows may be added (bans, manifest entries), never removed.
    GrowOnly,
}

/// A ratcheted `const NAME: … = &[…];` table.
#[derive(Clone, Copy, Debug)]
pub struct RatchetTable {
    pub file: &'static str,
    pub constant: &'static str,
    pub direction: Direction,
    pub row: fn(&[Atom]) -> Option<Row>,
}

fn strs(atoms: &[Atom]) -> Vec<&str> {
    atoms.iter().filter_map(|a| if let Atom::Str(s) = a { Some(s.as_str()) } else { None }).collect()
}
fn idents(atoms: &[Atom]) -> Vec<&str> {
    atoms.iter().filter_map(|a| if let Atom::Ident(s) = a { Some(s.as_str()) } else { None }).collect()
}
fn first_int(atoms: &[Atom]) -> Option<u64> {
    atoms.iter().find_map(|a| if let Atom::Int(n) = a { Some(*n) } else { None })
}

/// `(crate, path)` keyed allowlist rows; the constructor is the grade, Pending `loc` the size.
fn allowlist_row(atoms: &[Atom]) -> Option<Row> {
    let (ids, ss) = (idents(atoms), strs(atoms));
    Some(Row { key: format!("{}/{}", ids.get(1)?.to_lowercase(), ss.first()?), grade: (*ids.first()?).to_string(), size: first_int(atoms) })
}

/// `(a, b)` keyed exception / baseline rows: a `None` retirement slice is permanent.
fn pair_row(atoms: &[Atom]) -> Option<Row> {
    let ss = strs(atoms);
    let grade = if idents(atoms).contains(&"None") { "permanent" } else { "retiring" };
    Some(Row { key: format!("{} {}", ss.first()?, ss.get(1)?), grade: grade.into(), size: first_int(atoms) })
}

/// `(unit, ceiling)` rows and plain name lists.
fn first_str_row(atoms: &[Atom]) -> Option<Row> {
    Some(Row { key: (*strs(atoms).first()?).to_string(), grade: String::new(), size: first_int(atoms) })
}

const fn table(file: &'static str, constant: &'static str, direction: Direction, row: fn(&[Atom]) -> Option<Row>) -> RatchetTable {
    RatchetTable { file, constant, direction, row }
}

/// Every placement table and how it ratchets.
pub const RATCHET_TABLES: &[RatchetTable] = &[
    table("packages/tools/arch-invariants/src/placement/backend_allowlist.rs", "BACKEND_SUBMODULES", Direction::ShrinkOnly, allowlist_row),
    table("packages/tools/arch-invariants/src/placement/capability_names.rs", "CAPABILITY_NAME_EXCEPTIONS", Direction::ShrinkOnly, pair_row),
    table("packages/tools/arch-invariants/src/placement/capability_names.rs", "STATIC_TOKENS", Direction::GrowOnly, first_str_row),
    table("packages/tools/arch-invariants/src/placement/loc_ratchet.rs", "BACKEND_PROD_LOC", Direction::ShrinkOnly, first_str_row),
    table("packages/tools/arch-invariants/src/placement/loc_ratchet.rs", "HOST_PROD_LOC", Direction::ShrinkOnly, first_str_row),
    table("packages/tools/arch-invariants/src/placement/host_policy.rs", "POLICY_FAMILY_BASELINE", Direction::ShrinkOnly, pair_row),
    table("packages/tools/arch-invariants/src/placement/policy_constants.rs", "POLICY_CONSTANT_EXCEPTIONS", Direction::ShrinkOnly, pair_row),
    table("packages/tools/arch-invariants/src/placement/policy_constants.rs", "MANIFEST", Direction::GrowOnly, first_str_row),
];

fn atoms(expr: &syn::Expr, out: &mut Vec<Atom>) {
    use syn::Expr as E;
    match expr {
        E::Lit(l) => match &l.lit {
            syn::Lit::Str(s) => out.push(Atom::Str(s.value())),
            syn::Lit::Int(i) => out.extend(i.base10_parse().ok().map(Atom::Int)),
            _ => {}
        },
        E::Path(p) => out.extend(p.path.segments.last().map(|s| Atom::Ident(s.ident.to_string()))),
        E::Call(c) => {
            atoms(&c.func, out);
            c.args.iter().for_each(|a| atoms(a, out));
        }
        E::Tuple(t) => t.elems.iter().for_each(|e| atoms(e, out)),
        E::Array(a) => a.elems.iter().for_each(|e| atoms(e, out)),
        E::Reference(r) => atoms(&r.expr, out),
        E::Cast(c) => atoms(&c.expr, out),
        E::Paren(p) => atoms(&p.expr, out),
        E::Struct(s) => s
            .fields
            .iter()
            .filter(|f| !matches!(&f.member, syn::Member::Named(n) if n == "why"))
            .for_each(|f| atoms(&f.expr, out)),
        _ => {}
    }
}

/// Rows of `constant` in `source`, by key; `None` when the source has no such table.
pub fn table_rows(source: &str, t: &RatchetTable) -> Option<BTreeMap<String, Row>> {
    let ast = syn::parse_file(source).ok()?;
    let expr = ast.items.iter().find_map(|i| match i {
        syn::Item::Const(c) if c.ident == t.constant => Some(&*c.expr),
        _ => None,
    })?;
    let mut expr = expr;
    while let syn::Expr::Reference(r) = expr {
        expr = &r.expr;
    }
    let syn::Expr::Array(arr) = expr else { return None };
    Some(
        arr.elems
            .iter()
            .filter_map(|e| {
                let mut a = Vec::new();
                atoms(e, &mut a);
                (t.row)(&a)
            })
            .map(|r| (r.key.clone(), r))
            .collect(),
    )
}

/// One unjustified-until-proven growth: `key` is `<CONSTANT> <row key>`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Growth {
    pub file: &'static str,
    pub key: String,
    pub what: String,
}

/// How `head` grew against `base` for table `t`.
pub fn table_growth(t: &RatchetTable, base: &BTreeMap<String, Row>, head: &BTreeMap<String, Row>) -> Vec<Growth> {
    let mut out = Vec::new();
    let mut push = |key: &str, what: String| out.push(Growth { file: t.file, key: format!("{} {key}", t.constant), what });
    match t.direction {
        Direction::GrowOnly => {
            for key in base.keys().filter(|k| !head.contains_key(*k)) {
                push(key, "removed from a grow-only table".into());
            }
        }
        Direction::ShrinkOnly => {
            for (key, row) in head {
                match base.get(key) {
                    None => push(key, "new row".into()),
                    Some(b) if b.grade != row.grade => push(key, format!("grade `{}` → `{}`", b.grade, row.grade)),
                    Some(b) => {
                        if let (Some(was), Some(now)) = (b.size, row.size)
                            && now > was
                        {
                            push(key, format!("raised {was} → {now}"));
                        }
                    }
                }
            }
        }
    }
    out
}

/// Growths without a `Placement-Growth: <key>: <reason>` line among `justifications`.
pub fn check_growth(growths: &[Growth], justifications: &[String]) -> Vec<Violation> {
    let justified = |key: &str| {
        justifications.iter().any(|j| {
            j.split_once(": ").is_some_and(|(k, why)| k.trim() == key && why.trim().chars().count() >= MIN_WHY_CHARS)
        })
    };
    growths
        .iter()
        .filter(|g| !justified(&g.key))
        .map(|g| {
            Violation::new(
                g.file,
                0,
                format!("{}: {}", g.key, g.what),
                format!("placement tables are shrink-only: justify with a commit trailer `Placement-Growth: {}: <reason>` (or NVE_PLACEMENT_GROWTH for an uncommitted run)", g.key),
            )
        })
        .collect()
}

/// `Placement-Growth:` trailer values from `text` (commit messages or the environment variable).
pub fn trailers(text: &str) -> Vec<String> {
    text.lines().filter_map(|l| l.trim().strip_prefix("Placement-Growth:")).map(|v| v.trim().to_string()).collect()
}

/// The comparison against git, or why it was skipped.
#[derive(Debug)]
pub enum GrowthScan {
    Skipped(String),
    Checked { base: String, growths: Vec<Growth>, justifications: Vec<String> },
}

fn git(root: &Path, args: &[&str]) -> Option<String> {
    let out = Command::new("git").args(args).current_dir(root).output().ok()?;
    out.status.success().then(|| String::from_utf8_lossy(&out.stdout).into_owned())
}

/// Compares every [`RATCHET_TABLES`] entry in the working tree of `root` with the base commit.
pub fn scan_growth(root: &Path) -> GrowthScan {
    let base = match std::env::var("NVE_PLACEMENT_BASE").ok().filter(|b| !b.trim().is_empty()) {
        Some(b) => b.trim().to_string(),
        None => match git(root, &["merge-base", "HEAD", "origin/main"]) {
            Some(b) => b.trim().to_string(),
            None => return GrowthScan::Skipped("no git checkout or no origin/main to compare with".into()),
        },
    };
    if git(root, &["cat-file", "-e", &format!("{base}^{{commit}}")]).is_none() {
        return GrowthScan::Skipped(format!("base commit {base} is not in this clone (shallow fetch?)"));
    }
    let mut growths = Vec::new();
    for t in RATCHET_TABLES {
        let Some(base_src) = git(root, &["show", &format!("{base}:{}", t.file)]) else { continue };
        let Some(base_rows) = table_rows(&base_src, t) else { continue };
        let head_src = std::fs::read_to_string(root.join(t.file)).unwrap_or_default();
        let head_rows = table_rows(&head_src, t).unwrap_or_default();
        growths.extend(table_growth(t, &base_rows, &head_rows));
    }
    let mut justifications = trailers(&git(root, &["log", "--format=%B", &format!("{base}..HEAD")]).unwrap_or_default());
    let env = std::env::var("NVE_PLACEMENT_GROWTH").unwrap_or_default();
    justifications.extend(env.split([';', '\n']).map(str::trim).filter(|j| !j.is_empty()).map(String::from));
    GrowthScan::Checked { base, growths, justifications }
}
