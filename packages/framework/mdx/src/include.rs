//! Build-time fenced code block include expansion (`file=<rel_path>` + optional `region=<name>`).
//!
//! Lets `<LangTabs>` children and standalone fenced code blocks pull verified snippets directly
//! from compiled example files instead of duplicating code inline:
//!
//! ````markdown
//! ```swift file=../examples/swift/Sources/Main.swift region=copy
//! ```
//! ````
//!
//! Paths resolve relative to the page's directory on disk and are confined to `root` (the
//! repository root). Missing files, path escapes, non-empty inline fence bodies, missing regions,
//! and unclosed regions produce actionable [`DocsDiagnostic`] errors.

use std::collections::BTreeSet;
use std::fs;
use std::path::{Component, Path, PathBuf};

use crate::parser::{dedent_common_indent, parse_code_fence_open, strip_quotes, tokenize_meta};
use crate::validate::DocsDiagnostic;

/// Result of expanding `file=` fenced code block includes in one Markdown/MDX document.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExpandedIncludes {
    /// Document source with every valid `file=` fenced block replaced by its included snippet.
    pub markdown: String,
    /// Canonical disk paths of every file successfully included (deduplicated, sorted).
    pub included_files: Vec<PathBuf>,
    /// Validation errors for missing files, path escapes, bad regions, or non-empty bodies.
    pub diagnostics: Vec<DocsDiagnostic>,
}

/// Expands every fenced code block bearing a `file=<path>` attribute (with optional
/// `region=<name>`) inside `source`.
///
/// Relative paths are resolved from `page_disk_path.parent()` and rejected if they escape `root`.
/// `page_virtual_path` is used as the `file` field on emitted [`DocsDiagnostic`]s.
#[must_use]
pub fn expand_code_includes(
    source: &str,
    page_virtual_path: &str,
    page_disk_path: &Path,
    root: &Path,
) -> ExpandedIncludes {
    let lines: Vec<&str> = source.lines().collect();
    let had_trailing_newline = source.ends_with('\n');
    let mut out_lines: Vec<String> = Vec::with_capacity(lines.len());
    let mut included_set: BTreeSet<PathBuf> = BTreeSet::new();
    let mut diagnostics: Vec<DocsDiagnostic> = Vec::new();

    let canonical_root = fs::canonicalize(root).unwrap_or_else(|_| normalize_path(root));
    let raw_page_dir = page_disk_path.parent().unwrap_or(root);
    let page_dir = fs::canonicalize(raw_page_dir).unwrap_or_else(|_| normalize_path(raw_page_dir));

    let mut i = 0usize;
    while i < lines.len() {
        let line = lines[i];
        let Some((indent_cols, fence_byte, fence_len, info)) = parse_code_fence_open(line) else {
            out_lines.push(line.to_owned());
            i += 1;
            continue;
        };

        let open_line_num = i + 1;
        let close_idx = find_closing_fence(&lines, i + 1, fence_byte, fence_len);
        let body_end = close_idx.unwrap_or(lines.len());

        let Some(spec) = parse_include_spec(info) else {
            // Regular fenced block: copy verbatim so nested fence-like lines are never inspected.
            for &raw in &lines[i..=close_idx.unwrap_or(lines.len() - 1)] {
                out_lines.push(raw.to_owned());
            }
            i = close_idx.map_or(lines.len(), |idx| idx + 1);
            continue;
        };

        let body_lines = &lines[i + 1..body_end];
        let has_inline_body = body_lines.iter().any(|l| !l.trim().is_empty());
        if has_inline_body {
            diagnostics.push(DocsDiagnostic {
                file: page_virtual_path.to_owned(),
                line: open_line_num,
                column: 1,
                message: format!(
                    "fenced code block with `file={}` must have an empty body (remove inline code so the included file is the single source of truth)",
                    spec.file
                ),
            });
        }

        let resolved = resolve_include_path(&page_dir, &spec.file, &canonical_root);
        let extracted = match resolved {
            Err(msg) => {
                diagnostics.push(DocsDiagnostic {
                    file: page_virtual_path.to_owned(),
                    line: open_line_num,
                    column: 1,
                    message: msg,
                });
                None
            }
            Ok(disk_path) => match fs::read_to_string(&disk_path) {
                Err(err) => {
                    diagnostics.push(DocsDiagnostic {
                        file: page_virtual_path.to_owned(),
                        line: open_line_num,
                        column: 1,
                        message: format!(
                            "failed to read included file `{}` (resolved to `{}`): {err}",
                            spec.file,
                            disk_path.display()
                        ),
                    });
                    None
                }
                Ok(content) => {
                    included_set.insert(disk_path);
                    match &spec.region {
                        Some(region_name) => match extract_region(&content, region_name) {
                            Ok(snippet) => Some(snippet),
                            Err(msg) => {
                                diagnostics.push(DocsDiagnostic {
                                    file: page_virtual_path.to_owned(),
                                    line: open_line_num,
                                    column: 1,
                                    message: format!("in included file `{}`: {msg}", spec.file),
                                });
                                None
                            }
                        },
                        None => Some(trim_snippet_lines(content.lines().collect())),
                    }
                }
            },
        };

        let indent_prefix: String = line.chars().take_while(|c| *c == ' ' || *c == '\t').collect();
        let snippet_lines = extracted.unwrap_or_default();
        let safe_fence_len = required_fence_len(fence_byte, fence_len, &snippet_lines);
        let fence_str: String = std::iter::repeat_n(fence_byte as char, safe_fence_len).collect();

        let cleaned_info = spec.remaining_info.trim();
        let header = if cleaned_info.is_empty() {
            format!("{indent_prefix}{fence_str}")
        } else {
            format!("{indent_prefix}{fence_str}{cleaned_info}")
        };
        out_lines.push(header);
        for sline in snippet_lines {
            if sline.is_empty() {
                out_lines.push(String::new());
            } else {
                out_lines.push(format!("{indent_prefix}{sline}"));
            }
        }
        out_lines.push(format!("{indent_prefix}{fence_str}"));

        // Suppress unused-variable warning when indent_cols is only needed for CommonMark open.
        let _ = indent_cols;
        i = close_idx.map_or(lines.len(), |idx| idx + 1);
    }

    let mut markdown = out_lines.join("\n");
    if had_trailing_newline && !markdown.is_empty() {
        markdown.push('\n');
    }

    ExpandedIncludes {
        markdown,
        included_files: included_set.into_iter().collect(),
        diagnostics,
    }
}

struct IncludeSpec {
    file: String,
    region: Option<String>,
    remaining_info: String,
}

/// Returns `true` when fenced code block `info` declares a `file=<path>` include attribute.
pub(crate) fn has_file_include(info: &str) -> bool {
    parse_include_spec(info).is_some()
}

fn parse_include_spec(info: &str) -> Option<IncludeSpec> {
    let tokens = tokenize_meta(info.trim());
    let mut file: Option<String> = None;
    let mut region: Option<String> = None;
    let mut remaining: Vec<String> = Vec::with_capacity(tokens.len());

    for tok in tokens {
        if let Some((k, v)) = tok.split_once('=') {
            match k.trim() {
                "file" => {
                    let val = strip_quotes(v);
                    if !val.is_empty() {
                        file = Some(val);
                        continue;
                    }
                }
                "region" => {
                    let val = strip_quotes(v);
                    if !val.is_empty() {
                        region = Some(val);
                        continue;
                    }
                }
                _ => {}
            }
        }
        remaining.push(tok);
    }

    let file = file?;
    Some(IncludeSpec {
        file,
        region,
        remaining_info: remaining.join(" "),
    })
}

fn find_closing_fence(
    lines: &[&str],
    start: usize,
    fence_byte: u8,
    min_len: usize,
) -> Option<usize> {
    for (offset, &line) in lines[start..].iter().enumerate() {
        let trimmed = line.trim_start_matches([' ', '\t']);
        let lead_cols = line.len() - trimmed.len();
        if lead_cols >= 4 {
            continue;
        }
        let run = trimmed.bytes().take_while(|&b| b == fence_byte).count();
        if run >= min_len && trimmed[run..].trim().is_empty() {
            return Some(start + offset);
        }
    }
    None
}

fn required_fence_len(fence_byte: u8, current_len: usize, snippet: &[String]) -> usize {
    let mut max_run = current_len;
    for line in snippet {
        let trimmed = line.trim_start_matches([' ', '\t']);
        let run = trimmed.bytes().take_while(|&b| b == fence_byte).count();
        if run >= max_run {
            max_run = run + 1;
        }
    }
    max_run
}

fn resolve_include_path(
    page_dir: &Path,
    raw_rel: &str,
    canonical_root: &Path,
) -> Result<PathBuf, String> {
    let rel = Path::new(raw_rel);
    if rel.is_absolute() {
        return Err(format!(
            "included file `{raw_rel}` must be a relative path from the page directory"
        ));
    }
    let candidate = normalize_path(&page_dir.join(rel));
    let resolved = match fs::canonicalize(&candidate) {
        Ok(canon) => canon,
        Err(_) => {
            if !candidate.starts_with(canonical_root) {
                return Err(format!(
                    "included file `{raw_rel}` escapes repository root `{}`",
                    canonical_root.display()
                ));
            }
            return Err(format!(
                "included file `{raw_rel}` does not exist (resolved to `{}`)",
                candidate.display()
            ));
        }
    };
    if !resolved.starts_with(canonical_root) {
        return Err(format!(
            "included file `{raw_rel}` escapes repository root `{}`",
            canonical_root.display()
        ));
    }
    if !resolved.is_file() {
        return Err(format!(
            "included path `{raw_rel}` is not a regular file (resolved to `{}`)",
            resolved.display()
        ));
    }
    Ok(resolved)
}

fn normalize_path(path: &Path) -> PathBuf {
    let mut out = PathBuf::new();
    for comp in path.components() {
        match comp {
            Component::CurDir => {}
            Component::ParentDir => {
                if !out.pop() {
                    out.push(comp);
                }
            }
            other => out.push(other),
        }
    }
    out
}

enum RegionMarker<'a> {
    Start(&'a str),
    End(Option<&'a str>),
}

/// Parses a single line for `#region <name>` / `#endregion [name]` or `region:<name>` / `endregion`
/// markers in `//`, `#`, `/* ... */`, or `<!-- ... -->` comments.
fn parse_region_marker(line: &str) -> Option<RegionMarker<'_>> {
    let t = line.trim();
    let body = if let Some(rest) = t.strip_prefix("//") {
        rest.trim()
    } else if let Some(rest) = t.strip_prefix('#') {
        // Avoid treating Rust attributes `#[...]` or C preprocessor `#include` as region markers.
        let r = rest.trim_start();
        if r.starts_with('#') || r.starts_with("region") || r.starts_with("endregion") {
            r.trim()
        } else {
            return None;
        }
    } else if let Some(rest) = t.strip_prefix("/*").and_then(|s| s.strip_suffix("*/")) {
        rest.trim()
    } else if let Some(rest) = t.strip_prefix("<!--").and_then(|s| s.strip_suffix("-->")) {
        rest.trim()
    } else {
        return None;
    };

    if let Some(rest) = body
        .strip_prefix("#region")
        .or_else(|| body.strip_prefix("region:"))
    {
        let name = rest.trim();
        if !name.is_empty() {
            return Some(RegionMarker::Start(name));
        }
    }
    if let Some(rest) = body
        .strip_prefix("#endregion")
        .or_else(|| body.strip_prefix("endregion"))
    {
        let rest = rest.trim().strip_prefix(':').unwrap_or(rest.trim()).trim();
        return Some(RegionMarker::End((!rest.is_empty()).then_some(rest)));
    }
    None
}

fn extract_region(content: &str, target: &str) -> Result<Vec<String>, String> {
    let mut available: BTreeSet<String> = BTreeSet::new();
    let mut stack: Vec<String> = Vec::new();
    let mut captured: Vec<&str> = Vec::new();
    let mut capturing = false;
    let mut found = false;

    for line in content.lines() {
        if let Some(marker) = parse_region_marker(line) {
            match marker {
                RegionMarker::Start(name) => {
                    available.insert(name.to_owned());
                    if name == target {
                        if found {
                            return Err(format!("duplicate region `{target}`"));
                        }
                        if capturing {
                            return Err(format!("nested duplicate region `{target}`"));
                        }
                        capturing = true;
                        found = true;
                    }
                    stack.push(name.to_owned());
                }
                RegionMarker::End(opt_name) => {
                    let closed = match opt_name {
                        Some(explicit) => {
                            if let Some(pos) = stack.iter().rposition(|n| n == explicit) {
                                Some(stack.remove(pos))
                            } else {
                                Some(explicit.to_owned())
                            }
                        }
                        None => stack.pop(),
                    };
                    if capturing && closed.as_deref() == Some(target) {
                        capturing = false;
                    }
                }
            }
            continue;
        }
        if capturing {
            captured.push(line);
        }
    }

    if capturing {
        return Err(format!("unclosed region `{target}` (missing `#endregion`)"));
    }
    if !found {
        let avail_msg = if available.is_empty() {
            "file defines no regions".to_owned()
        } else {
            format!(
                "available regions: {}",
                available.into_iter().collect::<Vec<_>>().join(", ")
            )
        };
        return Err(format!("region `{target}` not found ({avail_msg})"));
    }

    Ok(trim_snippet_lines(captured))
}

fn trim_snippet_lines(mut lines: Vec<&str>) -> Vec<String> {
    while lines.first().is_some_and(|l| l.trim().is_empty()) {
        lines.remove(0);
    }
    while lines.last().is_some_and(|l| l.trim().is_empty()) {
        lines.pop();
    }
    dedent_common_indent(&lines)
        .into_iter()
        .map(|cow| cow.into_owned())
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::compile_document;

    fn temp_workspace(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "nv-mdx-include-{name}-{}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).expect("create temp dir");
        dir
    }

    #[test]
    fn expands_whole_file_and_region_inside_lang_tabs() {
        let root = temp_workspace("valid");
        let docs_dir = root.join("packages/modules/clipboard/docs");
        let swift_dir = root.join("packages/modules/clipboard/examples/swift/Sources");
        fs::create_dir_all(&docs_dir).unwrap();
        fs::create_dir_all(&swift_dir).unwrap();

        let swift_file = swift_dir.join("Main.swift");
        fs::write(
            &swift_file,
            "import Foundation\n\nfunc demo() {\n    // #region copy\n    let client = ClipboardClient()\n    client.writeText(\"hello\")\n    // #endregion copy\n}\n",
        )
        .unwrap();

        let page_path = docs_dir.join("getting-started.mdx");
        let mdx = "<LangTabs>\n\n```swift file=../examples/swift/Sources/Main.swift region=copy title=\"Main.swift\"\n```\n\n</LangTabs>\n";
        let res = expand_code_includes(mdx, "modules/clipboard/getting-started.mdx", &page_path, &root);

        assert!(res.diagnostics.is_empty(), "unexpected diagnostics: {:?}", res.diagnostics);
        assert_eq!(res.included_files.len(), 1);
        assert!(res.markdown.contains("let client = ClipboardClient()"));
        assert!(!res.markdown.contains("#region"));
        assert!(!res.markdown.contains("file="));
        assert!(!res.markdown.contains("region="));

        let compiled = compile_document("/modules/clipboard/getting-started", "modules/clipboard/getting-started.mdx", &res.markdown);
        let crate::Block::Component(comp) = &compiled.blocks[0] else {
            panic!("expected LangTabs component");
        };
        assert_eq!(comp.name, "LangTabs");
        let crate::Block::CodeBlock(cb) = &comp.children[0] else {
            panic!("expected CodeBlock child");
        };
        assert_eq!(cb.lang.as_deref(), Some("swift"));
        assert_eq!(cb.title.as_deref(), Some("Main.swift"));
        assert_eq!(cb.code, "let client = ClipboardClient()\nclient.writeText(\"hello\")");

        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn reports_missing_file_missing_region_unclosed_region_escape_and_non_empty_body() {
        let root = temp_workspace("errors");
        let docs_dir = root.join("docs/content");
        fs::create_dir_all(&docs_dir).unwrap();
        let ex = root.join("docs/sample.kt");
        fs::write(
            &ex,
            "// #region present\nval ok = 1\n// #endregion\n// #region unclosed\nval oops = 2\n",
        )
        .unwrap();

        let page = docs_dir.join("page.mdx");
        let mdx = "\
```swift file=../missing.swift
```

```kotlin file=../sample.kt region=nope
```

```kotlin file=../sample.kt region=unclosed
```

```kotlin file=../../../../etc/passwd
```

```kotlin file=../sample.kt region=present
inline drift
```
";
        let res = expand_code_includes(mdx, "page.mdx", &page, &root);
        assert_eq!(res.diagnostics.len(), 5, "diagnostics: {:?}", res.diagnostics);
        assert!(res.diagnostics[0].message.contains("does not exist"));
        assert!(res.diagnostics[1].message.contains("region `nope` not found") && res.diagnostics[1].message.contains("present"));
        assert!(res.diagnostics[2].message.contains("unclosed region `unclosed`"));
        assert!(res.diagnostics[3].message.contains("escapes repository root"));
        assert!(res.diagnostics[4].message.contains("must have an empty body"));

        let _ = fs::remove_dir_all(&root);
    }
}
