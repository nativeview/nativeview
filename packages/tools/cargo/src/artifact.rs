//! Compiler-artifact extraction from Cargo's `--message-format=json[-render-diagnostics]` stdout.
//!
//! Callers never guess `target/<profile>/lib<name>.<ext>` paths: they ask Cargo to build and take
//! the exact `filenames` / `executable` it reported, which stays correct under custom
//! `CARGO_TARGET_DIR`, `--target <triple>`, custom profiles and Windows import libraries.

use std::fmt;
use std::path::PathBuf;

use serde_json::Value;

/// Selects which package's `compiler-artifact` messages count.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ArtifactOwner<'a> {
    /// Exact Cargo package id (`cargo metadata` `packages[].id`).
    PackageId(&'a str),
    /// Package name or target name; `-` and `_` compare equal, so a package name also matches
    /// its default library target name.
    Name(&'a str),
}

impl ArtifactOwner<'_> {
    fn owns(self, msg: &Value) -> bool {
        let package_id = str_at(msg, "/package_id");
        match self {
            Self::PackageId(id) => package_id == Some(id),
            Self::Name(name) => {
                str_at(msg, "/target/name").is_some_and(|target| same_crate_name(target, name))
                    || package_id.is_some_and(|id| same_crate_name(package_name_from_id(id), name))
            }
        }
    }
}

impl fmt::Display for ArtifactOwner<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::PackageId(id) | Self::Name(id) => f.write_str(id),
        }
    }
}

/// A library artifact plus every file Cargo reported for the same target (for example the
/// `.rlib` next to a `.dylib`, or `.dll.lib` / `.pdb` next to a `.dll`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LibArtifact {
    /// The reported file ending with the requested suffix.
    pub path: PathBuf,
    /// All `filenames` of the matching message, `path` included.
    pub files: Vec<PathBuf>,
}

/// Returns the last `crate_type` (`cdylib`, `staticlib`, ...) file ending with `suffix` that
/// Cargo reported for `owner`, with its sibling files.
///
/// # Errors
///
/// No matching `compiler-artifact` message carries a file ending with `suffix`.
pub fn parse_lib_artifact(
    stdout: &[u8],
    owner: ArtifactOwner<'_>,
    crate_type: &str,
    suffix: &str,
) -> Result<LibArtifact, String> {
    let mut found = None;
    for msg in compiler_artifacts(stdout) {
        let has_type = array_contains(&msg, "/target/crate_types", crate_type)
            || array_contains(&msg, "/target/kind", crate_type);
        if !has_type || !owner.owns(&msg) {
            continue;
        }
        let files: Vec<PathBuf> = msg
            .get("filenames")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .filter_map(Value::as_str)
            .map(PathBuf::from)
            .collect();
        if let Some(path) = files.iter().rev().find(|f| f.to_string_lossy().ends_with(suffix)) {
            found = Some(LibArtifact { path: path.clone(), files });
        }
    }
    found.ok_or_else(|| {
        format!("cargo JSON output contained no `{crate_type}` artifact ending with '{suffix}' for '{owner}'")
    })
}

/// Returns the last `cdylib` file ending with `suffix` that Cargo reported for `owner`.
///
/// # Errors
///
/// Same as [`parse_lib_artifact`].
pub fn parse_cdylib_artifact(
    stdout: &[u8],
    owner: ArtifactOwner<'_>,
    suffix: &str,
) -> Result<PathBuf, String> {
    parse_lib_artifact(stdout, owner, "cdylib", suffix).map(|artifact| artifact.path)
}

/// Returns the executable of the `bin` target named exactly `bin_name`, restricted to
/// `package_id` when given.
///
/// # Errors
///
/// No matching `compiler-artifact` message carries a non-empty `executable`.
pub fn parse_bin_artifact(
    stdout: &[u8],
    package_id: Option<&str>,
    bin_name: &str,
) -> Result<PathBuf, String> {
    compiler_artifacts(stdout)
        .filter(|msg| package_id.is_none_or(|id| str_at(msg, "/package_id") == Some(id)))
        .filter(|msg| array_contains(msg, "/target/kind", "bin"))
        .filter(|msg| str_at(msg, "/target/name") == Some(bin_name))
        .filter_map(|msg| str_at(&msg, "/executable").filter(|exe| !exe.is_empty()).map(PathBuf::from))
        .last()
        .ok_or_else(|| format!("cargo JSON output contained no `bin` executable artifact for '{bin_name}'"))
}

/// `compiler-artifact` messages of a Cargo JSON stream; non-JSON lines (rendered diagnostics
/// interleaved by wrappers) and other message kinds are skipped.
fn compiler_artifacts(stdout: &[u8]) -> impl Iterator<Item = Value> + '_ {
    stdout
        .split(|&b| b == b'\n')
        .map(<[u8]>::trim_ascii)
        .filter(|line| line.starts_with(b"{"))
        .filter_map(|line| serde_json::from_slice::<Value>(line).ok())
        .filter(|msg| str_at(msg, "/reason") == Some("compiler-artifact"))
}

fn str_at<'v>(msg: &'v Value, pointer: &str) -> Option<&'v str> {
    msg.pointer(pointer).and_then(Value::as_str)
}

fn array_contains(msg: &Value, pointer: &str, needle: &str) -> bool {
    msg.pointer(pointer)
        .and_then(Value::as_array)
        .is_some_and(|items| items.iter().any(|item| item.as_str() == Some(needle)))
}

/// Package name encoded in a Cargo package id: `<source>#<name>@<version>`,
/// `<source>/<name>#<version>` (the directory name equals the package name), or the legacy
/// `<name> <version> (<source>)` form.
fn package_name_from_id(id: &str) -> &str {
    match id.split_once('#') {
        Some((source, fragment)) => match fragment.split_once('@') {
            Some((name, _version)) => name,
            None => source.rsplit(['/', '\\']).next().unwrap_or(source),
        },
        None => id.split(' ').next().unwrap_or(id),
    }
}

/// Cargo crate-name equality: `-` and `_` are interchangeable.
fn same_crate_name(a: &str, b: &str) -> bool {
    let fold = |c: u8| if c == b'-' { b'_' } else { c };
    a.len() == b.len() && a.bytes().zip(b.bytes()).all(|(x, y)| fold(x) == fold(y))
}

#[cfg(test)]
mod tests;
