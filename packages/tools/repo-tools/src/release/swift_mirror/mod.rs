//! `release swift-mirror`: stages the unified SwiftPM mirror (`nativeview/nativeview-swift`): one
//! `Package.swift` (33 Wave 1 products + the `NvRuntime` binary target), the sole `CNvAbi` module
//! with the 5 materialized ABI headers, and the Wave 1 Apple / SwiftUI / module sources with zero
//! relative `../` header escapes and zero L1 modules.

mod targets;

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::LazyLock;

use regex::Regex;

pub use targets::{target_specs, TargetSpec, CNV_ABI_HEADERS, WAVE1_LIBRARY_PRODUCTS};

use nativeview_hash::is_sha256_hex;

use super::RELEASE_BASE_URL;
use crate::util::{
    copy_tree, fail, io, is_semver, lower, read, rel_posix, sha256_file, sorted_dir, walk_files, write, Res,
};

const CNV_ABI_HOST_HEADERS: &[&str] = &["api.h", "table_word.h"];
const L1_EXCLUDED_MODULES: &[&str] = &["blur", "canvas", "video", "webview"];
const EXCLUDED_COPY_NAMES: &[&str] = &[".DS_Store", ".git", ".build", ".swiftpm"];

/// Private C helper headers that AppleCore `.m` files include from the module's `cxx/include/`.
const APPLE_CORE_PRIVATE_HEADERS: &[(&str, &str, &[&str])] = &[
    (
        "NativeViewClipboardAppleCore",
        "packages/modules/clipboard/cxx/include",
        &["nv/clipboard/nv_clipboard_policy.generated.h"],
    ),
    (
        "NativeViewDesktopMenuAppleCore",
        "packages/modules/desktop-menu/cxx/include",
        &["nv/desktop_menu/helpers_c.h", "nv/desktop_menu/accel_c.h"],
    ),
    ("NativeViewFilesystemAppleCore", "packages/modules/filesystem/cxx/include", &["nv/filesystem/helpers_c.h"]),
    (
        "NativeViewLinkingAppleCore",
        "packages/modules/linking/cxx/include",
        &["nv/linking/url_validate_c.h", "nv/linking/nv_deep_link_policy.generated.h"],
    ),
    ("NativeViewSystemEnvAppleCore", "packages/modules/system-env/cxx/include", &["nv/system_env/theme_helpers_c.h"]),
];

static RETROACTIVE_ABI: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r"@retroactive\s+((?:TableView|NodeRow|LayoutRect|ScrollOffset|TextRun|ParagraphSpan|OverlayItem|SceneView|SceneFact)ABI)\b",
    )
    .expect("retroactive regex")
});
static CNV_MODULE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?m)^\s*module\s+CNvAbi\b").expect("module regex"));
static RELATIVE_INCLUDE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r#"#include\s+[<"]\.\./"#).expect("include regex"));

fn skip_excluded(_rel: &Path, name: &str, _is_dir: bool) -> bool {
    EXCLUDED_COPY_NAMES.contains(&name)
}

fn modulemap(module: &str, headers: impl IntoIterator<Item = String>) -> String {
    let mut l = vec![format!("module {module} [system] {{")];
    l.extend(headers.into_iter().map(|h| format!("    header \"{h}\"")));
    l.extend(["    export *".into(), "}".into()]);
    l.join("\n") + "\n"
}

/// `Sources/CNvAbi`: the 5 generated ABI headers (`../host/` includes rewritten), the host headers
/// they include, the module map and one translation unit.
fn stage_cnv_abi(repo: &Path, stage: &Path) -> Res<()> {
    let generated = repo.join("packages/core/host-cxx/include/nv/generated");
    let dst = stage.join("Sources/CNvAbi");
    let missing: Vec<String> =
        CNV_ABI_HEADERS.iter().map(|h| generated.join(h)).filter(|p| !p.is_file()).map(|p| p.display().to_string()).collect();
    if !missing.is_empty() {
        return fail(format!(
            "missing required generated ABI header(s) — run `cargo xtask codegen abi` first:\n  {}",
            missing.join("\n  ")
        ));
    }
    for h in CNV_ABI_HEADERS {
        let text = read(&generated.join(h))?.replace("#include \"../host/", "#include \"nv/host/");
        write(&dst.join("include/nv/generated").join(h), text)?;
    }
    let host = repo.join("packages/core/host-cxx/include/nv/host");
    for h in CNV_ABI_HOST_HEADERS {
        let src = host.join(h);
        if src.is_file() {
            let text = read(&src)?.replace("#include \"../generated/", "#include \"nv/generated/");
            write(&dst.join("include/nv/host").join(h), text)?;
        }
    }
    write(
        &dst.join("include/module.modulemap"),
        modulemap("CNvAbi", CNV_ABI_HEADERS.iter().map(|h| format!("nv/generated/{h}"))),
    )?;
    write(
        &dst.join("abi.c"),
        "/* Compiles the generated C ABI once inside SwiftPM (a C target needs one translation unit). */\n\
         #include \"nv/generated/nv_abi.generated.h\"\n#include \"nv/generated/nv_tables.generated.h\"\n\n\
         uint32_t nv_abi_version(void) { return NV_ABI_VERSION; }\n",
    )
}

fn stage_target(repo: &Path, stage: &Path, spec: &TargetSpec) -> Res<()> {
    let dst = stage.join("Sources").join(&spec.name);
    if let Some(c) = &spec.c_headers {
        let include = repo.join(&c.include_rel);
        if !include.is_dir() {
            return fail(format!("missing required C ABI include dir: {}", include.display()));
        }
        let missing: Vec<String> =
            c.headers.iter().map(|h| include.join(h)).filter(|p| !p.is_file()).map(|p| p.display().to_string()).collect();
        if !missing.is_empty() {
            return fail(format!("missing required C ABI header(s) for target {}:\n  {}", spec.name, missing.join("\n  ")));
        }
        for h in &c.headers {
            copy_tree(&include.join(h), &dst.join("include").join(h), &skip_excluded)?;
        }
        write(&dst.join("include/module.modulemap"), modulemap(&spec.name, c.headers.iter().cloned()))?;
        return write(&dst.join("abi.c"), &c.abi_c);
    }
    let src = repo.join(&spec.source_rel);
    if !src.is_dir() {
        return fail(format!("missing required Wave 1 source directory for {}: {}", spec.name, src.display()));
    }
    copy_tree(&src, &dst, &skip_excluded)?;
    for (from, to) in &spec.extra_include_copy {
        let from = repo.join(from);
        if from.is_dir() {
            copy_tree(&from, &dst.join(to), &|rel, name, is_dir| {
                skip_excluded(rel, name, is_dir) || (!is_dir && name.ends_with(".hpp"))
            })?;
        }
    }
    if let Some((_, base, headers)) = APPLE_CORE_PRIVATE_HEADERS.iter().find(|(n, ..)| *n == spec.name) {
        for h in *headers {
            let src_h = repo.join(base).join(h);
            if !src_h.is_file() {
                continue;
            }
            copy_tree(&src_h, &dst.join(h), &skip_excluded)?;
            let old = format!("\"../../../cxx/include/{h}\"");
            let new = format!("\"{h}\"");
            rewrite_files(&dst, &["m", "mm", "c", "h"], |t| t.replace(&old, &new))?;
        }
    }
    // In the monorepo `host-swift` is a separate package; the mirror unifies them, so the
    // `@retroactive` on its ABI protocol conformances would be an error.
    if spec.name == "NativeViewSwiftUI" || spec.name == "NativeViewWidgetsProviderApple" {
        rewrite_files(&dst, &["swift"], |t| RETROACTIVE_ABI.replace_all(t, "$1").into_owned())?;
    }
    Ok(())
}

fn rewrite_files(dir: &Path, exts: &[&str], f: impl Fn(&str) -> String) -> Res<()> {
    for path in walk_files(dir)? {
        if !path.extension().is_some_and(|e| exts.iter().any(|x| e == *x)) {
            continue;
        }
        let text = read(&path)?;
        let updated = f(&text);
        if updated != text {
            write(&path, updated)?;
        }
    }
    Ok(())
}

fn write_docs(repo: &Path, stage: &Path, version: &str) -> Res<()> {
    write(
        &stage.join("README.md"),
        format!(
            "# NativeView SwiftPM Mirror (`v{version}`)\n\nOfficial Swift Package Manager distribution mirror for \
             [NativeView](https://github.com/nativeview/nativeview).\n\n## Requirements\n\n- Swift 6.0+\n- iOS 16.0+ / macOS 13.0+\n\n\
             ## Installation\n\n```swift\ndependencies: [\n    .package(url: \"https://github.com/nativeview/nativeview-swift.git\", \
             exact: \"{version}\")\n]\n```\n\n## License\n\nMIT OR Apache-2.0 — see [LICENSE](LICENSE).\n"
        ),
    )?;
    match ["LICENSE", "LICENSE.md"].iter().map(|n| repo.join(n)).find(|p| p.is_file()) {
        Some(license) => io(fs::copy(&license, stage.join("LICENSE")), &license).map(|_| ()),
        None => write(
            &stage.join("LICENSE"),
            "Dual-licensed under MIT OR Apache-2.0\n\nCopyright (c) 2026 NativeView Contributors\n",
        ),
    }
}

/// One `module CNvAbi`, all 5 headers, no relative `#include "../`, no `extern module`, no L1 dirs.
pub fn verify(stage: &Path) -> Res<()> {
    let cnv = stage.join("Sources/CNvAbi/include");
    let mm = read(&cnv.join("module.modulemap"))
        .or_else(|_| fail("verification failed: Sources/CNvAbi/include/module.modulemap missing"))?;
    for h in CNV_ABI_HEADERS {
        if !cnv.join("nv/generated").join(h).is_file() {
            return fail(format!("verification failed: missing materialized ABI header {h}"));
        }
        if !mm.contains(h) {
            return fail(format!("verification failed: {h} missing from CNvAbi module.modulemap"));
        }
    }
    let mut cnv_defs = 0;
    let mut broken = Vec::new();
    let mut l1 = Vec::new();
    let mut stack: Vec<PathBuf> = vec![stage.to_path_buf()];
    while let Some(dir) = stack.pop() {
        for entry in sorted_dir(&dir)? {
            let name = entry.file_name().map(|n| n.to_string_lossy().to_lowercase()).unwrap_or_default();
            if entry.is_dir() {
                if L1_EXCLUDED_MODULES.contains(&name.as_str()) {
                    l1.push(rel_posix(&entry, stage));
                }
                stack.push(entry);
                continue;
            }
            let text_ext = matches!(entry.extension().and_then(|e| e.to_str()), Some("swift" | "h" | "c" | "m" | "mm" | "modulemap" | "md" | "txt") | None);
            if !text_ext {
                continue;
            }
            let rel = rel_posix(&entry, stage);
            let content = read(&entry)?;
            if name == "module.modulemap" {
                if CNV_MODULE.is_match(&content) {
                    cnv_defs += 1;
                }
                if content.contains("extern module") {
                    broken.push(format!("{rel}: contains extern module reference"));
                }
            }
            if RELATIVE_INCLUDE.is_match(&content) {
                broken.push(format!("{rel}: contains relative '../' #include"));
            }
        }
    }
    if cnv_defs != 1 {
        return fail(format!("verification failed: expected 1 `module CNvAbi`, found {cnv_defs}"));
    }
    if !broken.is_empty() {
        return fail(format!("verification failed: broken header references:\n  {}", broken.join("\n  ")));
    }
    if !l1.is_empty() {
        return fail(format!("verification failed: L1 excluded directories staged:\n  {}", l1.join("\n  ")));
    }
    Ok(())
}

pub struct Args<'a> {
    pub version: &'a str,
    pub out: &'a Path,
    pub repo: &'a Path,
    pub url: Option<&'a str>,
    pub checksum: Option<&'a str>,
    pub zip: Option<&'a Path>,
}

/// `release swift-mirror`: stages into a temp dir beside `--out`, verifies, then replaces every
/// entry of `--out` except `.git`.
pub fn run(a: &Args) -> Res<()> {
    if !is_semver(a.version) {
        return fail(format!("invalid semver --version '{}'", a.version));
    }
    let mut url = a.url.map(str::to_string);
    let mut checksum = a.checksum.map(|c| lower(c.trim()));
    if let Some(zip) = a.zip {
        if !zip.is_file() {
            return fail(format!("--xcframework-zip not found: {}", zip.display()));
        }
        let computed = sha256_file(zip)?;
        if checksum.as_ref().is_some_and(|c| *c != computed) {
            return fail(format!(
                "--xcframework-checksum ({}) does not match computed SHA-256 ({computed})",
                checksum.unwrap_or_default()
            ));
        }
        checksum = Some(computed);
        url.get_or_insert_with(|| format!("{RELEASE_BASE_URL}/v{}/NvRuntime.xcframework.zip", a.version));
    }
    let Some(url) = url.filter(|u| u.starts_with("https://")) else {
        return fail("provide an https:// --xcframework-url (or --xcframework-zip)");
    };
    let Some(checksum) = checksum.filter(|c| is_sha256_hex(c)) else {
        return fail("provide a valid 64-hex --xcframework-checksum (or --xcframework-zip)");
    };
    let parent = a.out.parent().unwrap_or(Path::new("."));
    io(fs::create_dir_all(parent), parent)?;
    let tmp = parent.join(format!(".nv-swift-mirror-{}", std::process::id()));
    let _ = fs::remove_dir_all(&tmp);
    let staged = stage_all(a, &tmp, &url, &checksum);
    let result = staged.and_then(|()| replace_dir_contents(&tmp, a.out));
    let _ = fs::remove_dir_all(&tmp);
    result?;
    println!(
        "Staged NativeView SwiftPM mirror v{} -> {} ({} library products + NvRuntime binaryTarget)",
        a.version,
        a.out.display(),
        WAVE1_LIBRARY_PRODUCTS.len()
    );
    Ok(())
}

fn stage_all(a: &Args, stage: &Path, url: &str, checksum: &str) -> Res<()> {
    stage_cnv_abi(a.repo, stage)?;
    let specs = target_specs();
    for spec in &specs {
        stage_target(a.repo, stage, spec)?;
    }
    write(&stage.join("Package.swift"), targets::render_package_swift(url, checksum, &specs)?)?;
    write_docs(a.repo, stage, a.version)?;
    verify(stage)
}

fn replace_dir_contents(from: &Path, to: &Path) -> Res<()> {
    if to.is_dir() {
        for child in sorted_dir(to)? {
            if child.file_name().is_some_and(|n| n == ".git") {
                continue;
            }
            let r = if child.is_dir() && !child.is_symlink() { fs::remove_dir_all(&child) } else { fs::remove_file(&child) };
            io(r, &child)?;
        }
    }
    io(fs::create_dir_all(to), to)?;
    for child in sorted_dir(from)? {
        let dst = to.join(child.file_name().unwrap_or_default());
        io(fs::rename(&child, &dst), &dst)?;
    }
    Ok(())
}
