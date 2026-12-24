//! Edits of shared repository files: the root `Cargo.toml` and `docs/progress.json`, plus the
//! next free Direct-FFI interface id.

use std::collections::BTreeMap;
use std::fs;
use std::path::Path;

use nativeview_progress_schema::{
    LeafStatus, Level, ModuleCategory, ModuleEntry, PROGRESS_HISTORY_PATH, PROGRESS_JSON_PATH,
    ProgressDisposition, ProgressDoc, format_history_jsonl, is_ident_byte,
    parse_history_jsonl, parse_progress_json,
};

use crate::names::CapName;
use crate::{Leaf, ModuleRequest, PlannedFile, ScaffoldError};

const MODULES_PREFIX: &str = "packages/modules/";

pub(crate) fn read(repo_root: &Path, rel: &str) -> Result<String, ScaffoldError> {
    fs::read_to_string(repo_root.join(rel)).map_err(|e| ScaffoldError(format!("read {rel}: {e}")))
}

/// The synchronized release version: `version` under the root manifest's `[workspace.package]`.
pub fn workspace_version(root_manifest: &str) -> Result<String, ScaffoldError> {
    root_manifest
        .lines()
        .skip_while(|l| l.trim() != "[workspace.package]")
        .skip(1)
        .take_while(|l| !l.trim_start().starts_with('['))
        .find_map(|l| l.trim().strip_prefix("version = \"")?.strip_suffix('"'))
        .map(str::to_string)
        .ok_or_else(|| ScaffoldError("root Cargo.toml has no [workspace.package] version".into()))
}

/// Inserts `line` among the lines of `lines[scope]` that `key` maps to `Some`, keeping them sorted
/// by key. Non-keyed lines between the first and last keyed line must satisfy `allow_between` (for
/// example blank lines or comments). When `new_key` already exists, an equivalent line (as judged
/// by `same_entry`) is treated idempotently and a conflicting line returns an error.
#[allow(clippy::too_many_arguments)]
fn insert_sorted_in(
    lines: &mut Vec<String>,
    scope: std::ops::Range<usize>,
    line: String,
    key: impl Fn(&str) -> Option<String>,
    allow_between: impl Fn(&str) -> bool,
    same_entry: impl Fn(&str, &str) -> bool,
    file: &str,
    what: &str,
) -> Result<(), ScaffoldError> {
    let keyed: Vec<(usize, String)> = lines[scope.clone()]
        .iter()
        .enumerate()
        .filter_map(|(offset, l)| key(l).map(|k| (scope.start + offset, k)))
        .collect();
    let (Some(&(first, _)), Some(&(last, _))) = (keyed.first(), keyed.last()) else {
        return Err(ScaffoldError(format!(
            "{file} has no {what} under {MODULES_PREFIX}"
        )));
    };
    let keyed_indices: std::collections::BTreeSet<usize> = keyed.iter().map(|&(i, _)| i).collect();
    let has_invalid_between = (first..=last)
        .filter(|i| !keyed_indices.contains(i))
        .any(|i| !allow_between(&lines[i]));
    if has_invalid_between || keyed.windows(2).any(|w| w[0].1 >= w[1].1) {
        return Err(ScaffoldError(format!(
            "{file} {what} under {MODULES_PREFIX} must be one sorted block"
        )));
    }
    let new_key = key(&line).ok_or_else(|| ScaffoldError(format!("{line:?} is not a {what} line")))?;
    if let Some(&(existing_idx, _)) = keyed.iter().find(|(_, k)| *k == new_key) {
        if same_entry(&lines[existing_idx], &line) {
            return Ok(());
        }
        return Err(ScaffoldError(format!(
            "{file} {what} already contains a conflicting entry for `{new_key}`: `{}`",
            lines[existing_idx].trim()
        )));
    }
    let at = keyed
        .iter()
        .find(|(_, k)| *k > new_key)
        .map_or(last + 1, |&(i, _)| i);
    lines.insert(at, line);
    Ok(())
}

fn insert_sorted(
    lines: &mut Vec<String>,
    line: String,
    key: impl Fn(&str) -> Option<String>,
    file: &str,
    what: &str,
) -> Result<(), ScaffoldError> {
    let len = lines.len();
    insert_sorted_in(
        lines,
        0..len,
        line,
        key,
        |_| false,
        |existing, wanted| existing.trim() == wanted.trim(),
        file,
        what,
    )
}

fn member_key(line: &str) -> Option<String> {
    let path = line.trim().strip_prefix('"')?.strip_suffix("\",")?;
    path.starts_with(MODULES_PREFIX).then(|| path.to_string())
}

fn dependency_key(line: &str) -> Option<String> {
    if !line.starts_with("nativeview-") {
        return None;
    }
    let path = line.split("path = \"").nth(1)?.split('"').next()?;
    path.starts_with(MODULES_PREFIX).then(|| path.to_string())
}

/// Adds every module crate to the root `members` and `[workspace.dependencies]`, sorted.
pub fn edit_root_manifest(
    repo_root: &Path,
    name: &CapName,
    req: &ModuleRequest,
    version: &str,
) -> Result<PlannedFile, ScaffoldError> {
    let text = read(repo_root, "Cargo.toml")?;
    let mut lines: Vec<String> = text.lines().map(str::to_string).collect();
    let mut crates = vec![(
        format!("nativeview-{}", name.kebab),
        format!("{MODULES_PREFIX}{}", name.kebab),
    )];
    crates.extend(req.leaves.iter().filter(|l| l.is_rust()).map(|l| {
        (
            format!("nativeview-{}-{l}", name.kebab),
            format!("{MODULES_PREFIX}{}/{l}", name.kebab),
        )
    }));
    for (package, path) in &crates {
        insert_sorted(&mut lines, format!("    \"{path}\","), member_key, "root Cargo.toml", "workspace members")?;
        insert_sorted(
            &mut lines,
            format!("{package} = {{ version = \"{version}\", path = \"{path}\" }}"),
            dependency_key,
            "root Cargo.toml",
            "workspace dependencies",
        )?;
    }
    let mut content = lines.join("\n");
    if text.ends_with('\n') {
        content.push('\n');
    }
    Ok(PlannedFile {
        rel: "Cargo.toml".into(),
        content,
        edits_existing: true,
    })
}

const GRADLE_TEST_SETTINGS_REL: &str = "gradle/test-settings.gradle.kts";

fn strip_kotlin_line_comment(line: &str) -> &str {
    let bytes = line.as_bytes();
    let mut in_str = false;
    let mut i = 0usize;
    while i < bytes.len() {
        if in_str {
            if bytes[i] == b'\\' && i + 1 < bytes.len() {
                i += 2;
                continue;
            }
            if bytes[i] == b'"' {
                in_str = false;
            }
            i += 1;
        } else if bytes[i] == b'"' {
            in_str = true;
            i += 1;
        } else if bytes[i] == b'/' && i + 1 < bytes.len() && bytes[i + 1] == b'/' {
            return &line[..i];
        } else {
            i += 1;
        }
    }
    line
}

fn find_word_bounded(haystack: &str, needle: &str) -> Option<usize> {
    let bytes = haystack.as_bytes();
    for (idx, _) in haystack.match_indices(needle) {
        let before_ok = idx == 0 || !is_ident_byte(bytes[idx - 1]);
        let end = idx + needle.len();
        let after_ok = end == bytes.len() || !is_ident_byte(bytes[end]);
        if before_ok && after_ok {
            return Some(idx);
        }
    }
    None
}

/// Finds the line range (exclusive) inside `val testProjects = linkedMapOf(...)` / `mapOf(...)`.
fn find_test_projects_line_range(lines: &[String]) -> Option<std::ops::Range<usize>> {
    let mut in_block_comment = false;
    let mut start_line: Option<usize> = None;
    let mut paren_depth: usize = 0;

    for (line_idx, raw_line) in lines.iter().enumerate() {
        let bytes = raw_line.as_bytes();
        let mut i = 0usize;
        let mut in_str = false;
        let mut code = String::with_capacity(raw_line.len());

        while i < bytes.len() {
            if in_block_comment {
                if bytes[i] == b'*' && i + 1 < bytes.len() && bytes[i + 1] == b'/' {
                    in_block_comment = false;
                    i += 2;
                } else {
                    i += 1;
                }
                continue;
            }
            if in_str {
                if bytes[i] == b'\\' && i + 1 < bytes.len() {
                    code.push(bytes[i] as char);
                    code.push(bytes[i + 1] as char);
                    i += 2;
                    continue;
                }
                if bytes[i] == b'"' {
                    in_str = false;
                }
                code.push(bytes[i] as char);
                i += 1;
                continue;
            }
            if bytes[i] == b'/' && i + 1 < bytes.len() && bytes[i + 1] == b'/' {
                break;
            }
            if bytes[i] == b'/' && i + 1 < bytes.len() && bytes[i + 1] == b'*' {
                in_block_comment = true;
                i += 2;
                continue;
            }
            if bytes[i] == b'"' {
                in_str = true;
            }
            if let Some(start) = start_line {
                if bytes[i] == b'(' {
                    paren_depth += 1;
                } else if bytes[i] == b')' {
                    paren_depth = paren_depth.saturating_sub(1);
                    if paren_depth == 0 {
                        return Some(start..line_idx + 1);
                    }
                }
            }
            code.push(bytes[i] as char);
            i += 1;
        }

        if start_line.is_none()
            && let Some(pos) = find_word_bounded(&code, "testProjects")
        {
            let after_name = code[pos + "testProjects".len()..].trim_start();
            if let Some(after_eq) = after_name.strip_prefix('=')
                && !after_eq.starts_with('=')
            {
                let rhs = after_eq.trim_start();
                let map_tail = rhs
                    .strip_prefix("linkedMapOf")
                    .or_else(|| rhs.strip_prefix("mapOf"))
                    .map(str::trim_start);
                if let Some(after_call) = map_tail
                    && let Some(rest_paren) = after_call.strip_prefix('(')
                {
                    let mut depth = 1usize;
                    let mut s_in = false;
                    let rb = rest_paren.as_bytes();
                    let mut j = 0usize;
                    while j < rb.len() {
                        if s_in {
                            if rb[j] == b'\\' && j + 1 < rb.len() {
                                j += 2;
                                continue;
                            }
                            if rb[j] == b'"' {
                                s_in = false;
                            }
                        } else if rb[j] == b'"' {
                            s_in = true;
                        } else if rb[j] == b'(' {
                            depth += 1;
                        } else if rb[j] == b')' {
                            depth -= 1;
                            if depth == 0 {
                                return Some(line_idx..line_idx + 1);
                            }
                        }
                        j += 1;
                    }
                    start_line = Some(line_idx);
                    paren_depth = depth;
                }
            }
        }
    }
    None
}

fn parse_gradle_test_settings_entry(line: &str) -> Option<(&str, &str)> {
    let code = strip_kotlin_line_comment(line).trim();
    let rest = code.strip_prefix('"')?;
    let (artifact, after_key) = rest.split_once('"')?;
    let after_to = after_key.trim_start().strip_prefix("to")?;
    if !after_to.starts_with(char::is_whitespace) {
        return None;
    }
    let rest_val = after_to.trim_start().strip_prefix('"')?;
    let (path, tail) = rest_val.split_once('"')?;
    if !matches!(tail.trim(), "" | ",") {
        return None;
    }
    Some((artifact, path))
}

fn gradle_test_settings_key(line: &str) -> Option<String> {
    let (_, path) = parse_gradle_test_settings_entry(line)?;
    path.starts_with(MODULES_PREFIX).then(|| path.to_string())
}

fn is_kotlin_comment_or_blank(line: &str) -> bool {
    let trimmed = line.trim();
    trimmed.is_empty()
        || trimmed.starts_with("//")
        || trimmed.starts_with("/*")
        || trimmed.starts_with('*')
        || trimmed.starts_with("*/")
}

/// Registers a scaffolded Android library leaf in `gradle/test-settings.gradle.kts` (`testProjects`)
/// in sorted order so `./scripts/test-android.sh` sweeps it automatically.
///
/// Idempotent when the exact `(artifact, path)` entry is already present; returns an error if the
/// `testProjects` map anchor is missing or a conflicting artifact key already maps to the same
/// path.
pub fn edit_gradle_test_settings(repo_root: &Path, name: &CapName) -> Result<PlannedFile, ScaffoldError> {
    let text = read(repo_root, GRADLE_TEST_SETTINGS_REL)?;
    let mut lines: Vec<String> = text.lines().map(str::to_string).collect();
    let Some(scope) = find_test_projects_line_range(&lines) else {
        return Err(ScaffoldError(format!(
            "{GRADLE_TEST_SETTINGS_REL} is missing `testProjects = linkedMapOf(...)` anchor"
        )));
    };
    let artifact = format!("nativeview-{}-android", name.kebab);
    let rel_path = format!("{MODULES_PREFIX}{}/android", name.kebab);
    insert_sorted_in(
        &mut lines,
        scope,
        format!("    \"{artifact}\" to \"{rel_path}\","),
        gradle_test_settings_key,
        is_kotlin_comment_or_blank,
        |existing, wanted| {
            parse_gradle_test_settings_entry(existing) == parse_gradle_test_settings_entry(wanted)
        },
        GRADLE_TEST_SETTINGS_REL,
        "testProjects entries",
    )?;
    let mut content = lines.join("\n");
    if text.ends_with('\n') {
        content.push('\n');
    }
    Ok(PlannedFile {
        rel: GRADLE_TEST_SETTINGS_REL.into(),
        content,
        edits_existing: true,
    })
}

const CLI_MANIFEST_REL: &str = "packages/tools/abi-codegen/Cargo.toml";
const CLI_MODULES_MARKER: &str = "# Capability modules (sorted; scanned by `build.rs` via `[package.metadata.nativeview]`)";
const CLI_MODULES_END_MARKER: &str = "# end capability modules";

/// Adds a table-declaring module root crate to `packages/tools/abi-codegen/Cargo.toml` in sorted order so
/// `packages/tools/abi-codegen/build.rs` auto-registers its `[package.metadata.nativeview].tables`.
pub fn edit_cli_manifest(repo_root: &Path, name: &CapName) -> Result<PlannedFile, ScaffoldError> {
    let text = read(repo_root, CLI_MANIFEST_REL)?;
    let mut lines: Vec<String> = text.lines().map(str::to_string).collect();
    let Some(start) = lines.iter().position(|l| l.trim() == CLI_MODULES_MARKER) else {
        return Err(ScaffoldError(format!(
            "{CLI_MANIFEST_REL} is missing capability-module anchor `{CLI_MODULES_MARKER}`"
        )));
    };
    let Some(rel_end) = lines[start + 1..].iter().position(|l| l.trim() == CLI_MODULES_END_MARKER) else {
        return Err(ScaffoldError(format!(
            "{CLI_MANIFEST_REL} is missing capability-module end anchor `{CLI_MODULES_END_MARKER}`"
        )));
    };
    let end = start + 1 + rel_end;
    let pkg = format!("nativeview-{}", name.kebab);
    let new_line = format!("{pkg} = {{ workspace = true }}");
    let slice = &lines[start + 1..end];
    fn pkg_key(line: &str) -> Option<&str> {
        let (k, rest) = line.split_once('=')?;
        let k = k.trim();
        let rest = rest.trim();
        if k.starts_with("nativeview-") && rest.starts_with('{') && rest.ends_with('}') {
            Some(k)
        } else {
            None
        }
    }
    if slice.iter().any(|l| pkg_key(l).is_none()) {
        return Err(ScaffoldError(format!(
            "{CLI_MANIFEST_REL} capability-module block must only contain `nativeview-* = {{ ... }}` entries"
        )));
    }
    if slice.windows(2).any(|w| pkg_key(&w[0]) >= pkg_key(&w[1])) {
        return Err(ScaffoldError(format!(
            "{CLI_MANIFEST_REL} capability-module block must stay sorted"
        )));
    }
    if !slice.iter().any(|l| pkg_key(l) == Some(pkg.as_str())) {
        let offset = slice
            .iter()
            .position(|l| pkg_key(l).is_some_and(|k| k > pkg.as_str()))
            .unwrap_or(slice.len());
        lines.insert(start + 1 + offset, new_line);
    }
    let mut content = lines.join("\n");
    if text.ends_with('\n') {
        content.push('\n');
    }
    Ok(PlannedFile {
        rel: CLI_MANIFEST_REL.into(),
        content,
        edits_existing: true,
    })
}

/// Expands requested scaffold leaves into the exact tracked leaf subdirectories emitted by
/// `templates.rs` (`Leaf::Apple` emits `apple/` + `cxx/` via `Part::OsNative`, `Leaf::Cxx` emits
/// `cxx/`, `linux/`, and `windows/`).
fn expanded_leaf_dirs(leaves: &[Leaf]) -> BTreeMap<String, LeafStatus> {
    let mut map = BTreeMap::new();
    for &leaf in leaves {
        let dirs: &[&str] = match leaf {
            Leaf::Web => &["web"],
            Leaf::Skia => &["skia"],
            Leaf::Tui => &["tui"],
            Leaf::Apple => &["apple", "cxx"],
            Leaf::Android => &["android"],
            Leaf::Cxx => &["cxx", "linux", "windows"],
            Leaf::Dart => &["dart"],
        };
        for &dir in dirs {
            map.insert(dir.to_owned(), LeafStatus::Stub);
        }
    }
    map
}

/// Inserts a sorted L0 module entry into `docs/progress.json` via `nativeview-progress-schema`,
/// returning both the planned file edit and the updated [`ProgressDoc`].
pub fn edit_progress_json(
    repo_root: &Path,
    name: &CapName,
    req: &ModuleRequest,
) -> Result<(PlannedFile, ProgressDoc), ScaffoldError> {
    let text = read(repo_root, PROGRESS_JSON_PATH)?;
    let mut doc = parse_progress_json(&text).map_err(|e| ScaffoldError(e.0))?;
    if doc.areas.modules.iter().any(|m| m.id == name.kebab) {
        return Err(ScaffoldError(format!(
            "{PROGRESS_JSON_PATH} already contains module `{}`",
            name.kebab
        )));
    }
    doc.deferred_modules.retain(|d| d.id != name.kebab);
    let spec_note = if req.direct_spec {
        " and a Direct-FFI `src/spec.rs` host interface"
    } else {
        ""
    };
    doc.areas.modules.push(ModuleEntry {
        id: name.kebab.clone(),
        category: if req.direct_spec {
            ModuleCategory::OsService
        } else {
            ModuleCategory::UiPrimitive
        },
        level: Level::L0,
        direct_spec: req.direct_spec,
        leaves: expanded_leaf_dirs(&req.leaves),
        example_platforms: Vec::new(),
        disposition: ProgressDisposition::Implement,
        summary: format!(
            "{}. Scaffolded by `nv new module`: leaf registration stubs{spec_note}, no capability logic yet.",
            req.summary.trim_end_matches('.')
        ),
        gaps: vec![
            "Scaffolded L0 stub; implement capability logic and real-target verification.".into(),
        ],
    });
    doc.canonicalize();
    let content = doc
        .to_canonical_json_pretty()
        .map_err(|e| ScaffoldError(e.0))?;
    Ok((
        PlannedFile {
            rel: PROGRESS_JSON_PATH.into(),
            content,
            edits_existing: true,
        },
        doc,
    ))
}

/// Keeps a same-day latest row in `docs/progress-history.jsonl` aligned with the scaffolded
/// [`ProgressDoc`] deterministic rollup counts so `[INV:progress-ssot-synced]` stays green out of
/// the box.
pub fn edit_progress_history_jsonl(
    repo_root: &Path,
    doc: &ProgressDoc,
) -> Result<Option<PlannedFile>, ScaffoldError> {
    let history_path = repo_root.join(PROGRESS_HISTORY_PATH);
    if !history_path.is_file() {
        return Ok(None);
    }
    let raw = read(repo_root, PROGRESS_HISTORY_PATH)?;
    let mut entries = parse_history_jsonl(&raw).map_err(|e| ScaffoldError(e.0))?;
    let Some(latest) = entries.last_mut() else {
        return Ok(None);
    };
    if latest.date != doc.updated {
        return Ok(None);
    }
    let rollup = doc.rollup();
    let t1 = rollup.ui_tier(1);
    let t2 = rollup.ui_tier(2);
    latest.tracked_dirs = rollup.total.total();
    latest.modules = doc.areas.modules.len();
    latest.hosts = doc.areas.hosts.len();
    latest.audited_total = rollup.total.total();
    latest.l0 = rollup.total.l0;
    latest.l1 = rollup.total.l1;
    latest.l2 = rollup.total.l2;
    latest.l3 = rollup.total.l3;
    latest.l4 = rollup.total.l4;
    latest.ui_t1_done = t1.map_or(0, |t| t.done);
    latest.ui_t1_total = t1.map_or(0, |t| t.total);
    latest.ui_t2_done = t2.map_or(0, |t| t.done);
    latest.ui_t2_total = t2.map_or(0, |t| t.total);
    let content = format_history_jsonl(&entries).map_err(|e| ScaffoldError(e.0))?;
    Ok(Some(PlannedFile {
        rel: PROGRESS_HISTORY_PATH.into(),
        content,
        edits_existing: true,
    }))
}

const MODULES_DOCS_META_REL: &str = "docs/content/modules/_meta.toml";

fn parse_meta_toml_key(line: &str) -> Option<&str> {
    let trimmed = line.trim();
    if trimmed.is_empty() || trimmed.starts_with('#') || trimmed.starts_with('[') {
        return None;
    }
    let (raw_key, _) = trimmed.split_once('=')?;
    let key = raw_key.trim();
    let unquoted = key
        .strip_prefix('"')
        .and_then(|s| s.strip_suffix('"'))
        .or_else(|| key.strip_prefix('\'').and_then(|s| s.strip_suffix('\'')))
        .unwrap_or(key);
    (!unquoted.is_empty()).then_some(unquoted)
}

fn title_case_kebab(kebab: &str) -> String {
    kebab
        .split('-')
        .filter(|seg| !seg.is_empty())
        .map(|seg| {
            let mut chars = seg.chars();
            match chars.next() {
                Some(first) => format!("{}{}", first.to_ascii_uppercase(), chars.as_str()),
                None => String::new(),
            }
        })
        .collect::<Vec<_>>()
        .join(" ")
}

/// Registers a scaffolded module in `docs/content/modules/_meta.toml` so it appears in the
/// sidebar and satisfies `[INV:ui-showcase-and-docs-parity]` out of the box.
pub fn edit_modules_docs_meta(
    repo_root: &Path,
    name: &CapName,
    req: &ModuleRequest,
) -> Result<PlannedFile, ScaffoldError> {
    let text = read(repo_root, MODULES_DOCS_META_REL)?;
    let mut lines: Vec<String> = text.lines().map(str::to_string).collect();
    if !lines.iter().any(|l| parse_meta_toml_key(l) == Some(name.kebab.as_str())) {
        let title = title_case_kebab(&name.kebab);
        let entry = format!("{} = {{ title = \"{title}\" }}", name.kebab);
        let next_sep = if req.direct_spec { "sep_data" } else { "sep_media" };
        let Some(sep_idx) = lines.iter().position(|l| parse_meta_toml_key(l) == Some(next_sep)) else {
            return Err(ScaffoldError(format!(
                "{MODULES_DOCS_META_REL} is missing `{next_sep}` separator anchor"
            )));
        };
        let insert_at = if sep_idx > 0 && lines[sep_idx - 1].trim().is_empty() {
            sep_idx - 1
        } else {
            sep_idx
        };
        lines.insert(insert_at, entry);
    }
    let mut content = lines.join("\n");
    if text.ends_with('\n') {
        content.push('\n');
    }
    Ok(PlannedFile {
        rel: MODULES_DOCS_META_REL.into(),
        content,
        edits_existing: true,
    })
}
