//! Fresh Cargo workspace `cdylib` artifact resolution for integration tests.
//!
//! Avoids stale pre-existing `target/debug/...` libraries and broken `exists()`/`mtime` checks by
//! always invoking Cargo (an incremental no-op when up to date) with the active test profile and
//! inherited `CARGO_TARGET_DIR`, then extracting the exact built artifact path from Cargo's
//! `--message-format=json-render-diagnostics` stream.

use std::collections::HashMap;
use std::ffi::{OsStr, OsString};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::{Mutex, OnceLock};

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
enum CargoProfile {
    Dev,
    Release,
    Custom(String),
}

impl CargoProfile {
    fn from_exe_path(exe: &Path, debug_assertions: bool) -> Self {
        let dir_name = profile_dir_from_exe(exe);
        match dir_name {
            Some("debug") => Self::Dev,
            Some("release") => Self::Release,
            Some(custom) if !custom.is_empty() => Self::Custom(custom.to_owned()),
            _ if debug_assertions => Self::Dev,
            _ => Self::Release,
        }
    }

    fn active() -> Self {
        match std::env::current_exe() {
            Ok(exe) => Self::from_exe_path(&exe, cfg!(debug_assertions)),
            Err(_) if cfg!(debug_assertions) => Self::Dev,
            Err(_) => Self::Release,
        }
    }

    fn push_args(&self, cmd: &mut Command) {
        match self {
            Self::Dev => {}
            Self::Release => {
                cmd.arg("--release");
            }
            Self::Custom(name) => {
                cmd.args(["--profile", name]);
            }
        }
    }
}

fn profile_dir_from_exe(exe: &Path) -> Option<&str> {
    let parent = exe.parent()?;
    if parent.file_name() == Some(OsStr::new("deps")) {
        return parent.parent()?.file_name()?.to_str();
    }
    // Cargo build-dir layout: `<target-dir>/[<triple>/]<profile>/build/<pkg>/<hash>/out/<exe>`.
    if parent.file_name() == Some(OsStr::new("out")) {
        let build_dir = parent.parent()?.parent()?.parent()?;
        if build_dir.file_name() == Some(OsStr::new("build")) {
            return build_dir.parent()?.file_name()?.to_str();
        }
    }
    None
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
struct BuildCacheKey {
    workspace_root: PathBuf,
    package: String,
    profile: CargoProfile,
    target_dir: Option<OsString>,
    build_target: Option<OsString>,
}

/// Walks ancestors from `manifest_dir` until the Cargo workspace root containing `[workspace]` in
/// `Cargo.toml` is found.
///
/// # Errors
///
/// No ancestor of `manifest_dir` holds a workspace `Cargo.toml`.
pub fn workspace_root(manifest_dir: &Path) -> Result<PathBuf, String> {
    manifest_dir
        .ancestors()
        .find(|dir| {
            std::fs::read_to_string(dir.join("Cargo.toml"))
                .is_ok_and(|contents| contents.lines().any(|line| line.trim() == "[workspace]"))
        })
        .map(Path::to_path_buf)
        .ok_or_else(|| format!("failed to locate Cargo workspace root above {}", manifest_dir.display()))
}

/// Builds `package` as a workspace `cdylib` (once per test process per build configuration) and
/// returns the exact artifact path reported by Cargo.
///
/// The first call in a test process always invokes Cargo so stale artifacts left over from earlier
/// commits or profiles are never loaded; subsequent calls in the same test process reuse the
/// freshly verified path while the file still exists on disk.
///
/// # Errors
///
/// Cargo cannot be spawned, the build fails, or Cargo reports no existing `cdylib` for `package`.
pub fn build_workspace_cdylib(workspace_root: &Path, package: &str) -> Result<PathBuf, String> {
    static CACHE: OnceLock<Mutex<HashMap<BuildCacheKey, PathBuf>>> = OnceLock::new();
    let cache = CACHE.get_or_init(|| Mutex::new(HashMap::new()));

    let key = BuildCacheKey {
        workspace_root: workspace_root
            .canonicalize()
            .unwrap_or_else(|_| workspace_root.to_path_buf()),
        package: package.to_owned(),
        profile: CargoProfile::active(),
        target_dir: std::env::var_os("CARGO_TARGET_DIR"),
        build_target: std::env::var_os("CARGO_BUILD_TARGET"),
    };

    let mut guard = cache.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(cached) = guard.get(&key)
        && cached.is_file()
    {
        return Ok(cached.clone());
    }

    let built = build_workspace_cdylib_fresh_with_profile(workspace_root, package, &key.profile)?;
    guard.insert(key, built.clone());
    Ok(built)
}

/// Unconditionally invokes `cargo build --package <package> --lib` for the active test profile
/// and extracts the exact built `cdylib` path from Cargo's JSON artifact stream.
///
/// # Errors
///
/// Same as [`build_workspace_cdylib`].
pub fn build_workspace_cdylib_fresh(workspace_root: &Path, package: &str) -> Result<PathBuf, String> {
    build_workspace_cdylib_fresh_with_profile(workspace_root, package, &CargoProfile::active())
}

fn cargo_binary() -> OsString {
    std::env::var_os("CARGO")
        .or_else(|| option_env!("CARGO").map(OsString::from))
        .unwrap_or_else(|| OsString::from("cargo"))
}

fn build_workspace_cdylib_fresh_with_profile(
    workspace_root: &Path,
    package: &str,
    profile: &CargoProfile,
) -> Result<PathBuf, String> {
    let mut cmd = Command::new(cargo_binary());
    cmd.current_dir(workspace_root).args([
        "build",
        "--package",
        package,
        "--lib",
        "--message-format=json-render-diagnostics",
    ]);
    profile.push_args(&mut cmd);

    let output = cmd
        .output()
        .map_err(|err| format!("failed to invoke cargo build -p {package}: {err}"))?;
    let stderr = || String::from_utf8_lossy(&output.stderr).into_owned();
    if !output.status.success() {
        return Err(format!("cargo build -p {package} failed ({}):\n{}", output.status, stderr()));
    }
    let artifact = parse_cdylib_artifact_from_json(&output.stdout, package, std::env::consts::DLL_SUFFIX)
        .map_err(|err| format!("{err}\nstderr:\n{}", stderr()))?;
    if !artifact.is_file() {
        return Err(format!(
            "cargo reported cdylib artifact that does not exist on disk: {}",
            artifact.display()
        ));
    }
    Ok(artifact)
}

/// Parses Cargo `--message-format=json` stdout and returns the built `cdylib` filename ending
/// with `suffix` (for example `.dylib`, `.so`, or `.dll`) for `package`.
pub fn parse_cdylib_artifact_from_json(
    stdout: &[u8],
    package: &str,
    suffix: &str,
) -> Result<PathBuf, String> {
    let normalized = package.replace('-', "_");
    let mut found: Option<PathBuf> = None;

    for raw_line in stdout.split(|&b| b == b'\n') {
        let Ok(line) = std::str::from_utf8(raw_line) else {
            continue;
        };
        let trimmed = line.trim();
        if !trimmed.starts_with('{') {
            continue;
        }
        let Ok(JsonValue::Object(root)) = parse_json_value(trimmed) else {
            continue;
        };
        if object_str(&root, "reason") != Some("compiler-artifact") {
            continue;
        }
        let Some(target) = object_obj(&root, "target") else {
            continue;
        };
        let is_cdylib = object_str_array_contains(target, "crate_types", "cdylib")
            || object_str_array_contains(target, "kind", "cdylib");
        if !is_cdylib {
            continue;
        }
        let pkg_matches = object_str(&root, "package_id")
            .is_some_and(|pid| package_id_matches(pid, package));
        let target_matches = object_str(target, "name")
            .is_some_and(|name| name.replace('-', "_") == normalized);
        if !pkg_matches && !target_matches {
            continue;
        }
        if let Some(files) = object_array(&root, "filenames") {
            for item in files {
                if let JsonValue::Str(path) = item
                    && path.ends_with(suffix)
                {
                    found = Some(PathBuf::from(path));
                }
            }
        }
    }

    found.ok_or_else(|| {
        format!(
            "cargo JSON output contained no `cdylib` artifact ending with '{suffix}' for '{package}'"
        )
    })
}

fn package_id_matches(package_id: &str, package: &str) -> bool {
    if let Some((prefix, rest)) = package_id.split_once('#') {
        if let Some(after) = rest.strip_prefix(package)
            && after.starts_with('@')
        {
            return true;
        }
        if let Some(dir_name) = prefix.rsplit(['/', '\\']).next()
            && dir_name == package
        {
            return true;
        }
    }
    package_id
        .strip_prefix(package)
        .is_some_and(|rest| rest.starts_with(' '))
}

#[derive(Debug)]
enum JsonValue {
    Null,
    Bool,
    Number,
    Str(String),
    Array(Vec<JsonValue>),
    Object(Vec<(String, JsonValue)>),
}

fn object_get<'a>(entries: &'a [(String, JsonValue)], key: &str) -> Option<&'a JsonValue> {
    entries.iter().find(|(k, _)| k == key).map(|(_, v)| v)
}

fn object_str<'a>(entries: &'a [(String, JsonValue)], key: &str) -> Option<&'a str> {
    match object_get(entries, key)? {
        JsonValue::Str(s) => Some(s.as_str()),
        _ => None,
    }
}

fn object_obj<'a>(entries: &'a [(String, JsonValue)], key: &str) -> Option<&'a [(String, JsonValue)]> {
    match object_get(entries, key)? {
        JsonValue::Object(obj) => Some(obj.as_slice()),
        _ => None,
    }
}

fn object_array<'a>(entries: &'a [(String, JsonValue)], key: &str) -> Option<&'a [JsonValue]> {
    match object_get(entries, key)? {
        JsonValue::Array(arr) => Some(arr.as_slice()),
        _ => None,
    }
}

fn object_str_array_contains(entries: &[(String, JsonValue)], key: &str, needle: &str) -> bool {
    object_array(entries, key).is_some_and(|arr| {
        arr.iter()
            .any(|item| matches!(item, JsonValue::Str(s) if s == needle))
    })
}

fn parse_json_value(input: &str) -> Result<JsonValue, ()> {
    let mut parser = JsonParser {
        bytes: input.as_bytes(),
        pos: 0,
    };
    let value = parser.parse_value()?;
    parser.skip_ws();
    if parser.pos == parser.bytes.len() {
        Ok(value)
    } else {
        Err(())
    }
}

struct JsonParser<'a> {
    bytes: &'a [u8],
    pos: usize,
}

impl<'a> JsonParser<'a> {
    fn skip_ws(&mut self) {
        while let Some(&b) = self.bytes.get(self.pos) {
            if matches!(b, b' ' | b'\t' | b'\r' | b'\n') {
                self.pos += 1;
            } else {
                break;
            }
        }
    }

    fn peek(&self) -> Option<u8> {
        self.bytes.get(self.pos).copied()
    }

    fn next_byte(&mut self) -> Option<u8> {
        let b = self.peek()?;
        self.pos += 1;
        Some(b)
    }

    fn parse_value(&mut self) -> Result<JsonValue, ()> {
        self.skip_ws();
        match self.peek().ok_or(())? {
            b'{' => self.parse_object(),
            b'[' => self.parse_array(),
            b'"' => self.parse_string().map(JsonValue::Str),
            b't' => self.expect_literal(b"true").map(|()| JsonValue::Bool),
            b'f' => self.expect_literal(b"false").map(|()| JsonValue::Bool),
            b'n' => self.expect_literal(b"null").map(|()| JsonValue::Null),
            b'-' | b'0'..=b'9' => self.parse_number().map(|()| JsonValue::Number),
            _ => Err(()),
        }
    }

    fn expect_literal(&mut self, lit: &[u8]) -> Result<(), ()> {
        let end = self.pos.checked_add(lit.len()).ok_or(())?;
        if self.bytes.get(self.pos..end) == Some(lit) {
            self.pos = end;
            Ok(())
        } else {
            Err(())
        }
    }

    fn parse_object(&mut self) -> Result<JsonValue, ()> {
        if self.next_byte() != Some(b'{') {
            return Err(());
        }
        let mut entries = Vec::new();
        self.skip_ws();
        if self.peek() == Some(b'}') {
            self.pos += 1;
            return Ok(JsonValue::Object(entries));
        }
        loop {
            self.skip_ws();
            let key = self.parse_string()?;
            self.skip_ws();
            if self.next_byte() != Some(b':') {
                return Err(());
            }
            let val = self.parse_value()?;
            entries.push((key, val));
            self.skip_ws();
            match self.next_byte() {
                Some(b',') => continue,
                Some(b'}') => return Ok(JsonValue::Object(entries)),
                _ => return Err(()),
            }
        }
    }

    fn parse_array(&mut self) -> Result<JsonValue, ()> {
        if self.next_byte() != Some(b'[') {
            return Err(());
        }
        let mut items = Vec::new();
        self.skip_ws();
        if self.peek() == Some(b']') {
            self.pos += 1;
            return Ok(JsonValue::Array(items));
        }
        loop {
            items.push(self.parse_value()?);
            self.skip_ws();
            match self.next_byte() {
                Some(b',') => continue,
                Some(b']') => return Ok(JsonValue::Array(items)),
                _ => return Err(()),
            }
        }
    }

    fn parse_string(&mut self) -> Result<String, ()> {
        if self.next_byte() != Some(b'"') {
            return Err(());
        }
        let mut out = String::new();
        loop {
            let start = self.pos;
            while let Some(&b) = self.bytes.get(self.pos) {
                if b == b'"' || b == b'\\' {
                    break;
                }
                if b < 0x20 {
                    return Err(());
                }
                self.pos += 1;
            }
            let chunk = std::str::from_utf8(self.bytes.get(start..self.pos).ok_or(())?)
                .map_err(|_| ())?;
            out.push_str(chunk);
            match self.next_byte() {
                Some(b'"') => return Ok(out),
                Some(b'\\') => match self.next_byte().ok_or(())? {
                    b'"' => out.push('"'),
                    b'\\' => out.push('\\'),
                    b'/' => out.push('/'),
                    b'b' => out.push('\u{0008}'),
                    b'f' => out.push('\u{000C}'),
                    b'n' => out.push('\n'),
                    b'r' => out.push('\r'),
                    b't' => out.push('\t'),
                    b'u' => {
                        let code = self.parse_hex4()?;
                        if (0xD800..=0xDBFF).contains(&code) {
                            if self.next_byte() != Some(b'\\') || self.next_byte() != Some(b'u') {
                                return Err(());
                            }
                            let low = self.parse_hex4()?;
                            if !(0xDC00..=0xDFFF).contains(&low) {
                                return Err(());
                            }
                            let combined =
                                0x10000 + (((u32::from(code) - 0xD800) << 10) | (u32::from(low) - 0xDC00));
                            out.push(char::from_u32(combined).ok_or(())?);
                        } else {
                            out.push(char::from_u32(u32::from(code)).ok_or(())?);
                        }
                    }
                    _ => return Err(()),
                },
                _ => return Err(()),
            }
        }
    }

    fn parse_hex4(&mut self) -> Result<u16, ()> {
        let end = self.pos.checked_add(4).ok_or(())?;
        let slice = self.bytes.get(self.pos..end).ok_or(())?;
        self.pos = end;
        let s = std::str::from_utf8(slice).map_err(|_| ())?;
        u16::from_str_radix(s, 16).map_err(|_| ())
    }

    fn parse_number(&mut self) -> Result<(), ()> {
        if self.peek() == Some(b'-') {
            self.pos += 1;
        }
        let digits_start = self.pos;
        while matches!(self.peek(), Some(b'0'..=b'9')) {
            self.pos += 1;
        }
        if self.pos == digits_start {
            return Err(());
        }
        if self.peek() == Some(b'.') {
            self.pos += 1;
            let frac_start = self.pos;
            while matches!(self.peek(), Some(b'0'..=b'9')) {
                self.pos += 1;
            }
            if self.pos == frac_start {
                return Err(());
            }
        }
        if matches!(self.peek(), Some(b'e' | b'E')) {
            self.pos += 1;
            if matches!(self.peek(), Some(b'+' | b'-')) {
                self.pos += 1;
            }
            let exp_start = self.pos;
            while matches!(self.peek(), Some(b'0'..=b'9')) {
                self.pos += 1;
            }
            if self.pos == exp_start {
                return Err(());
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_cdylib_across_macos_linux_windows_and_dual_crate_types() {
        let stream = br#"
non-json preamble
{"reason":"compiler-artifact","package_id":"path+file:///repo/examples/studio-workspace/cdylib#nativeview-studio-workspace@0.1.0","target":{"kind":["cdylib","rlib"],"crate_types":["cdylib","rlib"],"name":"nativeview_studio_workspace"},"filenames":["/custom-target/release/libnativeview_studio_workspace.rlib","/custom-target/release/libnativeview_studio_workspace.dylib"],"fresh":true}
{"reason":"compiler-artifact","package_id":"path+file:///repo/examples/kitchen-sink/cdylib#nativeview-example-kitchen-sink@0.1.0","target":{"kind":["cdylib"],"crate_types":["cdylib"],"name":"nativeview_example_kitchen_sink"},"filenames":["C:\\nv\\target\\x86_64-pc-windows-msvc\\debug\\nativeview_example_kitchen_sink.dll.lib","C:\\nv\\target\\x86_64-pc-windows-msvc\\debug\\nativeview_example_kitchen_sink.dll"],"fresh":false}
{"reason":"compiler-artifact","package_id":"path+file:///repo/pkg#renamed-pkg@0.1.0","target":{"kind":["cdylib"],"crate_types":["cdylib"],"name":"custom_lib_stem"},"filenames":["/t/debug/libcustom_lib_stem.so"]}
{"reason":"build-finished","success":true}
"#;
        assert_eq!(
            parse_cdylib_artifact_from_json(stream, "nativeview-studio-workspace", ".dylib")
                .expect("macos dylib"),
            PathBuf::from("/custom-target/release/libnativeview_studio_workspace.dylib")
        );
        assert_eq!(
            parse_cdylib_artifact_from_json(stream, "nativeview-example-kitchen-sink", ".dll")
                .expect("windows dll"),
            PathBuf::from(
                r"C:\nv\target\x86_64-pc-windows-msvc\debug\nativeview_example_kitchen_sink.dll"
            )
        );
        assert_eq!(
            parse_cdylib_artifact_from_json(stream, "renamed-pkg", ".so")
                .expect("renamed lib stem matched by package_id"),
            PathBuf::from("/t/debug/libcustom_lib_stem.so")
        );
        assert!(parse_cdylib_artifact_from_json(stream, "missing", ".dylib").is_err());
    }

    #[test]
    fn detects_active_cargo_profile_from_test_executable_path() {
        assert_eq!(
            CargoProfile::from_exe_path(Path::new("/repo/target/debug/deps/suite-123"), true),
            CargoProfile::Dev
        );
        assert_eq!(
            CargoProfile::from_exe_path(
                Path::new("/custom/aarch64-apple-darwin/release/deps/suite-123"),
                false
            ),
            CargoProfile::Release
        );
        assert_eq!(
            CargoProfile::from_exe_path(Path::new("/repo/target/ci-fast/deps/suite-123"), false),
            CargoProfile::Custom("ci-fast".into())
        );
        assert_eq!(
            CargoProfile::from_exe_path(
                Path::new("/repo/target/release/build/studio/abc123/out/suite-123"),
                false
            ),
            CargoProfile::Release
        );
        assert_eq!(
            CargoProfile::from_exe_path(Path::new("/relocated/bin/suite"), true),
            CargoProfile::Dev
        );
        assert_eq!(
            CargoProfile::from_exe_path(Path::new("/relocated/bin/suite"), false),
            CargoProfile::Release
        );
    }
}
