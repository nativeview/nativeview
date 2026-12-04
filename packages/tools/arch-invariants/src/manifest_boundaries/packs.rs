//! Permanent `[INV:pack-manifest-sync]` guard (Slice M6-4b).
//!
//! Verifies that checked-in standard component packs (`packages/packs/standard-{swift,android,
//! flutter}`) stay strictly consistent between their manifests (`Package.swift`,
//! `settings.gradle.kts` + `build.gradle.kts`, `pubspec.yaml`), on-disk module leaf paths, and
//! component registration / export entrypoints (`NveStandardComponents.swift`,
//! `NveStandardAndroidComponents.kt`, `nve_standard_flutter.dart` + `standard_painters.dart`).

use std::collections::{BTreeMap, BTreeSet};
use std::sync::OnceLock;

use regex::Regex;

use crate::source_lexer::{strip_path, Strip};
use crate::{RepoIndex, Violation};

const SWIFT_PKG: &str = "packages/packs/standard-swift/Package.swift";
const SWIFT_REG: &str =
    "packages/packs/standard-swift/Sources/NveStandardSwift/NveStandardComponents.swift";

const ANDROID_BUILD: &str = "packages/packs/standard-android/build.gradle.kts";
const ANDROID_SETTINGS: &str = "packages/packs/standard-android/settings.gradle.kts";
const ANDROID_REG: &str =
    "packages/packs/standard-android/src/main/kotlin/dev/nve/compose/NveStandardAndroidComponents.kt";

const FLUTTER_PUBSPEC: &str = "packages/packs/standard-flutter/pubspec.yaml";
const FLUTTER_LIB: &str = "packages/packs/standard-flutter/lib/nve_standard_flutter.dart";
const FLUTTER_PAINTERS: &str = "packages/packs/standard-flutter/lib/src/standard_painters.dart";

/// Enforces `[INV:pack-manifest-sync]` across `packages/packs/standard-{swift,android,flutter}`.
pub fn check_pack_manifest_sync(idx: &RepoIndex) -> Vec<Violation> {
    let tracked: BTreeSet<&str> = idx.tracked.iter().map(String::as_str).collect();
    let mut violations = Vec::new();
    let read = |rel: &str, out: &mut Vec<Violation>| -> Option<String> {
        let text = idx.read_text(rel);
        if text.is_none() {
            out.push(Violation::new(
                rel,
                0,
                rel,
                "Missing required standard-pack manifest/entrypoint ([INV:pack-manifest-sync])",
            ));
        }
        text
    };

    if let (Some(pkg), Some(reg)) = (read(SWIFT_PKG, &mut violations), read(SWIFT_REG, &mut violations)) {
        validate_swift_pack(&pkg, &reg, &tracked, &mut violations);
    }
    if let (Some(build), Some(settings), Some(reg)) = (
        read(ANDROID_BUILD, &mut violations),
        read(ANDROID_SETTINGS, &mut violations),
        read(ANDROID_REG, &mut violations),
    ) {
        validate_android_pack(&build, &settings, &reg, &tracked, &mut violations);
    }
    if let (Some(pubspec), Some(lib), Some(painters)) = (
        read(FLUTTER_PUBSPEC, &mut violations),
        read(FLUTTER_LIB, &mut violations),
        read(FLUTTER_PAINTERS, &mut violations),
    ) {
        validate_flutter_pack(&pubspec, &lib, &painters, &tracked, &mut violations);
    }

    violations
}

/// Normalizes component stems for matching (e.g. `Charts` / `Chart` -> `chart`, `date-text` /
/// `date_text` / `DateText` -> `datetext`).
fn normalize_stem(raw: &str) -> String {
    let mut s: String = raw
        .chars()
        .filter(|c| c.is_ascii_alphanumeric())
        .map(|c| c.to_ascii_lowercase())
        .collect();
    if s.ends_with('s') && s != "progress" && s != "canvas" && s != "haptics" {
        s.pop();
    }
    s
}

fn quoted_strings(src: &str) -> Vec<String> {
    static RE: OnceLock<Regex> = OnceLock::new();
    let re = RE.get_or_init(|| Regex::new(r#""([^"]+)""#).expect("quoted regex"));
    re.captures_iter(src).map(|c| c[1].to_string()).collect()
}

fn extract_bracket_block<'a>(src: &'a str, marker: &str) -> Option<&'a str> {
    let start = src.find(marker)?;
    let rest = &src[start..];
    let eq = rest.find('=')?;
    let rest = &rest[eq + 1..];
    let open = rest.find('[')?;
    let mut depth = 0usize;
    for (idx, ch) in rest[open..].char_indices() {
        match ch {
            '[' => depth += 1,
            ']' => {
                depth -= 1;
                if depth == 0 {
                    return Some(&rest[open + 1..open + idx]);
                }
            }
            _ => {}
        }
    }
    None
}

/// Validates `packages/packs/standard-swift` (`Package.swift` <-> `NveStandardComponents.swift`).
pub fn validate_swift_pack(
    package_swift: &str,
    reg_swift: &str,
    tracked: &BTreeSet<&str>,
    out: &mut Vec<Violation>,
) {
    let pkg_code = strip_path(SWIFT_PKG, package_swift, Strip::Comments)
        .unwrap_or_else(|| package_swift.to_string());
    let reg_code = strip_path(SWIFT_REG, reg_swift, Strip::Comments)
        .unwrap_or_else(|| reg_swift.to_string());

    let mut declared_modules = BTreeSet::new();
    for marker in ["let osModules =", "let visualModules ="] {
        if let Some(block) = extract_bracket_block(&pkg_code, marker) {
            declared_modules.extend(quoted_strings(block));
        }
    }
    static DIRECT_PKG_RE: OnceLock<Regex> = OnceLock::new();
    let direct_re = DIRECT_PKG_RE
        .get_or_init(|| Regex::new(r#"\.package\(\s*path:\s*"\.\./\.\./modules/([^"/]+)""#).expect("re"));
    for cap in direct_re.captures_iter(&pkg_code) {
        let name = &cap[1];
        if !name.contains("\\(") {
            declared_modules.insert(name.to_string());
        }
    }
    if declared_modules.is_empty() {
        out.push(Violation::new(
            SWIFT_PKG,
            0,
            SWIFT_PKG,
            "No module dependencies found in standard-swift Package.swift ([INV:pack-manifest-sync])",
        ));
    }
    for cap in &declared_modules {
        let expected = format!("packages/modules/{cap}/Package.swift");
        if !tracked.contains(expected.as_str()) {
            out.push(Violation::new(
                SWIFT_PKG,
                0,
                cap,
                format!("Declared Swift module `{cap}` missing `{expected}` ([INV:pack-manifest-sync])"),
            ));
        }
    }

    static PROD_RE: OnceLock<Regex> = OnceLock::new();
    let prod_re = PROD_RE.get_or_init(|| {
        Regex::new(r#"\.product\(\s*name:\s*"([^"]+)"\s*,\s*package:\s*"([^"]+)"\s*\)"#)
            .expect("product regex")
    });
    let mut swiftui_products: BTreeMap<String, String> = BTreeMap::new();
    if let Some(block) = extract_bracket_block(&pkg_code, "let sharedTargetDeps") {
        for cap in prod_re.captures_iter(block) {
            let prod = cap[1].to_string();
            let pkg = cap[2].to_string();
            if prod.starts_with("Nve") && prod.ends_with("SwiftUI") && pkg != "swiftui" {
                if !declared_modules.contains(&pkg) {
                    out.push(Violation::new(
                        SWIFT_PKG,
                        0,
                        &prod,
                        format!("sharedTargetDeps product `{prod}` references undeclared package `{pkg}` ([INV:pack-manifest-sync])"),
                    ));
                }
                swiftui_products.insert(prod, pkg);
            }
        }
    }

    static IMPORT_RE: OnceLock<Regex> = OnceLock::new();
    let import_re = IMPORT_RE.get_or_init(|| Regex::new(r"(?m)^\s*import\s+(Nve\w+SwiftUI)\b").expect("re"));
    let mut imported_swiftui = BTreeSet::new();
    for cap in import_re.captures_iter(&reg_code) {
        let name = cap[1].to_string();
        if name != "NveSwiftUI" {
            imported_swiftui.insert(name);
        }
    }

    static COMP_RE: OnceLock<Regex> = OnceLock::new();
    let comp_re = COMP_RE
        .get_or_init(|| Regex::new(r"\bNve([A-Za-z0-9]+?)(?:Paint|Overlay)Component\(").expect("re"));
    let registered_stems: BTreeSet<String> = comp_re
        .captures_iter(&reg_code)
        .map(|c| normalize_stem(&c[1]))
        .collect();

    for prod in swiftui_products.keys() {
        if !imported_swiftui.contains(prod) {
            out.push(Violation::new(
                SWIFT_REG,
                0,
                prod,
                format!("Declared SwiftUI component dependency `{prod}` is not imported in NveStandardComponents.swift ([INV:pack-manifest-sync])"),
            ));
        }
        let stem = prod
            .strip_prefix("Nve")
            .and_then(|s| s.strip_suffix("SwiftUI"))
            .unwrap_or(prod);
        if !registered_stems.contains(&normalize_stem(stem)) {
            out.push(Violation::new(
                SWIFT_REG,
                0,
                prod,
                format!("Declared SwiftUI component dependency `{prod}` is not registered in NveStandardComponents.register(on:) ([INV:pack-manifest-sync])"),
            ));
        }
    }
    for imp in &imported_swiftui {
        if !swiftui_products.contains_key(imp) {
            out.push(Violation::new(
                SWIFT_REG,
                0,
                imp,
                format!("Imported `{imp}` in NveStandardComponents.swift is missing from Package.swift sharedTargetDeps ([INV:pack-manifest-sync])"),
            ));
        }
    }
    let declared_stems: BTreeSet<String> = swiftui_products
        .keys()
        .map(|p| {
            normalize_stem(
                p.strip_prefix("Nve")
                    .and_then(|s| s.strip_suffix("SwiftUI"))
                    .unwrap_or(p),
            )
        })
        .collect();
    for stem in &registered_stems {
        if !declared_stems.contains(stem) {
            out.push(Violation::new(
                SWIFT_REG,
                0,
                stem,
                format!("Registered SwiftUI component stem `{stem}` has no matching product in Package.swift ([INV:pack-manifest-sync])"),
            ));
        }
    }
}

/// Validates `packages/packs/standard-android` (`settings.gradle.kts` + `build.gradle.kts` <->
/// `NveStandardAndroidComponents.kt`).
pub fn validate_android_pack(
    build_gradle: &str,
    settings_gradle: &str,
    reg_kt: &str,
    tracked: &BTreeSet<&str>,
    out: &mut Vec<Violation>,
) {
    let build_code = strip_path(ANDROID_BUILD, build_gradle, Strip::Comments)
        .unwrap_or_else(|| build_gradle.to_string());
    let settings_code = strip_path(ANDROID_SETTINGS, settings_gradle, Strip::Comments)
        .unwrap_or_else(|| settings_gradle.to_string());
    let reg_code = strip_path(ANDROID_REG, reg_kt, Strip::Comments)
        .unwrap_or_else(|| reg_kt.to_string());

    static INC_RE: OnceLock<Regex> = OnceLock::new();
    let inc_re = INC_RE.get_or_init(|| {
        Regex::new(r#"includeBuild\("\.\./\.\./modules/([^"]+)"\)\s*\{\s*name\s*=\s*"([^"]+)"\s*\}"#)
            .expect("includeBuild regex")
    });
    let mut included_modules: BTreeMap<String, String> = BTreeMap::new();
    for cap in inc_re.captures_iter(&settings_code) {
        let rel_mod = cap[1].to_string();
        let artifact = cap[2].to_string();
        let kts = format!("packages/modules/{rel_mod}/build.gradle.kts");
        let groovy = format!("packages/modules/{rel_mod}/build.gradle");
        if !tracked.contains(kts.as_str()) && !tracked.contains(groovy.as_str()) {
            out.push(Violation::new(
                ANDROID_SETTINGS,
                0,
                &artifact,
                format!("includeBuild module `{rel_mod}` missing `{kts}` ([INV:pack-manifest-sync])"),
            ));
        }
        included_modules.insert(artifact, rel_mod);
    }

    static API_RE: OnceLock<Regex> = OnceLock::new();
    let api_re = API_RE.get_or_init(|| Regex::new(r#"api\("dev\.nve:([^"]+)"\)"#).expect("api re"));
    let mut api_modules = BTreeSet::new();
    for cap in api_re.captures_iter(&build_code) {
        let art = cap[1].to_string();
        if matches!(art.as_str(), "nve-host-java" | "nve-backend-android" | "nve-backend-compose") {
            continue;
        }
        api_modules.insert(art);
    }

    for art in &api_modules {
        if !included_modules.contains_key(art) {
            out.push(Violation::new(
                ANDROID_BUILD,
                0,
                art,
                format!("Declared `api(\"dev.nve:{art}\")` missing matching `includeBuild` in settings.gradle.kts ([INV:pack-manifest-sync])"),
            ));
        }
    }
    for art in included_modules.keys() {
        if !api_modules.contains(art) {
            out.push(Violation::new(
                ANDROID_SETTINGS,
                0,
                art,
                format!("Included module `{art}` in settings.gradle.kts is not declared via `api(...)` in build.gradle.kts ([INV:pack-manifest-sync])"),
            ));
        }
    }

    let compose_caps: BTreeSet<String> = api_modules
        .iter()
        .filter_map(|a| a.strip_prefix("nve-").and_then(|s| s.strip_suffix("-compose")))
        .map(str::to_string)
        .collect();
    for cap in &compose_caps {
        let android_art = format!("nve-{cap}-android");
        if !api_modules.contains(&android_art) {
            out.push(Violation::new(
                ANDROID_BUILD,
                0,
                &android_art,
                format!("Compose component `nve-{cap}-compose` is missing paired `{android_art}` in build.gradle.kts ([INV:pack-manifest-sync])"),
            ));
        }
    }

    static COMPOSE_COMP_RE: OnceLock<Regex> = OnceLock::new();
    static ANDROID_COMP_RE: OnceLock<Regex> = OnceLock::new();
    let compose_re = COMPOSE_COMP_RE
        .get_or_init(|| Regex::new(r"\bNve([A-Za-z0-9]+)ComposeComponent\(").expect("re"));
    let android_re = ANDROID_COMP_RE
        .get_or_init(|| Regex::new(r"\bNve([A-Za-z0-9]+)AndroidComponent\(").expect("re"));

    let reg_compose: BTreeSet<String> = compose_re
        .captures_iter(&reg_code)
        .map(|c| normalize_stem(&c[1]))
        .collect();
    let reg_android: BTreeSet<String> = android_re
        .captures_iter(&reg_code)
        .map(|c| normalize_stem(&c[1]))
        .collect();
    let declared_stems: BTreeSet<String> = compose_caps.iter().map(|c| normalize_stem(c)).collect();

    for cap in &compose_caps {
        let stem = normalize_stem(cap);
        if !reg_compose.contains(&stem) {
            out.push(Violation::new(
                ANDROID_REG,
                0,
                cap,
                format!("Declared `nve-{cap}-compose` is not registered in NveStandardAndroidComponents.composeRegistry() ([INV:pack-manifest-sync])"),
            ));
        }
        if !reg_android.contains(&stem) {
            out.push(Violation::new(
                ANDROID_REG,
                0,
                cap,
                format!("Declared `nve-{cap}-android` is not registered in NveStandardAndroidComponents.androidRegistry() ([INV:pack-manifest-sync])"),
            ));
        }
    }
    for stem in &reg_compose {
        if !declared_stems.contains(stem) {
            out.push(Violation::new(
                ANDROID_REG,
                0,
                stem,
                format!("Registered Compose component `{stem}` has no `nve-*-compose` dependency in build.gradle.kts ([INV:pack-manifest-sync])"),
            ));
        }
    }
    for stem in &reg_android {
        if !declared_stems.contains(stem) {
            out.push(Violation::new(
                ANDROID_REG,
                0,
                stem,
                format!("Registered Android component `{stem}` has no matching `nve-*-compose`/`nve-*-android` dependency in build.gradle.kts ([INV:pack-manifest-sync])"),
            ));
        }
    }
}

/// Validates `packages/packs/standard-flutter` (`pubspec.yaml` <-> `nve_standard_flutter.dart` +
/// `standard_painters.dart`).
pub fn validate_flutter_pack(
    pubspec: &str,
    lib_dart: &str,
    painters_dart: &str,
    tracked: &BTreeSet<&str>,
    out: &mut Vec<Violation>,
) {
    let mut deps: BTreeMap<String, String> = BTreeMap::new();
    let mut in_deps = false;
    let mut current_pkg: Option<String> = None;
    for raw_line in pubspec.lines() {
        let line = raw_line.split('#').next().unwrap_or("");
        if line.trim().is_empty() {
            continue;
        }
        let indent = line.len() - line.trim_start().len();
        let trimmed = line.trim();
        if indent == 0 {
            in_deps = trimmed == "dependencies:";
            current_pkg = None;
            continue;
        }
        if !in_deps {
            continue;
        }
        if indent == 2 && trimmed.ends_with(':') {
            current_pkg = Some(trimmed.trim_end_matches(':').to_string());
        } else if indent >= 4
            && let Some(path) = trimmed.strip_prefix("path:")
            && let Some(ref pkg) = current_pkg
        {
            let path = path.trim().trim_matches(|c| c == '"' || c == '\'');
            if let Some(rest) = path.strip_prefix("../../modules/") {
                let target = format!("packages/modules/{rest}/pubspec.yaml");
                if !tracked.contains(target.as_str()) {
                    out.push(Violation::new(
                        FLUTTER_PUBSPEC,
                        0,
                        pkg,
                        format!("Declared Flutter module dependency `{pkg}` missing `{target}` ([INV:pack-manifest-sync])"),
                    ));
                }
                deps.insert(pkg.clone(), rest.to_string());
            }
        }
    }

    let lib_code = strip_path(FLUTTER_LIB, lib_dart, Strip::Comments)
        .unwrap_or_else(|| lib_dart.to_string());
    let painters_code = strip_path(FLUTTER_PAINTERS, painters_dart, Strip::Comments)
        .unwrap_or_else(|| painters_dart.to_string());

    static EXPORT_RE: OnceLock<Regex> = OnceLock::new();
    let export_re = EXPORT_RE
        .get_or_init(|| Regex::new(r#"export\s+['"]package:(nve_[a-z0-9_]+)/"#).expect("re"));
    let exported: BTreeSet<String> = export_re
        .captures_iter(&lib_code)
        .map(|c| c[1].to_string())
        .filter(|p| p != "nve_flutter" && p != "nve_host")
        .collect();

    for pkg in deps.keys() {
        if !exported.contains(pkg) {
            out.push(Violation::new(
                FLUTTER_LIB,
                0,
                pkg,
                format!("Declared pubspec.yaml module `{pkg}` is not re-exported by nve_standard_flutter.dart ([INV:pack-manifest-sync])"),
            ));
        }
    }
    for pkg in &exported {
        if !deps.contains_key(pkg) {
            out.push(Violation::new(
                FLUTTER_LIB,
                0,
                pkg,
                format!("Re-exported `{pkg}` in nve_standard_flutter.dart is missing from pubspec.yaml dependencies ([INV:pack-manifest-sync])"),
            ));
        }
    }

    static FLUTTER_IMP_RE: OnceLock<Regex> = OnceLock::new();
    let imp_re = FLUTTER_IMP_RE
        .get_or_init(|| Regex::new(r#"import\s+['"]package:(nve_[a-z0-9_]+_flutter)/"#).expect("re"));
    let imported_painters: BTreeSet<String> = imp_re
        .captures_iter(&painters_code)
        .map(|c| c[1].to_string())
        .filter(|p| p != "nve_flutter")
        .collect();

    static PAINTER_REG_RE: OnceLock<Regex> = OnceLock::new();
    let reg_re = PAINTER_REG_RE.get_or_init(|| {
        Regex::new(r"\bNve([A-Za-z0-9]+?)(?:TablePainter|TableLayerPainter|FlutterOverlay)\(")
            .expect("re")
    });
    let registered_stems: BTreeSet<String> = reg_re
        .captures_iter(&painters_code)
        .map(|c| normalize_stem(&c[1]))
        .collect();

    let component_pkgs: BTreeSet<&String> = deps
        .keys()
        .filter(|p| p.ends_with("_flutter"))
        .collect();
    for pkg in &component_pkgs {
        if !imported_painters.contains(*pkg) {
            out.push(Violation::new(
                FLUTTER_PAINTERS,
                0,
                *pkg,
                format!("Declared component `{pkg}` is not imported in standard_painters.dart ([INV:pack-manifest-sync])"),
            ));
        }
        let stem = pkg
            .strip_prefix("nve_")
            .and_then(|s| s.strip_suffix("_flutter"))
            .unwrap_or(pkg);
        if !registered_stems.contains(&normalize_stem(stem)) {
            out.push(Violation::new(
                FLUTTER_PAINTERS,
                0,
                *pkg,
                format!("Declared component `{pkg}` is not registered in standard_painters.dart ([INV:pack-manifest-sync])"),
            ));
        }
    }
    for pkg in &imported_painters {
        if !deps.contains_key(pkg) {
            out.push(Violation::new(
                FLUTTER_PAINTERS,
                0,
                pkg,
                format!("Imported `{pkg}` in standard_painters.dart is missing from pubspec.yaml ([INV:pack-manifest-sync])"),
            ));
        }
    }
    let declared_stems: BTreeSet<String> = component_pkgs
        .iter()
        .map(|p| {
            normalize_stem(
                p.strip_prefix("nve_")
                    .and_then(|s| s.strip_suffix("_flutter"))
                    .unwrap_or(p),
            )
        })
        .collect();
    for stem in &registered_stems {
        if !declared_stems.contains(stem) {
            out.push(Violation::new(
                FLUTTER_PAINTERS,
                0,
                stem,
                format!("Registered Flutter painter/overlay stem `{stem}` has no `nve_*_flutter` dependency in pubspec.yaml ([INV:pack-manifest-sync])"),
            ));
        }
    }
}

#[cfg(test)]
#[path = "packs_tests.rs"]
mod tests;
