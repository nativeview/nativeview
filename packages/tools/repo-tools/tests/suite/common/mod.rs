//! Shared helpers of the `nv-repo` integration tests: run the binary, build fixture trees,
//! snapshot them.

#![allow(dead_code)]

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};

pub const NV_REPO: &str = env!("CARGO_BIN_EXE_nv-repo");

/// Repository root (two levels above this crate's manifest).
pub fn repo_root() -> PathBuf {
    // Not `canonicalize`: Bash cannot open the verbatim path (`\\?\D:\dir`) Windows answers with.
    Path::new(env!("CARGO_MANIFEST_DIR")).ancestors().nth(3).expect("repo root").to_path_buf()
}

/// Outcome of one process run: exit code plus captured streams.
pub struct Run {
    pub code: i32,
    pub stdout: String,
    pub stderr: String,
}

impl Run {
    pub fn all(&self) -> String {
        format!("{}{}", self.stdout, self.stderr)
    }
}

impl From<Output> for Run {
    fn from(o: Output) -> Self {
        Run {
            code: o.status.code().unwrap_or(-1),
            stdout: String::from_utf8_lossy(&o.stdout).into_owned(),
            stderr: String::from_utf8_lossy(&o.stderr).into_owned(),
        }
    }
}

/// Runs `nv-repo ARGS`, optionally feeding `stdin`.
pub fn nv_repo(args: &[&str], stdin: Option<&str>) -> Run {
    let mut cmd = Command::new(NV_REPO);
    cmd.args(args);
    run_cmd(cmd, stdin)
}

/// Bash. On Windows the one of Git: `CreateProcess` looks into `System32` before `PATH`, and the
/// `bash.exe` there belongs to the Windows Subsystem for Linux.
pub fn bash() -> Command {
    let git = std::env::var_os("ProgramFiles")
        .map(|dir| std::path::Path::new(&dir).join("Git").join("bin").join("bash.exe"))
        .filter(|_| cfg!(windows));
    Command::new(git.unwrap_or_else(|| "bash".into()))
}

/// Runs a repository shell script with `NV_REPO_TOOL` pointing at the test build.
pub fn script(rel: &str, args: &[&str], env: &[(&str, &str)]) -> Run {
    let mut cmd = bash();
    // With slashes: Bash takes a backslash for an escape.
    cmd.arg(repo_root().join(rel).display().to_string().replace('\\', "/")).args(args).env("NV_REPO_TOOL", NV_REPO);
    for (k, v) in env {
        cmd.env(k, v);
    }
    run_cmd(cmd, None)
}

pub fn run_cmd(mut cmd: Command, stdin: Option<&str>) -> Run {
    cmd.stdout(Stdio::piped()).stderr(Stdio::piped());
    cmd.stdin(if stdin.is_some() { Stdio::piped() } else { Stdio::null() });
    let mut child = cmd.spawn().expect("spawn");
    if let Some(input) = stdin {
        use std::io::Write;
        child.stdin.take().expect("stdin").write_all(input.as_bytes()).expect("write stdin");
    }
    child.wait_with_output().expect("wait").into()
}

/// Writes `content` to `root/rel`, creating parent directories.
pub fn put(root: &Path, rel: &str, content: impl AsRef<[u8]>) {
    let p = root.join(rel);
    std::fs::create_dir_all(p.parent().expect("parent")).expect("mkdir");
    std::fs::write(&p, content).expect("write");
}

pub fn get(root: &Path, rel: &str) -> String {
    std::fs::read_to_string(root.join(rel)).expect(rel)
}

/// The `[toolchain].channel` that `rust-toolchain.toml` pins.
pub fn pinned_channel() -> String {
    let doc: toml::Value = toml::from_str(&get(&repo_root(), "rust-toolchain.toml")).expect("rust-toolchain.toml parses");
    doc["toolchain"]["channel"].as_str().expect("[toolchain].channel").to_owned()
}

/// Every file under `root` (relative POSIX path -> content), sorted.
pub fn snapshot(root: &Path) -> BTreeMap<String, String> {
    let mut out = BTreeMap::new();
    let mut stack = vec![root.to_path_buf()];
    while let Some(dir) = stack.pop() {
        for e in std::fs::read_dir(&dir).expect("read_dir") {
            let p = e.expect("entry").path();
            if p.is_dir() {
                stack.push(p);
            } else {
                let rel = p.strip_prefix(root).expect("rel").to_string_lossy().replace('\\', "/");
                out.insert(rel, String::from_utf8_lossy(&std::fs::read(&p).expect("read")).into_owned());
            }
        }
    }
    out
}

pub fn tmp() -> tempfile::TempDir {
    tempfile::tempdir().expect("tempdir")
}

/// The composite action every workflow installs Rust with: it reads the toolchain
/// `rust-toolchain.toml` pins (plus a job's extra `targets` / `components`).
pub const SETUP_RUST: &str = "./.github/actions/setup-rust";

/// Job `name` of a parsed GitHub workflow.
pub fn job<'a>(wf: &'a serde_json::Value, name: &str) -> &'a serde_json::Value {
    wf["jobs"].get(name).expect(name)
}

/// The steps of a workflow job (empty when it has none).
pub fn steps(job: &serde_json::Value) -> &[serde_json::Value] {
    job["steps"].as_array().map_or(&[], |s| s.as_slice())
}

/// A step's `uses:` action reference (empty for `run:` steps).
pub fn uses(step: &serde_json::Value) -> &str {
    step["uses"].as_str().unwrap_or("")
}

/// Every `run:` block of a job, joined by newlines.
pub fn run_text(job: &serde_json::Value) -> String {
    steps(job).iter().filter_map(|s| s["run"].as_str()).collect::<Vec<_>>().join("\n")
}
