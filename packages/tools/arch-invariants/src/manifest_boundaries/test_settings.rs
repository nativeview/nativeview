//! Permanent `[INV:android-test-settings-sync]` guard.
//!
//! Ensures every Android library Gradle subproject under `packages/modules/*/{android,compose}`,
//! standalone-tested `packages/modules/*/flutter/android`, `packages/framework/*/{android,compose}`,
//! `packages/backends/*`, and `packages/packs/*` is registered in `gradle/test-settings.gradle.kts`
//! (`testProjects`) so `./scripts/test-android.sh` sweeps every Android Views and Jetpack Compose
//! leaf in one JVM, with zero stale paths, zero duplicate keys/paths, matching `rootProject.name`
//! across every registered project, and sorted module entries.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::OnceLock;

use nativeview_progress_schema::is_ident_byte;
use regex::Regex;

use crate::source_lexer::{strip, Lang, Strip};
use crate::{RepoIndex, Violation};

use super::gradle::{extract_gradle_library_targets, extract_gradle_root_project_name};
use super::parsers::{balanced_paren_slice, line_of_offset};

/// Repo-relative path to the unified multi-project Gradle test settings file.
pub const TEST_SETTINGS_PATH: &str = "gradle/test-settings.gradle.kts";

const MODULES_PREFIX: &str = "packages/modules/";

struct TestProjectEntry {
    artifact: String,
    rel_path: String,
    line: usize,
}

struct ParsedTestProjects {
    decl_line: usize,
    entries: Vec<TestProjectEntry>,
}

fn push_violation(
    out: &mut Vec<Violation>,
    path: &str,
    line: usize,
    snippet: &str,
    msg: impl Into<String>,
) {
    out.push(Violation::new(
        path,
        line,
        snippet,
        format!("{} ([INV:android-test-settings-sync])", msg.into()),
    ));
}

fn find_test_projects_body(code: &str) -> Option<(usize, usize, &str)> {
    let bytes = code.as_bytes();
    for (idx, _) in code.match_indices("testProjects") {
        let before_ok = idx == 0 || !is_ident_byte(bytes[idx - 1]);
        let end = idx + "testProjects".len();
        let after_ok = end == bytes.len() || !is_ident_byte(bytes[end]);
        if !before_ok || !after_ok {
            continue;
        }
        let after_ident = &code[end..];
        let trimmed = after_ident.trim_start();
        let Some(after_eq) = trimmed.strip_prefix('=') else {
            continue;
        };
        if after_eq.starts_with('=') {
            continue;
        }
        let rhs = after_eq.trim_start();
        let map_call = rhs
            .strip_prefix("linkedMapOf")
            .or_else(|| rhs.strip_prefix("mapOf"))
            .map(str::trim_start);
        let Some(after_call) = map_call else {
            continue;
        };
        let Some(body_rest) = after_call.strip_prefix('(') else {
            continue;
        };
        let body_offset = code.len() - body_rest.len();
        let body = balanced_paren_slice(body_rest);
        let decl_line = line_of_offset(code, idx);
        return Some((decl_line, body_offset, body));
    }
    None
}

fn parse_test_projects(settings_gradle: &str) -> Option<ParsedTestProjects> {
    let code = strip(Lang::Kotlin, settings_gradle, Strip::Comments);
    let (decl_line, body_offset, body) = find_test_projects_body(&code)?;

    static ENTRY_RE: OnceLock<Regex> = OnceLock::new();
    let re = ENTRY_RE.get_or_init(|| {
        Regex::new(r#""([^"]+)"\s+to\s+"([^"]+)""#).expect("testProjects entry regex")
    });
    let entries = re
        .captures_iter(body)
        .map(|cap| {
            let m = cap.get(0).expect("full capture");
            let line = line_of_offset(&code, body_offset + m.start());
            TestProjectEntry {
                artifact: cap[1].to_string(),
                rel_path: cap[2].to_string(),
                line,
            }
        })
        .collect();
    Some(ParsedTestProjects { decl_line, entries })
}

fn strip_gradle_build_suffix(rel: &str) -> Option<&str> {
    rel.strip_suffix("/build.gradle.kts")
        .or_else(|| rel.strip_suffix("/build.gradle"))
}

fn is_android_library_plugin(name: &str) -> bool {
    if name == "com.android.library" {
        return true;
    }
    let norm: String = name
        .chars()
        .filter(|c| c.is_ascii_alphanumeric())
        .map(|c| c.to_ascii_lowercase())
        .collect();
    !norm.contains("application") && norm.ends_with("androidlibrary")
}

fn is_required_android_leaf_build(rel: &str, build_text: &str, live_set: &BTreeSet<&str>) -> bool {
    let Some(dir) = strip_gradle_build_suffix(rel) else {
        return false;
    };
    let applies_android_library = extract_gradle_library_targets(build_text)
        .iter()
        .any(|t| is_android_library_plugin(&t.name));
    if !applies_android_library {
        return false;
    }

    if let Some(rest) = dir.strip_prefix(MODULES_PREFIX) {
        let segs: Vec<&str> = rest.split('/').collect();
        match segs.as_slice() {
            [_, "android" | "compose"] => true,
            [_, "flutter", "android"] => {
                let test_prefix = format!("{dir}/src/test/");
                let stripped = strip(Lang::Kotlin, build_text, Strip::Comments);
                stripped.contains("nativeviewStandaloneGradleTest")
                    || live_set.iter().any(|p| p.starts_with(&test_prefix))
            }
            _ => false,
        }
    } else if let Some(rest) = dir.strip_prefix("packages/framework/") {
        let segs: Vec<&str> = rest.split('/').collect();
        matches!(segs.as_slice(), [_, "android" | "compose"])
    } else if let Some(rest) = dir.strip_prefix("packages/backends/") {
        !rest.contains('/')
    } else if let Some(rest) = dir.strip_prefix("packages/packs/") {
        !rest.contains('/')
    } else {
        false
    }
}

fn read_subproject_root_name(
    dir: &str,
    read: &impl Fn(&str) -> Option<String>,
) -> Option<(String, String)> {
    for filename in ["settings.gradle.kts", "settings.gradle"] {
        let settings_rel = format!("{dir}/{filename}");
        if let Some(raw) = read(&settings_rel)
            && let Some(root_name) = extract_gradle_root_project_name(&raw)
        {
            return Some((settings_rel, root_name));
        }
    }
    None
}

/// Pure validator for `[INV:android-test-settings-sync]`, testable on synthetic trees.
pub fn validate_android_test_settings(
    settings_gradle: &str,
    live_files: &[String],
    read: impl Fn(&str) -> Option<String>,
) -> Vec<Violation> {
    let mut out = Vec::new();
    let Some(parsed) = parse_test_projects(settings_gradle) else {
        push_violation(
            &mut out,
            TEST_SETTINGS_PATH,
            1,
            "testProjects",
            "Parsed empty or missing `testProjects` map in `gradle/test-settings.gradle.kts`",
        );
        return out;
    };
    if parsed.entries.is_empty() {
        push_violation(
            &mut out,
            TEST_SETTINGS_PATH,
            parsed.decl_line,
            "testProjects",
            "Parsed empty `testProjects` map in `gradle/test-settings.gradle.kts`",
        );
        return out;
    }

    let live_set: BTreeSet<&str> = live_files.iter().map(String::as_str).collect();
    let mut by_path: BTreeMap<String, String> = BTreeMap::new();
    let mut seen_keys: BTreeSet<String> = BTreeSet::new();
    let mut module_entries: Vec<(&str, usize)> = Vec::new();

    for entry in &parsed.entries {
        if !seen_keys.insert(entry.artifact.clone()) {
            push_violation(
                &mut out,
                TEST_SETTINGS_PATH,
                entry.line,
                &entry.artifact,
                format!("Duplicate artifact key `{}` in `testProjects`", entry.artifact),
            );
        }
        if by_path.insert(entry.rel_path.clone(), entry.artifact.clone()).is_some() {
            push_violation(
                &mut out,
                TEST_SETTINGS_PATH,
                entry.line,
                &entry.rel_path,
                format!("Duplicate project path `{}` in `testProjects`", entry.rel_path),
            );
        }
        let build_kts = format!("{}/build.gradle.kts", entry.rel_path);
        let build_groovy = format!("{}/build.gradle", entry.rel_path);
        if !live_set.contains(build_kts.as_str()) && !live_set.contains(build_groovy.as_str()) {
            push_violation(
                &mut out,
                TEST_SETTINGS_PATH,
                entry.line,
                &entry.rel_path,
                format!(
                    "Registered test subproject `{}` points to missing `{build_kts}`",
                    entry.artifact
                ),
            );
        }
        if let Some((settings_rel, root_name)) = read_subproject_root_name(&entry.rel_path, &read)
            && entry.artifact != root_name
        {
            push_violation(
                &mut out,
                TEST_SETTINGS_PATH,
                entry.line,
                &entry.artifact,
                format!(
                    "Registered key `{}` for `{}` does not match `rootProject.name = \"{root_name}\"` in `{settings_rel}`",
                    entry.artifact, entry.rel_path
                ),
            );
        }
        if entry.rel_path.starts_with(MODULES_PREFIX) {
            module_entries.push((&entry.rel_path, entry.line));
        }
    }

    for pair in module_entries.windows(2) {
        if pair[0].0 >= pair[1].0 {
            push_violation(
                &mut out,
                TEST_SETTINGS_PATH,
                pair[1].1,
                pair[1].0,
                format!(
                    "Module entries in `testProjects` must stay sorted (`{}` should precede `{}`)",
                    pair[1].0, pair[0].0
                ),
            );
        }
    }

    let mut checked_dirs: BTreeSet<&str> = BTreeSet::new();
    for rel in live_files {
        let Some(dir) = strip_gradle_build_suffix(rel) else {
            continue;
        };
        if !checked_dirs.insert(dir) {
            continue;
        }
        let Some(build_text) = read(rel) else {
            continue;
        };
        if !is_required_android_leaf_build(rel, &build_text, &live_set) {
            continue;
        }
        if !by_path.contains_key(dir) {
            let suggested = read_subproject_root_name(dir, &read)
                .map(|(_, n)| n)
                .unwrap_or_else(|| "<artifact-id>".to_string());
            push_violation(
                &mut out,
                TEST_SETTINGS_PATH,
                parsed.decl_line,
                dir,
                format!(
                    "Android library subproject `{dir}` (`{suggested}`) is missing from `testProjects` in `gradle/test-settings.gradle.kts`"
                ),
            );
        }
    }

    out
}

/// Live repository guard for `[INV:android-test-settings-sync]`.
pub fn check_android_gradle_test_settings_sync(idx: &RepoIndex) -> Vec<Violation> {
    let Some(settings_gradle) = idx.read_text(TEST_SETTINGS_PATH) else {
        return vec![Violation::new(
            TEST_SETTINGS_PATH,
            1,
            TEST_SETTINGS_PATH,
            "Missing `gradle/test-settings.gradle.kts` ([INV:android-test-settings-sync])",
        )];
    };
    let live: Vec<String> = idx.live_files(&["packages", "gradle"]).into_iter().collect();
    validate_android_test_settings(&settings_gradle, &live, |rel| idx.read_text(rel))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run_synth(settings: &str, files: &[(&str, &str)]) -> Vec<Violation> {
        let paths: Vec<String> = files.iter().map(|(p, _)| (*p).to_string()).collect();
        validate_android_test_settings(settings, &paths, |rel| {
            files.iter().find(|(p, _)| *p == rel).map(|(_, body)| (*body).to_string())
        })
    }

    const ANDROID_LIB: &str = "plugins {\n    id(\"com.android.library\")\n}\n";
    const CATALOG_ANDROID_LIB: &str = "plugins {\n    alias(libs.plugins.android.library)\n}\n";
    const JVM_LIB: &str = "plugins {\n    kotlin(\"jvm\") version \"2.1.10\"\n}\n";

    #[test]
    fn clean_settings_passes_with_framework_groovy_catalog_mapof_and_comments() {
        let settings = "// val testProjects = linkedMapOf(\"ignored\" to \"ignored\")\r\n/* val testProjects = mapOf(\"block\" to \"ignored\") */\r\nval testProjects = mapOf(\r\n    \"nativeview-host-java\" to \"packages/core/host-java\",\r\n    \"nativeview-backend-android\" to \"packages/backends/android\",\r\n    \"nativeview-i18n-android\" to \"packages/framework/i18n/android\",\r\n    // \"nativeview-commented-android\" to \"packages/modules/commented/android\",\r\n    /* \"nativeview-block-android\" to \"packages/modules/block/android\", */\r\n    \"nativeview-button-android\"\r\n        to \"packages/modules/button/android\",\r\n    \"nativeview-button-compose\" to \"packages/modules/button/compose\",\r\n    \"nativeview-clipboard-flutter-android\" to \"packages/modules/clipboard/flutter/android\",\r\n    \"nativeview-standard-android\" to \"packages/packs/standard-android\",\r\n)\r\n";
        let files = [
            ("packages/core/host-java/build.gradle.kts", JVM_LIB),
            ("packages/core/host-java/settings.gradle.kts", "rootProject.name = \"nativeview-host-java\"\n"),
            ("packages/backends/android/build.gradle", "apply plugin: 'com.android.library'\n"),
            ("packages/backends/android/settings.gradle", "rootProject.name = 'nativeview-backend-android'\n"),
            ("packages/framework/i18n/android/build.gradle.kts", CATALOG_ANDROID_LIB),
            ("packages/framework/i18n/android/settings.gradle.kts", "rootProject.name = \"nativeview-i18n-android\"\n"),
            ("packages/modules/button/android/build.gradle.kts", ANDROID_LIB),
            ("packages/modules/button/android/settings.gradle.kts", "rootProject.name = \"nativeview-button-android\"\n"),
            ("packages/modules/button/compose/build.gradle.kts", ANDROID_LIB),
            ("packages/modules/button/compose/settings.gradle.kts", "rootProject.name = \"nativeview-button-compose\"\n"),
            ("packages/modules/clipboard/flutter/android/build.gradle.kts", "plugins { id(\"com.android.library\") }\nval x = findProperty(\"nativeviewStandaloneGradleTest\")\n"),
            ("packages/modules/clipboard/flutter/android/settings.gradle.kts", "rootProject.name = \"nativeview-clipboard-flutter-android\"\n"),
            // Commented-out nativeviewStandaloneGradleTest must NOT require registration:
            ("packages/modules/camera/flutter/android/build.gradle.kts", "plugins { id(\"com.android.library\") }\n// nativeviewStandaloneGradleTest\n"),
            ("packages/modules/nitro-bridge/android/build.gradle.kts", JVM_LIB),
            ("packages/packs/standard-android/build.gradle.kts", ANDROID_LIB),
            ("packages/packs/standard-android/settings.gradle.kts", "rootProject.name = \"nativeview-standard-android\"\n"),
        ];
        let v = run_synth(settings, &files);
        assert!(v.is_empty(), "expected clean settings, got: {v:#?}");
    }

    #[test]
    fn catches_missing_framework_flutter_src_test_duplicates_non_leaf_name_and_reports_lines() {
        let settings = "\
// header\r\n\
val otherTestProjects = linkedMapOf(\"x\" to \"y\")\r\n\
val testProjects = linkedMapOf(\r\n\
    \"nativeview-host-wrong\" to \"packages/core/host-java\",\r\n\
    \"nativeview-slider-android\" to \"packages/modules/slider/android\",\r\n\
    \"nativeview-button-wrong\" to \"packages/modules/button/android\",\r\n\
    \"nativeview-button-wrong\" to \"packages/modules/button/android\",\r\n\
    \"nativeview-ghost-android\" to \"packages/modules/ghost/android\",\r\n\
)\r\n";
        let files = [
            ("packages/core/host-java/build.gradle.kts", JVM_LIB),
            ("packages/core/host-java/settings.gradle.kts", "rootProject.name = \"nativeview-host-java\"\n"),
            ("packages/framework/i18n/android/build.gradle.kts", ANDROID_LIB),
            ("packages/framework/i18n/android/settings.gradle.kts", "rootProject.name = \"nativeview-i18n-android\"\n"),
            ("packages/modules/button/android/build.gradle.kts", ANDROID_LIB),
            ("packages/modules/button/android/settings.gradle.kts", "rootProject.name = \"nativeview-button-android\"\n"),
            ("packages/modules/button/compose/build.gradle", "plugins { id 'com.android.library' }\n"),
            ("packages/modules/slider/android/build.gradle.kts", ANDROID_LIB),
            ("packages/modules/slider/android/settings.gradle.kts", "rootProject.name = \"nativeview-slider-android\"\n"),
            ("packages/modules/video/flutter/android/build.gradle.kts", ANDROID_LIB),
            ("packages/modules/video/flutter/android/src/test/kotlin/VideoTest.kt", "class VideoTest\n"),
        ];
        let v = run_synth(settings, &files);
        assert!(
            v.iter().any(|x| x.line == 4 && x.reason.contains("nativeview-host-java")),
            "non-leaf rootProject.name mismatch at line 4: {v:#?}"
        );
        assert!(
            v.iter().any(|x| x.line == 6 && x.reason.contains("must stay sorted")),
            "unsorted entry at line 6: {v:#?}"
        );
        assert!(
            v.iter().any(|x| x.line == 7 && x.reason.contains("Duplicate artifact key")),
            "duplicate key at line 7: {v:#?}"
        );
        assert!(
            v.iter().any(|x| x.line == 7 && x.reason.contains("Duplicate project path")),
            "duplicate path at line 7: {v:#?}"
        );
        assert!(
            v.iter().any(|x| x.line == 8 && x.reason.contains("packages/modules/ghost/android")),
            "stale path at line 8: {v:#?}"
        );
        assert!(
            v.iter().any(|x| x.line == 3 && x.reason.contains("packages/framework/i18n/android")),
            "missing framework leaf: {v:#?}"
        );
        assert!(
            v.iter().any(|x| x.line == 3 && x.reason.contains("packages/modules/button/compose")),
            "missing groovy compose leaf: {v:#?}"
        );
        assert!(
            v.iter().any(|x| x.line == 3 && x.reason.contains("packages/modules/video/flutter/android")),
            "missing flutter/android leaf detected via src/test/: {v:#?}"
        );

        let empty = run_synth("// empty", &files);
        assert_eq!(empty.len(), 1);
        assert_eq!(empty[0].line, 1);
        assert!(empty[0].reason.contains("empty or missing `testProjects`"));
    }
}
