//! `scripts/check-all.sh` selection (`--only`, `SUITE_IDS`), its background lane and `kill_tree`
//! (scripts/check-select.sh), `scripts/test-crates.sh` and the `.pi/land.json` rules that call them.

#![cfg(unix)]

mod common;

use std::collections::BTreeSet;
use std::process::Command;

use common::{put, repo_root, run_cmd, tmp, Run};

/// Runs `body` in bash 3.2-compatible mode (macOS `/bin/bash`) after sourcing check-select.sh
/// with stub `record_result` / `banner`.
fn select(body: &str) -> Run {
    let build = tmp();
    let script = format!(
        "set -euo pipefail\nREPO_ROOT='{root}'; BUILD_ROOT='{build}'; ONLY_SUITES=''\n\
         record_result() {{ printf 'RECORD|%s|%s|%s|%s\\n' \"$@\"; }}\n\
         banner() {{ printf 'BANNER|%s\\n' \"$1\"; }}\n\
         source \"$REPO_ROOT/scripts/check-select.sh\"\n{body}",
        root = repo_root().display(),
        build = build.path().display(),
    );
    let mut cmd = Command::new("/bin/bash");
    cmd.arg("-c").arg(script);
    run_cmd(cmd, None)
}

fn suite_ids() -> BTreeSet<String> {
    let out = select("printf '%s\\n' $SUITE_IDS");
    assert_eq!(out.code, 0, "{}", out.stderr);
    out.stdout.lines().map(str::to_string).collect()
}

#[test]
fn only_rejects_unknown_ids_before_building_anything() {
    let out = common::script("scripts/check-all.sh", &["--only", "android,andriod"], &[]);
    assert_eq!(out.code, 2, "{}", out.all());
    assert!(out.stderr.contains("unknown suite id 'andriod'"), "{}", out.stderr);
    assert!(!out.stdout.contains("NV Unified"), "validation must precede the run: {}", out.stdout);
    let out = common::script("scripts/check-all.sh", &["--only"], &[]);
    assert_eq!(out.code, 2);
}

#[test]
fn unselected_follows_only_and_fails_loudly_on_typos() {
    let probe = "for id in android swiftui windows; do if unselected $id; then echo \"$id OUT\"; else echo \"$id IN\"; fi; done\n";
    let all = select(probe);
    assert_eq!(all.stdout, "android IN\nswiftui IN\nwindows IN\n", "{}", all.stderr);
    let some = select(&format!("ONLY_SUITES=swiftui,android\n{probe}"));
    assert_eq!(some.stdout, "android IN\nswiftui IN\nwindows OUT\n", "{}", some.stderr);
    let typo = select("unselected andriod; echo UNREACHED\n");
    assert_eq!(typo.code, 2);
    assert!(typo.stderr.contains("unknown suite id 'andriod'"));
    assert!(!typo.stdout.contains("UNREACHED"));
    let fine = select("validate_suite_ids 'android,,swiftui,'; echo FINE\n");
    assert_eq!(fine.stdout, "FINE\n", "{}", fine.stderr);
}

#[test]
fn every_suite_check_all_runs_has_a_known_id() {
    let ids = suite_ids();
    let text = std::fs::read_to_string(repo_root().join("scripts/check-all.sh")).expect("check-all.sh");
    let used: BTreeSet<String> = text
        .lines()
        .filter_map(|l| l.split("unselected ").nth(1))
        .map(|rest| rest.split([';', ' ']).next().unwrap_or("").trim_matches('"').replace("$host_rt", "HOST"))
        .flat_map(|id| {
            if id == "host-HOST" {
                ["ts", "cxx", "swift", "java", "dart"].iter().map(|rt| format!("host-{rt}")).collect()
            } else {
                vec![id]
            }
        })
        .collect();
    assert!(used.len() >= 25, "{used:?}");
    assert_eq!(used, ids, "every SUITE_IDS id guards exactly one check-all.sh suite group");
}

/// The values a `{name}` capture of `glob` takes over the existing tree, minus `exclude` globs.
fn capture_values(glob: &str, exclude: &[String]) -> Vec<String> {
    let (head, _) = glob.split_once('{').expect("capture");
    let (dir, prefix) = head.rsplit_once('/').expect("dir");
    let excluded: Vec<String> = exclude
        .iter()
        .flat_map(|e| match e.split_once('{') {
            Some((a, rest)) => {
                let (alts, tail) = rest.split_once('}').expect("alternatives");
                alts.split(',').map(|alt| format!("{a}{alt}{tail}")).collect()
            }
            None => vec![e.clone()],
        })
        .collect();
    let mut out = Vec::new();
    for entry in std::fs::read_dir(repo_root().join(dir)).expect(dir).flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        let Some(value) = name.strip_prefix(prefix) else { continue };
        let path = format!("{dir}/{name}/");
        if entry.path().is_dir() && !excluded.iter().any(|e| e.starts_with(&path)) {
            out.push(value.to_string());
        }
    }
    out
}

#[test]
fn land_rules_only_name_known_suites_and_existing_scripts() {
    let ids = suite_ids();
    let text = std::fs::read_to_string(repo_root().join(".pi/land.json")).expect(".pi/land.json");
    let config: serde_json::Value = serde_json::from_str(&text).expect("land.json is JSON");
    let mut checked = 0;
    for rule in config["rules"].as_array().expect("rules") {
        let strings = |key: &str| -> Vec<String> {
            rule[key].as_array().into_iter().flatten().filter_map(|v| v.as_str().map(str::to_string)).collect()
        };
        let (globs, exclude) = (strings("match"), strings("exclude"));
        for command in strings("run") {
            let program = command.split(' ').next().unwrap_or("");
            if program.starts_with("scripts/") {
                assert!(repo_root().join(program).is_file(), "{command}: {program} is missing");
            }
            let Some(list) = command.split("--only ").nth(1) else { continue };
            for id in list.split(' ').next().unwrap_or("").split(',') {
                let values = if id.contains("{rt}") {
                    let glob = globs.iter().find(|g| g.contains("{rt}")).expect("a glob captures {rt}");
                    capture_values(glob, &exclude)
                } else {
                    vec![String::new()]
                };
                assert!(!values.is_empty(), "{command}: the capture matches no directory");
                for value in values {
                    let id = id.replace("{rt}", &value);
                    assert!(ids.contains(&id), "{command}: unknown suite id '{id}'");
                    checked += 1;
                }
            }
        }
    }
    assert!(checked >= 25, "{checked}");
    assert_eq!(config["mode"], "push");
    assert_eq!(config["full"][0], "./scripts/check-all.sh");
}

/// `scripts/test-crates.sh FILES` with a fake `cargo` that prints its arguments.
fn test_crates(files: &[&str]) -> Run {
    let bin = tmp();
    put(bin.path(), "cargo", "#!/bin/sh\necho \"cargo $*\"\n");
    for tool in ["cargo", "cargo-nextest"] {
        let p = bin.path().join(tool);
        if tool == "cargo-nextest" {
            put(bin.path(), tool, "#!/bin/sh\n");
        }
        Command::new("chmod").arg("+x").arg(&p).status().expect("chmod");
    }
    let mut cmd = Command::new("bash");
    cmd.arg(repo_root().join("scripts/test-crates.sh"))
        .args(files)
        .env("PATH", format!("{}:/usr/bin:/bin", bin.path().display()));
    run_cmd(cmd, None)
}

#[test]
fn test_crates_resolves_the_nearest_package_of_every_file() {
    let root = repo_root();
    let abs = root.join("packages/core/engine/src/lib.rs");
    let out = test_crates(&[
        "packages/modules/svg/src/lib.rs",
        "packages/modules/svg/skia/src/lib.rs",
        "packages/modules/svg/Cargo.toml",
        abs.to_str().expect("utf-8 path"),
        "Cargo.toml",
        "docs/architecture.md",
    ]);
    assert_eq!(out.code, 0, "{}", out.all());
    let p = "-p nativeview-svg -p nativeview-svg-skia -p nativeview-engine";
    assert!(out.stdout.contains("test-crates: nativeview-svg nativeview-svg-skia nativeview-engine\n"), "{}", out.stdout);
    assert!(out.stdout.contains(&format!("cargo clippy --locked {p} --all-targets -- -D warnings")), "{}", out.stdout);
    assert!(out.stdout.contains(&format!("cargo nextest run --locked {p} --no-fail-fast")), "{}", out.stdout);
}

#[test]
fn test_crates_without_an_owned_file_runs_nothing() {
    let out = test_crates(&["Cargo.toml", "docs/a b.md", "Path/Does/Not/Exist.rs"]);
    assert_eq!(out.code, 0, "{}", out.all());
    assert_eq!(out.stdout, "test-crates: no workspace package owns the given files\n");
}

#[test]
fn kill_tree_stops_every_descendant() {
    // A suite shell -> a build driver -> a compiler, like run_suite -> cargo -> rustc.
    let out = select(
        "( bash -c 'sleep 300 & echo $! > \"$0/grandchild\"; wait' \"$BUILD_ROOT\" ) &\n\
         suite=$!\n\
         for _ in $(seq 50); do [ -s \"$BUILD_ROOT/grandchild\" ] && break; sleep 0.1; done\n\
         grandchild=\"$(cat \"$BUILD_ROOT/grandchild\")\"\n\
         kill_tree \"$suite\"; sleep 0.3\n\
         kill -0 \"$grandchild\" 2>/dev/null && echo ALIVE || echo GONE\n\
         kill -0 \"$suite\" 2>/dev/null && echo ALIVE || echo GONE\n",
    );
    assert_eq!(out.code, 0, "{}", out.stderr);
    assert_eq!(out.stdout.split_whitespace().collect::<Vec<_>>(), ["GONE", "GONE"]);
}

#[test]
fn background_lane_records_status_time_and_errexit() {
    let out = select(
        "ok() { echo fine; }; bad() { echo broken; false; echo not-reached; }\n\
         run_suite_bg Good ok note; run_suite_bg Bad bad; join_bg_suites\n",
    );
    assert_eq!(out.code, 0, "{}", out.stderr);
    let re = |p: &str| regex::Regex::new(p).expect("regex").is_match(&out.stdout);
    assert!(re(r"RECORD\|Good\|PASS\|\d+s\|note"), "{}", out.stdout);
    assert!(re(r"RECORD\|Bad\|FAIL\|\d+s\|exit code 1"), "{}", out.stdout);
    assert!(out.stdout.contains("broken"));
    assert!(!out.stdout.contains("not-reached"), "errexit holds inside a suite");
}

#[test]
fn gate_jobs_stays_within_cpus_and_keeps_a_floor() {
    let cpus: usize = std::thread::available_parallelism().map_or(4, usize::from);
    let jobs: usize = select("gate_jobs").stdout.trim().parse().expect("a number");
    assert!(jobs >= (cpus / 2).max(2) && jobs <= cpus.max(2), "{jobs} of {cpus}");
    let kept = select("CARGO_BUILD_JOBS=3; apply_gate_jobs; echo \"$CARGO_BUILD_JOBS\"");
    assert_eq!(kept.stdout.trim(), "3");
}
