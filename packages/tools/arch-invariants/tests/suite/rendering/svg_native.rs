//! Architectural invariant tests for native `nv.svg` rendering on every native platform host.

use nativeview_arch_invariants::{assert_no_violations, repo_index, svg_native_guard};
use svg_native_guard::{
    check_sources, check_sources_with_tables, Required, CALL_SITES, EXEMPT_BACKENDS, EXEMPT_HOSTS, RENDERERS,
};

/// Enforces [INV:svg-native-every-host].
#[test]
fn every_native_host_draws_svg_with_its_platform_path_api() {
    let violations = svg_native_guard::check_svg_native_every_host(repo_index());
    assert_no_violations(
        "every native host renders nv.svg through its own vector path API ([INV:svg-native-every-host])",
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
        .flat_map(|r| r.tokens)
        .map(|t| {
            // A required call prefix includes the opening parenthesis. The Rust
            // comment stripper lexes the whole fixture, so close the call too.
            let end = if t.ends_with('(') { ")" } else { "" };
            format!("x = {t}{end}\n")
        })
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

fn backends() -> Vec<String> {
    let mut dirs: Vec<String> = RENDERERS
        .iter()
        .chain(CALL_SITES)
        .filter_map(|r| svg_native_guard::unit_dir_of(r.file)?.strip_prefix("packages/backends/").map(str::to_owned))
        .chain(EXEMPT_BACKENDS.iter().map(|(d, _)| (*d).to_owned()))
        .collect();
    dirs.sort();
    dirs.dedup();
    dirs
}

#[test]
fn synthetic_sources_with_every_token_pass() {
    let v = check_sources(|f| Some(all_tokens(f)), &hosts(), &backends());
    assert!(v.is_empty(), "{v:?}");
}

#[test]
fn terminal_replay_requires_both_dispatch_and_paint_calls() {
    for (file, call) in [
        ("packages/modules/svg/tui/src/record.rs", "paint_svg_path("),
        ("packages/modules/svg/tui/src/paint.rs", "target.fill_path("),
        ("packages/modules/svg/tui/src/paint.rs", "target.stroke_path("),
    ] {
        let source = all_tokens(file).replace(&format!("{call})"), &format!("/* {call}) */"));
        let v = check_sources(reader(file, source), &hosts(), &backends());
        assert!(v.iter().any(|v| v.path == file && v.snippet == call), "{v:?}");
    }
}

#[test]
fn a_token_only_in_comments_fails() {
    let file = "packages/modules/svg/gtk/Core.cpp";
    for doctored in [
        "// (void)render_svg_to_cairo(cr, w, h, pic, tint);\n",
        "/* render_svg_to_cairo(cr, w, h, pic, tint); */ int x = 0;\n",
        "/// render_svg_to_cairo( documented, never called\n",
    ] {
        let v = check_sources(reader(file, doctored.to_owned()), &hosts(), &backends());
        assert!(
            v.iter().any(|v| v.path == file && v.snippet == "render_svg_to_cairo("),
            "comment-only call site must fail: {doctored:?} -> {v:?}"
        );
    }
    let renderer = "packages/modules/svg/qt/Core.cpp";
    let commented = all_tokens(renderer).replace("Qt::OddEvenFill", "/* Qt::OddEvenFill */");
    let v = check_sources(reader(renderer, commented), &hosts(), &backends());
    assert!(v.iter().any(|v| v.path == renderer && v.snippet == "Qt::OddEvenFill"), "{v:?}");
}

#[test]
fn every_host_and_backend_dir_is_covered_or_exempt() {
    let mut dirs = hosts();
    dirs.push("tizen-shell".to_owned());
    let v = check_sources(|f| Some(all_tokens(f)), &dirs, &backends());
    assert!(v.iter().any(|v| v.path == "hosts/tizen-shell"), "an uncovered host must fail: {v:?}");

    let without_exempt: Vec<String> = hosts().into_iter().filter(|d| d != EXEMPT_HOSTS[0].0).collect();
    let v = check_sources(|f| Some(all_tokens(f)), &without_exempt, &backends());
    assert!(v.iter().any(|v| v.path == format!("hosts/{}", EXEMPT_HOSTS[0].0)), "a stale exemption must fail: {v:?}");

    let mut b_dirs = backends();
    b_dirs.push("tizen".to_owned());
    let v = check_sources(|f| Some(all_tokens(f)), &hosts(), &b_dirs);
    assert!(
        v.iter().any(|v| v.path == "packages/backends/tizen" && v.reason.contains("EXEMPT_BACKENDS")),
        "an uncovered backend must fail: {v:?}"
    );

    let without_backend_exempt: Vec<String> = backends().into_iter().filter(|d| d != EXEMPT_BACKENDS[0].0).collect();
    let v = check_sources(|f| Some(all_tokens(f)), &hosts(), &without_backend_exempt);
    assert!(
        v.iter().any(|v| v.path == format!("packages/backends/{}", EXEMPT_BACKENDS[0].0) && v.reason.contains("stale")),
        "a stale backend exemption must fail: {v:?}"
    );
}

#[test]
fn extracted_backend_renderer_is_checked_identically_to_hosts() {
    let renderers = &[Required {
        file: "packages/backends/qt/Core.cpp",
        tokens: &["QPainterPath", "Qt::OddEvenFill"],
    }];
    let call_sites = &[Required {
        file: "packages/backends/qt/Paint.cpp",
        tokens: &["paint_svg("],
    }];
    let backend_dirs = vec!["qt".to_owned(), "skia".to_owned()];
    let exempt_backends = &[("skia", "Rust Skia backend paints via nativeview-svg-skia")];

    let ok = check_sources_with_tables(
        |f| match f {
            "packages/backends/qt/Core.cpp" => Some("QPainterPath p; Qt::OddEvenFill;".into()),
            "packages/backends/qt/Paint.cpp" => Some("paint_svg(p);".into()),
            _ => None,
        },
        renderers,
        &[],
        call_sites,
        &[],
        &backend_dirs,
        &[],
        exempt_backends,
    );
    assert!(ok.is_empty(), "{ok:?}");

    // Comment-only token + hand-written rasterizer word under packages/backends/* fail.
    let bad = check_sources_with_tables(
        |f| match f {
            "packages/backends/qt/Core.cpp" => Some("QPainterPath p; /* Qt::OddEvenFill */ int scanline = 0;".into()),
            "packages/backends/qt/Paint.cpp" => Some("paint_svg(p);".into()),
            _ => None,
        },
        renderers,
        &[],
        call_sites,
        &[],
        &backend_dirs,
        &[],
        exempt_backends,
    );
    assert!(bad.iter().any(|v| v.snippet == "Qt::OddEvenFill"), "{bad:?}");
    assert!(bad.iter().any(|v| v.reason.contains("hand-written rasterizer")), "{bad:?}");

    // Covered backend listed in exempt_backends fails.
    let both = check_sources_with_tables(
        |f| match f {
            "packages/backends/qt/Core.cpp" => Some("QPainterPath p; Qt::OddEvenFill;".into()),
            "packages/backends/qt/Paint.cpp" => Some("paint_svg(p);".into()),
            _ => None,
        },
        renderers,
        &[],
        call_sites,
        &[],
        &backend_dirs,
        &[],
        &[("qt", "duplicate"), ("skia", "ok")],
    );
    assert!(
        both.iter().any(|v| v.path == "packages/backends/qt" && v.reason.contains("yet is in EXEMPT_BACKENDS")),
        "{both:?}"
    );
}

#[test]
fn module_leaf_renderer_covers_its_backend_and_rejects_rasterizer_tokens() {
    let renderers = &[Required {
        file: "packages/modules/svg/flutter/lib/src/picture_painter.dart",
        tokens: &["quadraticBezierTo", "PathFillType.evenOdd"],
    }];
    let call_sites = &[Required {
        file: "packages/packs/standard-flutter/lib/src/painters.dart",
        tokens: &["NvSvgTablePainter("],
    }];
    let backend_dirs = vec!["flutter".to_owned(), "skia".to_owned()];
    let exempt_backends = &[("skia", "Rust Skia backend paints via nativeview-svg-skia")];

    let ok = check_sources_with_tables(
        |f| match f {
            "packages/modules/svg/flutter/lib/src/picture_painter.dart" => {
                Some("p.quadraticBezierTo(0, 0, 1, 1); p.fillType = PathFillType.evenOdd;".into())
            }
            "packages/packs/standard-flutter/lib/src/painters.dart" => {
                Some("target.add(NvSvgTablePainter());".into())
            }
            _ => None,
        },
        renderers,
        &[],
        call_sites,
        &[],
        &backend_dirs,
        &[],
        exempt_backends,
    );
    assert!(ok.is_empty(), "{ok:?}");

    let bad = check_sources_with_tables(
        |f| match f {
            "packages/modules/svg/flutter/lib/src/picture_painter.dart" => {
                Some("p.quadraticBezierTo(0, 0, 1, 1); // PathFillType.evenOdd\nint scanline = 0;".into())
            }
            "packages/packs/standard-flutter/lib/src/painters.dart" => {
                Some("target.add(NvSvgTablePainter());".into())
            }
            _ => None,
        },
        renderers,
        &[],
        call_sites,
        &[],
        &backend_dirs,
        &[],
        exempt_backends,
    );
    assert!(bad.iter().any(|v| v.snippet == "PathFillType.evenOdd"), "{bad:?}");
    assert!(bad.iter().any(|v| v.reason.contains("hand-written rasterizer")), "{bad:?}");
}

#[test]
fn unit_dir_of_ignores_non_backend_svg_module_subdirs() {
    assert_eq!(
        svg_native_guard::unit_dir_of("packages/modules/svg/flutter/lib/src/picture_painter.dart").as_deref(),
        Some("packages/backends/flutter"),
    );
    for non_backend in [
        "packages/modules/svg/dart/lib/nativeview_svg_dart.dart",
        "packages/modules/svg/cxx/include/nv/svg/svg.hpp",
        "packages/modules/svg/ts/nv_svg_tables.generated.ts",
        "packages/modules/svg/src/lib.rs",
        "packages/modules/svg/tests/fixtures/native_paint.svgpic",
    ] {
        assert_eq!(
            svg_native_guard::unit_dir_of(non_backend),
            None,
            "{non_backend} must not spuriously map to packages/backends/*"
        );
    }
}

#[test]
fn a_missing_file_fails() {
    let file = "packages/modules/svg/apple/Plugin.mm";
    let v = check_sources(|f| (f != file).then(|| all_tokens(f)), &hosts(), &backends());
    assert!(v.iter().any(|v| v.path == file), "{v:?}");
}
