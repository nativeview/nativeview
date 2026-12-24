//! `release check-versions`: cross-ecosystem release version parity (Cargo, npm, Gradle, pub,
//! CocoaPods). The manifest lists are shared with `release bump`.

use std::path::Path;
use std::sync::LazyLock;

use regex::Regex;

use crate::util::{is_semver, read, usage, Res};

pub const WAVE1_NPM_MANIFESTS: &[&str] = &[
    "packages/core/host-ts/package.json",
    "hosts/web-kit/package.json",
    "hosts/rn-kit/package.json",
    "hosts/nitro-ui-kit/package.json",
    "packages/tools/cli-npm/package.json",
    "packages/modules/app-scene/js/package.json",
    "packages/modules/camera/js/package.json",
    "packages/modules/canvas/js/package.json",
    "packages/modules/clipboard/js/package.json",
    "packages/modules/haptics/js/package.json",
    "packages/modules/linking/js/package.json",
    "packages/modules/system-env/js/package.json",
];

/// The Wave 1 Dart / Flutter packages (layers 0-4 of `scripts/publish-pub.sh`).
pub const WAVE1_PUB_MANIFESTS: &[&str] = &[
    "packages/core/host-dart/pubspec.yaml",
    "packages/backends/flutter/pubspec.yaml",
    "packages/modules/glass/dart/pubspec.yaml",
    "packages/modules/button/dart/pubspec.yaml",
    "packages/modules/camera/dart/pubspec.yaml",
    "packages/modules/canvas/dart/pubspec.yaml",
    "packages/modules/charts/dart/pubspec.yaml",
    "packages/modules/checkbox/dart/pubspec.yaml",
    "packages/modules/clipboard/dart/pubspec.yaml",
    "packages/modules/color-picker/dart/pubspec.yaml",
    "packages/modules/date-picker/dart/pubspec.yaml",
    "packages/modules/date-text/dart/pubspec.yaml",
    "packages/modules/filesystem/dart/pubspec.yaml",
    "packages/modules/gauge/dart/pubspec.yaml",
    "packages/modules/haptics/dart/pubspec.yaml",
    "packages/modules/image/dart/pubspec.yaml",
    "packages/modules/linking/dart/pubspec.yaml",
    "packages/modules/lottie/dart/pubspec.yaml",
    "packages/modules/media-fit/dart/pubspec.yaml",
    "packages/modules/native-component/dart/pubspec.yaml",
    "packages/modules/notifications/dart/pubspec.yaml",
    "packages/modules/particles/dart/pubspec.yaml",
    "packages/modules/progress/dart/pubspec.yaml",
    "packages/modules/secure-store/dart/pubspec.yaml",
    "packages/modules/segmented-control/dart/pubspec.yaml",
    "packages/modules/select/dart/pubspec.yaml",
    "packages/modules/shader/dart/pubspec.yaml",
    "packages/modules/share/dart/pubspec.yaml",
    "packages/modules/slider/dart/pubspec.yaml",
    "packages/modules/splash/dart/pubspec.yaml",
    "packages/modules/stepper/dart/pubspec.yaml",
    "packages/modules/svg/dart/pubspec.yaml",
    "packages/modules/system-env/dart/pubspec.yaml",
    "packages/modules/text-input/dart/pubspec.yaml",
    "packages/modules/time-picker/dart/pubspec.yaml",
    "packages/modules/toggle/dart/pubspec.yaml",
    "packages/modules/video/dart/pubspec.yaml",
    "packages/modules/webview/dart/pubspec.yaml",
    "packages/modules/glass/flutter/pubspec.yaml",
    "packages/modules/button/flutter/pubspec.yaml",
    "packages/modules/camera/flutter/pubspec.yaml",
    "packages/modules/canvas/flutter/pubspec.yaml",
    "packages/modules/charts/flutter/pubspec.yaml",
    "packages/modules/checkbox/flutter/pubspec.yaml",
    "packages/modules/clipboard/flutter/pubspec.yaml",
    "packages/modules/color-picker/flutter/pubspec.yaml",
    "packages/modules/date-picker/flutter/pubspec.yaml",
    "packages/modules/date-text/flutter/pubspec.yaml",
    "packages/modules/gauge/flutter/pubspec.yaml",
    "packages/modules/image/flutter/pubspec.yaml",
    "packages/modules/lottie/flutter/pubspec.yaml",
    "packages/modules/native-component/flutter/pubspec.yaml",
    "packages/modules/particles/flutter/pubspec.yaml",
    "packages/modules/progress/flutter/pubspec.yaml",
    "packages/modules/segmented-control/flutter/pubspec.yaml",
    "packages/modules/select/flutter/pubspec.yaml",
    "packages/modules/shader/flutter/pubspec.yaml",
    "packages/modules/slider/flutter/pubspec.yaml",
    "packages/modules/splash/flutter/pubspec.yaml",
    "packages/modules/stepper/flutter/pubspec.yaml",
    "packages/modules/svg/flutter/pubspec.yaml",
    "packages/modules/text-input/flutter/pubspec.yaml",
    "packages/modules/time-picker/flutter/pubspec.yaml",
    "packages/modules/toggle/flutter/pubspec.yaml",
    "packages/modules/video/flutter/pubspec.yaml",
    "packages/modules/webview/flutter/pubspec.yaml",
    "packages/tools/test-support/flutter/pubspec.yaml",
    "packages/packs/standard-flutter/pubspec.yaml",
];

pub const PODSPEC_MANIFESTS: &[&str] = &[
    "packages/modules/camera/flutter/darwin/nativeview_camera_flutter.podspec",
    "packages/modules/clipboard/flutter/darwin/nativeview_clipboard_flutter.podspec",
    "packages/modules/video/flutter/darwin/nativeview_video_flutter.podspec",
    "packages/modules/webview/flutter/darwin/nativeview_webview_flutter.podspec",
];
pub const GRADLE_PROPERTY_FILES: &[&str] = &["gradle/gradle.properties", "gradle.properties"];
pub const GRADLE_PUBLISH_FILES: &[&str] = &["gradle/publish-settings.gradle.kts", "gradle/publish-build.gradle.kts"];
pub const GRADLE_PUBLISH_SETTINGS: &str = "gradle/publish-settings.gradle.kts";
pub const README_SNIPPET_FILES: &[&str] = &["README.md", "packages/nativeview/README.md", "packages/nativeview/src/lib.rs"];

macro_rules! re {
    ($name:ident, $pat:expr) => {
        static $name: LazyLock<Regex> = LazyLock::new(|| Regex::new($pat).expect(stringify!($name)));
    };
}

re!(GRADLE_PROP_VERSION, r"^\s*(?:version|VERSION_NAME|nativeviewVersion)\s*=\s*([^\s#]+)\s*$");
re!(GRADLE_KTS_GET_OR_ELSE, r#"providers\.gradleProperty\("nativeviewVersion"\)\.getOrElse\("([^"]+)"\)"#);
re!(GRADLE_KTS_VERSION, r#"^\s*(?:val\s+releaseVersion\s*=|version\s*=)\s*"([^"]+)""#);
re!(GRADLE_SETTINGS_ARTIFACT, r#""(nativeview-[A-Za-z0-9-]+)"\s+to\s+"([^"]+)""#);
re!(PUBSPEC_VERSION, r"^version:\s*([^\s#]+)\s*$");
re!(PODSPEC_VERSION, r#"^\s*s\.version\s*=\s*['"]([^'"]+)['"]"#);
re!(README_NV_VERSION, r#"^(?://!\s*)?\s*nativeview\s*=\s*\{\s*version\s*=\s*"([^"]+)""#);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Status {
    Ok,
    Mismatch,
    Missing,
}

impl Status {
    fn label(self) -> &'static str {
        match self {
            Self::Ok => "OK",
            Self::Mismatch => "MISMATCH",
            Self::Missing => "MISSING",
        }
    }
}

#[derive(Debug, Clone)]
pub struct CheckResult {
    pub ecosystem: &'static str,
    pub rel_path: String,
    pub actual: Option<String>,
    pub status: Status,
}

fn trim_quotes(s: &str) -> String {
    s.trim().trim_matches('"').trim_matches('\'').to_string()
}

pub fn cargo_workspace_version(text: &str) -> Option<String> {
    let doc: toml::Table = toml::from_str(text).ok()?;
    doc.get("workspace")?.get("package")?.get("version")?.as_str().map(str::to_string)
}

pub fn package_json_version(text: &str) -> Option<String> {
    let v: serde_json::Value = serde_json::from_str(text).ok()?;
    v.get("version")?.as_str().map(str::to_string)
}

pub fn gradle_properties_version(text: &str) -> Option<String> {
    text.lines()
        .map(str::trim)
        .filter(|l| !l.is_empty() && !l.starts_with('#') && !l.starts_with('!'))
        .find_map(|l| GRADLE_PROP_VERSION.captures(l).map(|c| trim_quotes(&c[1])))
}

pub fn gradle_kts_version(text: &str) -> Option<String> {
    text.lines().map(str::trim).filter(|l| !l.is_empty() && !l.starts_with("//")).find_map(|l| {
        GRADLE_KTS_GET_OR_ELSE
            .captures(l)
            .or_else(|| GRADLE_KTS_VERSION.captures(l))
            .map(|c| c[1].trim().to_string())
    })
}

/// Project directories of the `"nativeview-<artifact>" to "<dir>"` map in the publish settings.
pub fn gradle_wave1_projects(repo: &Path) -> Vec<String> {
    let Ok(text) = read(&repo.join(GRADLE_PUBLISH_SETTINGS)) else { return Vec::new() };
    GRADLE_SETTINGS_ARTIFACT.captures_iter(&text).map(|c| c[2].to_string()).collect()
}

pub fn pubspec_version(text: &str) -> Option<String> {
    text.lines()
        .filter(|l| !l.starts_with([' ', '\t', '#']))
        .find_map(|l| PUBSPEC_VERSION.captures(l.trim_end()).map(|c| trim_quotes(&c[1])))
}

pub fn podspec_version(text: &str) -> Option<String> {
    text.lines()
        .filter(|l| !l.trim().is_empty() && !l.trim().starts_with('#'))
        .find_map(|l| PODSPEC_VERSION.captures(l).map(|c| c[1].trim().to_string()))
}

/// Extracts the exact-pinned version from a `nativeview = { version = "=<ver>", ... }` snippet.
/// Returns `Some("<ver>")` when exact-pinned (`=<ver>`), or `Some("<raw>")` (causing a mismatch
/// against `expected`) when an unpinned range such as `"0.1"` is present.
pub fn readme_install_version(text: &str) -> Option<String> {
    text.lines().find_map(|l| {
        let req = README_NV_VERSION.captures(l)?.get(1)?.as_str().trim();
        Some(req.strip_prefix('=').map_or_else(|| format!("unpinned:{req}"), str::to_string))
    })
}

type Parse = fn(&str) -> Option<String>;

struct Collector<'a> {
    repo: &'a Path,
    expected: &'a str,
    strict: bool,
    out: Vec<CheckResult>,
}

impl Collector<'_> {
    fn text(&self, rel: &str) -> Option<String> {
        read(&self.repo.join(rel)).ok()
    }

    fn push(&mut self, ecosystem: &'static str, rel: &str, actual: Option<String>, missing: bool) {
        let status = if missing {
            Status::Missing
        } else if actual.as_deref() == Some(self.expected) {
            Status::Ok
        } else {
            Status::Mismatch
        };
        self.out.push(CheckResult { ecosystem, rel_path: rel.to_string(), actual, status });
    }

    /// Present files are compared; absent ones are `MISSING` only when strict.
    fn per_file(&mut self, ecosystem: &'static str, rels: &[&str], parse: Parse) {
        for rel in rels {
            match self.text(rel) {
                Some(t) => self.push(ecosystem, rel, parse(&t), false),
                None if self.strict => self.push(ecosystem, rel, None, true),
                None => {}
            }
        }
    }
}

pub fn check_versions(repo: &Path, expected: &str, strict: bool) -> Vec<CheckResult> {
    let mut c = Collector { repo, expected, strict, out: Vec::new() };
    match c.text("Cargo.toml") {
        Some(t) => c.push("cargo", "Cargo.toml", cargo_workspace_version(&t), false),
        None => c.push("cargo", "Cargo.toml", None, true),
    }
    c.per_file("npm", WAVE1_NPM_MANIFESTS, package_json_version);
    let mut gradle_found = false;
    for (rels, parse) in [(GRADLE_PROPERTY_FILES, gradle_properties_version as Parse), (GRADLE_PUBLISH_FILES, gradle_kts_version)] {
        for rel in rels {
            if let Some(v) = c.text(rel).and_then(|t| parse(&t)) {
                gradle_found = true;
                c.push("gradle", rel, Some(v), false);
            }
        }
    }
    for dir in gradle_wave1_projects(repo) {
        let rel = format!("{dir}/build.gradle.kts");
        match c.text(&rel).map(|t| gradle_kts_version(&t)) {
            None if strict => c.push("gradle", &rel, None, true),
            Some(Some(v)) => {
                gradle_found = true;
                c.push("gradle", &rel, Some(v), false);
            }
            Some(None) if strict => c.push("gradle", &rel, None, false),
            _ => {}
        }
    }
    if strict && !gradle_found {
        c.push("gradle", "gradle.properties | gradle/publish-settings.gradle.kts", None, true);
    }
    c.per_file("pub", WAVE1_PUB_MANIFESTS, pubspec_version);
    c.per_file("podspec", PODSPEC_MANIFESTS, podspec_version);
    for rel in README_SNIPPET_FILES {
        if let Some(t) = c.text(rel) {
            c.push("docs", rel, readme_install_version(&t), false);
        }
    }
    c.out
}

pub fn format_table(results: &[CheckResult], expected: &str) -> String {
    let headers = ["Ecosystem", "Manifest", "Expected", "Actual", "Status"];
    let rows: Vec<[String; 5]> = results
        .iter()
        .map(|r| {
            [
                r.ecosystem.to_string(),
                r.rel_path.clone(),
                expected.to_string(),
                r.actual.clone().unwrap_or_else(|| "<missing>".into()),
                r.status.label().to_string(),
            ]
        })
        .collect();
    let widths: Vec<usize> = (0..5).map(|i| rows.iter().map(|r| r[i].len()).chain([headers[i].len()]).max().unwrap_or(0)).collect();
    let sep = format!("+-{}-+", widths.iter().map(|w| "-".repeat(*w)).collect::<Vec<_>>().join("-+-"));
    let line = |cells: &[&str]| {
        format!("| {} |", cells.iter().zip(&widths).map(|(c, w)| format!("{c:<w$}")).collect::<Vec<_>>().join(" | "))
    };
    let mut lines = vec![sep.clone(), line(&headers), sep.clone()];
    lines.extend(rows.iter().map(|r| line(&r.iter().map(String::as_str).collect::<Vec<_>>())));
    lines.push(sep);
    lines.join("\n")
}

/// `release check-versions`.
pub fn run(repo: &Path, version: &str, strict: bool) -> Res<()> {
    if !is_semver(version) {
        return usage(format!(
            "invalid SemVer version {version:?} (expected X.Y.Z or X.Y.Z-prerelease without leading 'v')"
        ));
    }
    let results = check_versions(repo, version, strict);
    let failures: Vec<CheckResult> = results.iter().filter(|r| r.status != Status::Ok).cloned().collect();
    if !failures.is_empty() {
        eprintln!("Version parity check FAILED for {version} ({} issue(s)):", failures.len());
        eprintln!("{}", format_table(&failures, version));
        return Err(crate::util::Fail { code: 1, msg: "version parity check failed".into() });
    }
    println!("Version parity check PASSED for {version} ({} manifest(s) verified):", results.len());
    println!("{}", format_table(&results, version));
    Ok(())
}
