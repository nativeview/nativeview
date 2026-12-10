//! Human-readable report and Makefile depfile formatting for `nv shader`.

use std::fmt::Write as _;
use std::path::{Path, PathBuf};

use super::{ShaderCheckReport, ShaderCompileReport};

/// Formats a Makefile-style dependency file listing all emitted output targets and resolved WESL
/// source dependencies.
pub fn format_depfile(targets: &[PathBuf], dependencies: &[PathBuf]) -> Result<String, String> {
    let lhs = targets
        .iter()
        .map(|p| escape_depfile_path(p))
        .collect::<Result<Vec<_>, _>>()?
        .join(" ");
    let rhs = dependencies
        .iter()
        .map(|p| escape_depfile_path(p))
        .collect::<Result<Vec<_>, _>>()?
        .join(" ");
    Ok(format!("{lhs}: {rhs}\n"))
}

/// Formats a human-readable summary of [`ShaderCheckReport`].
pub fn format_check_report(report: &ShaderCheckReport) -> String {
    let mut out = String::new();
    let _ = writeln!(out, "entry:        {}", report.entry);
    let _ = writeln!(out, "entry_point:  {}", report.entry_point);
    let _ = writeln!(out, "dependencies: {}", report.dependencies_count);
    let _ = writeln!(out, "std140_size:  {} bytes", report.std140_size_bytes);
    let _ = writeln!(
        out,
        "content_hash: {} ({} bundle bytes)",
        report.content_hash, report.bundle_bytes
    );

    out.push_str("\nuniforms:\n");
    if report.uniforms.is_empty() {
        out.push_str("  (none)\n");
    } else {
        let name_w = report
            .uniforms
            .iter()
            .map(|u| u.name.len())
            .max()
            .unwrap_or(4)
            .max(4);
        let kind_w = report
            .uniforms
            .iter()
            .map(|u| u.kind.len())
            .max()
            .unwrap_or(4)
            .max(4);
        let _ = writeln!(
            out,
            "  {:<name_w$}  {:<kind_w$}  {:>6}  {:>4}  builtin",
            "name", "kind", "offset", "size"
        );
        for u in &report.uniforms {
            let _ = writeln!(
                out,
                "  {:<name_w$}  {:<kind_w$}  {:>6}  {:>4}  {}",
                u.name,
                u.kind,
                u.offset,
                u.size,
                if u.builtin { "yes" } else { "no" }
            );
        }
    }

    out.push_str("\ntargets:\n");
    for t in &report.targets {
        if let Some(words) = t.words {
            let _ = writeln!(
                out,
                "  {:<10}  {:>6} bytes ({} words)",
                t.language, t.bytes, words
            );
        } else {
            let _ = writeln!(out, "  {:<10}  {:>6} bytes", t.language, t.bytes);
        }
    }
    out
}

pub(super) fn format_compile_report(report: &ShaderCompileReport) -> String {
    let mut out = String::new();
    let _ = writeln!(
        out,
        "compiled {} (entry_point: {}, deps: {}, hash: {})",
        report.check.entry,
        report.check.entry_point,
        report.check.dependencies_count,
        report.check.content_hash
    );
    for path in &report.emitted_files {
        let _ = writeln!(out, "  wrote {}", path.display());
    }
    if let Some(ref bundle) = report.bundle_path {
        let _ = writeln!(
            out,
            "  wrote {} ({} bytes)",
            bundle.display(),
            report.check.bundle_bytes
        );
    }
    if let Some(ref depfile) = report.depfile_path {
        let _ = writeln!(
            out,
            "  wrote {} ({} dep(s))",
            depfile.display(),
            report.check.dependencies_count
        );
    }
    out
}

fn strip_windows_verbatim_drive_prefix(raw: &str) -> &str {
    if let Some(rest) = raw.strip_prefix(r"\\?\") {
        let bytes = rest.as_bytes();
        if bytes.len() >= 3
            && bytes[0].is_ascii_alphabetic()
            && bytes[1] == b':'
            && (bytes[2] == b'\\' || bytes[2] == b'/')
        {
            return rest;
        }
    }
    raw
}

fn escape_depfile_path(path: &Path) -> Result<String, String> {
    let raw = path.to_string_lossy();
    let stripped = strip_windows_verbatim_drive_prefix(&raw);
    let mut out = String::with_capacity(stripped.len());
    let mut pending_backslashes: usize = 0;

    for (idx, ch) in stripped.chars().enumerate() {
        match ch {
            '\\' => {
                pending_backslashes += 1;
                out.push('\\');
            }
            ' ' | '\t' | '#' => {
                for _ in 0..pending_backslashes {
                    out.push('\\');
                }
                pending_backslashes = 0;
                out.push('\\');
                out.push(ch);
            }
            ':' if !(idx == 1 && stripped.as_bytes()[0].is_ascii_alphabetic()) => {
                for _ in 0..pending_backslashes {
                    out.push('\\');
                }
                pending_backslashes = 0;
                out.push_str("\\:");
            }
            '$' => {
                pending_backslashes = 0;
                out.push_str("$$");
            }
            '\n' | '\r' | '\0' => {
                return Err(format!(
                    "depfile path `{}` contains unsupported control character",
                    path.display()
                ));
            }
            _ => {
                pending_backslashes = 0;
                out.push(ch);
            }
        }
    }
    for _ in 0..pending_backslashes {
        out.push('\\');
    }
    Ok(out)
}
