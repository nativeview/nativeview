//! Zero-dependency `build.rs` helpers for NVE native OS capability modules.

#![cfg_attr(doctest, doc = include_str!("../README.md"))]

use std::process::Command;

/// Splits whitespace-delimited `pkg-config` stdout text into individual flag tokens.
#[must_use]
pub fn split_pkg_config_flags(raw: &str) -> Vec<String> {
    raw.split_whitespace().map(str::to_owned).collect()
}

/// Queries `pkg-config --cflags` and `--libs` for `pkg` when building native OS module cores in
/// `build.rs`. Returns `None` if `pkg-config` or the package is absent.
#[must_use]
pub fn probe_pkg_config(pkg: &str) -> Option<(Vec<String>, Vec<String>)> {
    let run = |flag: &str| -> Option<Vec<String>> {
        let out = Command::new("pkg-config").args([flag, pkg]).output().ok()?;
        out.status
            .success()
            .then_some(out.stdout)
            .and_then(|b| String::from_utf8(b).ok().map(|s| split_pkg_config_flags(&s)))
    };
    Some((run("--cflags")?, run("--libs")?))
}
