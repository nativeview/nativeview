//! `[INV:host-conformance-single-source]`: cross-platform host behaviour is specified once
//! (`nativeview-host-conformance`), and every host runs the whole case list through its one
//! runner; skips are data with reasons, ratcheted down (`docs/design/archive/host-conformance.md`).

use nativeview_arch_invariants::repo_index;
use nativeview_host_conformance::{
    Host, MIN_SKIP_REASON, PENDING_RUNNER_CEILING, Runner, SKIP_CEILING, SKIPS, cases,
};

/// The text a runner must contain to run the generated loop as `host`.
fn run_call(host: Host) -> String {
    match host {
        Host::SkiaShell => "run(Host::SkiaShell".to_owned(),
        Host::Tui => "run(Host::Tui".to_owned(),
        Host::AndroidJvm | Host::Web => format!("HostConformance.run(\"{}\"", host.id()),
        _ => format!("conformance::run(\"{}\"", host.id()),
    }
}

/// [INV:host-conformance-single-source] every live runner runs the full list as its own host and
/// checks the report; none names, indexes or filters a case.
#[test]
fn every_host_runner_runs_the_whole_case_list() {
    let idx = repo_index();
    let names: Vec<&str> = cases().iter().map(|c| c.name).collect();
    let mut problems = Vec::new();
    for host in Host::ALL {
        let Runner::Live(path) = host.runner() else { continue };
        let Some(text) = idx.read_text(path) else {
            problems.push(format!("{}: runner `{path}` is missing", host.id()));
            continue;
        };
        if !text.contains(&run_call(host)) {
            problems.push(format!("{}: `{path}` never calls `{}`", host.id(), run_call(host)));
        }
        if !["assert_complete(", ".print(", ".complete()"].iter().any(|n| text.contains(n)) {
            problems.push(format!("{}: `{path}` ignores the runner's report", host.id()));
        }
        for needle in ["kCases", "kSkips", "cases()[", "cases().iter()", "cases().into_iter()"] {
            if text.contains(needle) {
                problems.push(format!("{}: `{path}` iterates or indexes the cases itself (`{needle}`)", host.id()));
            }
        }
        for name in &names {
            if text.contains(name) {
                problems.push(format!("{}: `{path}` names case `{name}` (skips live in `SKIPS`)", host.id()));
            }
        }
    }
    assert!(problems.is_empty(), "[INV:host-conformance-single-source] {problems:#?}");
}

/// [INV:host-conformance-single-source] skips and pending runners only shrink: each count equals
/// its ceiling, and every skip names a known case with a reason.
#[test]
fn skips_and_pending_runners_are_ratcheted() {
    let names: Vec<&str> = cases().iter().map(|c| c.name).collect();
    for s in SKIPS {
        assert!(names.contains(&s.case), "[INV:host-conformance-single-source] skip of unknown case `{}`", s.case);
        assert!(
            s.reason.len() >= MIN_SKIP_REASON,
            "[INV:host-conformance-single-source] skip `{}` on {} needs a reason",
            s.case,
            s.host.id()
        );
    }
    assert_eq!(
        SKIPS.len(),
        SKIP_CEILING,
        "[INV:host-conformance-single-source] SKIPS changed: lower SKIP_CEILING with it (raising it needs review)"
    );
    let pending = Host::ALL.iter().filter(|h| matches!(h.runner(), Runner::Pending(_))).count();
    assert_eq!(
        pending,
        PENDING_RUNNER_CEILING,
        "[INV:host-conformance-single-source] pending runners changed: lower PENDING_RUNNER_CEILING with them"
    );
}

/// [INV:host-conformance-single-source] the migration map only names cases that exist, so no
/// deleted host test maps to a case that silently went away.
#[test]
fn migration_map_names_existing_cases() {
    let idx = repo_index();
    let doc = idx.read_text("docs/design/archive/host-conformance.md").expect("design doc");
    let names: Vec<&str> = cases().iter().map(|c| c.name).collect();
    let families: Vec<&str> = names.iter().filter_map(|n| n.split_once('/').map(|(f, _)| f)).collect();
    let unknown: Vec<&str> = doc
        .split('`')
        .skip(1)
        .step_by(2)
        .filter(|t| t.split_once('/').is_some_and(|(f, s)| families.contains(&f) && !s.contains('/') && !s.contains('.')))
        .filter(|t| !names.contains(t))
        .collect();
    assert!(unknown.is_empty(), "[INV:host-conformance-single-source] the migration map names unknown cases: {unknown:?}");
}

/// [INV:host-conformance-single-source] every opt-in pack conformance runner executes the full
/// generated pack suite for its host without filtering or naming individual cases.
#[test]
fn every_pack_conformance_runner_runs_the_whole_pack_list() {
    let idx = repo_index();
    let runners: &[(&str, &str, &str, &str)] = &[
        (
            "skia-shell",
            "hosts/skia-shell/src/window/conformance_tests.rs",
            "run(Host::SkiaShell, &pack_cases()",
            ".assert_complete(Host::SkiaShell)",
        ),
        (
            "macos",
            "hosts/macos-shell/tests/pack_conformance.mm",
            "pack::run(\"macos\"",
            ".print(",
        ),
        (
            "gtk",
            "hosts/gtk-shell/tests/pack_conformance.cpp",
            "pack::run(\"gtk\"",
            ".print(",
        ),
        (
            "qt",
            "hosts/qt-shell/tests/pack_conformance.cpp",
            "pack::run(\"qt\"",
            ".print(",
        ),
        (
            "android-jvm",
            "packages/packs/standard-android/src/test/kotlin/io/github/nativeview/compose/PackConformanceTest.kt",
            "PackConformance.run(\"android-jvm\"",
            ".complete()",
        ),
        (
            "web",
            "hosts/web-shell/e2e/conformance.mjs",
            "PackConformance.run(\"web\"",
            "finishConformanceSuite(",
        ),
    ];
    let mut problems = Vec::new();
    for &(host, path, needle, report_needle) in runners {
        let Some(text) = idx.read_text(path) else {
            problems.push(format!("{host}: pack runner `{path}` is missing"));
            continue;
        };
        let Some(call_pos) = text.find(needle) else {
            problems.push(format!("{host}: `{path}` never calls `{needle}`"));
            continue;
        };
        if !text[call_pos..].contains(report_needle) {
            problems.push(format!(
                "{host}: `{path}` ignores the pack runner's report (missing `{report_needle}` after `{needle}`)"
            ));
        }
        for forbidden in [
            "kCases",
            "kSkips",
            "cases()[",
            "cases().",
            "PackConformance.cases(",
            "PackConformance.SKIPS",
            "pack_cases()[",
            "pack_cases().iter()",
            "pack_cases().into_iter()",
            "pack/",
        ] {
            if text.contains(forbidden) {
                problems.push(format!("{host}: `{path}` filters or names pack cases directly (`{forbidden}`)"));
            }
        }
    }
    assert!(problems.is_empty(), "[INV:host-conformance-single-source] pack runners: {problems:#?}");
}

/// [INV:host-conformance-single-source] every desktop host runs the single-sourced Direct-FFI +
/// `desktop-menu` pack conformance suite and checks its report without filtering cases.
#[test]
fn every_direct_pack_conformance_runner_runs_the_whole_direct_suite() {
    let idx = repo_index();
    let runners: &[(&str, &str, &str, &str, &str)] = &[
        (
            "skia-shell",
            "hosts/skia-shell/src/window/conformance_tests.rs",
            "run_direct_pack(Host::SkiaShell",
            "",
            ".assert_complete(Host::SkiaShell)",
        ),
        (
            "macos",
            "hosts/macos-shell/tests/os_modules.mm",
            "nv::host::pack_direct::run(",
            "\"macos\"",
            "CHECK(direct_report.print(\"macos (pack_direct)\"))",
        ),
        (
            "gtk",
            "hosts/gtk-shell/tests/direct_modules.cpp",
            "nv::host::pack_direct::run(",
            "\"gtk\"",
            "NV_CHECK(direct_report.print(\"gtk (pack_direct)\"))",
        ),
        (
            "qt",
            "hosts/qt-shell/tests/direct_modules.cpp",
            "nv::host::pack_direct::run(",
            "\"qt\"",
            "NV_CHECK(direct_report.print(\"qt (pack_direct)\"))",
        ),
    ];
    let mut problems = Vec::new();
    for &(host, path, needle, host_arg, report_needle) in runners {
        let Some(text) = idx.read_text(path) else {
            problems.push(format!("{host}: direct-pack runner `{path}` is missing"));
            continue;
        };
        let Some(call_pos) = text.find(needle) else {
            problems.push(format!("{host}: `{path}` never calls `{needle}`"));
            continue;
        };
        let after_call = &text[call_pos + needle.len()..];
        if !host_arg.is_empty() && !after_call.trim_start().starts_with(host_arg) {
            problems.push(format!(
                "{host}: `{path}` does not pass `{host_arg}` as the first argument to `{needle}`"
            ));
        }
        if !text[call_pos..].contains(report_needle) {
            problems.push(format!(
                "{host}: `{path}` ignores or does not assert the direct-pack report (missing `{report_needle}` after `{needle}`)"
            ));
        }
        for forbidden in ["pack_direct/", "kExpectedMenuInitial", "kExpectedMenuPatched"] {
            if text.contains(forbidden) {
                problems.push(format!(
                    "{host}: `{path}` filters or duplicates direct-pack vectors (`{forbidden}`)"
                ));
            }
        }
    }
    assert!(
        problems.is_empty(),
        "[INV:host-conformance-single-source] direct-pack runners: {problems:#?}"
    );
}
