//! Permanent `[INV:pack-manifest-sync]` guard (Slice M6-4b).
//!
//! Verifies that checked-in standard component packs (`packages/packs/standard-{swift,android,
//! flutter}`) stay strictly consistent between their manifests (`Package.swift`,
//! `settings.gradle.kts` + `build.gradle.kts`, `pubspec.yaml`), on-disk module leaf paths, and
//! component registration / export entrypoints (`Components.swift`,
//! `NvStandardAndroidComponents.kt`, `nativeview_standard_flutter.dart` + `painters.dart`),
//! and that no unguarded pack directory exists under `packages/packs/`.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::OnceLock;

use regex::Regex;

use crate::source_lexer::{strip_path, Strip};
use crate::{RepoIndex, Violation};

/// Pack directories under `packages/packs/` covered by `[INV:pack-manifest-sync]`.
pub const GUARDED_PACK_DIRS: &[&str] = &["standard-swift", "standard-android", "standard-flutter"];

const SWIFT_PKG: &str = "packages/packs/standard-swift/Package.swift";
const SWIFT_REG: &str =
    "packages/packs/standard-swift/Sources/NativeViewStandardSwift/Components.swift";

const ANDROID_BUILD: &str = "packages/packs/standard-android/build.gradle.kts";
const ANDROID_SETTINGS: &str = "packages/packs/standard-android/settings.gradle.kts";
const ANDROID_REG: &str =
    "packages/packs/standard-android/src/main/kotlin/io/github/nativeview/compose/NvStandardAndroidComponents.kt";

const FLUTTER_PUBSPEC: &str = "packages/packs/standard-flutter/pubspec.yaml";
const FLUTTER_LIB: &str = "packages/packs/standard-flutter/lib/nativeview_standard_flutter.dart";
const FLUTTER_PAINTERS: &str = "packages/packs/standard-flutter/lib/src/painters.dart";

fn push_sync(out: &mut Vec<Violation>, path: &str, snippet: &str, msg: impl Into<String>) {
    out.push(Violation::new(path, 0, snippet, format!("{} ([INV:pack-manifest-sync])", msg.into())));
}

fn require_non_empty(empty: bool, path: &str, section: &str, out: &mut Vec<Violation>) {
    if empty {
        push_sync(out, path, section, format!("Parsed empty `{section}` section in `{path}` — check manifest formatting/parser"));
    }
}

/// Validates that every directory under `packages/packs/` is listed in [`GUARDED_PACK_DIRS`].
pub fn validate_guarded_pack_dirs(dirs: &[String], out: &mut Vec<Violation>) {
    require_non_empty(dirs.is_empty(), "packages/packs", "packages/packs", out);
    for dir in dirs {
        if !GUARDED_PACK_DIRS.contains(&dir.as_str()) {
            push_sync(
                out,
                &format!("packages/packs/{dir}"),
                dir,
                format!("Unguarded pack directory `packages/packs/{dir}` must be validated by check_pack_manifest_sync"),
            );
        }
    }
}

/// Enforces `[INV:pack-manifest-sync]` across `packages/packs/*`.
pub fn check_pack_manifest_sync(idx: &RepoIndex) -> Vec<Violation> {
    let tracked: BTreeSet<&str> = idx.tracked.iter().map(String::as_str).collect();
    let mut violations = Vec::new();
    validate_guarded_pack_dirs(&idx.dirs_in("packages/packs"), &mut violations);

    let read = |rel: &str, out: &mut Vec<Violation>| -> Option<String> {
        let text = idx.read_text(rel);
        if text.is_none() {
            push_sync(out, rel, rel, "Missing required standard-pack manifest/entrypoint");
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
/// `date_text` / `DateText` -> `datetext`, companion stems `Pressable` -> `button`,
/// `GpuSurface` -> `gpucanvas`, `VideoPlayer` -> `video`).
fn normalize_stem(raw: &str) -> String {
    let mut s: String = raw
        .chars()
        .filter(|c| c.is_ascii_alphanumeric())
        .map(|c| c.to_ascii_lowercase())
        .collect();
    if s.ends_with('s') && !s.ends_with("canvas") && s != "progress" && s != "haptics" {
        s.pop();
    }
    match s.as_str() {
        "pressable" => "button".to_string(),
        "gpusurface" => "gpucanvas".to_string(),
        "videoplayer" => "video".to_string(),
        _ => s,
    }
}

fn quoted_strings(src: &str) -> Vec<String> {
    static RE: OnceLock<Regex> = OnceLock::new();
    let re = RE.get_or_init(|| Regex::new(r#""([^"]+)""#).expect("quoted regex"));
    re.captures_iter(src).map(|c| c[1].to_string()).collect()
}

fn extract_bracket_block_with_tail<'a>(src: &'a str, marker: &str) -> Option<(&'a str, &'a str)> {
    let rest = &src[src.find(marker)?..];
    let rest = &rest[rest.find('=')? + 1..];
    let open = rest.find('[')?;
    let mut depth = 0usize;
    for (idx, ch) in rest[open..].char_indices() {
        match ch {
            '[' => depth += 1,
            ']' => {
                depth -= 1;
                if depth == 0 {
                    return Some((&rest[open + 1..open + idx], &rest[open + idx + 1..]));
                }
            }
            _ => {}
        }
    }
    None
}

fn extract_bracket_block<'a>(src: &'a str, marker: &str) -> Option<&'a str> {
    extract_bracket_block_with_tail(src, marker).map(|(block, _)| block)
}

fn visual_products_map_tail(tail: &str, expected_suffix: &str, target: &str, out: &mut Vec<Violation>) -> bool {
    static TAIL_RE: OnceLock<Regex> = OnceLock::new();
    static PROD_RE: OnceLock<Regex> = OnceLock::new();
    let tail_re = TAIL_RE.get_or_init(|| {
        Regex::new(r#"^\s*\+\s*(?:watchosVisualProducts|\(\s*watchosVisualProducts\s*\+\s*appleOnlyVisualProducts\s*\))\.map\s*\{([^}]*)\}"#)
            .expect("tail re")
    });
    let prod_re = PROD_RE.get_or_init(|| {
        Regex::new(r#"^\s*\.product\(\s*name:\s*"NativeView\\\(\$0\.0\)([A-Za-z0-9_]+)"\s*,\s*package:\s*\$0\.1\s*\)\s*$"#)
            .expect("map prod re")
    });
    let Some(cap) = tail_re.captures(tail) else { return false };
    match prod_re.captures(&cap[1]) {
        Some(p) if &p[1] == expected_suffix => true,
        _ => {
            push_sync(out, SWIFT_PKG, target, format!("{target} `+ ...VisualProducts.map` must map `NativeView\\($0.0){expected_suffix}`"));
            false
        }
    }
}

/// Validates `packages/packs/standard-swift` (`Package.swift` <-> `Components.swift`).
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

    let os_modules: BTreeSet<String> = extract_bracket_block(&pkg_code, "let osModules")
        .map(|b| quoted_strings(b).into_iter().collect())
        .unwrap_or_default();
    let visual_modules: BTreeSet<String> = extract_bracket_block(&pkg_code, "let visualModules")
        .map(|b| quoted_strings(b).into_iter().collect())
        .unwrap_or_default();
    require_non_empty(os_modules.is_empty(), SWIFT_PKG, "os_modules", out);
    require_non_empty(visual_modules.is_empty(), SWIFT_PKG, "visual_modules", out);

    let mut declared_modules: BTreeSet<String> =
        os_modules.iter().chain(visual_modules.iter()).cloned().collect();
    let mut non_module_pkgs = BTreeSet::new();

    static ANY_PKG_RE: OnceLock<Regex> = OnceLock::new();
    let any_pkg_re = ANY_PKG_RE
        .get_or_init(|| Regex::new(r#"\.package\(\s*path:\s*"([^"]+)""#).expect("pkg path re"));
    for cap in any_pkg_re.captures_iter(&pkg_code) {
        let path = &cap[1];
        if path.contains("\\(") {
            continue;
        }
        if let Some(rest) = path.strip_prefix("../../modules/") {
            if let Some(name) = rest.split('/').next().filter(|s| !s.is_empty()) {
                declared_modules.insert(name.to_string());
            }
        } else if let Some(pkg) = path.trim_end_matches('/').rsplit('/').next().filter(|s| !s.is_empty()) {
            non_module_pkgs.insert(pkg.to_string());
        }
    }
    for cap in &declared_modules {
        let expected = format!("packages/modules/{cap}/Package.swift");
        if !tracked.contains(expected.as_str()) {
            push_sync(out, SWIFT_PKG, cap, format!("Declared Swift module `{cap}` missing `{expected}`"));
        }
    }

    static PROD_RE: OnceLock<Regex> = OnceLock::new();
    let prod_re = PROD_RE.get_or_init(|| {
        Regex::new(r#"\.product\(\s*name:\s*"([^"]+)"\s*,\s*package:\s*"([^"]+)"\s*\)"#)
            .expect("product regex")
    });
    static TUPLE_RE: OnceLock<Regex> = OnceLock::new();
    let tuple_re = TUPLE_RE.get_or_init(|| {
        Regex::new(r#"\(\s*"([^"]+)"\s*,\s*"([^"]+)"\s*\)"#).expect("tuple regex")
    });
    let mut watchos_product_pairs: Vec<(String, String)> = Vec::new();
    if let Some(block) = extract_bracket_block(&pkg_code, "let watchosVisualProducts") {
        for cap in tuple_re.captures_iter(block) {
            watchos_product_pairs.push((cap[1].to_string(), cap[2].to_string()));
        }
    }
    let mut apple_only_product_pairs: Vec<(String, String)> = Vec::new();
    if let Some(block) = extract_bracket_block(&pkg_code, "let appleOnlyVisualProducts") {
        for cap in tuple_re.captures_iter(block) {
            apple_only_product_pairs.push((cap[1].to_string(), cap[2].to_string()));
        }
    }
    let mut watchos_products: BTreeMap<String, String> = BTreeMap::new();
    let mut shared_dep_pkgs = BTreeSet::new();
    if let Some((block, tail)) = extract_bracket_block_with_tail(&pkg_code, "let sharedTargetDeps") {
        for cap in prod_re.captures_iter(block) {
            let (prod, pkg) = (cap[1].to_string(), cap[2].to_string());
            if !declared_modules.contains(&pkg) && !non_module_pkgs.contains(&pkg) {
                push_sync(out, SWIFT_PKG, &prod, format!("sharedTargetDeps product `{prod}` references undeclared package `{pkg}`"));
            }
            shared_dep_pkgs.insert(pkg.clone());
            if prod.starts_with("NativeView") && prod.ends_with("WatchOS") && pkg != "watchos" {
                watchos_products.insert(prod, pkg);
            }
        }
        if visual_products_map_tail(tail, "WatchOS", "sharedTargetDeps", out) {
            for (name, pkg) in &watchos_product_pairs {
                let prod = format!("NativeView{name}WatchOS");
                if !declared_modules.contains(pkg) && !non_module_pkgs.contains(pkg) {
                    push_sync(out, SWIFT_PKG, &prod, format!("watchosVisualProducts entry `{prod}` references undeclared package `{pkg}`"));
                }
                shared_dep_pkgs.insert(pkg.clone());
                watchos_products.insert(prod, pkg.clone());
            }
        }
    }
    require_non_empty(watchos_products.is_empty(), SWIFT_PKG, "watchos_products", out);

    let mut test_visual_pkgs = BTreeSet::new();
    if let Some((block, tail)) = extract_bracket_block_with_tail(&pkg_code, "let testOnlyVisualAppleDeps") {
        for cap in prod_re.captures_iter(block) {
            let (prod, pkg) = (cap[1].to_string(), cap[2].to_string());
            if !declared_modules.contains(&pkg) && !non_module_pkgs.contains(&pkg) {
                push_sync(out, SWIFT_PKG, &prod, format!("testOnlyVisualAppleDeps product `{prod}` references undeclared package `{pkg}`"));
            }
            test_visual_pkgs.insert(pkg);
        }
        if visual_products_map_tail(tail, "Apple", "testOnlyVisualAppleDeps", out) {
            for (name, pkg) in watchos_product_pairs.iter().chain(apple_only_product_pairs.iter()) {
                if !declared_modules.contains(pkg) && !non_module_pkgs.contains(pkg) {
                    let prod = format!("NativeView{name}Apple");
                    push_sync(out, SWIFT_PKG, &prod, format!("visualProducts entry `{prod}` references undeclared package `{pkg}`"));
                }
                test_visual_pkgs.insert(pkg.clone());
            }
        }
    }
    require_non_empty(test_visual_pkgs.is_empty(), SWIFT_PKG, "testOnlyVisualAppleDeps", out);

    for cap in &os_modules {
        if !shared_dep_pkgs.contains(cap) {
            push_sync(out, SWIFT_PKG, cap, format!("Declared osModules entry `{cap}` has no .product(..., package: \"{cap}\") in sharedTargetDeps"));
        }
    }
    for cap in &visual_modules {
        if !test_visual_pkgs.contains(cap) {
            push_sync(out, SWIFT_PKG, cap, format!("Declared visualModules entry `{cap}` has no .product(..., package: \"{cap}\") in testOnlyVisualAppleDeps"));
        }
    }

    static IMPORT_RE: OnceLock<Regex> = OnceLock::new();
    let import_re =
        IMPORT_RE.get_or_init(|| Regex::new(r"(?m)^\s*import\s+(NativeView\w+WatchOS)\b").expect("re"));
    let imported_watchos: BTreeSet<String> = import_re
        .captures_iter(&reg_code)
        .map(|c| c[1].to_string())
        .filter(|n| n != "NativeViewWatchOS")
        .collect();

    static COMP_RE: OnceLock<Regex> = OnceLock::new();
    let comp_re = COMP_RE
        .get_or_init(|| Regex::new(r"\bNv([A-Za-z0-9]+?)(?:SwiftUI|WatchOS)?(?:Paint|Overlay)Component\(").expect("re"));
    let registered_stems: BTreeSet<String> = comp_re
        .captures_iter(&reg_code)
        .map(|c| normalize_stem(&c[1]))
        .collect();

    for prod in watchos_products.keys() {
        if !imported_watchos.contains(prod) {
            push_sync(out, SWIFT_REG, prod, format!("Declared watchOS component dependency `{prod}` is not imported in Components.swift"));
        }
        let stem = prod.strip_prefix("NativeView").and_then(|s| s.strip_suffix("WatchOS")).unwrap_or(prod);
        if !registered_stems.contains(&normalize_stem(stem)) {
            push_sync(out, SWIFT_REG, prod, format!("Declared watchOS component dependency `{prod}` is not registered in NvStandardComponents.register(on:)"));
        }
    }
    for imp in &imported_watchos {
        if !watchos_products.contains_key(imp) {
            push_sync(out, SWIFT_REG, imp, format!("Imported `{imp}` in Components.swift is missing from Package.swift sharedTargetDeps"));
        }
    }
    let declared_stems: BTreeSet<String> = watchos_products
        .keys()
        .map(|p| normalize_stem(p.strip_prefix("NativeView").and_then(|s| s.strip_suffix("WatchOS")).unwrap_or(p)))
        .collect();
    for stem in &registered_stems {
        if !declared_stems.contains(stem) {
            push_sync(out, SWIFT_REG, stem, format!("Registered watchOS component stem `{stem}` has no matching product in Package.swift"));
        }
    }
}

/// Validates `packages/packs/standard-android` (`settings.gradle.kts` + `build.gradle.kts` <->
/// `NvStandardAndroidComponents.kt`).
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
        let (rel_mod, artifact) = (cap[1].to_string(), cap[2].to_string());
        let kts = format!("packages/modules/{rel_mod}/build.gradle.kts");
        let groovy = format!("packages/modules/{rel_mod}/build.gradle");
        if !tracked.contains(kts.as_str()) && !tracked.contains(groovy.as_str()) {
            push_sync(out, ANDROID_SETTINGS, &artifact, format!("includeBuild module `{rel_mod}` missing `{kts}`"));
        }
        included_modules.insert(artifact, rel_mod);
    }
    require_non_empty(included_modules.is_empty(), ANDROID_SETTINGS, "included_modules", out);

    static API_RE: OnceLock<Regex> = OnceLock::new();
    let api_re = API_RE.get_or_init(|| Regex::new(r#"api\("io\.github\.nativeview:([^"]+)"\)"#).expect("api re"));
    let api_modules: BTreeSet<String> = api_re
        .captures_iter(&build_code)
        .map(|c| c[1].to_string())
        .filter(|art| !matches!(art.as_str(), "nativeview-host-java" | "nativeview-backend-android" | "nativeview-backend-compose"))
        .collect();
    require_non_empty(api_modules.is_empty(), ANDROID_BUILD, "api_modules", out);

    for art in &api_modules {
        if !included_modules.contains_key(art) {
            push_sync(out, ANDROID_BUILD, art, format!("Declared `api(\"io.github.nativeview:{art}\")` missing matching `includeBuild` in settings.gradle.kts"));
        }
    }
    for art in included_modules.keys() {
        if !api_modules.contains(art) {
            push_sync(out, ANDROID_SETTINGS, art, format!("Included module `{art}` in settings.gradle.kts is not declared via `api(...)` in build.gradle.kts"));
        }
    }

    let compose_caps: BTreeSet<String> = api_modules
        .iter()
        .filter_map(|a| a.strip_prefix("nativeview-").and_then(|s| s.strip_suffix("-compose")))
        .map(str::to_string)
        .collect();
    let android_caps: BTreeSet<String> = api_modules
        .iter()
        .filter_map(|a| a.strip_prefix("nativeview-").and_then(|s| s.strip_suffix("-android")))
        .map(str::to_string)
        .collect();
    require_non_empty(compose_caps.is_empty(), ANDROID_BUILD, "compose_caps", out);
    require_non_empty(android_caps.is_empty(), ANDROID_BUILD, "android_caps", out);

    for cap in &compose_caps {
        if !android_caps.contains(cap) {
            let android_art = format!("nativeview-{cap}-android");
            push_sync(out, ANDROID_BUILD, &android_art, format!("Compose component `nativeview-{cap}-compose` is missing paired `{android_art}` in build.gradle.kts"));
        }
    }

    static COMPOSE_COMP_RE: OnceLock<Regex> = OnceLock::new();
    static ANDROID_COMP_RE: OnceLock<Regex> = OnceLock::new();
    let compose_re = COMPOSE_COMP_RE
        .get_or_init(|| Regex::new(r"\bNv([A-Za-z0-9]+)ComposeComponent\(").expect("re"));
    let android_re = ANDROID_COMP_RE
        .get_or_init(|| Regex::new(r"\bNv([A-Za-z0-9]+)AndroidComponent\(").expect("re"));

    let reg_compose: BTreeSet<String> =
        compose_re.captures_iter(&reg_code).map(|c| normalize_stem(&c[1])).collect();
    let reg_android: BTreeSet<String> =
        android_re.captures_iter(&reg_code).map(|c| normalize_stem(&c[1])).collect();
    let declared_compose_stems: BTreeSet<String> = compose_caps.iter().map(|c| normalize_stem(c)).collect();
    let declared_android_stems: BTreeSet<String> = android_caps.iter().map(|c| normalize_stem(c)).collect();

    for cap in &compose_caps {
        let compose_art = format!("nativeview-{cap}-compose");
        // OS-service Compose performers (e.g. `haptics/compose/.../ComposeHapticsPerformer.kt`)
        // provide host-service bindings rather than visual `Nv*ComposeComponent` table painters.
        // When tracked main sources exist under `packages/modules/<rel>/src/main/` and none define
        // `*ComposeComponent.kt`, treat the module as a non-component service leaf.
        let is_service_only_compose = included_modules.get(&compose_art).is_some_and(|rel_mod| {
            let main_prefix = format!("packages/modules/{rel_mod}/src/main/");
            let mut has_main_code = false;
            let mut has_component = false;
            for p in tracked.iter().filter(|p| p.starts_with(&main_prefix)) {
                if p.ends_with(".kt") || p.ends_with(".java") {
                    has_main_code = true;
                }
                if p.ends_with("ComposeComponent.kt") {
                    has_component = true;
                }
            }
            has_main_code && !has_component
        });
        if is_service_only_compose {
            continue;
        }
        let stem = normalize_stem(cap);
        if !reg_compose.contains(&stem) {
            push_sync(out, ANDROID_REG, cap, format!("Declared `nativeview-{cap}-compose` is not registered in NvStandardAndroidComponents.composeRegistry()"));
        }
        if !reg_android.contains(&stem) {
            push_sync(out, ANDROID_REG, cap, format!("Declared `nativeview-{cap}-android` is not registered in NvStandardAndroidComponents.androidRegistry()"));
        }
    }
    for stem in &reg_compose {
        if !declared_compose_stems.contains(stem) {
            push_sync(out, ANDROID_REG, stem, format!("Registered Compose component `{stem}` has no `nativeview-*-compose` dependency in build.gradle.kts"));
        }
    }
    for stem in &reg_android {
        if !declared_android_stems.contains(stem) {
            push_sync(out, ANDROID_REG, stem, format!("Registered Android component `{stem}` has no matching `nativeview-*-android` dependency in build.gradle.kts"));
        }
    }
}

/// Validates `packages/packs/standard-flutter` (`pubspec.yaml` <-> `nativeview_standard_flutter.dart` +
/// `painters.dart`).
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
        } else if indent == 2
            && let Some((raw_pkg, raw_ver)) = trimmed.split_once(':')
            && !raw_ver.trim().is_empty()
        {
            current_pkg = None;
            let pkg = raw_pkg.trim();
            if pkg != "nativeview_flutter"
                && pkg != "nativeview_host"
                && let Some(cap_and_leaf) = pkg.strip_prefix("nativeview_")
                && let Some((cap_snake, leaf)) = cap_and_leaf
                    .strip_suffix("_flutter")
                    .map(|c| (c, "flutter"))
                    .or_else(|| cap_and_leaf.strip_suffix("_dart").map(|c| (c, "dart")))
                && !cap_snake.is_empty()
            {
                let rest = format!("{}/{leaf}", cap_snake.replace('_', "-"));
                let target = format!("packages/modules/{rest}/pubspec.yaml");
                if !tracked.contains(target.as_str()) {
                    push_sync(
                        out,
                        FLUTTER_PUBSPEC,
                        pkg,
                        format!("Declared Flutter module dependency `{pkg}` missing `{target}`"),
                    );
                }
                deps.insert(pkg.to_string(), rest);
            }
        } else if indent >= 4
            && let Some(path) = trimmed.strip_prefix("path:")
            && let Some(ref pkg) = current_pkg
        {
            let path = path.trim().trim_matches(|c| c == '"' || c == '\'');
            if let Some(rest) = path.strip_prefix("../../modules/") {
                let target = format!("packages/modules/{rest}/pubspec.yaml");
                if !tracked.contains(target.as_str()) {
                    push_sync(out, FLUTTER_PUBSPEC, pkg, format!("Declared Flutter module dependency `{pkg}` missing `{target}`"));
                }
                deps.insert(pkg.clone(), rest.to_string());
            }
        }
    }
    require_non_empty(deps.is_empty(), FLUTTER_PUBSPEC, "deps", out);

    let lib_code = strip_path(FLUTTER_LIB, lib_dart, Strip::Comments)
        .unwrap_or_else(|| lib_dart.to_string());
    let painters_code = strip_path(FLUTTER_PAINTERS, painters_dart, Strip::Comments)
        .unwrap_or_else(|| painters_dart.to_string());

    static EXPORT_RE: OnceLock<Regex> = OnceLock::new();
    let export_re = EXPORT_RE
        .get_or_init(|| Regex::new(r#"export\s+['"]package:(nativeview_[a-z0-9_]+)/"#).expect("re"));
    let exported: BTreeSet<String> = export_re
        .captures_iter(&lib_code)
        .map(|c| c[1].to_string())
        .filter(|p| p != "nativeview_flutter" && p != "nativeview_host")
        .collect();

    for pkg in deps.keys() {
        if !exported.contains(pkg) {
            push_sync(out, FLUTTER_LIB, pkg, format!("Declared pubspec.yaml module `{pkg}` is not re-exported by nativeview_standard_flutter.dart"));
        }
    }
    for pkg in &exported {
        if !deps.contains_key(pkg) {
            push_sync(out, FLUTTER_LIB, pkg, format!("Re-exported `{pkg}` in nativeview_standard_flutter.dart is missing from pubspec.yaml dependencies"));
        }
    }

    static FLUTTER_IMP_RE: OnceLock<Regex> = OnceLock::new();
    let imp_re = FLUTTER_IMP_RE
        .get_or_init(|| Regex::new(r#"import\s+['"]package:(nativeview_[a-z0-9_]+_flutter)/"#).expect("re"));
    let imported_painters: BTreeSet<String> = imp_re
        .captures_iter(&painters_code)
        .map(|c| c[1].to_string())
        .filter(|p| p != "nativeview_flutter")
        .collect();

    static PAINTER_REG_RE: OnceLock<Regex> = OnceLock::new();
    static OVERLAY_REG_RE: OnceLock<Regex> = OnceLock::new();
    let painter_re = PAINTER_REG_RE.get_or_init(|| {
        Regex::new(r"\bNv([A-Za-z0-9]+?)(?:TablePainter|TableLayerPainter)\(").expect("re")
    });
    let overlay_re = OVERLAY_REG_RE
        .get_or_init(|| Regex::new(r"\bNv([A-Za-z0-9]+?)(?:Flutter|Table)Overlay\(").expect("re"));
    let registered_painters: BTreeSet<String> =
        painter_re.captures_iter(&painters_code).map(|c| normalize_stem(&c[1])).collect();
    let registered_overlays: BTreeSet<String> =
        overlay_re.captures_iter(&painters_code).map(|c| normalize_stem(&c[1])).collect();

    let component_pkgs: BTreeSet<&String> = deps
        .iter()
        .filter(|(pkg, mod_path)| {
            let Some(stem) = pkg.strip_suffix("_flutter") else {
                return false;
            };
            let paired_service_dart = format!("{stem}_dart");
            let lib_prefix = format!("packages/modules/{mod_path}/lib/");
            let ships_painter = tracked
                .iter()
                .any(|p| p.starts_with(&lib_prefix) && p.ends_with("painter.dart"));
            let ships_overlay = tracked
                .iter()
                .any(|p| p.starts_with(&lib_prefix) && p.ends_with("overlay.dart"));
            !deps.contains_key(&paired_service_dart) || ships_painter || ships_overlay
        })
        .map(|(pkg, _)| pkg)
        .collect();
    require_non_empty(component_pkgs.is_empty(), FLUTTER_PUBSPEC, "component_pkgs", out);
    require_non_empty(registered_painters.is_empty(), FLUTTER_PAINTERS, "registered_painters", out);
    require_non_empty(registered_overlays.is_empty(), FLUTTER_PAINTERS, "registered_overlays", out);

    for pkg in &component_pkgs {
        if !imported_painters.contains(*pkg) {
            push_sync(out, FLUTTER_PAINTERS, pkg, format!("Declared component `{pkg}` is not imported in painters.dart"));
        }
        let stem = normalize_stem(pkg.strip_prefix("nativeview_").and_then(|s| s.strip_suffix("_flutter")).unwrap_or(pkg));
        let (ships_painter, ships_overlay) = deps.get(*pkg).map_or((false, false), |mod_path| {
            let lib_prefix = format!("packages/modules/{mod_path}/lib/");
            let sp = tracked
                .iter()
                .any(|p| p.starts_with(&lib_prefix) && p.ends_with("painter.dart"));
            let so = tracked
                .iter()
                .any(|p| p.starts_with(&lib_prefix) && p.ends_with("overlay.dart"));
            (sp, so)
        });
        if ships_painter && !registered_painters.contains(&stem) {
            push_sync(out, FLUTTER_PAINTERS, pkg, format!("Declared component `{pkg}` is not registered as a TablePainter/TableLayerPainter in painters.dart"));
        }
        if ships_overlay && !registered_overlays.contains(&stem) {
            push_sync(out, FLUTTER_PAINTERS, pkg, format!("Declared component `{pkg}` ships an Overlay under `lib/` that is not registered in painters.dart"));
        }
        if !ships_painter && !ships_overlay && !registered_painters.contains(&stem) && !registered_overlays.contains(&stem) {
            push_sync(out, FLUTTER_PAINTERS, pkg, format!("Declared component `{pkg}` is not registered as a TablePainter/TableLayerPainter or Overlay in painters.dart"));
        }
    }
    for pkg in &imported_painters {
        if !deps.contains_key(pkg) {
            push_sync(out, FLUTTER_PAINTERS, pkg, format!("Imported `{pkg}` in painters.dart is missing from pubspec.yaml"));
        }
    }
    let declared_stems: BTreeSet<String> = component_pkgs
        .iter()
        .map(|p| normalize_stem(p.strip_prefix("nativeview_").and_then(|s| s.strip_suffix("_flutter")).unwrap_or(p)))
        .collect();
    for stem in &registered_painters {
        if !declared_stems.contains(stem) {
            push_sync(out, FLUTTER_PAINTERS, stem, format!("Registered Flutter painter stem `{stem}` has no `nativeview_*_flutter` dependency in pubspec.yaml"));
        }
    }
    for stem in &registered_overlays {
        if !declared_stems.contains(stem) {
            push_sync(out, FLUTTER_PAINTERS, stem, format!("Registered Flutter overlay stem `{stem}` has no `nativeview_*_flutter` dependency in pubspec.yaml"));
        }
    }
}

#[cfg(test)]
#[path = "packs_tests.rs"]
mod tests;
