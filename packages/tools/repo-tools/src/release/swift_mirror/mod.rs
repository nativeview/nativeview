//! `release swift-mirror`: stages the unified SwiftPM mirror (`nativeview/nativeview-swift`): one
//! `Package.swift` covering all 67 Apple/Swift packages (118 library products including the
//! `NvRuntime` binary target), the sole `CNvAbi` module with materialized ABI/host headers, and
//! every module/framework source tree with zero relative `../` header escapes and zero `.unsafeFlags`.

mod catalog;
mod spec;
mod targets;

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::LazyLock;

use regex::Regex;

pub use spec::{ClangModule, TargetSpec, CNV_ABI_HEADERS, CNV_ABI_MODULE_HOST_HEADER, LIBRARY_PRODUCTS};
pub use targets::target_specs;

use nativeview_hash::is_sha256_hex;

use super::RELEASE_BASE_URL;
use crate::util::{
    copy_tree, fail, io, is_semver, lower, read, rel_posix, sha256_file, sorted_dir, walk_files, write, Res,
};

const EXCLUDED_COPY_NAMES: &[&str] = &[".DS_Store", ".git", ".build", ".swiftpm"];

/// Private C headers included via relative `../../../cxx/include/...` or `../../../../cxx/include/...`
/// paths from AppleCore `.m`/`.h` files: `(target, repo_cxx_include_base, rel_headers, dst_prefix)`.
const APPLE_CORE_PRIVATE_HEADERS: &[(&str, &str, &[&str], &str)] = &[
    (
        "NativeViewAssetsAppleCore",
        "packages/modules/assets/cxx/include",
        &["nv/assets/apple.h", "nv/assets/path.h"],
        "include",
    ),
    (
        "NativeViewClipboardAppleCore",
        "packages/modules/clipboard/cxx/include",
        &["nv/clipboard/nv_clipboard_policy.generated.h"],
        "",
    ),
    (
        "NativeViewDesktopMenuAppleCore",
        "packages/modules/desktop-menu/cxx/include",
        &["nv/desktop_menu/helpers_c.h", "nv/desktop_menu/accel_c.h"],
        "",
    ),
    ("NativeViewFilesystemAppleCore", "packages/modules/filesystem/cxx/include", &["nv/filesystem/helpers_c.h"], ""),
    (
        "NativeViewLinkingAppleCore",
        "packages/modules/linking/cxx/include",
        &["nv/linking/url_validate_c.h", "nv/linking/nv_deep_link_policy.generated.h"],
        "",
    ),
    ("NativeViewSystemEnvAppleCore", "packages/modules/system-env/cxx/include", &["nv/system_env/theme_helpers_c.h"], ""),
    ("NativeViewVideoAppleCore", "packages/modules/video/cxx/include", &["nv/video/nv_video_policy.generated.h"], ""),
    (
        "NativeViewWebViewAppleCore",
        "packages/modules/webview/cxx/include",
        &["nv/webview/nv_webview_policy.generated.h", "nv/webview/proxy_c.h"],
        "",
    ),
];

static RETROACTIVE_ABI: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r"@retroactive\s+((?:TableView|NodeRow|LayoutRect|ScrollOffset|TextRun|ParagraphSpan|OverlayItem|SceneView|SceneFact)ABI)\b",
    )
    .expect("retroactive regex")
});
static CNV_MODULE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?m)^\s*module\s+CNvAbi\b").expect("module regex"));
static RELATIVE_INCLUDE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r#"#(?:include|import)\s+[<"]\.\./"#).expect("include regex"));
static HOST_PARENT_INCLUDE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r#"#include\s+"\.\./([^"/]+\.(?:h|hpp))""#).expect("host parent regex"));

fn skip_excluded(_rel: &Path, name: &str, _is_dir: bool) -> bool {
    EXCLUDED_COPY_NAMES.contains(&name)
}

fn render_modulemap(modules: &[ClangModule]) -> String {
    let mut blocks = Vec::with_capacity(modules.len());
    for m in modules {
        let mut l = vec![format!("module {} [system] {{", m.name)];
        l.extend(m.headers.iter().map(|h| format!("    header \"{h}\"")));
        l.extend(["    export *".into(), "}".into()]);
        blocks.push(l.join("\n"));
    }
    blocks.join("\n\n") + "\n"
}

fn rewrite_host_header(text: &str) -> String {
    let text = text
        .replace("#include \"../../generated/", "#include \"nv/generated/")
        .replace("#include \"../generated/", "#include \"nv/generated/")
        .replace("#include \"../host/", "#include \"nv/host/");
    HOST_PARENT_INCLUDE.replace_all(&text, "#include \"nv/host/$1\"").into_owned()
}

/// `Sources/CNvAbi`: materialized generated ABI headers (`nv/generated/*.generated.{h,hpp}`),
/// `nv/host/**` headers (all relative `../` includes rewritten to `nv/{generated,host}/...`), the
/// sole `CNvAbi` module map, and one translation unit.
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
    for path in walk_files(&generated)? {
        let rel = path.strip_prefix(&generated).unwrap_or(&path);
        let text = rewrite_host_header(&read(&path)?);
        write(&dst.join("include/nv/generated").join(rel), text)?;
    }
    let host = repo.join("packages/core/host-cxx/include/nv/host");
    if host.is_dir() {
        for path in walk_files(&host)? {
            let rel = path.strip_prefix(&host).unwrap_or(&path);
            let text = rewrite_host_header(&read(&path)?);
            write(&dst.join("include/nv/host").join(rel), text)?;
        }
    }
    let private_api = dst.join("include").join(CNV_ABI_MODULE_HOST_HEADER);
    if !private_api.is_file() {
        write(
            &private_api,
            "#pragma once\n#ifndef NV_ALLOW_PRIVATE_APIS\n#define NV_ALLOW_PRIVATE_APIS 0\n#endif\n",
        )?;
    }
    let mut mod_headers: Vec<String> = CNV_ABI_HEADERS.iter().map(|h| format!("nv/generated/{h}")).collect();
    mod_headers.push(CNV_ABI_MODULE_HOST_HEADER.into());
    write(
        &dst.join("include/module.modulemap"),
        render_modulemap(&[ClangModule { name: "CNvAbi".into(), headers: mod_headers }]),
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
        let mut all_headers: Vec<&String> = c.headers.iter().collect();
        for extra in &c.extra_modules {
            all_headers.extend(extra.headers.iter());
        }
        let missing: Vec<String> = all_headers
            .iter()
            .map(|h| include.join(h))
            .filter(|p| !p.is_file())
            .map(|p| p.display().to_string())
            .collect();
        if !missing.is_empty() {
            return fail(format!("missing required C ABI header(s) for target {}:\n  {}", spec.name, missing.join("\n  ")));
        }
        for h in all_headers {
            copy_tree(&include.join(h), &dst.join("include").join(h), &skip_excluded)?;
        }
        let mut modules = vec![ClangModule { name: spec.name.clone(), headers: c.headers.clone() }];
        modules.extend(c.extra_modules.clone());
        write(&dst.join("include/module.modulemap"), render_modulemap(&modules))?;
        return write(&dst.join("abi.c"), &c.abi_c);
    }
    let src = repo.join(&spec.source_rel);
    if !src.is_dir() {
        return fail(format!("missing required source directory for {}: {}", spec.name, src.display()));
    }
    if spec.source_entries.is_empty() {
        copy_tree(&src, &dst, &skip_excluded)?;
    } else {
        for rel in &spec.source_entries {
            let entry_src = src.join(rel);
            if !entry_src.exists() {
                return fail(format!("missing required source entry for {}: {}", spec.name, entry_src.display()));
            }
            copy_tree(&entry_src, &dst.join(rel), &skip_excluded)?;
        }
    }
    for (from, to, keep_hpp) in &spec.extra_include_copy {
        let from = repo.join(from);
        if from.is_dir() {
            let keep = *keep_hpp;
            copy_tree(&from, &dst.join(to), &|rel, name, is_dir| {
                skip_excluded(rel, name, is_dir) || (!is_dir && !keep && name.ends_with(".hpp"))
            })?;
        }
    }
    if let Some(mm) = &spec.modulemap_override {
        write(&dst.join("include/module.modulemap"), render_modulemap(std::slice::from_ref(mm)))?;
    }
    if let Some((_, base, headers, dst_prefix)) = APPLE_CORE_PRIVATE_HEADERS.iter().find(|(n, ..)| *n == spec.name) {
        let target_base = if dst_prefix.is_empty() { dst.clone() } else { dst.join(dst_prefix) };
        for h in *headers {
            let src_h = repo.join(base).join(h);
            if !src_h.is_file() {
                continue;
            }
            copy_tree(&src_h, &target_base.join(h), &skip_excluded)?;
            let old3 = format!("\"../../../cxx/include/{h}\"");
            let old4 = format!("\"../../../../cxx/include/{h}\"");
            let new = format!("\"{h}\"");
            rewrite_files(&dst, &["m", "mm", "c", "h"], |t| t.replace(&old4, &new).replace(&old3, &new))?;
        }
    }
    if spec.name == "NativeViewAppleSurface" {
        rewrite_files(&dst, &["m", "mm", "h"], |t| {
            t.replace("\"../component/HostInternal.h\"", "\"component/HostInternal.h\"")
        })?;
    }
    // In the monorepo `host-swift` is a separate package; the mirror unifies them, so `@retroactive`
    // on its ABI protocol conformances would be an error.
    if spec.name == "NativeViewWatchOS" || spec.name == "NativeViewWidgetsProviderApple" {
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

/// Verifies one `module CNvAbi`, all ABI headers, no relative `#include`/`#import "../`, no
/// `extern module`, and no `.unsafeFlags(` in `Package.swift`.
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
    if !cnv.join(CNV_ABI_MODULE_HOST_HEADER).is_file() || !mm.contains(CNV_ABI_MODULE_HOST_HEADER) {
        return fail(format!("verification failed: {CNV_ABI_MODULE_HOST_HEADER} missing from CNvAbi"));
    }
    let pkg = read(&stage.join("Package.swift"))
        .or_else(|_| fail("verification failed: Package.swift missing"))?;
    if pkg.contains(".unsafeFlags(") {
        return fail("verification failed: Package.swift contains .unsafeFlags(...)");
    }
    let mut cnv_defs = 0;
    let mut broken = Vec::new();
    let mut stack: Vec<PathBuf> = vec![stage.to_path_buf()];
    while let Some(dir) = stack.pop() {
        for entry in sorted_dir(&dir)? {
            let name = entry.file_name().map(|n| n.to_string_lossy().to_lowercase()).unwrap_or_default();
            if entry.is_dir() {
                stack.push(entry);
                continue;
            }
            let text_ext = matches!(
                entry.extension().and_then(|e| e.to_str()),
                Some("swift" | "h" | "hpp" | "c" | "m" | "mm" | "modulemap" | "md" | "txt") | None
            );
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
                broken.push(format!("{rel}: contains relative '../' #include/#import"));
            }
        }
    }
    if cnv_defs != 1 {
        return fail(format!("verification failed: expected 1 `module CNvAbi`, found {cnv_defs}"));
    }
    if !broken.is_empty() {
        return fail(format!("verification failed: broken header references:\n  {}", broken.join("\n  ")));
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
        "Staged NativeView SwiftPM mirror v{} -> {} ({} library products including NvRuntime binaryTarget)",
        a.version,
        a.out.display(),
        LIBRARY_PRODUCTS.len()
    );
    Ok(())
}

fn stage_all(a: &Args, stage: &Path, url: &str, checksum: &str) -> Res<()> {
    stage_cnv_abi(a.repo, stage)?;
    let specs = target_specs();
    for spec in &specs {
        stage_target(a.repo, stage, spec)?;
    }
    write(&stage.join("Package.swift"), spec::render_package_swift(url, checksum, &specs)?)?;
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
