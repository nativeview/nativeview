//! `[INV:no-stutter-names]`: a file name never repeats words its directory path or owning package
//! already gives, across every tracked file under `packages/`, `hosts/`, and `examples/`.
//!
//! Only `snake_case` / `kebab-case` stems (the name before the first `.`) are judged; CamelCase
//! type-named files and tool-dictated names are exempt ([`words::is_exempt_file`]). Words compare
//! by canonical form ([`words::canon`]: synonyms, plurals). A stem stutters when:
//! 1. **project prefix**: it starts with `nv_` / `nativeview_` (redundant inside the repository;
//!    below `include/` only when the namespace path already holds `nv`);
//! 2. **prefix**: it has `>= 2` words and starts with words of its directory path or owning
//!    Cargo / pub package (`camera/linux/nv_camera_linux_capture.c` → `capture.c`);
//! 3. **role suffix**: it ends in `test(s)` / `bench(es)` below a directory of that role
//!    (`tests/foo_tests.rs` → `foo.rs`, `benches/foo_bench.rs` → `foo.rs`), except Dart's
//!    `*_test.dart` the Dart test runner requires;
//! 4. **flat public header**: it sits directly in an `include/` directory instead of the
//!    `include/nv/<module>/<platform>/` namespace. Below `include/` only the namespace directories
//!    count as context, the include path a consumer writes (`#include "nv/camera/linux/core.h"`).
//!
//! A stuttering C / C++ header template (`templates/**/<name>.h[pp][.tmpl]`) renders a generated
//! public header, so its suggestion mirrors the generated-header include namespace
//! ([`GENERATED_HEADER_NAMESPACE`]: `templates/c/nv_abi.h` → `templates/c/nv/generated/abi.h`)
//! instead of a bare name that would land flat on the include path.
//!
//! Stripping everything leaves `core`; a suggestion that collides with an existing sibling or
//! another suggestion is still reported, marked as a collision to merge or rename by hand.

pub mod words;

use std::collections::{BTreeMap, BTreeSet};

use crate::dag::workspace_rel_dir;
use crate::{RepoIndex, Violation};

use words::{Token, PLATFORMS, PROJECT, ROLE_SUFFIXES, TEST};

/// Every tracked file in a directory is judged, except tool-owned dot-directories (`.github/`,
/// `.cargo/`, `.pi/`): their names belong to the tools that read them.
fn scanned(rel: &str) -> bool {
    rel.contains('/') && !rel.starts_with('.')
}
/// Stem left when every word repeats the path.
const EMPTY_STEM: &str = "core";
/// Include namespace of generated C / C++ headers (`nv codegen abi` writes them to
/// `packages/core/host-cxx/include/nv/generated/`).
const GENERATED_HEADER_NAMESPACE: &str = "nv/generated";
const HEADER_EXTS: &[&str] = &[".h", ".hpp", ".hh"];

/// What a [`Stutter`] has to change.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// Drop the repeated words.
    Name,
    /// A public header directly in `include/`: move it into its namespace directory.
    FlatHeader,
    /// A header template: drop the repeated words into the generated-header namespace directory.
    HeaderTemplate,
}

/// One stuttering file and its proposed repository-relative path.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Stutter {
    pub path: String,
    pub new_path: String,
    /// The suggestion as written in the message: the bare file name, or for a public header its
    /// include path (`nv/camera/linux/core.h`).
    pub suggestion: String,
    /// The repeated words as written in the stem (empty for a flat header without repeats).
    pub words: Vec<String>,
    pub kind: Kind,
    /// The suggestion collides with an existing sibling or another suggestion.
    pub collision: bool,
}

impl Stutter {
    /// `path<TAB>new_path`, plus `<TAB>collision` when the suggestion needs a hand-picked name.
    pub fn tsv_line(&self) -> String {
        let mark = if self.collision { "\tcollision" } else { "" };
        format!("{}\t{}{mark}", self.path, self.new_path)
    }

    fn violation(&self) -> Violation {
        let words = self.words.iter().map(|w| format!("`{w}`")).collect::<Vec<_>>().join(", ");
        let what = match (self.kind, words.is_empty()) {
            (Kind::FlatHeader, true) => "public header sits flat in `include/`".to_owned(),
            (Kind::FlatHeader, false) => format!("public header sits flat in `include/` and its name repeats {words}"),
            (_, _) => format!("name repeats {words} from its path"),
        };
        let namespace = match self.kind {
            Kind::Name => "",
            Kind::FlatHeader => "; move it into the `include/nv/<module>/<platform>/` namespace",
            Kind::HeaderTemplate => "; its rendered header is public, so mirror the `nv/generated/` include namespace",
        };
        let collision = if self.collision { " (collides with a sibling: merge or choose a distinct name)" } else { "" };
        Violation::new(
            &self.path,
            0,
            &self.new_path,
            format!("{what} ([INV:no-stutter-names]){namespace}; rename to `{}`{collision}", self.suggestion),
        )
    }
}

/// Enforces `[INV:no-stutter-names]` on every tracked file under the scan roots of `idx`.
pub fn check_no_stutter_names(idx: &RepoIndex) -> Vec<Violation> {
    stutter_names(idx).iter().map(Stutter::violation).collect()
}

/// Every stuttering tracked file of `idx`, sorted by path (the `stutter-names` binary's list).
pub fn stutter_names(idx: &RepoIndex) -> Vec<Stutter> {
    let files: Vec<String> = idx
        .tracked
        .iter()
        .filter(|rel| scanned(rel) && idx.is_file(rel))
        .cloned()
        .collect();
    let mut packages: BTreeMap<String, String> = idx
        .graph
        .workspace()
        .iter()
        .filter_map(|pkg| Some((workspace_rel_dir(&pkg)?, pkg.name().to_owned())))
        .collect();
    for pubspec in files.iter().filter(|rel| rel.ends_with("/pubspec.yaml")) {
        let name = idx.read_text(pubspec).and_then(|text| {
            text.lines().find_map(|line| Some(line.strip_prefix("name:")?.trim().to_owned()))
        });
        if let (Some(name), Some((dir, _))) = (name, pubspec.rsplit_once('/')) {
            packages.insert(dir.to_owned(), name);
        }
    }
    scan_stutter_names(&files, &packages)
}

/// [`stutter_names`] over explicit `files` (repository-relative) and owning `packages`
/// (package directory → package name).
pub fn scan_stutter_names(files: &[String], packages: &BTreeMap<String, String>) -> Vec<Stutter> {
    let mut found: Vec<Stutter> = files.iter().filter_map(|path| judge(path, packages)).collect();
    let existing: BTreeSet<&str> = files.iter().map(String::as_str).collect();
    let mut targets: BTreeMap<String, usize> = BTreeMap::new();
    for s in &found {
        *targets.entry(s.new_path.clone()).or_default() += 1;
    }
    for s in &mut found {
        s.collision = targets[&s.new_path] > 1 || (s.new_path != s.path && existing.contains(s.new_path.as_str()));
    }
    found.sort_by(|a, b| a.path.cmp(&b.path));
    found
}

fn judge(path: &str, packages: &BTreeMap<String, String>) -> Option<Stutter> {
    let (dir, file) = path.rsplit_once('/')?;
    let comps: Vec<&str> = dir.split('/').collect();
    if words::is_exempt_file(&comps, file) {
        return None;
    }
    let (stem, ext) = file.split_at(file.find('.').unwrap_or(file.len()));
    let tokens = words::stem_tokens(stem)?;
    let package = owning_package(path, packages);
    // Dart's library entry point is `lib/<package>.dart`, imported as `package:<package>/<package>.dart`.
    if ext == ".dart" && comps.last() == Some(&"lib") && package == Some(stem) {
        return None;
    }
    let include = comps.iter().rposition(|c| *c == "include");

    if include == Some(comps.len() - 1) {
        let namespace = header_namespace(&comps[..comps.len() - 1]);
        let ctx = context(namespace.iter().map(String::as_str), None);
        let renamed = strip(stem, &tokens, &ctx, true, &[], ext);
        let suggestion = format!("{}/{}", namespace.join("/"), renamed.name);
        return Some(Stutter {
            path: path.to_owned(),
            new_path: format!("{dir}/{suggestion}"),
            suggestion,
            words: renamed.dropped,
            kind: Kind::FlatHeader,
            collision: false,
        });
    }

    let (ctx, project_redundant) = match include {
        Some(i) => {
            let ctx = context(comps[i + 1..].iter().copied(), None);
            let has_project = ctx.contains(PROJECT);
            (ctx, has_project)
        }
        None => (context(comps.iter().copied(), package), true),
    };
    let roles: Vec<String> = comps.iter().map(|c| words::canon(&c.to_ascii_lowercase())).filter(|c| ROLE_SUFFIXES.contains(&c.as_str())).collect();
    let renamed = strip(stem, &tokens, &ctx, project_redundant, &roles, ext);
    if renamed.dropped.is_empty() {
        return None;
    }
    let header_ext = ext.strip_suffix(".tmpl").unwrap_or(ext);
    let kind = if include.is_none() && comps.contains(&"templates") && HEADER_EXTS.contains(&header_ext) {
        Kind::HeaderTemplate
    } else {
        Kind::Name
    };
    let suggestion = match (include, kind) {
        (Some(i), _) => format!("{}/{}", comps[i + 1..].join("/"), renamed.name),
        (None, Kind::HeaderTemplate) => format!("{GENERATED_HEADER_NAMESPACE}/{}", renamed.name),
        (None, _) => renamed.name.clone(),
    };
    let new_path = match kind {
        Kind::HeaderTemplate => format!("{dir}/{suggestion}"),
        _ => format!("{dir}/{}", renamed.name),
    };
    Some(Stutter { path: path.to_owned(), new_path, suggestion, words: renamed.dropped, kind, collision: false })
}

/// `include/nv/<module>/<platforms…>` for a header in `<above>/include/`: the module is the
/// directory naming the package (`packages/<group>/<module>`, `hosts/<module>`,
/// `examples/<module>`), the platforms every [`PLATFORMS`] directory below it.
fn header_namespace(above: &[&str]) -> Vec<String> {
    let module_at = if above.first() == Some(&"packages") { 2 } else { 1 };
    let mut namespace = vec![PROJECT.to_owned()];
    let Some(module) = above.get(module_at) else { return namespace };
    namespace.push(module.replace('-', "_"));
    for comp in &above[module_at + 1..] {
        if PLATFORMS.contains(comp) && !namespace.iter().any(|n| n == comp) {
            namespace.push((*comp).to_owned());
        }
    }
    namespace
}

/// The owning package's name: the package whose directory is the longest prefix of `path`.
fn owning_package<'a>(path: &str, packages: &'a BTreeMap<String, String>) -> Option<&'a str> {
    packages
        .iter()
        .filter(|(dir, _)| path.strip_prefix(dir.as_str()).is_some_and(|rest| rest.starts_with('/')))
        .max_by_key(|(dir, _)| dir.len())
        .map(|(_, name)| name.as_str())
}

fn context<'a>(comps: impl Iterator<Item = &'a str>, package: Option<&'a str>) -> BTreeSet<String> {
    let mut ctx = BTreeSet::new();
    for comp in comps.chain(package) {
        words::component_words(comp, &mut ctx);
    }
    ctx
}

struct Renamed {
    name: String,
    dropped: Vec<String>,
}

/// `stem` without its stuttering words: a leading project prefix, then the leading words in
/// `ctx`, and a trailing role word (`test`, `bench`) below a directory in `roles`. A trailing Dart
/// `test` is kept and stays out of the prefix scan. A one-word body is never stripped
/// (`camera/camera.rs`, `camera_test.dart`); a fully stripped one becomes [`EMPTY_STEM`].
fn strip(stem: &str, tokens: &[Token], ctx: &BTreeSet<String>, project_redundant: bool, roles: &[String], ext: &str) -> Renamed {
    let word = |t: &Token| stem[t.start..t.end].to_owned();
    let mut dropped = Vec::new();
    let mut body = tokens;
    let mut kept_suffix: Option<&Token> = None;
    let mut dropped_suffix: Option<&Token> = None;
    if let [rest @ .., last] = body
        && !rest.is_empty()
    {
        if ext == ".dart" && last.canon == TEST {
            kept_suffix = Some(last);
            body = rest;
        } else if roles.contains(&last.canon) && !rest.last().is_some_and(|prev| words::is_role_suffix_term(&prev.canon, &last.canon)) {
            dropped_suffix = Some(last);
            body = rest;
        }
    }
    if let [first, rest @ ..] = body
        && !rest.is_empty()
        && first.canon == PROJECT
        && project_redundant
    {
        dropped.push(word(first));
        body = rest;
    }
    if body.len() >= 2 {
        let run = body.iter().take_while(|t| ctx.contains(&t.canon)).count();
        dropped.extend(body[..run].iter().map(word));
        body = &body[run..];
    }
    dropped.extend(dropped_suffix.map(word));
    let name_stem = match (body, kept_suffix) {
        ([], None) => EMPTY_STEM.to_owned(),
        ([], Some(suffix)) => format!("{EMPTY_STEM}_{}", word(suffix)),
        ([first, ..], suffix) => {
            let end = suffix.map_or(body[body.len() - 1].end, |s| s.end);
            stem[first.start..end].to_owned()
        }
    };
    Renamed { name: format!("{name_stem}{ext}"), dropped }
}

#[cfg(test)]
mod tests;
