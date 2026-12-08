//! Permanent `[INV:android-test-settings-sync]` guard.
//!
//! Ensures every `com.android.library` Gradle subproject under `packages/modules/*/{android,compose}`,
//! standalone-tested `packages/modules/*/flutter/android`, `packages/backends/*`, and
//! `packages/packs/*` is registered in `gradle/test-settings.gradle.kts` (`testProjects`) so
//! `./scripts/test-android.sh` sweeps every Android Views and Jetpack Compose leaf in one JVM,
//! with zero stale paths, zero duplicate keys/paths, matching `rootProject.name`, and sorted
//! module entries.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::OnceLock;

use regex::Regex;

use crate::source_lexer::{strip_path, Strip};
use crate::{RepoIndex, Violation};

use super::gradle::{extract_gradle_library_targets, extract_gradle_root_project_name};
use super::parsers::balanced_paren_slice;

/// Repo-relative path to the unified multi-project Gradle test settings file.
pub const TEST_SETTINGS_PATH: &str = "gradle/test-settings.gradle.kts";

const MODULES_PREFIX: &str = "packages/modules/";

fn push_violation(out: &mut Vec<Violation>, path: &str, snippet: &str, msg: impl Into<String>) {
    out.push(Violation::new(
        path,
        0,
        snippet,
        format!("{} ([INV:android-test-settings-sync])", msg.into()),
    ));
}

fn parse_test_projects(settings_gradle: &str) -> Vec<(String, String)> {
    let code = strip_path(TEST_SETTINGS_PATH, settings_gradle, Strip::Comments)
        .unwrap_or_else(|| settings_gradle.to_string());
    let Some(marker) = code.find("testProjects") else {
        return Vec::new();
    };
    let rest = &code[marker..];
    let Some(map_start) = rest.find("linkedMapOf(") else {
        return Vec::new();
    };
    let body = balanced_paren_slice(&rest[map_start + "linkedMapOf(".len()..]);

    static ENTRY_RE: OnceLock<Regex> = OnceLock::new();
    let re = ENTRY_RE.get_or_init(|| {
        Regex::new(r#""([^"]+)"\s+to\s+"([^"]+)""#).expect("testProjects entry regex")
    });
    re.captures_iter(body)
        .map(|cap| (cap[1].to_string(), cap[2].to_string()))
        .collect()
}

fn is_required_android_leaf_build(rel: &str, build_text: &str, live_set: &BTreeSet<&str>) -> bool {
    let Some(dir) = rel.strip_suffix("/build.gradle.kts") else {
        return false;
    };
    let applies_android_library = extract_gradle_library_targets(build_text)
        .iter()
        .any(|t| t.name == "com.android.library");
    if !applies_android_library {
        return false;
    }

    if let Some(rest) = dir.strip_prefix(MODULES_PREFIX) {
        let segs: Vec<&str> = rest.split('/').collect();
        match segs.as_slice() {
            [_, "android" | "compose"] => true,
            [_, "flutter", "android"] => {
                let test_prefix = format!("{dir}/src/test/");
                build_text.contains("nativeviewStandaloneGradleTest")
                    || live_set.iter().any(|p| p.starts_with(&test_prefix))
            }
            _ => false,
        }
    } else if let Some(rest) = dir.strip_prefix("packages/backends/") {
        !rest.contains('/')
    } else if let Some(rest) = dir.strip_prefix("packages/packs/") {
        !rest.contains('/')
    } else {
        false
    }
}

/// Pure validator for `[INV:android-test-settings-sync]`, testable on synthetic trees.
pub fn validate_android_test_settings(
    settings_gradle: &str,
    live_files: &[String],
    read: impl Fn(&str) -> Option<String>,
) -> Vec<Violation> {
    let mut out = Vec::new();
    let entries = parse_test_projects(settings_gradle);
    if entries.is_empty() {
        push_violation(
            &mut out,
            TEST_SETTINGS_PATH,
            "testProjects",
            "Parsed empty `testProjects` map in `gradle/test-settings.gradle.kts`",
        );
        return out;
    }

    let live_set: BTreeSet<&str> = live_files.iter().map(String::as_str).collect();
    let mut by_path: BTreeMap<String, String> = BTreeMap::new();
    let mut seen_keys: BTreeSet<String> = BTreeSet::new();
    let mut module_paths: Vec<String> = Vec::new();

    for (artifact, rel_path) in &entries {
        if !seen_keys.insert(artifact.clone()) {
            push_violation(
                &mut out,
                TEST_SETTINGS_PATH,
                artifact,
                format!("Duplicate artifact key `{artifact}` in `testProjects`"),
            );
        }
        if by_path.insert(rel_path.clone(), artifact.clone()).is_some() {
            push_violation(
                &mut out,
                TEST_SETTINGS_PATH,
                rel_path,
                format!("Duplicate project path `{rel_path}` in `testProjects`"),
            );
        }
        let build_kts = format!("{rel_path}/build.gradle.kts");
        let build_groovy = format!("{rel_path}/build.gradle");
        if !live_set.contains(build_kts.as_str()) && !live_set.contains(build_groovy.as_str()) {
            push_violation(
                &mut out,
                TEST_SETTINGS_PATH,
                rel_path,
                format!("Registered test subproject `{artifact}` points to missing `{build_kts}`"),
            );
        }
        if rel_path.starts_with(MODULES_PREFIX) {
            module_paths.push(rel_path.clone());
        }
    }

    for pair in module_paths.windows(2) {
        if pair[0] >= pair[1] {
            push_violation(
                &mut out,
                TEST_SETTINGS_PATH,
                &pair[1],
                format!(
                    "Module entries in `testProjects` must stay sorted (`{}` should precede `{}`)",
                    pair[1], pair[0]
                ),
            );
        }
    }

    for rel in live_files {
        if !rel.ends_with("/build.gradle.kts") {
            continue;
        }
        let Some(build_text) = read(rel) else {
            continue;
        };
        if !is_required_android_leaf_build(rel, &build_text, &live_set) {
            continue;
        }
        let dir = rel.trim_end_matches("/build.gradle.kts");
        let settings_rel = format!("{dir}/settings.gradle.kts");
        let expected_name = read(&settings_rel).and_then(|s| extract_gradle_root_project_name(&s));

        match by_path.get(dir) {
            None => {
                let suggested = expected_name.as_deref().unwrap_or("<artifact-id>");
                push_violation(
                    &mut out,
                    TEST_SETTINGS_PATH,
                    dir,
                    format!(
                        "Android library subproject `{dir}` (`{suggested}`) is missing from `testProjects` in `gradle/test-settings.gradle.kts`"
                    ),
                );
            }
            Some(registered_key) => {
                if let Some(root_name) = expected_name
                    && registered_key != &root_name
                {
                    push_violation(
                        &mut out,
                        TEST_SETTINGS_PATH,
                        registered_key,
                        format!(
                            "Registered key `{registered_key}` for `{dir}` does not match `rootProject.name = \"{root_name}\"` in `{settings_rel}`"
                        ),
                    );
                }
            }
        }
    }

    out
}

/// Live repository guard for `[INV:android-test-settings-sync]`.
pub fn check_android_gradle_test_settings_sync(idx: &RepoIndex) -> Vec<Violation> {
    let Some(settings_gradle) = idx.read_text(TEST_SETTINGS_PATH) else {
        return vec![Violation::new(
            TEST_SETTINGS_PATH,
            0,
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
    const JVM_LIB: &str = "plugins {\n    kotlin(\"jvm\") version \"2.1.10\"\n}\n";

    #[test]
    fn clean_settings_passes_and_excludes_pure_jvm_and_untested_flutter_stub() {
        let settings = r#"
val testProjects = linkedMapOf(
    "nativeview-backend-android" to "packages/backends/android",
    "nativeview-button-android" to "packages/modules/button/android",
    "nativeview-button-compose" to "packages/modules/button/compose",
    "nativeview-clipboard-flutter-android" to "packages/modules/clipboard/flutter/android",
    "nativeview-standard-android" to "packages/packs/standard-android",
)
"#;
        let files = [
            ("packages/backends/android/build.gradle.kts", ANDROID_LIB),
            ("packages/backends/android/settings.gradle.kts", "rootProject.name = \"nativeview-backend-android\"\n"),
            ("packages/modules/button/android/build.gradle.kts", ANDROID_LIB),
            ("packages/modules/button/android/settings.gradle.kts", "rootProject.name = \"nativeview-button-android\"\n"),
            ("packages/modules/button/compose/build.gradle.kts", ANDROID_LIB),
            ("packages/modules/button/compose/settings.gradle.kts", "rootProject.name = \"nativeview-button-compose\"\n"),
            ("packages/modules/clipboard/flutter/android/build.gradle.kts", "plugins { id(\"com.android.library\") }\nval x = findProperty(\"nativeviewStandaloneGradleTest\")\n"),
            ("packages/modules/clipboard/flutter/android/settings.gradle.kts", "rootProject.name = \"nativeview-clipboard-flutter-android\"\n"),
            ("packages/modules/camera/flutter/android/build.gradle.kts", ANDROID_LIB),
            ("packages/modules/nitro-bridge/android/build.gradle.kts", JVM_LIB),
            ("packages/packs/standard-android/build.gradle.kts", ANDROID_LIB),
            ("packages/packs/standard-android/settings.gradle.kts", "rootProject.name = \"nativeview-standard-android\"\n"),
        ];
        let v = run_synth(settings, &files);
        assert!(v.is_empty(), "expected clean settings, got: {v:#?}");
    }

    #[test]
    fn catches_missing_module_stale_path_wrong_name_unsorted_and_empty() {
        let settings = r#"
val testProjects = linkedMapOf(
    "nativeview-slider-android" to "packages/modules/slider/android",
    "nativeview-button-wrong" to "packages/modules/button/android",
    "nativeview-ghost-android" to "packages/modules/ghost/android",
)
"#;
        let files = [
            ("packages/modules/button/android/build.gradle.kts", ANDROID_LIB),
            ("packages/modules/button/android/settings.gradle.kts", "rootProject.name = \"nativeview-button-android\"\n"),
            ("packages/modules/button/compose/build.gradle.kts", ANDROID_LIB),
            ("packages/modules/slider/android/build.gradle.kts", ANDROID_LIB),
            ("packages/modules/slider/android/settings.gradle.kts", "rootProject.name = \"nativeview-slider-android\"\n"),
        ];
        let v = run_synth(settings, &files);
        assert!(v.iter().any(|x| x.reason.contains("packages/modules/button/compose")), "missing compose leaf: {v:#?}");
        assert!(v.iter().any(|x| x.reason.contains("packages/modules/ghost/android")), "stale path: {v:#?}");
        assert!(v.iter().any(|x| x.reason.contains("nativeview-button-android")), "mismatched rootProject.name: {v:#?}");
        assert!(v.iter().any(|x| x.reason.contains("must stay sorted")), "unsorted modules: {v:#?}");

        let empty = run_synth("// empty", &files);
        assert_eq!(empty.len(), 1);
        assert!(empty[0].reason.contains("empty `testProjects`"));
    }
}
