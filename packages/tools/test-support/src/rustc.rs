//! Direct `rustc` invocation helper for tests and benchmarks compiling `#[nativeview_hybrid_spec]`
//! crates and downstream drivers against this workspace's `nativeview_abi` rlib and
//! `nativeview_hybrid_macros` proc-macro dylib.

use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::SystemTime;

/// Located `nativeview_abi` rlib, Cargo dependency search directories, and optional
/// `nativeview_hybrid_macros` proc-macro dylib for the active test/bench profile.
#[derive(Debug, Clone)]
pub struct Rustc {
    nv_abi_rlib: PathBuf,
    dep_dirs: Vec<PathBuf>,
    hybrid_macros_dylib: Option<PathBuf>,
}

impl Rustc {
    /// Locates `libnativeview_abi-*.rlib`, dependency search directories, and (when present in the
    /// active Cargo profile) the `nativeview_hybrid_macros` proc-macro dylib across both classic
    /// `target/<profile>/deps/` and Cargo 1.100+ per-unit `target/<profile>/build/<pkg>/<hash>/out/`
    /// layouts.
    pub fn locate() -> Self {
        let (nv_abi_rlib, dep_dirs) = locate_nv_abi_and_dep_dirs();
        let hybrid_macros_dylib = locate_host_proc_macro_dylib("nativeview_hybrid_macros");
        Self {
            nv_abi_rlib,
            dep_dirs,
            hybrid_macros_dylib,
        }
    }

    /// Returns a copy of `self` targeting a different `nativeview_abi` rlib and dependency search
    /// directories (e.g. a `--no-default-features` wire-free build) while keeping the located host
    /// `nativeview_hybrid_macros` proc-macro dylib.
    #[must_use]
    pub fn with_nv_abi(&self, nv_abi_rlib: PathBuf, dep_dirs: Vec<PathBuf>) -> Self {
        Self {
            nv_abi_rlib,
            dep_dirs,
            hybrid_macros_dylib: self.hybrid_macros_dylib.clone(),
        }
    }

    /// `rustc --edition=2024 -D warnings <args> --extern nativeview_abi=… <externs> <src> -o <out>`,
    /// failing the test with rustc's diagnostics.
    pub fn build(
        &self,
        work_dir: &Path,
        args: &[&str],
        externs: &[(&str, &Path)],
        src: &Path,
        out: &Path,
    ) {
        let mut cmd = Command::new("rustc");
        cmd.args(["--edition=2024", "-D", "warnings"]).args(args);
        add_dep_search_dirs(&mut cmd, work_dir, &self.dep_dirs);
        cmd.arg("--extern")
            .arg(format!("nativeview_abi={}", self.nv_abi_rlib.display()));
        for (name, artifact) in externs {
            cmd.arg("--extern")
                .arg(format!("{name}={}", artifact.display()));
        }
        let output = cmd.arg(src).arg("-o").arg(out).output().expect("run rustc");
        assert!(
            output.status.success(),
            "rustc {} failed:\nstdout:\n{}\nstderr:\n{}",
            src.display(),
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        );
    }

    /// Builds `src` as the rlib `lib<crate_name>.rlib` in `work_dir` and returns its path.
    pub fn build_lib(&self, work_dir: &Path, crate_name: &str, src: &Path) -> PathBuf {
        let rlib = work_dir.join(format!("lib{crate_name}.rlib"));
        let name_arg = format!("--crate-name={crate_name}");
        self.build(work_dir, &["--crate-type=lib", &name_arg], &[], src, &rlib);
        rlib
    }

    /// Compiles an inline `#[nativeview_hybrid_spec]` Rust source string directly through the
    /// `nativeview_hybrid_macros` proc macro into `work_dir/lib<crate_name>.rlib`.
    pub fn build_hybrid_spec_lib(
        &self,
        work_dir: &Path,
        crate_name: &str,
        spec_src: &str,
    ) -> PathBuf {
        self.build_hybrid_spec_lib_with_args(work_dir, crate_name, spec_src, &[], "")
    }

    /// Like [`Self::build_hybrid_spec_lib`], forwarding extra `rustc` flags (e.g.
    /// `["-C", "opt-level=2"]` or `["--target=wasm32-unknown-unknown"]`) and optional trailing Rust
    /// items appended at the crate root (e.g. contract rule stubs).
    pub fn build_hybrid_spec_lib_with_args(
        &self,
        work_dir: &Path,
        crate_name: &str,
        spec_src: &str,
        extra_args: &[&str],
        extra_tail: &str,
    ) -> PathBuf {
        let macros = self.hybrid_macros_dylib();
        let src_path = work_dir.join(format!("{crate_name}_spec_crate.rs"));
        let crate_src = render_hybrid_spec_crate_source(spec_src, extra_tail);
        std::fs::write(&src_path, crate_src).expect("write hybrid spec fixture crate");
        let rlib = work_dir.join(format!("lib{crate_name}.rlib"));
        let name_arg = format!("--crate-name={crate_name}");
        let mut args = vec!["--crate-type=lib", name_arg.as_str()];
        args.extend_from_slice(extra_args);
        self.build(
            work_dir,
            &args,
            &[("nativeview_hybrid_macros", macros)],
            &src_path,
            &rlib,
        );
        rlib
    }

    /// Compiles an on-disk `src/spec.rs` (including any relative `include!("...")` fragments)
    /// directly through `#[nativeview_hybrid_spec]` into `work_dir/lib<crate_name>.rlib`.
    pub fn build_hybrid_spec_file_lib(
        &self,
        work_dir: &Path,
        crate_name: &str,
        spec_path: &Path,
        extra_args: &[&str],
        extra_tail: &str,
    ) -> PathBuf {
        let macros = self.hybrid_macros_dylib();
        let canonical = spec_path
            .canonicalize()
            .unwrap_or_else(|_| spec_path.to_path_buf());
        let src_path = work_dir.join(format!("{crate_name}_spec_file_crate.rs"));
        let mut crate_src = format!(
            "#[path = {canonical:?}]\npub mod _nv_spec;\npub use _nv_spec::*;\n"
        );
        if !extra_tail.is_empty() {
            crate_src.push('\n');
            crate_src.push_str(extra_tail);
            if !extra_tail.ends_with('\n') {
                crate_src.push('\n');
            }
        }
        std::fs::write(&src_path, crate_src).expect("write hybrid spec file wrapper crate");
        let rlib = work_dir.join(format!("lib{crate_name}.rlib"));
        let name_arg = format!("--crate-name={crate_name}");
        let mut args = vec!["--crate-type=lib", name_arg.as_str()];
        args.extend_from_slice(extra_args);
        self.build(
            work_dir,
            &args,
            &[("nativeview_hybrid_macros", macros)],
            &src_path,
            &rlib,
        );
        rlib
    }

    /// Returns the located `nativeview_hybrid_macros` proc-macro dylib path, panicking with a clear
    /// message if the caller's crate did not include `nativeview-hybrid-macros` in its dependencies.
    pub fn hybrid_macros_dylib(&self) -> &Path {
        self.hybrid_macros_dylib.as_deref().expect(
            "nativeview_hybrid_macros proc-macro dylib not found; add `nativeview-hybrid-macros` to `[dev-dependencies]`",
        )
    }

    /// The newest `lib<crate_name>-*.rlib` Cargo built into the dependency directories (e.g.
    /// `nativeview_test_support`, built next to `nativeview-abi`).
    pub fn dependency_rlib(&self, crate_name: &str) -> PathBuf {
        let prefix = format!("lib{crate_name}-");
        let newest = self
            .dep_dirs
            .iter()
            .flat_map(|dir| std::fs::read_dir(dir).into_iter().flatten().flatten())
            .map(|entry| entry.path())
            .filter(|path| {
                path.file_name()
                    .and_then(|n| n.to_str())
                    .is_some_and(|n| n.starts_with(&prefix) && n.ends_with(".rlib"))
            })
            .max_by_key(|path| {
                std::fs::metadata(path)
                    .and_then(|m| m.modified())
                    .unwrap_or(SystemTime::UNIX_EPOCH)
            });
        assert!(
            newest.is_some(),
            "{prefix}*.rlib must exist in {:?}",
            self.dep_dirs
        );
        newest.expect("asserted above")
    }

    /// Ensures `nativeview-abi` and `nativeview-test-support` are built for `wasm32-unknown-unknown`
    /// in a dedicated cache target dir (avoiding Cargo lock contention with the enclosing test
    /// process) and locates its rlib, dependency dirs, and host `nativeview_hybrid_macros` dylib.
    pub fn locate_wasm32(workspace_root: &Path) -> Option<Self> {
        Self::locate_wasm32_profile(workspace_root, false)
    }

    /// [`Self::locate_wasm32`] with an optimized (`--release`) `nativeview-abi`, for benchmarks.
    pub fn locate_wasm32_release(workspace_root: &Path) -> Option<Self> {
        Self::locate_wasm32_profile(workspace_root, true)
    }

    fn locate_wasm32_profile(workspace_root: &Path, release: bool) -> Option<Self> {
        let wasm_target_dir = std::env::temp_dir().join("nv_codegen_wasm32_abi_target");
        let output = Command::new("cargo")
            .current_dir(workspace_root)
            .args([
                "build",
                "--locked",
                "-p",
                "nativeview-abi",
                "-p",
                "nativeview-test-support",
                "--target",
                "wasm32-unknown-unknown",
                "--target-dir",
            ])
            .arg(&wasm_target_dir)
            .args(release.then_some("--release"))
            .output()
            .expect("run cargo build -p nativeview-abi --target wasm32-unknown-unknown");
        if !output.status.success() {
            return None;
        }
        let profile = if release { "release" } else { "debug" };
        let wasm_profile = wasm_target_dir
            .join("wasm32-unknown-unknown")
            .join(profile);
        let (nv_abi_rlib, mut dep_dirs) = locate_nv_abi_in_profile(&wasm_profile);
        let host_deps = wasm_target_dir.join(profile).join("deps");
        if host_deps.is_dir() {
            dep_dirs.push(host_deps);
        }
        let host_build = wasm_target_dir.join(profile).join("build");
        for pkg_entry in std::fs::read_dir(&host_build)
            .into_iter()
            .flatten()
            .flatten()
        {
            for hash_entry in std::fs::read_dir(pkg_entry.path())
                .into_iter()
                .flatten()
                .flatten()
            {
                let out_dir = hash_entry.path().join("out");
                if out_dir.is_dir() {
                    dep_dirs.push(out_dir);
                }
            }
        }
        let hybrid_macros_dylib = locate_host_proc_macro_dylib("nativeview_hybrid_macros");
        Some(Self {
            nv_abi_rlib,
            dep_dirs,
            hybrid_macros_dylib,
        })
    }
}

/// Wraps a `#[nativeview_hybrid_spec]` source string into a standalone crate root that expands via
/// `nativeview_hybrid_macros::nativeview_hybrid_spec` and re-exports the expanded module's items at
/// the crate root.
pub fn render_hybrid_spec_crate_source(spec_src: &str, extra_tail: &str) -> String {
    let split_at = inner_preamble_end_byte(spec_src);
    let (preamble, rest) = spec_src.split_at(split_at);
    let mod_ident = find_hybrid_mod_ident(rest);
    let has_reexport = mod_ident.is_some_and(|ident| {
        let needle = format!("pub use {ident}::*;");
        rest.lines().any(|line| line.trim() == needle)
    });

    let mut out = String::with_capacity(spec_src.len() + extra_tail.len() + 128);
    out.push_str(preamble);
    if !preamble.is_empty() && !preamble.ends_with('\n') {
        out.push('\n');
    }
    out.push_str("#[allow(unused_imports)]\nuse nativeview_hybrid_macros::nativeview_hybrid_spec;\n");
    out.push_str(rest);
    if !out.ends_with('\n') {
        out.push('\n');
    }
    if !has_reexport
        && let Some(ident) = mod_ident
    {
        out.push_str(&format!("pub use {ident}::*;\n"));
    }
    if !extra_tail.is_empty() {
        out.push('\n');
        out.push_str(extra_tail);
        if !extra_tail.ends_with('\n') {
            out.push('\n');
        }
    }
    out
}

/// Returns the byte offset immediately after leading blank lines, `//!` inner doc comments, and
/// `#![...]` inner attributes so `use` can be inserted before any `///` outer doc comments or items.
fn inner_preamble_end_byte(src: &str) -> usize {
    let mut offset = 0usize;
    for chunk in src.split_inclusive('\n') {
        let trimmed = chunk.trim_start();
        if trimmed.is_empty() || trimmed.starts_with("//!") || trimmed.starts_with("#![") {
            offset += chunk.len();
        } else {
            break;
        }
    }
    offset
}

/// Extracts `<ident>` from the `mod <ident>` item annotated with `nativeview_hybrid_spec`.
fn find_hybrid_mod_ident(src: &str) -> Option<&str> {
    let attr_pos = src.find("nativeview_hybrid_spec")?;
    let after_attr = &src[attr_pos..];
    for line in after_attr.lines() {
        let trimmed = line.trim_start();
        if trimmed.is_empty()
            || trimmed.starts_with("//")
            || trimmed.starts_with('#')
            || trimmed.starts_with("nativeview_hybrid_spec")
        {
            continue;
        }
        let after_vis = strip_visibility(trimmed);
        if let Some(rest) = after_vis.strip_prefix("mod ") {
            let ident = rest
                .trim_start()
                .split(|c: char| !(c.is_ascii_alphanumeric() || c == '_'))
                .next()?;
            if !ident.is_empty() {
                return Some(ident);
            }
        }
    }
    None
}

fn strip_visibility(s: &str) -> &str {
    let Some(after_pub) = s.strip_prefix("pub") else {
        return s;
    };
    if let Some(rest) = after_pub.strip_prefix(' ') {
        return rest.trim_start();
    }
    if let Some(after_paren) = after_pub.strip_prefix('(')
        && let Some((_, rest)) = after_paren.split_once(')')
    {
        return rest.trim_start();
    }
    s
}

fn locate_nv_abi_in_profile(profile_dir: &Path) -> (PathBuf, Vec<PathBuf>) {
    let deps = profile_dir.join("deps");
    let classic = nv_abi_rlibs_in(&deps);
    if !classic.is_empty() {
        return (newest_wire_rlib(classic, &deps), vec![deps]);
    }
    let build_root = profile_dir.join("build");
    let mut candidates = Vec::new();
    let mut dep_dirs = Vec::new();
    for pkg_entry in std::fs::read_dir(&build_root)
        .into_iter()
        .flatten()
        .flatten()
    {
        let pkg_path = pkg_entry.path();
        let is_nv_abi = pkg_entry.file_name() == "nativeview-abi";
        for hash_entry in std::fs::read_dir(&pkg_path)
            .into_iter()
            .flatten()
            .flatten()
        {
            let out_dir = hash_entry.path().join("out");
            if !out_dir.is_dir() {
                continue;
            }
            if is_nv_abi {
                candidates.extend(nv_abi_rlibs_in(&out_dir));
            }
            let has_lib = std::fs::read_dir(&out_dir)
                .into_iter()
                .flatten()
                .flatten()
                .any(|e| {
                    e.path()
                        .extension()
                        .and_then(|ext| ext.to_str())
                        .is_some_and(|ext| matches!(ext, "rlib" | "dll" | "so" | "dylib"))
                });
            if has_lib {
                dep_dirs.push(out_dir);
            }
        }
    }
    (newest_wire_rlib(candidates, &build_root), dep_dirs)
}

type NvAbiRlib = (bool, SystemTime, PathBuf);

fn nv_abi_rlibs_in(dir: &Path) -> Vec<NvAbiRlib> {
    const NEEDLE: &[u8] = b"nv_hybrid_free_bytes";
    let Ok(entries) = std::fs::read_dir(dir) else {
        return Vec::new();
    };
    entries
        .filter_map(|e| e.ok())
        .map(|e| e.path())
        .filter(|p| {
            p.file_name()
                .and_then(|n| n.to_str())
                .is_some_and(|n| n.starts_with("libnativeview_abi-") && n.ends_with(".rlib"))
        })
        .map(|p| {
            let has_wire = std::fs::read(&p)
                .is_ok_and(|bytes| bytes.windows(NEEDLE.len()).any(|w| w == NEEDLE));
            let mtime = std::fs::metadata(&p)
                .and_then(|m| m.modified())
                .unwrap_or(SystemTime::UNIX_EPOCH);
            (has_wire, mtime, p)
        })
        .collect()
}

fn newest_wire_rlib(candidates: Vec<NvAbiRlib>, searched: &Path) -> PathBuf {
    let newest = candidates
        .into_iter()
        .filter(|(has_wire, _, _)| *has_wire)
        .max_by_key(|(_, mtime, _)| *mtime)
        .map(|(_, _, path)| path);
    assert!(
        newest.is_some(),
        "wire-enabled libnativeview_abi-*.rlib must exist in {}",
        searched.display()
    );
    newest.expect("asserted above")
}

fn locate_nv_abi_and_dep_dirs() -> (PathBuf, Vec<PathBuf>) {
    let current_exe = std::env::current_exe().expect("current_exe");
    let exe_dir = current_exe.parent().expect("test executable parent dir");

    let classic = nv_abi_rlibs_in(exe_dir);
    if !classic.is_empty() {
        return (newest_wire_rlib(classic, exe_dir), vec![exe_dir.to_path_buf()]);
    }

    let build_root = current_exe
        .ancestors()
        .find(|p| p.file_name().and_then(|n| n.to_str()) == Some("build"))
        .expect("expected Cargo deps/ or build/ ancestor directory for test executable");

    let mut candidates = Vec::new();
    let mut dep_dirs = Vec::new();
    for pkg_entry in std::fs::read_dir(build_root)
        .into_iter()
        .flatten()
        .flatten()
    {
        let pkg_path = pkg_entry.path();
        let is_nv_abi = pkg_entry.file_name() == "nativeview-abi";
        for hash_entry in std::fs::read_dir(&pkg_path)
            .into_iter()
            .flatten()
            .flatten()
        {
            let out_dir = hash_entry.path().join("out");
            if !out_dir.is_dir() {
                continue;
            }
            if is_nv_abi {
                candidates.extend(nv_abi_rlibs_in(&out_dir));
            }
            let has_lib = std::fs::read_dir(&out_dir)
                .into_iter()
                .flatten()
                .flatten()
                .any(|e| {
                    e.path()
                        .extension()
                        .and_then(|ext| ext.to_str())
                        .is_some_and(|ext| matches!(ext, "rlib" | "dll" | "so" | "dylib"))
                });
            if has_lib {
                dep_dirs.push(out_dir);
            }
        }
    }
    (newest_wire_rlib(candidates, build_root), dep_dirs)
}

fn proc_macro_dylibs_in(dir: &Path, crate_name: &str) -> Vec<(SystemTime, PathBuf)> {
    let prefix = format!("{}{crate_name}-", std::env::consts::DLL_PREFIX);
    let suffix = format!(".{}", std::env::consts::DLL_EXTENSION);
    let Ok(entries) = std::fs::read_dir(dir) else {
        return Vec::new();
    };
    entries
        .filter_map(|e| e.ok())
        .map(|e| e.path())
        .filter(|p| {
            p.file_name()
                .and_then(|n| n.to_str())
                .is_some_and(|n| n.starts_with(&prefix) && n.ends_with(&suffix))
        })
        .map(|p| {
            let mtime = std::fs::metadata(&p)
                .and_then(|m| m.modified())
                .unwrap_or(SystemTime::UNIX_EPOCH);
            (mtime, p)
        })
        .collect()
}

fn locate_host_proc_macro_dylib(crate_name: &str) -> Option<PathBuf> {
    let current_exe = std::env::current_exe().ok()?;
    let exe_dir = current_exe.parent()?;

    // 1. Classic Cargo layout (`target/<profile>/deps/`).
    if let Some((_, best)) = proc_macro_dylibs_in(exe_dir, crate_name)
        .into_iter()
        .max_by_key(|(t, _)| *t)
    {
        return Some(best);
    }

    // 2. Cargo 1.100+ per-unit build layout (`target/<profile>/build/<pkg>/<hash>/out/`).
    let build_root = current_exe
        .ancestors()
        .find(|p| p.file_name().and_then(|n| n.to_str()) == Some("build"))?;
    let pkg_name = crate_name.replace('_', "-");
    let pkg_dir = build_root.join(pkg_name);
    let mut candidates = Vec::new();
    for hash_entry in std::fs::read_dir(&pkg_dir).into_iter().flatten().flatten() {
        let out_dir = hash_entry.path().join("out");
        if out_dir.is_dir() {
            candidates.extend(proc_macro_dylibs_in(&out_dir, crate_name));
        }
    }
    candidates
        .into_iter()
        .max_by_key(|(t, _)| *t)
        .map(|(_, path)| path)
}

fn add_dep_search_dirs(cmd: &mut Command, temp_dir: &Path, dep_dirs: &[PathBuf]) {
    if dep_dirs.len() <= 8 {
        for dir in dep_dirs {
            cmd.arg("-L").arg(format!("dependency={}", dir.display()));
        }
        return;
    }
    let rsp_path = temp_dir.join("rustc_dep_dirs.rsp");
    let mut contents = String::new();
    for dir in dep_dirs {
        contents.push_str("-L\ndependency=");
        contents.push_str(&dir.to_string_lossy());
        contents.push('\n');
    }
    std::fs::write(&rsp_path, contents).expect("write rustc dep dirs response file");
    cmd.arg(format!("@{}", rsp_path.display()));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn renders_spec_with_inner_and_outer_docs_and_implicit_reexport() {
        let src = "//! Crate doc\n\n/// Module doc\n#[nativeview_hybrid_spec(namespace = \"demo\")]\npub mod demo_ffi {\n}\n";
        let rendered = render_hybrid_spec_crate_source(src, "");
        assert!(rendered.starts_with("//! Crate doc\n\n#[allow(unused_imports)]\nuse nativeview_hybrid_macros::nativeview_hybrid_spec;\n/// Module doc\n"));
        assert!(rendered.ends_with("pub use demo_ffi::*;\n"));
    }

    #[test]
    fn preserves_explicit_reexport_without_duplication() {
        let src = "#[nativeview_hybrid_spec]\npub mod ffi {}\npub use ffi::*;\n";
        let rendered = render_hybrid_spec_crate_source(src, "pub struct Extra;");
        assert_eq!(rendered.matches("pub use ffi::*;").count(), 1);
        assert!(rendered.ends_with("\npub struct Extra;\n"));
    }
}
