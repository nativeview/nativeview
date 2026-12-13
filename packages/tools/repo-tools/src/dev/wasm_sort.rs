//! `wasm sort-funcs IN OUT`: sort a wasm module's defined functions by body size (one
//! `wasm-tools print` / `parse` round trip).
//!
//! Single-sourced in `nativeview_web_pack::wasm_opt` (compiled with `default-features = false`
//! so `nv-repo` stays lightweight with zero `oxc` or compression dependencies).

use std::path::Path;

use crate::util::{fail, Res};

/// The printed module with its top-level `(func …)` blocks ordered by line count (stable: equal
/// sizes keep link order), and the number of functions.
pub fn sort_wat(wat: &str) -> Res<(String, usize)> {
    nativeview_web_pack::wasm_opt::sort_wat(wat).or_else(fail)
}

pub fn sort_funcs(src: &Path, dst: &Path) -> Res<()> {
    let n = nativeview_web_pack::wasm_opt::sort_funcs(src, dst).or_else(fail)?;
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
