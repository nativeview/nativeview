//! Architectural invariant tests for native `nve.svg` rendering on every native platform host.

use nve_arch_invariants::{assert_no_violations, repo_index, svg_native_guard};
use svg_native_guard::{check_sources, CALL_SITES, EXEMPT_HOSTS, RENDERERS};

/// Enforces [INV:svg-native-every-host].
#[test]
fn every_native_host_draws_svg_with_its_platform_path_api() {
    let violations = svg_native_guard::check_svg_native_every_host(repo_index());
    assert_no_violations(
        "every native host renders nve.svg through its own vector path API ([INV:svg-native-every-host])",
        &violations,
    );
}

/// Every file the guard names, with one file's code replaced by `doctored`.
fn reader(file: &'static str, doctored: String) -> impl Fn(&str) -> Option<String> {
    move |f| Some(if f == file { doctored.clone() } else { all_tokens(f) })
}

/// Synthetic code holding every required token of `file`.
fn all_tokens(file: &str) -> String {
    RENDERERS
        .iter()
        .chain(svg_native_guard::DRIVERS)
        .chain(CALL_SITES)
        .filter(|r| r.file == file)
        .flat_map(|r| r.tokens.iter().map(|t| format!("x = {t}\n")))
        .collect()
}

fn hosts() -> Vec<String> {
    let mut dirs: Vec<String> = RENDERERS
        .iter()
        .chain(CALL_SITES)
        .filter_map(|r| Some(r.file.strip_prefix("hosts/")?.split('/').next()?.to_owned()))
        .chain(EXEMPT_HOSTS.iter().map(|(d, _)| (*d).to_owned()))
        .collect();
    dirs.sort();
    dirs.dedup();
    dirs
}

#[test]
fn synthetic_sources_with_every_token_pass() {
    let v = check_sources(|f| Some(all_tokens(f)), &hosts());
    assert!(v.is_empty(), "{v:?}");
}

#[test]
fn a_token_only_in_comments_fails() {
    let file = "hosts/gtk-shell/NveGtkReconciler.cpp";
    for doctored in [
        "// (void)render_svg_to_cairo(cr, w, h, pic, tint);\n",
        "/* render_svg_to_cairo(cr, w, h, pic, tint); */ int x = 0;\n",
        "/// render_svg_to_cairo( documented, never called\n",
    ] {
        let v = check_sources(reader(file, doctored.to_owned()), &hosts());
        assert!(
            v.iter().any(|v| v.path == file && v.snippet == "render_svg_to_cairo("),
            "comment-only call site must fail: {doctored:?} -> {v:?}"
        );
    }
    let renderer = "hosts/qt-shell/NveQtSvg.cpp";
    let commented = all_tokens(renderer).replace("Qt::OddEvenFill", "/* Qt::OddEvenFill */");
    let v = check_sources(reader(renderer, commented), &hosts());
    assert!(v.iter().any(|v| v.path == renderer && v.snippet == "Qt::OddEvenFill"), "{v:?}");
}

#[test]
fn every_host_dir_is_covered_or_exempt() {
    let mut dirs = hosts();
    dirs.push("tizen-shell".to_owned());
    let v = check_sources(|f| Some(all_tokens(f)), &dirs);
    assert!(v.iter().any(|v| v.path == "hosts/tizen-shell"), "an uncovered host must fail: {v:?}");

    let without_exempt: Vec<String> = hosts().into_iter().filter(|d| d != EXEMPT_HOSTS[0].0).collect();
    let v = check_sources(|f| Some(all_tokens(f)), &without_exempt);
    assert!(v.iter().any(|v| v.path == format!("hosts/{}", EXEMPT_HOSTS[0].0)), "a stale exemption must fail: {v:?}");
}

#[test]
fn a_missing_file_fails() {
    let file = "hosts/apple-common/NveAppleSvgView.mm";
    let v = check_sources(|f| (f != file).then(|| all_tokens(f)), &hosts());
    assert!(v.iter().any(|v| v.path == file), "{v:?}");
}
