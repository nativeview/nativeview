//! `[INV:no-stutter-names]`: a file name never repeats words its directory path or owning package
//! already gives, across every tracked file under `packages/`, `hosts/`, and `examples/`.
//!
//! The stem (the name before the first `.`) splits into words on `_` / `-`; CamelCase stems of C,
//! C++, Objective-C(++), and Swift files ([`words::CAMEL_EXTS`]) also on case boundaries, with
//! acronyms and framework names kept whole (`NvUIKitJNIHost` → Nv, UIKit, JNI, Host). Other
//! CamelCase stems are type names a tool dictates (Java / Kotlin public classes, `README`,
//! `CMakeLists`) and stay exempt like the other tool-dictated names
//! ([`words::is_exempt_file`]). An Objective-C / Swift category file `Class+Category.m` is judged
//! by its class part only: it renames with its class's file, the category names a facet. Words
//! compare by canonical form ([`words::canon`]: synonyms, plurals). A stem stutters when:
//! 1. **project prefix**: it starts with `nv_` / `Nv` / `nativeview_` / `NativeView` (redundant
//!    inside the repository; below `include/` only when the namespace path already holds `nv`);
//! 2. **leading / trailing words**: it has `>= 2` words and starts or ends with words of its
//!    directory path or owning Cargo / pub package (`camera/linux/nv_camera_linux_capture.c` →
//!    `capture.c`, `camera/linux/NvLinuxCameraHost.hpp` → `Host.hpp`, `linux/capture_linux.c` →
//!    `capture.c`, `tests/foo_tests.rs` → `foo.rs`). Dart's `*_test.dart` suffix the Dart test
//!    runner requires is kept, and a trailing word that ends a domain term stays
//!    (`tests/hit_test.mm`, [`words::is_suffix_term`]). Adjacent words may match one context
//!    word (`webview/NvWebViewHost.mm` → `Host.mm`); tool-dictated layout directories give no
//!    words ([`words::LAYOUT_DIRS`]). Remaining words keep their casing;
//! 3. **Swift module scope**: Swift rejects two files of one name in a module, so inside a SwiftPM
//!    target (`Sources/<Target>/`, `Tests/<Target>/`) suggestions stay unique across the whole
//!    target tree by restoring path words where stripping would collide, and existing duplicate
//!    names are violations ([`swift`]);
//! 4. **flat public header**: it sits directly in an `include/` directory instead of the
//!    `include/nv/<module>/<platform>/` namespace. Below `include/` only the namespace directories
//!    count as context, the include path a consumer writes (`#include "nv/camera/linux/core.h"`).
//!
//! A stuttering C / C++ header template (`templates/**/<name>.h[pp][.tmpl]`) renders a generated
//! public header, so its suggestion mirrors the generated-header include namespace
//! ([`GENERATED_HEADER_NAMESPACE`]: `templates/c/nv_abi.h` → `templates/c/nv/generated/abi.h`)
//! instead of a bare name that would land flat on the include path.
//!
//! Stripping everything leaves `core` (`Core` for a CamelCase stem); a suggestion that collides
//! with an existing sibling or another suggestion is still reported, marked as a collision to
//! merge or rename by hand.

mod swift;
pub mod words;

use std::collections::{BTreeMap, BTreeSet};
use std::ops::Range;

use crate::dag::workspace_rel_dir;
use crate::{RepoIndex, Violation};

use words::{Token, CAMEL_EXTS, PLATFORMS, PROJECT, TEST};

/// Every tracked file in a directory is judged, except tool-owned dot-directories (`.github/`,
/// `.cargo/`, `.pi/`): their names belong to the tools that read them.
fn scanned(rel: &str) -> bool {
    rel.contains('/') && !rel.starts_with('.')
}
/// Stem left when every word repeats the path (`Core` for a CamelCase stem).
const EMPTY_STEM: &str = "core";
const EMPTY_CAMEL_STEM: &str = "Core";
/// Most adjacent tokens one context word may span.
const MAX_JOINED: usize = 3;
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
    /// A Swift file whose name another file of its SwiftPM target already has.
    SwiftDuplicate,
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
            (Kind::SwiftDuplicate, _) => "another file of its Swift target has the same name".to_owned(),
            (_, _) => format!("name repeats {words} from its path"),
        };
        let fix = match (self.kind, self.collision) {
            (Kind::SwiftDuplicate, _) => "Swift rejects a file name used twice in a module: merge or choose a distinct name".to_owned(),
            (kind, collision) => {
                let namespace = match kind {
                    Kind::FlatHeader => "move it into the `include/nv/<module>/<platform>/` namespace; ",
                    Kind::HeaderTemplate => "its rendered header is public, so mirror the `nv/generated/` include namespace; ",
                    Kind::Name | Kind::SwiftDuplicate => "",
                };
                let collision = if collision { " (collides with a sibling: merge or choose a distinct name)" } else { "" };
                format!("{namespace}rename to `{}`{collision}", self.suggestion)
            }
        };
        Violation::new(&self.path, 0, &self.new_path, format!("{what} ([INV:no-stutter-names]); {fix}"))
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
    let judged: Vec<(Stutter, Plan)> = files.iter().filter_map(|path| judge(path, packages)).collect();
    let mut found = swift::unique_in_targets(files, judged);
    let existing: BTreeSet<&str> = files.iter().map(String::as_str).collect();
    let mut targets: BTreeMap<String, usize> = BTreeMap::new();
    for s in &found {
        *targets.entry(s.new_path.clone()).or_default() += 1;
    }
    for s in &mut found {
        s.collision |= targets[&s.new_path] > 1 || (s.new_path != s.path && existing.contains(s.new_path.as_str()));
    }
    found.sort_by(|a, b| a.path.cmp(&b.path));
    found
}

fn judge(path: &str, packages: &BTreeMap<String, String>) -> Option<(Stutter, Plan)> {
    let (dir, file) = path.rsplit_once('/')?;
    let comps: Vec<&str> = dir.split('/').collect();
    if words::is_exempt_file(&comps, file) {
        return None;
    }
    let (stem, ext) = file.split_at(file.find('.').unwrap_or(file.len()));
    let camel = CAMEL_EXTS.contains(&ext.strip_suffix(".tmpl").unwrap_or(ext));
    // `Class+Category`: only the class part is judged, the category rides along.
    let (base, category) = match stem.split_once('+') {
        Some((class, _)) if camel => (class, &stem[class.len()..]),
        _ => (stem, ""),
    };
    let tokens = words::stem_tokens(base, camel)?;
    let package = owning_package(path, packages);
    // Dart's library entry point is `lib/<package>.dart`, imported as `package:<package>/<package>.dart`.
    if ext == ".dart" && comps.last() == Some(&"lib") && package == Some(stem) {
        return None;
    }
    let include = comps.iter().rposition(|c| *c == "include");

    if include == Some(comps.len() - 1) {
        let namespace = header_namespace(&comps[..comps.len() - 1]);
        let ctx = context(namespace.iter().map(String::as_str), None);
        let plan = Plan::new(base, format!("{category}{ext}"), tokens, &ctx, true);
        let renamed = plan.render(0);
        let suggestion = format!("{}/{}", namespace.join("/"), renamed.name);
        let stutter = Stutter {
            path: path.to_owned(),
            new_path: format!("{dir}/{suggestion}"),
            suggestion,
            words: renamed.dropped,
            kind: Kind::FlatHeader,
            collision: false,
        };
        return Some((stutter, plan));
    }

    let (ctx, project_redundant) = match include {
        Some(i) => {
            let ctx = context(comps[i + 1..].iter().copied(), None);
            let has_project = ctx.contains(PROJECT);
            (ctx, has_project)
        }
        None => (context(comps.iter().copied(), package), true),
    };
    let plan = Plan::new(base, format!("{category}{ext}"), tokens, &ctx, project_redundant);
    let renamed = plan.render(0);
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
    Some((Stutter { path: path.to_owned(), new_path, suggestion, words: renamed.dropped, kind, collision: false }, plan))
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
    for comp in comps.filter(|c| !words::LAYOUT_DIRS.contains(c)).chain(package) {
        words::component_words(comp, &mut ctx);
    }
    ctx
}

struct Renamed {
    /// The new file name.
    name: String,
    /// The dropped words as written, in stem order.
    dropped: Vec<String>,
}

/// A stem's stuttering words and how to rename it with some of them restored (the Swift module
/// scope restores words where stripping would collide).
struct Plan {
    stem: String,
    /// What follows the judged stem: a `+Category` and the extension.
    tail: String,
    tokens: Vec<Token>,
    /// The dropped words, each a token range (one context word may span several tokens), in
    /// restore order: the leading run innermost first, the trailing run innermost first, then the
    /// project prefix.
    dropped: Vec<Range<usize>>,
    /// Dart's `_test` suffix: kept, and outside the stripped body.
    kept_suffix: Option<usize>,
}

impl Plan {
    /// Drops a project prefix (when `project_redundant`), then the leading and trailing runs of
    /// words in `ctx`; up to [`MAX_JOINED`] adjacent tokens match a context word spelled as one
    /// (`Web` `View` in `webview/`), longest first. A one-word body is never stripped
    /// (`camera/camera.rs`, `camera_test.dart`).
    fn new(stem: &str, tail: String, tokens: Vec<Token>, ctx: &BTreeSet<String>, project_redundant: bool) -> Self {
        let n = tokens.len();
        let kept_suffix = (tail.ends_with(".dart") && n >= 2 && tokens[n - 1].canon == TEST).then_some(n - 1);
        let body_end = kept_suffix.unwrap_or(n);
        let prefix = project_redundant && body_end >= 2 && tokens[0].canon == PROJECT;
        let in_ctx = |r: Range<usize>| match r.len() {
            1 => ctx.contains(&tokens[r.start].canon),
            _ => {
                let joined: String = tokens[r].iter().flat_map(|t| stem[t.start..t.end].chars()).collect();
                ctx.contains(&words::canon(&joined))
            }
        };
        let (mut lo, mut hi) = (usize::from(prefix), body_end);
        let (mut leading, mut trailing) = (Vec::new(), Vec::new());
        if hi - lo >= 2 {
            while let Some(len) = (1..=MAX_JOINED.min(hi - lo)).rev().find(|&len| in_ctx(lo..lo + len)) {
                leading.push(lo..lo + len);
                lo += len;
            }
            while let Some(len) = (1..=MAX_JOINED.min(hi - lo)).rev().find(|&len| in_ctx(hi - len..hi))
                && !(len == 1 && hi >= 2 && words::is_suffix_term(&tokens[hi - 2].canon, &tokens[hi - 1].canon))
            {
                trailing.push(hi - len..hi);
                hi -= len;
            }
        }
        let dropped = leading.into_iter().rev().chain(trailing.into_iter().rev()).chain(prefix.then_some(0..1)).collect();
        Plan { stem: stem.to_owned(), tail, tokens, dropped, kept_suffix }
    }

    /// The file name with the first `restore` dropped words back; a fully stripped body becomes
    /// [`EMPTY_STEM`] / [`EMPTY_CAMEL_STEM`].
    fn render(&self, restore: usize) -> Renamed {
        let gone = &self.dropped[restore.min(self.dropped.len())..];
        let word = |i: usize| &self.stem[self.tokens[i].start..self.tokens[i].end];
        let body_end = self.kept_suffix.unwrap_or(self.tokens.len());
        let kept: Vec<usize> = (0..body_end).filter(|i| !gone.iter().any(|r| r.contains(i))).collect();
        let suffix = self.kept_suffix.map_or("", |s| &self.stem[self.tokens[s - 1].end..self.tokens[s].end]);
        let body = match (kept.first(), kept.last()) {
            (Some(&a), Some(&b)) => &self.stem[self.tokens[a].start..self.tokens[b].end],
            _ if self.stem.bytes().any(|c| c.is_ascii_uppercase()) => EMPTY_CAMEL_STEM,
            _ => EMPTY_STEM,
        };
        let mut dropped: Vec<usize> = gone.iter().flat_map(Clone::clone).collect();
        dropped.sort_unstable();
        Renamed { name: format!("{body}{suffix}{}", self.tail), dropped: dropped.into_iter().map(|i| word(i).to_owned()).collect() }
    }
}

#[cfg(test)]
mod tests;
