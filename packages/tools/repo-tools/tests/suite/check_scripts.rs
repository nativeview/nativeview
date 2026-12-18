//! `scripts/check-all.sh` selection (`--only`, `SUITE_IDS`), its background lane and `kill_tree`
//! (scripts/check-select.sh), `nv-repo affected` + `scripts/test-affected.sh` and the
//! `.pi/land.json` rules that call them.

use crate::common;

use std::collections::BTreeSet;
use std::process::Command;

use crate::common::{put, repo_root, run_cmd, tmp, Run};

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
fn test_affected_selects_tui_backend_shell_and_module_leaves() {
    let out = test_affected(
        &[
            "--files",
            "packages/backends/tui/src/lib.rs",
            "hosts/tui-shell/src/main.rs",
            "packages/modules/svg/tui/src/lib.rs",
        ],
        &[],
    );
    assert_eq!(out.code, 0, "{}", out.all());
    let nextest = out
        .stdout
        .lines()
        .find(|l| l.starts_with("cargo nextest "))
        .unwrap_or_else(|| panic!("no nextest invocation:\n{}", out.stdout));
    for pkg in ["nativeview-backend-tui", "nativeview-tui-shell", "nativeview-svg-tui"] {
        assert!(
            nextest.contains(&format!("package(={pkg})")),
            "expected {pkg} in affected nextest filter: {nextest}"
        );
    }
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

/// `scripts/<script> ARGS` with a fake `cargo` that prints its arguments (and forwards
/// `cargo metadata`, which `nv-repo affected` reads, to the cargo running this test: `$CARGO`, not
/// the first `cargo` on PATH, which may be a wrapper's shim that would find the fake again). An
/// invocation matching one of the `fail` shell `case` patterns (no spaces) on its arguments exits with its code after
/// printing (nextest: 100 tests failed, 101 the build failed).
fn test_affected(args: &[&str], fail: &[(&str, u8)]) -> Run {
    fake_cargo("test-affected.sh", args, fail)
}

fn fake_cargo(script: &str, args: &[&str], fail: &[(&str, u8)]) -> Run {
    let real = std::env::var("CARGO").expect("cargo sets CARGO for tests");
    // The scripts pass the pinned toolchain (`rust-toolchain.toml`) to Forge as `+<channel>`.
    let pinned: toml::Table = std::fs::read_to_string(repo_root().join("rust-toolchain.toml"))
        .expect("rust-toolchain.toml")
        .parse()
        .expect("rust-toolchain.toml parses");
    let channel = pinned["toolchain"]["channel"].as_str().expect("toolchain.channel");
    let forge = format!("forge +{channel}");
    let bin = tmp();
    let fails: String = fail.iter().map(|(p, code)| format!("case \"$*\" in {p}) exit {code};; esac\n")).collect();
    put(bin.path(), "cargo", format!("#!/bin/sh\n[ \"$1\" = metadata ] && exec '{real}' \"$@\"\necho \"cargo $*\"\n{fails}"));
    Command::new("chmod").arg("+x").arg(bin.path().join("cargo")).status().expect("chmod");
    let mut cmd = Command::new("bash");
    cmd.arg(repo_root().join("scripts").join(script))
        .args(args)
        .env("NV_REPO_TOOL", common::NV_REPO)
        // The agent runner (`test_changed`) sets this and would turn "all packages" into a build only.
        .env_remove("LAND_RUNNER")
        .env_remove("LAND_BASE")
        // Isolate fake `cargo` tests from a locally installed `forge` binary.
        .env("NV_NO_FORGE", "1")
        .env("PATH", format!("{}:{}", bin.path().display(), std::env::var("PATH").unwrap_or_default()));
    run_cmd(cmd, None)
}

#[test]
fn cargo_affected_runs_one_subcommand_over_the_affected_packages() {
    let leaf = ["--files", "packages/modules/svg/skia/src/lib.rs", "--", "clippy", "--locked", "--", "-D", "warnings"];
    let out = fake_cargo("cargo-affected.sh", &leaf, &[]);
    assert_eq!(out.code, 0, "{}", out.all());
    let line = out.stdout.lines().find(|l| l.starts_with("cargo clippy")).expect("clippy line");
    assert!(line.starts_with("cargo clippy -p ") && line.contains("-p nativeview-svg-skia"), "{line}");
    assert!(line.ends_with("--locked -- -D warnings") && !line.contains("--workspace"), "{line}");
    let all = fake_cargo("cargo-affected.sh", &["--files", "rust-toolchain.toml", "--", "check", "--all-targets"], &[]);
    assert!(all.stdout.contains("cargo check --workspace --all-targets"), "{}", all.all());
    // A failing cargo fails the script.
    assert_eq!(fake_cargo("cargo-affected.sh", &["--files", "rust-toolchain.toml", "--", "check"], &[("check*", 101)]).code, 101);
    for bad in [&["--files", "x"][..], &["--files", "--", "check"], &["--files", "x", "--"], &[]] {
        assert_eq!(fake_cargo("cargo-affected.sh", bad, &[]).code, 2, "{bad:?}");
    }
}

#[test]
fn nv_cargo_routes_through_forge_when_installed_and_falls_back_cleanly() {
    // The scripts pass the pinned toolchain (`rust-toolchain.toml`) to Forge as `+<channel>`.
    let pinned: toml::Table = std::fs::read_to_string(repo_root().join("rust-toolchain.toml"))
        .expect("rust-toolchain.toml")
        .parse()
        .expect("rust-toolchain.toml parses");
    let channel = pinned["toolchain"]["channel"].as_str().expect("toolchain.channel");
    let forge = format!("forge +{channel}");
    let real = std::env::var("CARGO").expect("cargo sets CARGO for tests");
    let run_with = |forge_help: &str, envs: &[(&str, &str)]| {
        let bin = tmp();
        put(bin.path(), "cargo", format!("#!/bin/sh\n[ \"$1\" = metadata ] && exec '{real}' \"$@\"\necho \"cargo $*\"\n"));
        put(bin.path(), "forge", format!("#!/bin/sh\n[ \"$1\" = --help ] && {{ echo \"{forge_help}\"; exit 0; }}\necho \"forge $*\"\n"));
        for tool in ["cargo", "forge"] {
            Command::new("chmod").arg("+x").arg(bin.path().join(tool)).status().expect("chmod");
        }
        let mut cmd = Command::new("bash");
        cmd.arg(repo_root().join("scripts/test-affected.sh"))
            .args(["--files", "packages/core/layout/src/lib.rs"])
            .env("NV_REPO_TOOL", common::NV_REPO)
            .env_remove("CI")
            .env_remove("NV_NO_FORGE")
            .env_remove("NV_FORGE_LLVM")
            .env_remove("LAND_RUNNER")
            .env_remove("LAND_BASE")
            .env("PATH", format!("{}:{}", bin.path().display(), std::env::var("PATH").unwrap_or_default()));
        for (k, v) in envs {
            cmd.env(k, v);
        }
        run_cmd(cmd, None)
    };

    // Forge with nextest support routes build, nextest, and doctests through `forge +<tc>`.
    let with_nextest = run_with("usage: forge build | test | nextest | check", &[]);
    assert_eq!(with_nextest.code, 0, "{}", with_nextest.all());
    assert!(with_nextest.stdout.contains(&format!("{forge} build --locked -p nativeview-example-kitchen-sink")), "{}", with_nextest.stdout);
    assert!(with_nextest.stdout.contains(&format!("{forge} nextest run --locked")), "{}", with_nextest.stdout);
    assert!(!with_nextest.stdout.lines().any(|l| l.starts_with("cargo ")), "{}", with_nextest.stdout);

    // Stock Forge without nextest support falls back to `cargo` for nextest only.
    let stock = run_with("usage: forge build | test | check", &[]);
    assert_eq!(stock.code, 0, "{}", stock.all());
    assert!(stock.stdout.contains(&format!("{forge} build --locked")), "{}", stock.stdout);
    assert!(stock.stdout.contains("cargo nextest run --locked"), "{}", stock.stdout);

    // CI stays on plain `cargo` (GHCR OCI kache).
    let ci = run_with("usage: forge build | test | nextest | check", &[("CI", "true")]);
    assert_eq!(ci.code, 0, "{}", ci.all());
    assert!(!ci.stdout.lines().any(|l| l.starts_with("forge ")), "{}", ci.stdout);

    // NV_FORGE_LLVM=1 passes `--llvm` while keeping Forge's shared store.
    let llvm = run_with("usage: forge build | test | nextest | check", &[("NV_FORGE_LLVM", "1")]);
    assert_eq!(llvm.code, 0, "{}", llvm.all());
    assert!(llvm.stdout.contains(&format!("{forge} --llvm build --locked -p nativeview-example-kitchen-sink")), "{}", llvm.stdout);
    assert!(llvm.stdout.contains(&format!("{forge} --llvm nextest run --locked")), "{}", llvm.stdout);
}

#[test]
fn affected_lists_owners_dependents_and_readers_of_the_real_workspace() {
    let root = repo_root();
    let svg = root.join("packages/modules/svg/skia/src/lib.rs");
    let out = common::nv_repo(&["affected", svg.to_str().expect("utf-8"), "docs/never/read.md"], None);
    assert_eq!(out.code, 0, "{}", out.stderr);
    assert_eq!(out.stdout, "ALL\n", "a file no package owns or reads selects everything");
    let out = common::nv_repo(&["affected", svg.to_str().expect("utf-8")], None);
    assert_eq!(out.code, 0, "{}", out.stderr);
    let names: BTreeSet<&str> = out.stdout.lines().filter_map(|l| l.split('\t').next()).collect();
    assert!(names.contains("nativeview-svg-skia"), "{}", out.stdout);
    assert!(names.contains("nativeview-arch-invariants"), "computed-path readers are always selected: {}", out.stdout);
    assert!(!names.contains("nativeview-abi"), "dependencies of the owner are not affected: {}", out.stdout);
    assert!(out.stdout.lines().all(|l| l.ends_with("\t0") || l.ends_with("\t1")), "{}", out.stdout);
    // A workspace-wide setting selects everything; an unchanged lock selects only its readers.
    assert_eq!(common::nv_repo(&["affected", "rust-toolchain.toml"], None).stdout, "ALL\n");
    let lock = common::nv_repo(&["affected", "--base", "HEAD", "Cargo.lock"], None);
    assert_eq!(lock.code, 0, "{}", lock.stderr);
    assert!(!lock.stdout.contains("nativeview-svg-skia"), "{}", lock.stdout);
    assert_eq!(common::nv_repo(&["affected", "--base", "no-such-rev", "Cargo.lock"], None).stdout, "ALL\n");
    assert_ne!(common::nv_repo(&["affected"], None).code, 0, "at least one file is required");
}

#[test]
fn test_affected_runs_nextest_and_doctests_for_the_affected_packages() {
    let out = test_affected(&["--files", "packages/modules/svg/skia/src/lib.rs", "packages/modules/svg/skia/deleted.rs"], &[]);
    assert_eq!(out.code, 0, "{}", out.all());
    assert!(out.stdout.contains("cargo build --locked -p nativeview-example-kitchen-sink"), "{}", out.stdout);
    assert!(out.stdout.contains("affected packages by the given paths"), "{}", out.stdout);
    let nextest = out.stdout.lines().find(|l| l.starts_with("cargo nextest run")).expect("nextest line");
    assert!(nextest.contains("package(=nativeview-svg-skia)"), "{nextest}");
    assert!(!nextest.contains("package(=nativeview-arch-invariants)"), "arch invariants run in their own rule: {nextest}");
    let ex_check = out
        .stdout
        .lines()
        .find(|l| l.starts_with("cargo check") && l.contains("packages/modules/svg/example/Cargo.toml"))
        .expect("affected module example check");
    assert!(ex_check.contains("--all-targets") && ex_check.contains("/module-examples"), "{ex_check}");
    let all = test_affected(&["--files", "rust-toolchain.toml"], &[]);
    assert!(all.stdout.contains("workspace tests: all packages"), "{}", all.all());
    assert!(all.stdout.contains("cargo nextest run --locked --workspace --exclude nativeview-arch-invariants"), "{}", all.stdout);
    for bad in [&["--files"][..], &["--diff", "a", "b"], &["--all", "x"], &[]] {
        assert_eq!(test_affected(bad, &[]).code, 2, "{bad:?}");
    }
}

#[test]
fn check_module_examples_dedups_and_uses_shared_target_dir() {
    let out = fake_cargo(
        "check-module-examples.sh",
        &[
            "--no-web",
            "--files",
            "packages/modules/svg/src/lib.rs",
            "packages/modules/svg/example/src/app.rs",
            "packages/modules/button/src/lib.rs",
            "packages/core/layout/src/lib.rs",
        ],
        &[],
    );
    assert_eq!(out.code, 0, "{}", out.all());
    let checks: Vec<&str> = out.stdout.lines().filter(|l| l.starts_with("cargo check")).collect();
    assert_eq!(checks.len(), 1, "svg deduped once, button has no example: {checks:?}");
    assert!(checks[0].contains("--manifest-path packages/modules/svg/example/Cargo.toml"), "{}", checks[0]);
    assert!(checks[0].contains("--all-targets") && checks[0].contains("/module-examples"), "{}", checks[0]);
    // Non-module files are a silent no-op.
    let noop = fake_cargo("check-module-examples.sh", &["--no-web", "--files", "packages/core/layout/src/lib.rs"], &[]);
    assert_eq!(noop.code, 0, "{}", noop.all());
    assert!(noop.stdout.trim().is_empty(), "{}", noop.stdout);
    // Failures propagate non-zero exit status.
    let fail = fake_cargo("check-module-examples.sh", &["--no-web", "svg"], &[("check*", 101)]);
    assert_eq!(fail.code, 1, "{}", fail.all());
    assert!(fail.stderr.contains("svg native (exit 101)"), "{}", fail.stderr);
}

#[test]
fn test_affected_runs_every_stage_and_retries_a_broken_workspace_build_with_the_affected_packages() {
    let files = ["--files", "packages/modules/svg/skia/src/lib.rs"];
    // The host cdylib build and the workspace-wide test build fail (a compile error elsewhere).
    let out = test_affected(&files, &[("build*", 101), ("nextest*--workspace*", 101)]);
    assert_eq!(out.code, 1, "{}", out.all());
    let ran: Vec<&str> = out.stdout.lines().filter(|l| l.starts_with("cargo ")).collect();
    let fallback = ran.iter().find(|l| l.starts_with("cargo nextest run") && !l.contains("--workspace")).expect("fallback nextest");
    assert!(fallback.contains("-p nativeview-svg-skia") && !fallback.contains("-E"), "{fallback}");
    assert!(!fallback.contains("nativeview-arch-invariants"), "{fallback}");
    assert!(ran.iter().any(|l| l.starts_with("cargo test --locked --doc")), "doctests still run: {}", out.stdout);
    assert!(out.stderr.contains("2 failed stage(s)"), "{}", out.stderr);
    assert!(out.stderr.contains("host cdylibs (exit 101)") && out.stderr.contains("affected tests (exit 101)"), "{}", out.stderr);
    // A test failure (not a build failure, exit != 101) is not retried; the doctests still run.
    let tests_red = test_affected(&files, &[("nextest*", 100)]);
    assert_eq!(tests_red.code, 1, "{}", tests_red.all());
    assert_eq!(tests_red.stdout.lines().filter(|l| l.starts_with("cargo nextest")).count(), 1, "{}", tests_red.stdout);
    assert!(tests_red.stdout.contains("cargo test --locked --doc"), "{}", tests_red.stdout);
    let lone = test_affected(&files, &[("test*--doc*", 101)]);
    assert_eq!(lone.code, 1, "{}", lone.all());
    assert!(lone.stderr.contains("1 failed stage(s)") && lone.stderr.contains("affected doctests"), "{}", lone.stderr);
    // ALL under test_changed: a failed cdylib build does not skip the test build.
    let all = test_affected(&["--files", "rust-toolchain.toml"], &[("build*", 101)]);
    assert_eq!(all.code, 1, "{}", all.all());
    assert!(all.stdout.contains("cargo nextest run --locked --workspace"), "{}", all.stdout);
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
