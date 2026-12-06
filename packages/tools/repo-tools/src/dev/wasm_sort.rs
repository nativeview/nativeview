//! `wasm sort-funcs IN OUT`: sort a wasm module's defined functions by body size (one
//! `wasm-tools print` / `parse` round trip).
//!
//! Placing similar-sized (and therefore often similar-shaped) functions next to each other is
//! worth ~1 KB brotli / ~22 KB gzip on the web-shell bundle (docs/research/wasm-size/toolchain.md).
//! Moving `(func ...)` blocks is semantics-preserving only because the printed text references
//! functions symbolically (`$name`): the input keeps its `name` section and `--name-unnamed`
//! synthesizes names for the functions it lacks. A function still printed without a name is
//! rejected. Run wasm-opt afterwards to strip the names; its passes must not reorder functions.

use std::io::Write;
use std::path::Path;
use std::process::{Command, Stdio};
use std::sync::LazyLock;

use regex::Regex;

use crate::util::{fail, io, Res};

static NAMED: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r#"^  \(func \$(?:"(?:[^"\\]|\\.)*"|\S+) "#).expect("named func regex"));
static QUOTED: LazyLock<Regex> = LazyLock::new(|| Regex::new(r#""(?:[^"\\]|\\.)*""#).expect("quoted regex"));

/// The printed module with its top-level `(func …)` blocks ordered by line count (stable: equal
/// sizes keep link order), and the number of functions.
pub fn sort_wat(wat: &str) -> Res<(String, usize)> {
    let lines: Vec<&str> = wat.split('\n').collect();
    let (mut pre, mut funcs, mut post): (Vec<&str>, Vec<&[&str]>, Vec<&str>) = (Vec::new(), Vec::new(), Vec::new());
    let mut i = 0;
    while i < lines.len() {
        let line = lines[i];
        if !line.starts_with("  (func ") {
            if funcs.is_empty() { pre.push(line) } else { post.push(line) }
            i += 1;
            continue;
        }
        if !NAMED.is_match(line) {
            return fail(format!("wasm-sort-funcs: unnamed function, cannot reorder safely: {}", line.chars().take(80).collect::<String>()));
        }
        let unquoted = QUOTED.replace_all(line, "\"\"");
        let mut j = i;
        // A multi-line block ends at its `  )` line, else it is a `(func … )` one-liner.
        if unquoted.matches('(').count() != unquoted.matches(')').count() {
            while j < lines.len() && lines[j] != "  )" {
                j += 1;
            }
            if j == lines.len() {
                return fail(format!("wasm-sort-funcs: unterminated function at line {}", i + 1));
            }
        }
        funcs.push(&lines[i..=j]);
        i = j + 1;
    }
    funcs.sort_by_key(|f| f.len());
    let n = funcs.len();
    let out: Vec<&str> = pre.into_iter().chain(funcs.into_iter().flatten().copied()).chain(post).collect();
    Ok((out.join("\n"), n))
}

pub fn sort_funcs(src: &Path, dst: &Path) -> Res<()> {
    let printed = io(Command::new("wasm-tools").args(["print", "--name-unnamed"]).arg(src).output(), src)?;
    if !printed.status.success() {
        return fail(format!("wasm-tools print {}: {}", src.display(), String::from_utf8_lossy(&printed.stderr).trim()));
    }
    let (wat, n) = sort_wat(&String::from_utf8_lossy(&printed.stdout))?;
    let mut child = io(
        Command::new("wasm-tools").args(["parse", "-o"]).arg(dst).arg("-").stdin(Stdio::piped()).spawn(),
        dst,
    )?;
    if let Some(mut stdin) = child.stdin.take() {
        io(stdin.write_all(wat.as_bytes()), dst)?;
    }
    if !io(child.wait(), dst)?.success() {
        return fail(format!("wasm-tools parse -o {} failed", dst.display()));
    }
    eprintln!("sorted {n} functions by size");
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::sort_wat;

    #[test]
    fn sorts_blocks_by_size_stably_and_keeps_the_rest() {
        let wat = "(module\n  (type (;0;) (func))\n  (func $big (type 0)\n    nop\n    nop\n  )\n  (func $one (type 0))\n  (func $mid (type 0)\n    nop\n  )\n  (func $\"q (x)\" (type 0))\n  (export \"a\" (func $big))\n)";
        let (out, n) = sort_wat(wat).expect("sorted");
        assert_eq!(n, 4);
        assert_eq!(
            out,
            "(module\n  (type (;0;) (func))\n  (func $one (type 0))\n  (func $\"q (x)\" (type 0))\n  (func $mid (type 0)\n    nop\n  )\n  (func $big (type 0)\n    nop\n    nop\n  )\n  (export \"a\" (func $big))\n)"
        );
    }

    #[test]
    fn rejects_unnamed_and_unterminated_functions() {
        assert!(sort_wat("(module\n  (func (;0;) (type 0))\n)").is_err());
        assert!(sort_wat("(module\n  (func $a (type 0)\n    nop\n").is_err());
    }
}
