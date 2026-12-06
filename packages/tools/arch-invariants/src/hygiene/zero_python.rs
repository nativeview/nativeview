//! [INV:zero-python]: repository tooling is Rust (`nv-repo`, `cargo xtask`) and shell. No tracked
//! Python source and no Python interpreter invocation in any tracked text (scripts, CI workflows,
//! heredocs, docs telling a reader to run one). Prose naming the language is fine.

use std::sync::LazyLock;

use regex::Regex;

use crate::{is_binary_ext, is_self_invariant_file, RepoIndex, Violation, DOC_EXCLUDES};

const PYTHON_EXTS: &[&str] = &[".py", ".pyw", ".pyi", ".ipynb"];

/// An interpreter invocation: `python3` (any use), `env python`, or `python` followed by a flag,
/// a `.py` script, a heredoc or a quoted / expanded argument.
static INVOCATION: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r#"\bpython3(\.\d+)?\b|\benv\s+python\b|\bpython(\s+-\w|\s+\S+\.py\b|\s*<<|\s+["'$])"#)
        .expect("python invocation regex")
});

pub fn line_invokes_python(line: &str) -> bool {
    INVOCATION.is_match(line)
}

pub fn check_zero_python(idx: &RepoIndex) -> Vec<Violation> {
    let mut violations = Vec::new();
    for rel in &idx.tracked {
        if PYTHON_EXTS.iter().any(|ext| rel.ends_with(ext)) {
            violations.push(Violation::new(rel, 1, rel, "Python source: port it to `nv-repo` (packages/tools/repo-tools) or shell"));
            continue;
        }
        if is_binary_ext(rel) || rel == "Cargo.lock" || DOC_EXCLUDES.contains(&rel.as_str()) || is_self_invariant_file(rel) {
            continue;
        }
        let Some(content) = idx.read_text(rel) else { continue };
        for (i, line) in content.lines().enumerate() {
            if line_invokes_python(line) {
                violations.push(Violation::new(rel, i + 1, line, "Python invocation: use `nv-repo` / `cargo xtask` / shell tools"));
            }
        }
    }
    violations
}

#[cfg(test)]
mod tests {
    use super::line_invokes_python as hit;

    #[test]
    fn flags_interpreter_invocations_only() {
        for line in [
            "python3 -c 'import json'",
            "if command -v python3 >/dev/null; then",
            "#!/usr/bin/env python",
            "python scripts/x.py --check",
            "python -m unittest",
            "python3.12 tool.py",
            "python <<'EOF'",
            "run: python \"$SCRIPT\"",
        ] {
            assert!(hit(line), "{line}");
        }
        for line in [
            "removed with the repository's Python tooling",
            "ComboboxOption::new(\"py\", \"Python\")",
            "let cy = f.py + b.y;",
            "pythonic naming",
            "the python crate",
        ] {
            assert!(!hit(line), "{line}");
        }
    }
}
