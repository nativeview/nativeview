//! `scripts/check-all.sh` selection (`--only`, `SUITE_IDS`), its background lane and `kill_tree`
//! (scripts/check-select.sh), and `nv-repo affected` + `scripts/test-affected.sh`.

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
            nextest.contains(&format!("-p {pkg}")),
            "expected {pkg} in the nextest selection: {nextest}"
        );
    }
}

#[test]
fn the_suite_table_only_names_known_suites() {
    let ids = suite_ids();
    let docs = std::fs::read_to_string(repo_root().join("docs/iteration-speed.md")).expect("docs/iteration-speed.md");
    let named: BTreeSet<&str> = regex::Regex::new(r"--only ([a-z0-9][a-z0-9,-]*)")
        .expect("regex")
        .captures_iter(&docs)
        .flat_map(|c| c.get(1).expect("ids").as_str().split(','))
        .collect();
    assert!(named.len() >= 10, "{named:?}");
    for id in named {
        assert!(ids.contains(id), "docs/iteration-speed.md: unknown suite id '{id}'");
    }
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
    let bin = tmp();
    let fails: String = fail.iter().map(|(p, code)| format!("case \"$*\" in {p}) exit {code};; esac\n")).collect();
    put(bin.path(), "cargo", format!("#!/bin/sh\n[ \"$1\" = metadata ] && exec '{real}' \"$@\"\necho \"cargo $*\"\n{fails}"));
    Command::new("chmod").arg("+x").arg(bin.path().join("cargo")).status().expect("chmod");
    let mut cmd = Command::new("bash");
    cmd.arg(repo_root().join("scripts").join(script))
        .args(args)
        .env("NV_REPO_TOOL", common::NV_REPO)
        .env_remove("NV_TEST_AFFECTED_MAX_PKGS")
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
fn nv_cargo_uses_the_cargo_on_path_without_capping_build_jobs() {
    // Scripts and agents share one accelerator (a `cargo` shim) only if nothing here picks another
    // build tool, and a lone build gets the whole machine only if nothing here sets a job count.
    let run_with = |function: &str, envs: &[(&str, &str)]| {
        let bin = tmp();
        put(bin.path(), "cargo", "#!/bin/sh\necho \"cargo $* jobs=${CARGO_BUILD_JOBS:-unset} tests=${NEXTEST_TEST_THREADS:-unset}\"\nexit 7\n");
        put(bin.path(), "forge", "#!/bin/sh\necho \"forge $*\"\n");
        for tool in ["cargo", "forge"] {
            Command::new("chmod").arg("+x").arg(bin.path().join(tool)).status().expect("chmod");
        }
        let mut cmd = Command::new("bash");
        cmd.arg("-c")
            .arg(format!("source '{}'; {function} nextest run --locked", repo_root().join("scripts/lib/cargo.sh").display()))
            .env_remove("CI")
            .env_remove("CARGO_BUILD_JOBS")
            .env_remove("NEXTEST_TEST_THREADS")
            .env("PATH", format!("{}:{}", bin.path().display(), std::env::var("PATH").unwrap_or_default()));
        for (k, v) in envs {
            cmd.env(k, v);
        }
        run_cmd(cmd, None)
    };
    for function in ["nv_cargo", "nv_cargo_exec"] {
        let local = run_with(function, &[]);
        assert_eq!(local.code, 7, "cargo's exit code is kept: {}", local.all());
        assert!(local.stdout.starts_with("cargo nextest run --locked jobs=unset tests="), "{function}: {}", local.stdout);
        assert!(!local.stdout.contains("tests=unset"), "{function}: {}", local.stdout);
        let explicit = run_with(function, &[("CARGO_BUILD_JOBS", "3"), ("NEXTEST_TEST_THREADS", "2")]);
        assert_eq!(explicit.stdout, "cargo nextest run --locked jobs=3 tests=2\n", "{function}: the caller's choice wins");
        let ci = run_with(function, &[("CI", "true")]);
        assert_eq!(ci.stdout, "cargo nextest run --locked jobs=unset tests=unset\n", "{function}");
    }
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
    // `--owners`: the owning packages alone, also for files that affect everything.
    let owners = common::nv_repo(&["affected", "--owners", svg.to_str().expect("utf-8"), "rust-toolchain.toml"], None);
    let names: Vec<&str> = owners.stdout.lines().filter_map(|l| l.split('\t').next()).collect();
    assert_eq!(names, ["nativeview-svg-skia"], "{}", owners.all());
}

/// The nextest line of a `test-affected.sh` run with the fake cargo.
#[expect(clippy::panic, reason = "a test helper that names what is missing")]
fn nextest_line(out: &Run) -> &str {
    out.stdout.lines().find(|l| l.starts_with("cargo nextest run")).unwrap_or_else(|| panic!("no nextest line:\n{}", out.all()))
}

#[test]
fn test_affected_runs_nextest_and_doctests_for_the_affected_packages() {
    let out = test_affected(&["--files", "packages/modules/svg/skia/src/lib.rs", "packages/modules/svg/skia/deleted.rs"], &[]);
    assert_eq!(out.code, 0, "{}", out.all());
    assert!(out.stdout.contains("cargo build --locked -p nativeview-example-kitchen-sink"), "{}", out.stdout);
    let nextest = nextest_line(&out);
    assert!(nextest.contains("-p nativeview-svg-skia"), "{nextest}");
    assert!(!nextest.contains("--workspace"), "only the selected packages are built: {nextest}");
    assert!(!nextest.contains("nativeview-arch-invariants"), "arch invariants have a row of their own: {nextest}");
    let ex_check = out
        .stdout
        .lines()
        .find(|l| l.starts_with("cargo check") && l.contains("packages/modules/svg/example/Cargo.toml"))
        .expect("affected module example check");
    assert!(ex_check.contains("--all-targets") && ex_check.contains("/module-examples"), "{ex_check}");
    for bad in [&["--files"][..], &["--diff", "a", "b"], &["--all", "x"], &[]] {
        assert_eq!(test_affected(bad, &[]).code, 2, "{bad:?}");
    }
}

#[test]
fn test_affected_tests_the_whole_workspace_only_when_asked_to() {
    let all = test_affected(&["--all"], &[]);
    assert_eq!(all.code, 0, "{}", all.all());
    assert!(nextest_line(&all).contains("--workspace --exclude nativeview-arch-invariants"), "{}", all.stdout);

    // A core crate reaches more packages than the limit: only its owner is tested, and the output says so.
    let core = test_affected(&["--files", "packages/core/abi/src/lib.rs"], &[]);
    assert_eq!(core.code, 0, "{}", core.all());
    assert!(nextest_line(&core).ends_with("--no-tests=pass -p nativeview-abi"), "{}", core.stdout);
    assert!(core.stdout.contains("testing only the packages that own them; --all tests everything"), "{}", core.stdout);

    // A setting no package owns affects all of them: nothing is tested, and that is no success.
    let setting = test_affected(&["--files", "rust-toolchain.toml"], &[]);
    assert_eq!(setting.code, 1, "{}", setting.all());
    assert!(!setting.stdout.contains("cargo nextest"), "{}", setting.stdout);
    assert!(setting.stderr.contains("affect every package and belong to none: nothing was tested"), "{}", setting.stderr);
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
fn test_affected_runs_every_stage_and_lists_each_failure() {
    let files = ["--files", "packages/modules/svg/skia/src/lib.rs"];
    let out = test_affected(&files, &[("build*", 101), ("nextest*", 100)]);
    assert_eq!(out.code, 1, "{}", out.all());
    assert!(out.stdout.contains("cargo test --locked --doc"), "doctests still run: {}", out.stdout);
    assert!(out.stderr.contains("2 failed stage(s)"), "{}", out.stderr);
    assert!(out.stderr.contains("host cdylibs (exit 101)") && out.stderr.contains("affected tests (exit 100)"), "{}", out.stderr);
    let lone = test_affected(&files, &[("test*--doc*", 101)]);
    assert_eq!(lone.code, 1, "{}", lone.all());
    assert!(lone.stderr.contains("1 failed stage(s)") && lone.stderr.contains("affected doctests"), "{}", lone.stderr);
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
fn attempt_reports_every_failed_step_and_fails_the_suite() {
    let out = select(
        "steps() { attempt sh -c 'exit 3'; echo SECOND; V=set attempt sh -c 'echo $V'; attempt false; echo THIRD; }\n\
         good() { attempt true; }\n\
         strict() { attempt true; false; echo UNREACHED; }\n\
         for suite in steps good strict; do set +e; suite_body $suite; echo \"$suite=$?\"; set -e; done\n",
    );
    assert_eq!(out.stdout, "SECOND\nset\nTHIRD\nsteps=1\ngood=0\nstrict=1\n", "{}", out.stderr);
    assert!(out.stderr.contains("step failed: sh -c exit 3") && out.stderr.contains("step failed: false"), "{}", out.stderr);
}

/// The workspace suites with a fake `cargo` whose build fails for the packages in `broken`.
fn run_all_tests(broken: &str, args: &str) -> Run {
    let dir = tmp();
    let script = format!(
        "set -euo pipefail; REPO_ROOT='{root}'; BUILD_ROOT='{build}'; unset CI; source '{root}/scripts/suites/rust.sh'; with_display() {{ \"$@\"; }}\n\
         cargo() {{ [ \"$1 $2\" = 'nextest --version' ] && return 0; echo \"cargo $*\"; [ \"$1\" = build ] || return 0\n\
           local p; for p in {broken}; do echo \"error: could not compile \\`$p\\` (lib) due to 1 previous error\"; done\n\
           [ -z '{broken}' ]; }}\n\
         run_all_tests {args}\n",
        root = repo_root().display(),
        build = dir.path().display(),
    );
    let mut cmd = Command::new("bash");
    cmd.args(["-c", &script]);
    run_cmd(cmd, None)
}

#[test]
fn a_package_that_does_not_compile_leaves_the_others_tested() {
    let all = run_all_tests("", "--workspace --exclude x");
    assert_eq!(all.code, 0, "{}", all.all());
    assert!(all.stdout.contains("cargo nextest run --locked --no-fail-fast --no-tests=pass --workspace --exclude x\n"), "{}", all.all());
    assert!(all.stdout.contains("--doc --workspace --exclude x\n"), "{}", all.all());

    let workspace = run_all_tests("b c", "--workspace --exclude x");
    assert_eq!(workspace.code, 1);
    assert!(workspace.stdout.contains("--no-tests=pass --workspace --exclude x --exclude b --exclude c\n"), "{}", workspace.all());

    let named = run_all_tests("b", "-p a -p b");
    assert_eq!(named.code, 1);
    assert!(named.stdout.contains("--no-tests=pass -p a\n"), "{}", named.all());
    assert!(named.stderr.contains("not compiled, so not tested: b"), "{}", named.all());

    let none = run_all_tests("a b", "-p a -p b");
    assert_eq!(none.code, 1);
    assert!(!none.stdout.contains("nextest run"), "{}", none.all());
}

/// `.github/ci/plan.mjs` exits non-zero when a suite of `SUITE_IDS` runs in no CI job.
#[test]
fn ci_runs_every_suite_and_selects_single_jobs() {
    let plan = |only: &str| {
        let mut cmd = Command::new("node");
        cmd.arg(repo_root().join(".github/ci/plan.mjs")).env("ONLY", only);
        run_cmd(cmd, None)
    };
    let all = plan("");
    assert_eq!(all.code, 0, "{}", all.stderr);
    assert!(all.stdout.starts_with("matrix={\"include\":[") && all.stdout.lines().count() == 1, "{}", all.stdout);
    let one = plan(" web ");
    assert!(one.stdout.contains("\"id\":\"web\"") && one.stdout.matches("\"id\"").count() == 1, "{}", one.all());
    assert_eq!(plan("web,nope").code, 1);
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
