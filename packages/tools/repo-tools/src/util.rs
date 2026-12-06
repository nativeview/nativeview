//! Shared helpers: exit-coded errors, file IO, SemVer, SHA-256, checksum lists, tree copies.

use std::collections::BTreeMap;
use std::fmt::Display;
use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::LazyLock;

use regex::Regex;
use sha2::{Digest, Sha256};

/// A failure with the process exit code it maps to (`1` = check failed, `2` = bad usage).
#[derive(Debug)]
pub struct Fail {
    pub code: u8,
    pub msg: String,
}

pub type Res<T> = Result<T, Fail>;

pub fn fail<T>(msg: impl Display) -> Res<T> {
    Err(Fail { code: 1, msg: msg.to_string() })
}

pub fn usage<T>(msg: impl Display) -> Res<T> {
    Err(Fail { code: 2, msg: msg.to_string() })
}

/// Attaches the path to an IO error.
pub fn io<T>(r: std::io::Result<T>, path: &Path) -> Res<T> {
    r.map_err(|e| Fail { code: 1, msg: format!("{}: {e}", path.display()) })
}

pub fn read(path: &Path) -> Res<String> {
    io(fs::read_to_string(path), path)
}

pub fn write(path: &Path, content: impl AsRef<[u8]>) -> Res<()> {
    if let Some(parent) = path.parent() {
        io(fs::create_dir_all(parent), parent)?;
    }
    io(fs::write(path, content), path)
}

/// Writes through a temp file in the same directory and renames it over `path`, keeping the old
/// file's permissions.
pub fn write_atomic(path: &Path, content: &str) -> Res<()> {
    let dir = path.parent().unwrap_or(Path::new("."));
    io(fs::create_dir_all(dir), dir)?;
    let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let tmp = dir.join(format!(".{name}.{}.tmp", std::process::id()));
    io(fs::write(&tmp, content), &tmp)?;
    if let Ok(meta) = fs::metadata(path) {
        io(fs::set_permissions(&tmp, meta.permissions()), &tmp)?;
    }
    fs::rename(&tmp, path).or_else(|e| {
        let _ = fs::remove_file(&tmp);
        io(Err(e), path)
    })
}

static SEMVER: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"^(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)(-[0-9A-Za-z.-]+)?$").expect("semver regex")
});

/// A release version without leading `v` (`X.Y.Z` or `X.Y.Z-prerelease`, no build metadata).
pub fn is_semver(v: &str) -> bool {
    SEMVER.is_match(v)
}

/// `MAJOR.MINOR.PATCH` of a release version.
pub fn semver_core(v: &str) -> Option<String> {
    SEMVER.captures(v).map(|c| format!("{}.{}.{}", &c[1], &c[2], &c[3]))
}

/// The unanchored release-version pattern, for embedding into larger regexes.
pub const SEMVER_CORE: &str = r"(?:0|[1-9][0-9]*)\.(?:0|[1-9][0-9]*)\.(?:0|[1-9][0-9]*)(?:-[0-9A-Za-z.-]+)?";

pub fn sha256_hex(bytes: &[u8]) -> String {
    hex(&Sha256::digest(bytes))
}

pub fn sha256_file(path: &Path) -> Res<String> {
    let mut file = io(fs::File::open(path), path)?;
    let mut hasher = Sha256::new();
    let mut buf = vec![0u8; 1 << 16];
    loop {
        let n = io(file.read(&mut buf), path)?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
    }
    Ok(hex(&hasher.finalize()))
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

/// ASCII-lowercased copy (hex digests, names).
pub fn lower(s: &str) -> String {
    s.chars().map(|c| c.to_ascii_lowercase()).collect()
}

pub fn is_sha256(s: &str) -> bool {
    s.len() == 64 && s.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

static SHA_LINE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^([0-9a-fA-F]{64})\s+\*?(.+)$").expect("sha line regex"));

/// `SHA256SUMS.txt` (`<hex>  [*]<path>`, `#` comments) as basename -> lowercase digest. Malformed
/// lines fail when `strict`, else they are skipped.
pub fn parse_checksums(text: &str, origin: &str, strict: bool) -> Res<BTreeMap<String, String>> {
    let mut out = BTreeMap::new();
    for (i, raw) in text.lines().enumerate() {
        let line = raw.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        match SHA_LINE.captures(line) {
            Some(c) => {
                let name = c[2].trim();
                let base = name.rsplit('/').next().unwrap_or(name);
                out.insert(base.to_string(), lower(&c[1]));
            }
            None if strict => return fail(format!("{origin}:{}: malformed SHA-256 entry: {raw:?}", i + 1)),
            None => {}
        }
    }
    Ok(out)
}

/// Copies `src` (file or directory, symlinks kept as links) to `dst`. `skip(rel, name, is_dir)`
/// prunes entries; `rel` is relative to `src`.
pub fn copy_tree(src: &Path, dst: &Path, skip: &dyn Fn(&Path, &str, bool) -> bool) -> Res<()> {
    copy_entry(src, dst, Path::new(""), skip)
}

fn copy_entry(src: &Path, dst: &Path, rel: &Path, skip: &dyn Fn(&Path, &str, bool) -> bool) -> Res<()> {
    let meta = io(fs::symlink_metadata(src), src)?;
    if let Some(parent) = dst.parent() {
        io(fs::create_dir_all(parent), parent)?;
    }
    if meta.file_type().is_symlink() {
        let target = io(fs::read_link(src), src)?;
        let _ = fs::remove_file(dst);
        return symlink(&target, dst);
    }
    if !meta.is_dir() {
        io(fs::copy(src, dst), dst)?;
        return Ok(());
    }
    io(fs::create_dir_all(dst), dst)?;
    for entry in sorted_dir(src)? {
        let name = entry.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        let child_rel = rel.join(&name);
        let is_dir = fs::symlink_metadata(&entry).map(|m| m.is_dir()).unwrap_or(false);
        if skip(&child_rel, &name, is_dir) {
            continue;
        }
        copy_entry(&entry, &dst.join(&name), &child_rel, skip)?;
    }
    Ok(())
}

#[cfg(unix)]
fn symlink(target: &Path, link: &Path) -> Res<()> {
    io(std::os::unix::fs::symlink(target, link), link)
}

#[cfg(not(unix))]
fn symlink(target: &Path, link: &Path) -> Res<()> {
    io(fs::copy(target, link).map(|_| ()), link)
}

/// Directory entries sorted by name.
pub fn sorted_dir(dir: &Path) -> Res<Vec<PathBuf>> {
    let mut out: Vec<PathBuf> = io(fs::read_dir(dir), dir)?.filter_map(|e| e.ok().map(|e| e.path())).collect();
    out.sort();
    Ok(out)
}

/// Every regular file beneath `root` (recursive, sorted, symlinks not followed).
pub fn walk_files(root: &Path) -> Res<Vec<PathBuf>> {
    let mut out = Vec::new();
    let mut stack = vec![root.to_path_buf()];
    while let Some(dir) = stack.pop() {
        for entry in sorted_dir(&dir)? {
            let meta = io(fs::symlink_metadata(&entry), &entry)?;
            if meta.is_dir() {
                stack.push(entry);
            } else if meta.is_file() {
                out.push(entry);
            }
        }
    }
    out.sort();
    Ok(out)
}

/// `path` relative to `root` with `/` separators.
pub fn rel_posix(path: &Path, root: &Path) -> String {
    let rel = path.strip_prefix(root).unwrap_or(path);
    rel.components().map(|c| c.as_os_str().to_string_lossy()).collect::<Vec<_>>().join("/")
}

/// Runs `git -C <repo> <args>` and returns stdout.
pub fn git(repo: &Path, args: &[&str]) -> Res<Vec<u8>> {
    let out = io(Command::new("git").arg("-C").arg(repo).args(args).output(), repo)?;
    if !out.status.success() {
        return fail(format!("git {}: {}", args.join(" "), String::from_utf8_lossy(&out.stderr).trim()));
    }
    Ok(out.stdout)
}

/// The repository root of the current directory.
pub fn repo_root() -> Res<PathBuf> {
    let out = git(Path::new("."), &["rev-parse", "--show-toplevel"])?;
    Ok(PathBuf::from(String::from_utf8_lossy(&out).trim()))
}

/// `--repo-root` if given (must exist), else the repository of the current directory.
pub fn resolve_repo_root(arg: Option<&Path>) -> Res<PathBuf> {
    match arg {
        Some(p) if p.is_dir() => Ok(fs::canonicalize(p).unwrap_or_else(|_| p.to_path_buf())),
        Some(p) => usage(format!("repo root does not exist: {}", p.display())),
        None => repo_root(),
    }
}
