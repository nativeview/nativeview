//! `release bump`: rewrites every release version and internal cross-package pin (Cargo, npm,
//! Gradle, CocoaPods, CMake, pub + changelogs) to one version, then re-runs `check-versions`.

use std::collections::BTreeSet;
use std::path::Path;
use std::sync::LazyLock;

use regex::{Captures, Regex};

use super::manifests::{
    check_versions, format_table, gradle_wave1_projects, Status, GRADLE_PROPERTY_FILES, GRADLE_PUBLISH_FILES,
    PODSPEC_MANIFESTS, README_SNIPPET_FILES, WAVE1_NPM_MANIFESTS, WAVE1_PUB_MANIFESTS,
};
use crate::util::{fail, is_semver, read, semver_core, usage, write_atomic, Fail, Res, SEMVER_CORE};

const EXTRA_PODSPEC_FILES: &[&str] =
    &["hosts/rn-kit/NativeViewReactNative.podspec", "packages/modules/camera/apple/NativeViewCameraAppleCore.podspec"];
const EXTRA_GRADLE_COORDINATE_FILES: &[&str] = &[
    "hosts/rn-kit/android/build.gradle",
    "hosts/nitro-ui-kit/android/build.gradle",
    "packages/modules/camera/flutter/android/build.gradle",
    "packages/modules/camera/flutter/android/build.gradle.kts",
];
const KIT_TS_VERSION_FILES: &[(&str, &str)] = &[
    ("hosts/rn-kit/src/index.ts", "NV_REACT_NATIVE_KIT_VERSION"),
    ("hosts/nitro-ui-kit/src/index.ts", "NV_NITRO_UI_KIT_VERSION"),
];
const KIT_HPP_VERSION_FILE: &str = "hosts/nitro-ui-kit/cpp/HybridNvRuntime.hpp";
const NPM_DEP_SECTIONS: &[&str] = &["dependencies", "optionalDependencies", "peerDependencies", "devDependencies"];

fn re(pat: &str) -> Regex {
    Regex::new(&pat.replace("{SEMVER}", SEMVER_CORE)).expect("bump regex")
}

macro_rules! re {
    ($name:ident, $pat:expr) => {
        static $name: LazyLock<Regex> = LazyLock::new(|| re($pat));
    };
}

re!(CARGO_WS_VERSION, r#"^(\s*version\s*=\s*")[^"]+(".*)$"#);
re!(CARGO_INLINE_DEP, r"^(\s*[A-Za-z0-9_-]+\s*=\s*\{)([^}]*)(\}.*)$");
re!(CARGO_INLINE_NV_KEY, r"^\s*nativeview(?:-[A-Za-z0-9_-]+)?\s*=");
re!(CARGO_INLINE_NV_PKG, r#"\bpackage\s*=\s*"nativeview(?:-[A-Za-z0-9_-]+)?""#);
re!(CARGO_INLINE_PATH, r#"\bpath\s*=\s*"[^"]+""#);
re!(CARGO_INLINE_VER, r#"(\bversion\s*=\s*")[^"]+(")"#);
re!(README_NV_DEP, r#"^((?://!\s*)?\s*nativeview\s*=\s*\{\s*version\s*=\s*")[^"]+(".*)$"#);
re!(NPM_TOP_OBJECT, r#"^  "([A-Za-z]+)": \{\s*$"#);
re!(NPM_TOP_VERSION, r#"^(  "version": ")[^"]*(".*)$"#);
re!(NPM_PIN, r#"^(    "@nativeview/[^"]+": "[\^~]?){SEMVER}(".*)$"#);
re!(GRADLE_PROP_LINE, r"^(\s*(?:version|VERSION_NAME|nativeviewVersion)\s*=\s*)[^\s#]+(\s*(?:#.*)?)$");
re!(GRADLE_KTS_RELEASE, r#"^(\s*(?:val\s+releaseVersion\s*=|version\s*=)\s*")([^"]+)(".*)$"#);
re!(GRADLE_KTS_GET_OR_ELSE, r#"(providers\.gradleProperty\("nativeviewVersion"\)\.getOrElse\("){SEMVER}("\))"#);
re!(GRADLE_KTS_TOP_VERSION, r#"^(\s*version\s*=\s*"){SEMVER}(".*)$"#);
re!(GRADLE_MAVEN_COORD, r#"(io\.github\.nativeview:nativeview-[A-Za-z0-9-]+:){SEMVER}(["'])"#);
re!(PODSPEC_VERSION, r#"^(\s*s\.version\s*=\s*)(?:'[^'"]+'|"[^'"]+")(.*)$"#);
re!(CMAKE_SET_VER, r#"^(\s*set\s*\(\s*_nv_project_version\s+")[0-9]+\.[0-9]+\.[0-9]+("\s*\).*)$"#);
re!(CMAKE_PROJECT_VER, r"^(\s*project\s*\(\s*nativeview\s+VERSION\s+)[0-9]+\.[0-9]+\.[0-9]+(\b.*)$");
re!(PUBSPEC_TOP_VERSION, r#"^(version:\s*)(['"]?)[^\s#'"]+(['"]?)(\s*(?:#.*)?)$"#);
re!(PUBSPEC_DEP, r#"^(\s+nativeview_[a-z0-9_]+:\s*)(['"]?)([\^~]?){SEMVER}(['"]?)(\s*(?:#.*)?)$"#);
re!(PUBSPEC_PUBLISH_NONE, r#"(?m)^publish_to:\s*['"]?none['"]?(?:\s*(?:#.*)?)$"#);
re!(CHANGELOG_TITLE, r"(?i)^(\s*#\s+changelog\b[^\r\n]*)(?:\r?\n)*");
re!(DART_WORKSPACE_ITEM, r"^\s*-\s+([^\s#]+)");
re!(KIT_HPP, r#"(?s)(static\s+std::string\s+getKitVersion\s*\(\s*\)\s*\{.*?\breturn\s+"){SEMVER}(";)"#);

/// Maps each line body (without its `\n` / `\r\n`) through `f`; `None` keeps the line.
fn map_lines(text: &str, mut f: impl FnMut(&str) -> Option<String>) -> String {
    let mut out = String::with_capacity(text.len());
    for line in text.split_inclusive('\n') {
        let nl = if line.ends_with("\r\n") {
            "\r\n"
        } else if line.ends_with('\n') {
            "\n"
        } else {
            ""
        };
        let body = &line[..line.len() - nl.len()];
        match f(body) {
            Some(new) => {
                out.push_str(&new);
                out.push_str(nl);
            }
            None => out.push_str(line),
        }
    }
    out
}

fn is_cargo_dep_section(h: &str) -> bool {
    matches!(h, "[workspace.dependencies]" | "[dependencies]" | "[build-dependencies]" | "[dev-dependencies]")
        || (h.starts_with("[target.")
            && [".dependencies]", ".build-dependencies]", ".dev-dependencies]"].iter().any(|s| h.ends_with(s)))
}

/// Workspace version (root only) and exact `={version}` pins on every `nativeview*` dependency
/// that also has a `path` (`publish = false` path-only deps stay versionless).
pub fn update_cargo_toml(text: &str, version: &str, is_root: bool) -> String {
    let mut section = String::new();
    map_lines(text, |body| {
        let stripped = body.trim();
        if stripped.starts_with('[') && !stripped.starts_with("[[") {
            section = stripped.split('#').next().unwrap_or("").trim().to_string();
            return None;
        }
        if is_root
            && section == "[workspace.package]"
            && let Some(c) = CARGO_WS_VERSION.captures(body)
        {
            return Some(format!("{}{version}{}", &c[1], &c[2]));
        }
        if is_cargo_dep_section(&section) {
            let c = CARGO_INLINE_DEP.captures(body)?;
            let inner = &c[2];
            let is_nv = CARGO_INLINE_NV_KEY.is_match(&c[1]) || CARGO_INLINE_NV_PKG.is_match(inner);
            if is_nv && CARGO_INLINE_PATH.is_match(inner) && CARGO_INLINE_VER.is_match(inner) {
                let new_inner = CARGO_INLINE_VER.replacen(inner, 1, |v: &Captures| format!("{}={version}{}", &v[1], &v[2]));
                return Some(format!("{}{new_inner}{}", &c[1], &c[3]));
            }
        }
        None
    })
}

/// Updates `nativeview = { version = "=<ver>", ... }` install snippets in README / crate-root docs.
pub fn update_readme_snippet(text: &str, version: &str) -> String {
    map_lines(text, |body| {
        README_NV_DEP.captures(body).map(|c| format!("{}={version}{}", &c[1], &c[2]))
    })
}

/// Top-level `version` and every `@nativeview/*` pin in the dependency sections of a 2-space
/// pretty-printed `package.json`; the rest of the file stays byte-identical.
pub fn update_package_json(text: &str, version: &str) -> Res<String> {
    let parsed: serde_json::Value = serde_json::from_str(text).map_err(|e| Fail { code: 1, msg: format!("{e}") })?;
    if !parsed.is_object() {
        return fail("package.json root must be a JSON object");
    }
    let mut section: Option<String> = None;
    let mut versioned = false;
    let out = map_lines(text, |body| {
        if let Some(c) = NPM_TOP_OBJECT.captures(body) {
            section = Some(c[1].to_string());
            return None;
        }
        if body.starts_with("  }") {
            section = None;
            return None;
        }
        match section.as_deref() {
            None if !versioned => NPM_TOP_VERSION.captures(body).map(|c| {
                versioned = true;
                format!("{}{version}{}", &c[1], &c[2])
            }),
            Some(s) if NPM_DEP_SECTIONS.contains(&s) => {
                NPM_PIN.captures(body).map(|c| format!("{}{version}{}", &c[1], &c[2]))
            }
            _ => None,
        }
    });
    let check: serde_json::Value = serde_json::from_str(&out).map_err(|e| Fail { code: 1, msg: format!("{e}") })?;
    if check.get("version").and_then(|v| v.as_str()) != Some(version) {
        return fail("package.json has no top-level \"version\" at 2-space indent");
    }
    Ok(out)
}

pub fn update_gradle_properties(text: &str, version: &str) -> String {
    map_lines(text, |body| {
        let s = body.trim();
        if s.is_empty() || s.starts_with('#') || s.starts_with('!') {
            return None;
        }
        GRADLE_PROP_LINE.captures(body).map(|c| format!("{}{version}{}", &c[1], &c[2]))
    })
}

pub fn update_gradle_kts(text: &str, version: &str) -> String {
    map_lines(text, |body| {
        if body.trim().starts_with("//") {
            return None;
        }
        let updated = GRADLE_KTS_GET_OR_ELSE.replace_all(body, |c: &Captures| format!("{}{version}{}", &c[1], &c[2]));
        if let Some(c) = GRADLE_KTS_RELEASE.captures(&updated).filter(|c| is_semver(&c[2])) {
            return Some(format!("{}{version}{}", &c[1], &c[3]));
        }
        if let Some(c) = GRADLE_KTS_TOP_VERSION.captures(&updated) {
            return Some(format!("{}{version}{}", &c[1], &c[2]));
        }
        Some(updated.into_owned())
    })
}

pub fn update_gradle_coordinates(text: &str, version: &str) -> String {
    GRADLE_MAVEN_COORD.replace_all(text, |c: &Captures| format!("{}{version}{}", &c[1], &c[2])).into_owned()
}

/// Literal `s.version = '<v>'` only; `s.version = package["version"]` stays dynamic.
pub fn update_podspec(text: &str, version: &str) -> String {
    map_lines(text, |body| {
        if body.trim().starts_with('#') {
            return None;
        }
        let c = PODSPEC_VERSION.captures(body)?;
        let quote = body[c.get(1).map_or(0, |m| m.end())..].chars().next().unwrap_or('\'');
        Some(format!("{}{quote}{version}{quote}{}", &c[1], &c[2]))
    })
}

/// CMake takes the numeric `MAJOR.MINOR.PATCH` only.
pub fn update_cmakelists(text: &str, version: &str) -> Res<String> {
    let Some(numeric) = semver_core(version) else { return fail(format!("Invalid SemVer: {version}")) };
    Ok(map_lines(text, |body| {
        if body.trim().starts_with('#') {
            return None;
        }
        CMAKE_SET_VER
            .captures(body)
            .or_else(|| CMAKE_PROJECT_VER.captures(body))
            .map(|c| format!("{}{numeric}{}", &c[1], &c[2]))
    }))
}

/// Top-level `version:` and `nativeview_*` constraints in dependency sections; prose stays.
pub fn update_pubspec(text: &str, version: &str) -> String {
    let mut in_deps = false;
    map_lines(text, |body| {
        if !body.is_empty() && !body.starts_with([' ', '\t', '#']) {
            let key = body.split(':').next().unwrap_or("").trim();
            in_deps = matches!(key, "dependencies" | "dev_dependencies" | "dependency_overrides");
            return PUBSPEC_TOP_VERSION.captures(body).map(|c| format!("{}{}{version}{}{}", &c[1], &c[2], &c[3], &c[4]));
        }
        if !in_deps || body.trim_start().starts_with('#') {
            return None;
        }
        let c = PUBSPEC_DEP.captures(body).filter(|c| c[2] == c[4])?;
        Some(format!("{}{}{}{version}{}{}", &c[1], &c[2], &c[3], &c[4], &c[5]))
    })
}

fn is_publishable_pubspec(text: &str) -> bool {
    !PUBSPEC_PUBLISH_NONE.is_match(text)
}

/// Prepends `## <version>` once (after a `# Changelog` title), unless the heading exists.
pub fn update_pub_changelog(text: &str, version: &str) -> String {
    let heading = Regex::new(&format!(r"(?m)^##[ \t]+\[?{}\]?(?:[ \t]*$|[ \t]+)", regex::escape(version))).expect("heading");
    if heading.is_match(text) {
        return text.to_string();
    }
    let entry = format!("## {version}\n\n- Release {version}.\n\n");
    if text.trim().is_empty() {
        return format!("## {version}\n\n- Release {version}.\n");
    }
    if let Some(c) = CHANGELOG_TITLE.captures(text) {
        let header = &c[1];
        let rest = &text[c.get(0).map_or(0, |m| m.end())..];
        if rest.is_empty() {
            return format!("{header}\n\n## {version}\n\n- Release {version}.\n");
        }
        return format!("{header}\n\n{entry}{rest}");
    }
    format!("{entry}{}", text.trim_start_matches(['\r', '\n']))
}

pub fn update_kit_ts_const(text: &str, name: &str, version: &str) -> String {
    let pat = Regex::new(&format!(
        r#"(?m)^(\s*export\s+const\s+{}\s*=\s*)(['"]){SEMVER_CORE}(['"])(;\s*)$"#,
        regex::escape(name)
    ))
    .expect("kit ts regex");
    pat.replace_all(text, |c: &Captures| {
        if c[2] == c[3] {
            format!("{}{}{version}{}{}", &c[1], &c[2], &c[3], &c[4])
        } else {
            c[0].to_string()
        }
    })
    .into_owned()
}

pub fn update_kit_hpp(text: &str, version: &str) -> String {
    KIT_HPP.replacen(text, 1, |c: &Captures| format!("{}{version}{}", &c[1], &c[2])).into_owned()
}

fn cargo_members(root_toml: &str) -> Vec<String> {
    let Ok(doc) = toml::from_str::<toml::Table>(root_toml) else { return Vec::new() };
    doc.get("workspace")
        .and_then(|w| w.get("members"))
        .and_then(|m| m.as_array())
        .map(|a| a.iter().filter_map(|v| v.as_str().map(str::to_string)).collect())
        .unwrap_or_default()
}

fn dart_workspace_pubspecs(root_pubspec: &str) -> Vec<String> {
    let mut in_ws = false;
    let mut out = Vec::new();
    for raw in root_pubspec.lines() {
        if !raw.is_empty() && !raw.starts_with([' ', '\t', '#']) {
            in_ws = raw.trim() == "workspace:";
        } else if in_ws && let Some(c) = DART_WORKSPACE_ITEM.captures(raw) {
            out.push(format!("{}/pubspec.yaml", c[1].trim_matches(['\'', '"'])));
        }
    }
    out
}

#[derive(Debug)]
pub struct Planned {
    pub ecosystem: &'static str,
    pub rel_path: String,
    pub old: String,
    pub new: String,
}

impl Planned {
    pub fn changed(&self) -> bool {
        self.old != self.new
    }
}

struct Planner<'a> {
    repo: &'a Path,
    seen: BTreeSet<String>,
    plans: Vec<Planned>,
}

impl Planner<'_> {
    fn add(&mut self, eco: &'static str, rel: &str, create: bool, f: impl FnOnce(&str) -> Res<String>) -> Res<()> {
        if self.seen.contains(rel) {
            return Ok(());
        }
        let old = match read(&self.repo.join(rel)) {
            Ok(t) => t,
            Err(_) if create => String::new(),
            Err(_) => return Ok(()),
        };
        self.seen.insert(rel.to_string());
        let new = f(&old).map_err(|e| Fail { code: e.code, msg: format!("{rel}: {}", e.msg) })?;
        self.plans.push(Planned { ecosystem: eco, rel_path: rel.to_string(), old, new });
        Ok(())
    }
}

pub fn plan_updates(repo: &Path, v: &str) -> Res<Vec<Planned>> {
    let mut p = Planner { repo, seen: BTreeSet::new(), plans: Vec::new() };
    if let Ok(root) = read(&repo.join("Cargo.toml")) {
        p.add("cargo", "Cargo.toml", false, |t| Ok(update_cargo_toml(t, v, true)))?;
        for m in cargo_members(&root) {
            p.add("cargo", &format!("{m}/Cargo.toml"), false, |t| Ok(update_cargo_toml(t, v, false)))?;
        }
    }
    for rel in README_SNIPPET_FILES {
        p.add("docs", rel, false, |t| Ok(update_readme_snippet(t, v)))?;
    }
    for rel in WAVE1_NPM_MANIFESTS {
        p.add("npm", rel, false, |t| update_package_json(t, v))?;
    }
    for (rel, name) in KIT_TS_VERSION_FILES {
        p.add("npm", rel, false, |t| Ok(update_kit_ts_const(t, name, v)))?;
    }
    p.add("npm", KIT_HPP_VERSION_FILE, false, |t| Ok(update_kit_hpp(t, v)))?;
    for rel in GRADLE_PROPERTY_FILES {
        p.add("gradle", rel, false, |t| Ok(update_gradle_properties(t, v)))?;
    }
    for rel in GRADLE_PUBLISH_FILES {
        p.add("gradle", rel, false, |t| Ok(update_gradle_kts(t, v)))?;
    }
    for dir in gradle_wave1_projects(repo) {
        p.add("gradle", &format!("{dir}/build.gradle.kts"), false, |t| Ok(update_gradle_kts(t, v)))?;
    }
    for rel in EXTRA_GRADLE_COORDINATE_FILES {
        p.add("gradle", rel, false, |t| Ok(update_gradle_coordinates(t, v)))?;
    }
    for rel in PODSPEC_MANIFESTS.iter().chain(EXTRA_PODSPEC_FILES) {
        p.add("podspec", rel, false, |t| Ok(update_podspec(t, v)))?;
    }
    p.add("cmake", "CMakeLists.txt", false, |t| update_cmakelists(t, v))?;
    let mut pubs: Vec<String> = WAVE1_PUB_MANIFESTS.iter().map(|s| s.to_string()).collect();
    if let Ok(root) = read(&repo.join("pubspec.yaml")) {
        for ws in dart_workspace_pubspecs(&root) {
            if !pubs.contains(&ws) {
                pubs.push(ws);
            }
        }
    }
    for rel in &pubs {
        p.add("pub", rel, false, |t| Ok(update_pubspec(t, v)))?;
        let publishable = read(&repo.join(rel)).is_ok_and(|t| is_publishable_pubspec(&t));
        if rel.starts_with("packages/") && publishable {
            let changelog = format!("{}/CHANGELOG.md", rel.rsplit_once('/').map_or("", |(d, _)| d));
            p.add("pub", &changelog, true, |t| Ok(update_pub_changelog(t, v)))?;
        }
    }
    Ok(p.plans)
}

/// `release bump`.
pub fn run(repo: &Path, version: &str, dry_run: bool, check: bool) -> Res<()> {
    if !is_semver(version) {
        return usage(format!(
            "invalid SemVer version {version:?} (expected X.Y.Z or X.Y.Z-prerelease without leading 'v')"
        ));
    }
    let plans = plan_updates(repo, version)?;
    let changed: Vec<&Planned> = plans.iter().filter(|p| p.changed()).collect();
    let unchanged = plans.len() - changed.len();
    if check {
        if changed.is_empty() {
            println!("Version check OK for {version} ({} file(s) in sync).", plans.len());
            return Ok(());
        }
        eprintln!("Version check FAILED for {version} ({} file(s) out of sync):", changed.len());
        for p in &changed {
            eprintln!("  [{}] {}", p.ecosystem, p.rel_path);
        }
        return fail("release manifests out of sync");
    }
    if dry_run {
        println!("[dry-run] Target version {version}: {} file(s) would change, {unchanged} unchanged.", changed.len());
        for p in &changed {
            println!("  [would update] [{}] {}", p.ecosystem, p.rel_path);
        }
        return Ok(());
    }
    for p in &changed {
        write_atomic(&repo.join(&p.rel_path), &p.new)?;
    }
    let has_cargo = repo.join("Cargo.toml").is_file();
    let results: Vec<_> = check_versions(repo, version, false)
        .into_iter()
        .filter(|r| has_cargo || !(r.ecosystem == "cargo" && r.status == Status::Missing))
        .collect();
    let failures: Vec<_> = results.iter().filter(|r| r.status != Status::Ok).cloned().collect();
    if !failures.is_empty() {
        eprintln!("{}", format_table(&failures, version));
        return fail(format!("post-bump parity verification FAILED for {version} ({} issue(s))", failures.len()));
    }
    println!(
        "Bumped version to {version}: {} file(s) updated, {unchanged} unchanged ({} release manifest(s) verified).",
        changed.len(),
        results.len()
    );
    for p in &changed {
        println!("  [updated] [{}] {}", p.ecosystem, p.rel_path);
    }
    Ok(())
}
