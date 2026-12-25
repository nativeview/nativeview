//! Shrink-only, mechanically: every placement table is compared with its own source at the base
//! commit, and growth fails unless a commit trailer since the base (or, for an uncommitted run,
//! the `NV_PLACEMENT_GROWTH` environment variable, `;`-separated) justifies it:
//!
//! ```text
//! Placement-Growth: <CONSTANT> <row key>: <reason of at least 24 characters>
//! ```
//!
//! Only real git trailers count (the last paragraph of a commit message, read with
//! `%(trailers:key=Placement-Growth,valueonly)`), never a line quoted in a body.
//!
//! Growth is a new row, a row whose grade changed (an allowlist kind, an exception made
//! permanent), a raised size (LOC ceiling, Pending `loc`, baseline count), or, for grow-only
//! tables (capability tokens), a removed row. Both sides are parsed from
//! source with `syn`, so the comparison needs no build of the base. A table is looked up by its
//! constant name in every source file of this crate at the base, so moving it between files is no
//! free pass. A table no file at the base has (new, or renamed, which would otherwise restart
//! from nothing) is itself growth: `Placement-Growth: <CONSTANT> (new table): <reason>`.
//!
//! A row the ratchet cannot read is never skipped: only plain literals, paths, calls, tuples,
//! arrays, references, casts and struct literals are rows, and a table with sizes takes integer
//! literals only (`8962 + 5000` or a constant would hide the number). Any other row fails to
//! parse, and a size that disappears from a row is growth. A size absent at the base (a column
//! added later) is not compared.
//!
//! **Where it runs.** Every change lands directly on `main`, after which `merge-base HEAD
//! origin/main == HEAD`, so a plain local run sees only uncommitted edits (and says so). The
//! committed range is checked by:
//! - `.github/workflows/placement-growth.yml` on every push to `main`: base = the push's
//!   `before` commit (fetched when missing; the merge-base or `HEAD~1` with a warning otherwise);
//! - the CI Linux job on pull requests: base = the PR base commit.
//!
//! Without `NV_PLACEMENT_BASE` the base is `git merge-base HEAD origin/main`; the head is the
//! working tree unless `NV_PLACEMENT_HEAD` names a commit. A missing git checkout, `origin/main`
//! or base commit skips the check with a note, and the skip is a failure when
//! `NV_PLACEMENT_BASE` is set or `CI` is truthy (the macOS and Windows CI jobs, shallow clones,
//! exclude the test instead).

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
    /// Rows may be added (bans), never removed.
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

/// `(crate, path)` keyed allowlist rows; the constructor is the grade.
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

/// [`pair_row`] of a table whose every row has a count.
fn counted_pair_row(atoms: &[Atom]) -> Option<Row> {
    pair_row(atoms).filter(|row| row.size.is_some())
}

/// Exactly `(a, b)`.
fn key_pair_row(atoms: &[Atom]) -> Option<Row> {
    let [Atom::Str(a), Atom::Str(b)] = atoms else { return None };
    Some(Row { key: format!("{a} {b}"), grade: String::new(), size: None })
}

/// Exactly `(a, b, ceiling)`.
fn sized_pair_row(atoms: &[Atom]) -> Option<Row> {
    let [Atom::Str(a), Atom::Str(b), Atom::Int(size)] = atoms else { return None };
    Some(Row { key: format!("{a} {b}"), grade: String::new(), size: Some(*size) })
}

/// Exactly `(unit, ceiling)`.
fn sized_row(atoms: &[Atom]) -> Option<Row> {
    let [Atom::Str(unit), Atom::Int(size)] = atoms else { return None };
    Some(Row { key: unit.clone(), grade: String::new(), size: Some(*size) })
}

/// Rows keyed by their first string: plain name lists and `(name, why)`.
fn first_str_row(atoms: &[Atom]) -> Option<Row> {
    Some(Row { key: (*strs(atoms).first()?).to_string(), grade: String::new(), size: first_int(atoms) })
}

const fn table(file: &'static str, constant: &'static str, direction: Direction, row: fn(&[Atom]) -> Option<Row>) -> RatchetTable {
    RatchetTable { file, constant, direction, row }
}

/// Every active placement table and how it ratchets. Retiring an empty (0-row) `ShrinkOnly`
/// table into a direct zero-tolerance check produces zero growth.
pub const RATCHET_TABLES: &[RatchetTable] = &[
    table("packages/tools/arch-invariants/src/placement/backend_allowlist.rs", "BACKEND_SUBMODULES", Direction::ShrinkOnly, allowlist_row),
    table("packages/tools/arch-invariants/src/placement/capability_names.rs", "CAPABILITY_NAME_EXCEPTIONS", Direction::ShrinkOnly, counted_pair_row),
    table("packages/tools/arch-invariants/src/placement/capability_names.rs", "STATIC_TOKENS", Direction::GrowOnly, first_str_row),
    table("packages/tools/arch-invariants/src/placement/loc_ratchet.rs", "BACKEND_PROD_LOC", Direction::ShrinkOnly, sized_row),
    table("packages/tools/arch-invariants/src/placement/loc_ratchet.rs", "HOST_PROD_LOC", Direction::ShrinkOnly, sized_row),
    table("packages/tools/arch-invariants/src/placement/host_policy.rs", "NO_FFI_TARGETS", Direction::ShrinkOnly, pair_row),
    table("packages/tools/arch-invariants/src/single_source_abi_guard/baseline.rs", "RULE_C_ALLOWED_OFFSET_OF", Direction::ShrinkOnly, pair_row),
    table("packages/tools/arch-invariants/src/manifest_boundaries/baseline.rs", "APPROVED_HOST_CMAKE_TARGETS", Direction::ShrinkOnly, pair_row),
    table("packages/tools/arch-invariants/src/manifest_boundaries/baseline.rs", "APPROVED_HOST_KIT_TARGETS", Direction::ShrinkOnly, pair_row),
    table("packages/tools/arch-invariants/src/manifest_boundaries/baseline.rs", "CORE_CMAKE_NV_TARGETS", Direction::ShrinkOnly, first_str_row),
    table("packages/tools/arch-invariants/src/native/tui.rs", "TUI_LEAF_EXEMPTIONS", Direction::ShrinkOnly, first_str_row),
    table("packages/tools/arch-invariants/src/dag/web/slim.rs", "ALLOWED_SSR_WEB_MODULE_LEAVES", Direction::ShrinkOnly, first_str_row),
    table("packages/tools/arch-invariants/src/scene/schema_only.rs", "CORE_TABLES_ALLOWED_MODULES", Direction::ShrinkOnly, first_str_row),
    table("packages/tools/arch-invariants/src/placement/module_leaves/baseline.rs", "MODULE_FOREIGN_LEAF_LOC_CEILINGS", Direction::ShrinkOnly, sized_pair_row),
    table("packages/tools/arch-invariants/src/guards/ui_primitives/baseline.rs", "UI_BYPASSES_PRIMITIVES_ALLOWLIST", Direction::ShrinkOnly, key_pair_row),
    table("packages/tools/arch-invariants/src/guards/ui_primitives/baseline.rs", "DOCS_SHADOW_PRIMITIVES_ALLOWLIST", Direction::ShrinkOnly, first_str_row),
    table("packages/tools/arch-invariants/src/guards/ui_silos/baseline.rs", "UI_COMPONENTS_PRIVATE_IMPORT_ALLOWLIST", Direction::ShrinkOnly, first_str_row),
    table("packages/tools/arch-invariants/src/host_runtimes/duplicates/baseline.rs", "DUPLICATE_HOST_RUNTIME_ALLOWLIST", Direction::ShrinkOnly, key_pair_row),
    table("packages/tools/arch-invariants/src/dup_functions/near/baseline/c_family.rs", "NEAR_DUP_C_FAMILY_ALLOWLIST", Direction::ShrinkOnly, key_pair_row),
    table("packages/tools/arch-invariants/src/dup_functions/near/baseline/managed.rs", "NEAR_DUP_MANAGED_ALLOWLIST", Direction::ShrinkOnly, key_pair_row),
    table("packages/tools/arch-invariants/src/dup_functions/near/baseline/rust.rs", "NEAR_DUP_RUST_ALLOWLIST", Direction::ShrinkOnly, key_pair_row),
    table("packages/tools/arch-invariants/src/dup_functions/near/baseline/swift.rs", "NEAR_DUP_SWIFT_ALLOWLIST", Direction::ShrinkOnly, key_pair_row),
];

/// Appends the literals of `expr`; `None` on any expression whose value the ratchet cannot read.
fn atoms(expr: &syn::Expr, out: &mut Vec<Atom>) -> Option<()> {
    use syn::Expr as E;
    match expr {
        E::Lit(l) => match &l.lit {
            syn::Lit::Str(s) => out.push(Atom::Str(s.value())),
            syn::Lit::Int(i) => out.push(Atom::Int(i.base10_parse().ok()?)),
            _ => return None,
        },
        E::Path(p) => out.push(Atom::Ident(p.path.segments.last()?.ident.to_string())),
        E::Call(c) => {
            atoms(&c.func, out)?;
            for arg in &c.args {
                let start = out.len();
                atoms(arg, out)?;
                // `row("a", max(1, BIG))`: a number passed to a nested call is not the row's.
                if matches!(arg, E::Call(_)) && out[start..].iter().any(|a| matches!(a, Atom::Int(_))) {
                    return None;
                }
            }
        }
        E::Tuple(t) => t.elems.iter().try_for_each(|e| atoms(e, out))?,
        E::Array(a) => a.elems.iter().try_for_each(|e| atoms(e, out))?,
        E::Reference(r) => atoms(&r.expr, out)?,
        E::Cast(c) => atoms(&c.expr, out)?,
        E::Paren(p) => atoms(&p.expr, out)?,
        E::Struct(s) if s.rest.is_none() => s
            .fields
            .iter()
            .filter(|f| !matches!(&f.member, syn::Member::Named(n) if n == "why"))
            .try_for_each(|f| atoms(&f.expr, out))?,
        _ => return None,
    }
    Some(())
}

/// The array elements of `const <constant>: … = &[…];` in `source`.
fn table_elems(source: &str, constant: &str) -> Option<Vec<syn::Expr>> {
    if !source.contains(constant) {
        return None;
    }
    let mut expr = syn::parse_file(source).ok()?.items.into_iter().find_map(|i| match i {
        syn::Item::Const(c) if c.ident == constant => Some(*c.expr),
        _ => None,
    })?;
    while let syn::Expr::Reference(r) = expr {
        expr = *r.expr;
    }
    let syn::Expr::Array(arr) = expr else { return None };
    Some(arr.elems.into_iter().collect())
}

/// Parsed contents of a ratcheted `const <constant>: … = &[…];` array, recording both the
/// parsed rows and any element indices whose row parser returned `None`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TableParse {
    pub rows: BTreeMap<String, Row>,
    pub total_elems: usize,
    pub parsed_elems: usize,
    pub unparsed_indices: Vec<usize>,
}

/// Parses `t.constant` from `source`, reporting every unparseable array element index so a broken
/// or obfuscated row can never silently escape the ratchet.
pub fn parse_table(source: &str, t: &RatchetTable) -> Option<TableParse> {
    let elems = table_elems(source, t.constant)?;
    let mut rows: BTreeMap<String, Row> = BTreeMap::new();
    let mut parsed_elems = 0usize;
    let mut unparsed_indices = Vec::new();
    for (idx, e) in elems.iter().enumerate() {
        let mut a = Vec::new();
        let Some(row) = atoms(e, &mut a).and_then(|()| (t.row)(&a)) else {
            unparsed_indices.push(idx);
            continue;
        };
        parsed_elems += 1;
        rows.entry(row.key.clone())
            .and_modify(|existing| {
                if let (Some(was), Some(add)) = (existing.size, row.size) {
                    existing.size = Some(was.saturating_add(add));
                }
            })
            .or_insert(row);
    }
    Some(TableParse { rows, total_elems: elems.len(), parsed_elems, unparsed_indices })
}

/// Rows of `constant` in `source`, by key; `None` when the source has no such table.
pub fn table_rows(source: &str, t: &RatchetTable) -> Option<BTreeMap<String, Row>> {
    parse_table(source, t).map(|p| p.rows)
}

/// One unjustified-until-proven growth: `key` is `<CONSTANT> <row key>`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Growth {
    pub file: &'static str,
    pub key: String,
    pub what: String,
}

/// The row key of a whole table absent at the base.
pub const NEW_TABLE: &str = "(new table)";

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
                    Some(b) => match (b.size, row.size) {
                        (Some(was), Some(now)) if now > was => push(key, format!("raised {was} → {now}")),
                        (Some(was), None) => push(key, format!("size {was} removed")),
                        _ => {}
                    },
                }
            }
        }
    }
    out
}

/// Growths without a `Placement-Growth: <key>: <reason>` line among `justifications`.
pub fn check_growth(growths: &[Growth], justifications: &[String]) -> Vec<Violation> {
    // By prefix, never by splitting at `: `: a row key may hold one (`…::apply:animated: …`).
    let justified = |key: &str| {
        justifications.iter().any(|j| {
            j.trim()
                .strip_prefix(key)
                .and_then(|rest| rest.strip_prefix(": "))
                .is_some_and(|why| why.trim().chars().count() >= MIN_WHY_CHARS)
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
                format!("placement tables are shrink-only: justify with a commit trailer `Placement-Growth: {}: <reason>` (or NV_PLACEMENT_GROWTH for an uncommitted run)", g.key),
            )
        })
        .collect()
}

/// The comparison against git, or why it was skipped.
#[derive(Debug)]
pub enum GrowthScan {
    /// Nothing to compare with. `required`: the caller asked for a comparison (an explicit base
    /// or CI), so the skip itself is a failure.
    Skipped { reason: String, required: bool },
    /// `note` says what the comparison could not see (base == head: only uncommitted edits).
    Checked { base: String, note: Option<String>, growths: Vec<Growth>, justifications: Vec<String> },
}

fn git(root: &Path, args: &[&str]) -> Option<String> {
    let out = Command::new("git").args(args).current_dir(root).output().ok()?;
    out.status.success().then(|| String::from_utf8_lossy(&out.stdout).into_owned())
}

fn env_var(name: &str) -> Option<String> {
    std::env::var(name).ok().map(|v| v.trim().to_string()).filter(|v| !v.is_empty())
}

fn rev(root: &Path, rev: &str) -> Option<String> {
    git(root, &["rev-parse", "--verify", "--quiet", &format!("{rev}^{{commit}}")]).map(|s| s.trim().to_string())
}

/// `Placement-Growth` trailer values of the commits in `range` (real trailers only).
pub fn trailer_justifications(root: &Path, range: &str) -> Vec<String> {
    git(root, &["log", "--format=%(trailers:key=Placement-Growth,valueonly,unfold)", range])
        .unwrap_or_default()
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .map(String::from)
        .collect()
}

/// Source directory of this crate: every ratcheted table lives below it.
const GUARD_SRC: &str = "packages/tools/arch-invariants/src";

/// The source holding each [`RATCHET_TABLES`] constant at `commit`, found by constant name in any
/// file below [`GUARD_SRC`] (today's file first); one `git grep` picks the files worth reading.
fn tables_at(root: &Path, commit: &str) -> BTreeMap<&'static str, String> {
    let mut args = vec!["grep", "-l", "-F"];
    RATCHET_TABLES.iter().for_each(|t| args.extend(["-e", t.constant]));
    args.extend([commit, "--", GUARD_SRC]);
    let sources: BTreeMap<String, String> = git(root, &args)
        .unwrap_or_default()
        .lines()
        .filter_map(|spec| {
            let path = spec.split_once(':')?.1;
            Some((path.to_string(), git(root, &["show", spec])?))
        })
        .collect();
    RATCHET_TABLES
        .iter()
        .filter_map(|t| {
            let src = sources
                .get(t.file)
                .into_iter()
                .chain(sources.values())
                .find(|s| table_rows(s, t).is_some())?;
            Some((t.constant, src.clone()))
        })
        .collect()
}

/// What to compare: [`GrowthInputs::from_env`] in the guard, explicit values in tests.
#[derive(Clone, Debug, Default)]
pub struct GrowthInputs {
    /// Base commit; `None`: `git merge-base HEAD origin/main`.
    pub base: Option<String>,
    /// Head commit; `None`: the working tree (trailers up to `HEAD`).
    pub head: Option<String>,
    /// A skip is a failure.
    pub required: bool,
    /// Justifications beyond the commit trailers (uncommitted runs).
    pub extra_justifications: Vec<String>,
}

impl GrowthInputs {
    /// `NV_PLACEMENT_BASE`, `NV_PLACEMENT_HEAD`, `NV_PLACEMENT_GROWTH` (`;`-separated) and `CI`.
    pub fn from_env() -> Self {
        let base = env_var("NV_PLACEMENT_BASE");
        let ci = env_var("CI").is_some_and(|v| !matches!(v.as_str(), "0" | "false"));
        Self {
            required: base.is_some() || ci,
            base,
            head: env_var("NV_PLACEMENT_HEAD"),
            extra_justifications: std::env::var("NV_PLACEMENT_GROWTH")
                .unwrap_or_default()
                .split([';', '\n'])
                .map(str::trim)
                .filter(|j| !j.is_empty())
                .map(String::from)
                .collect(),
        }
    }
}

/// Verifies every [`RATCHET_TABLES`] entry exists in today's source and every array element
/// parses into a row (zero silent skips if a row parser breaks or an element uses an unsupported
/// expression shape).
pub fn check_ratchet_tables_parse(root: &Path) -> Vec<Violation> {
    let mut violations = Vec::new();
    for t in RATCHET_TABLES {
        let Ok(src) = std::fs::read_to_string(root.join(t.file)) else {
            violations.push(Violation::new(t.file, 0, t.constant, "ratcheted table file is missing"));
            continue;
        };
        let Some(parsed) = parse_table(&src, t) else {
            violations.push(Violation::new(t.file, 0, t.constant, format!("{} not found in {}", t.constant, t.file)));
            continue;
        };
        if !parsed.unparsed_indices.is_empty() || parsed.parsed_elems != parsed.total_elems {
            violations.push(Violation::new(
                t.file,
                0,
                t.constant,
                format!(
                    "{} has {} array elements but only parsed {} (unparsed indices: {:?})",
                    t.constant, parsed.total_elems, parsed.parsed_elems, parsed.unparsed_indices
                ),
            ));
        }
    }
    violations
}

/// The guard's verdict on [`scan_growth`]: the invariant title and its violations. A skip is a
/// violation when the inputs require the check, else a note on stderr.
pub fn growth_violations(root: &Path, inputs: GrowthInputs) -> (String, Vec<Violation>) {
    match scan_growth(root, inputs) {
        GrowthScan::Skipped { reason, required: true } => (
            "placement growth".into(),
            vec![Violation::new(".", 0, "", format!("the check could not run although NV_PLACEMENT_BASE or CI asks for it: {reason}"))],
        ),
        GrowthScan::Skipped { reason, required: false } => {
            eprintln!("placement growth check skipped: {reason}");
            ("placement growth".into(), Vec::new())
        }
        GrowthScan::Checked { base, note, growths, justifications } => {
            if let Some(note) = note {
                eprintln!("placement growth check: {note}");
            }
            (format!("placement tables are shrink-only against {base}"), check_growth(&growths, &justifications))
        }
    }
}

/// Compares every [`RATCHET_TABLES`] entry at the head with the base commit.
pub fn scan_growth(root: &Path, inputs: GrowthInputs) -> GrowthScan {
    let skip = |reason: String| GrowthScan::Skipped { reason, required: inputs.required };
    let base = match inputs.base.or_else(|| git(root, &["merge-base", "HEAD", "origin/main"]).map(|b| b.trim().to_string())) {
        Some(b) => b,
        None => return skip("no git checkout or no origin/main to compare with".into()),
    };
    let Some(base) = rev(root, &base) else {
        return skip(format!("base commit {base} is not in this clone (shallow fetch?)"));
    };
    let head = inputs.head;
    let head_commit = match &head {
        Some(h) => match rev(root, h) {
            Some(c) => c,
            None => return skip(format!("head commit {h} is not in this clone")),
        },
        None => rev(root, "HEAD").unwrap_or_default(),
    };
    let base_tables = tables_at(root, &base);
    let head_tables = head.as_ref().map(|_| tables_at(root, &head_commit));
    let mut growths = Vec::new();
    for t in RATCHET_TABLES {
        let head_src = match &head_tables {
            Some(tables) => tables.get(t.constant).cloned().unwrap_or_default(),
            None => std::fs::read_to_string(root.join(t.file)).unwrap_or_default(),
        };
        let head_parse = parse_table(&head_src, t);
        if let Some(p) = &head_parse {
            for &idx in &p.unparsed_indices {
                growths.push(Growth {
                    file: t.file,
                    key: format!("{} (unparsed row #{idx})", t.constant),
                    what: "array element failed to parse into a ratcheted row".into(),
                });
            }
        }
        let head_rows = head_parse.map(|p| p.rows);
        match base_tables.get(t.constant).and_then(|s| table_rows(s, t)) {
            Some(base_rows) => growths.extend(table_growth(t, &base_rows, &head_rows.unwrap_or_default())),
            None if head_rows.is_some() => growths.push(Growth {
                file: t.file,
                key: format!("{} {NEW_TABLE}", t.constant),
                what: "table absent at the base (new, or renamed)".into(),
            }),
            None => {}
        }
    }
    let mut justifications = trailer_justifications(root, &format!("{base}..{head_commit}"));
    justifications.extend(inputs.extra_justifications);
    let note = (base == head_commit).then(|| {
        format!("base {base} is the head commit: only uncommitted edits were compared; committed growth is checked by CI")
    });
    GrowthScan::Checked { base, note, growths, justifications }
}
