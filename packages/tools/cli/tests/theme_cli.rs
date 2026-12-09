//! End-to-end integration tests for `nv theme import` (CSS theme importer + WCAG contrast audit).

use std::fs;
use std::process::Command;

use nativeview_abi::ColorRgba;
use nativeview_cli::theme::contrast::ContrastGrade;
use nativeview_cli::theme::resolve::resolve_css_theme;
use nativeview_cli::theme::{run_theme_import, run_theme_import_checked, ThemeImportArgs};
use nativeview_style::{SemanticColor, SemanticRadius, SemanticTextSize, TokenId};
use tempfile::TempDir;

const SHADCN_V4_CSS: &str = r#"
@import "tailwindcss";
@custom-variant dark (&:is(.dark *));

@theme inline {
    --color-background: var(--background);
    --color-foreground: var(--foreground);
    --color-card: var(--card);
    --color-card-foreground: var(--card-foreground);
    --color-popover: var(--popover);
    --color-popover-foreground: var(--popover-foreground);
    --color-primary: var(--primary);
    --color-primary-foreground: var(--primary-foreground);
    --color-secondary: var(--secondary);
    --color-secondary-foreground: var(--secondary-foreground);
    --color-muted: var(--muted);
    --color-muted-foreground: var(--muted-foreground);
    --color-accent: var(--accent);
    --color-accent-foreground: var(--accent-foreground);
    --color-destructive: var(--destructive);
    --color-destructive-foreground: var(--destructive-foreground);
    --color-border: color-mix(in oklab, var(--foreground) 15%, var(--background));
    --color-ring: color-mix(in oklch, var(--primary) 80%, #3b82f6 20%);
    --radius-sm: calc(var(--radius) - 4px);
    --radius-md: calc(var(--radius) - 2px);
    --radius-lg: var(--radius);
    --radius-xl: calc(var(--radius) + 4px);
    --radius-2xl: calc(var(--radius) + 8px);
    --text-sm: 14px;
    --spacing-card: 16px;
    --font-sans: "Inter", -apple-system, sans-serif;
    --font-mono: "JetBrains Mono", monospace;
}

:root {
    --background: oklch(1 0 0);
    --foreground: #09090b;
    --card: #ffffff;
    --card-foreground: #09090b;
    --popover: #ffffff;
    --popover-foreground: #09090b;
    --primary: oklch(0.205 0 0);
    --primary-foreground: #fafafa;
    --secondary: #f4f4f5;
    --secondary-foreground: #18181b;
    --muted: color-mix(in srgb, #ffffff 94%, #000000 6%);
    --muted-foreground: #52525b;
    --accent: light-dark(#e4e4e7, #27272a);
    --accent-foreground: light-dark(#18181b, #fafafa);
    --destructive: #b91c1c;
    --destructive-foreground: #ffffff;
    --radius: 0.625rem;
    --sidebar: #f8fafc;
}

.dark {
    --background: oklch(0.145 0 0);
    --foreground: #fafafa;
    --card: #18181b;
    --card-foreground: #fafafa;
    --popover: #18181b;
    --popover-foreground: #fafafa;
    --primary: oklch(0.922 0 0);
    --primary-foreground: #09090b;
    --secondary: #27272a;
    --secondary-foreground: #fafafa;
    --muted: #27272a;
    --muted-foreground: #a1a1aa;
    --destructive: #f87171;
    --destructive-foreground: #09090b;
    --sidebar: #0f172a;
}
"#;

const UNIWIND_CSS: &str = r#"
@layer theme {
    :root {
        --color-background: #ffffff;
        --color-foreground: #0f172a;
        --color-primary: #1d4ed8;
        --color-primary-foreground: #ffffff;
        --radius: 8px;

        @variant midnight {
            color-scheme: dark;
            --color-background: #020617;
            --color-foreground: #f8fafc;
            --color-primary: #38bdf8;
            --color-primary-foreground: #020617;
        }
    }
}

.light {
    --color-secondary: #f1f5f9;
    --color-secondary-foreground: #0f172a;
}

.dark {
    --color-background: #09090b;
    --color-foreground: #fafafa;
    --color-primary: #60a5fa;
    --color-primary-foreground: #09090b;
}

[data-theme="ocean"] {
    --color-primary: #0369a1;
    --color-primary-foreground: #f0f9ff;
    --ocean-surface: #e0f2fe;
}
"#;

const LOW_CONTRAST_CSS: &str = r#"
:root {
    --background: #ffffff;
    --foreground: #09090b;
    --primary: #d4d4d8;
    --primary-foreground: #fafafa;
}
"#;

fn nv_bin() -> Command {
    Command::new(env!("CARGO_BIN_EXE_nv"))
}

#[test]
fn nv_theme_import_parses_shadcn_v4_resolves_tokens_audits_contrast_and_emits_valid_rust() {
    let tmp = TempDir::new().expect("tempdir");
    let css_path = tmp.path().join("shadcn-v4.css");
    let out_path = tmp.path().join("generated/theme.rs");
    fs::write(&css_path, SHADCN_V4_CSS).expect("write shadcn css");

    let report = run_theme_import_checked(&ThemeImportArgs {
        css_path: css_path.clone(),
        out: Some(out_path.clone()),
        name: Some("shadcn".into()),
        check_contrast: true,
        strict: true,
    })
    .expect("shadcn v4 import + strict contrast should pass");

    assert_eq!(report.ident, "shadcn");
    assert!(report.theme.has_dark_rules);
    assert!(
        report.audit.all_pass_aa(),
        "expected all shadcn pairs to pass WCAG AA:\n{}",
        report.audit.format_table()
    );
    assert_eq!(report.audit.rows.len(), 16);

    let light = report.theme.light.to_theme_values();
    let dark = report.theme.dark.to_theme_values();
    assert!(!light.is_dark);
    assert!(dark.is_dark);
    assert_eq!(light.color(SemanticColor::Background), ColorRgba::WHITE);
    assert_eq!(light.color(SemanticColor::Foreground), ColorRgba::rgb(0x09, 0x09, 0x0b));
    assert_eq!(dark.color(SemanticColor::Foreground), ColorRgba::rgb(0xfa, 0xfa, 0xfa));
    assert_eq!(light.color(SemanticColor::Accent), ColorRgba::rgb(0xe4, 0xe4, 0xe7));
    assert_eq!(dark.color(SemanticColor::Accent), ColorRgba::rgb(0x27, 0x27, 0x2a));

    assert!((light.radius(SemanticRadius::Lg) - 10.0).abs() < 1e-4);
    assert!((light.radius(SemanticRadius::Sm) - 6.0).abs() < 1e-4);
    assert!((light.radius(SemanticRadius::Md) - 8.0).abs() < 1e-4);
    assert!((light.radius(SemanticRadius::Xl) - 14.0).abs() < 1e-4);
    assert!((light.radius(SemanticRadius::Xl2) - 18.0).abs() < 1e-4);
    assert!((light.text_size(SemanticTextSize::Sm).0 - 14.0).abs() < 1e-4);
    assert!(light.font_sans.contains("Inter"));
    assert!(light.font_mono.contains("JetBrains Mono"));
    assert_eq!(light.custom_length(TokenId::of("--spacing-card")), Some(16.0));
    assert_eq!(
        light.custom_color(TokenId::of("--sidebar")),
        Some(ColorRgba::rgb(0xf8, 0xfa, 0xfc))
    );
    assert_eq!(
        dark.custom_color(TokenId::of("--sidebar")),
        Some(ColorRgba::rgb(0x0f, 0x17, 0x2a))
    );

    let written = fs::read_to_string(&out_path).expect("read generated theme.rs");
    assert_eq!(written, report.rust_source);
    assert!(written.contains("create_theme!"));
    assert!(written.contains("pub fn shadcn_light_override() -> ThemeOverride"));
    assert!(written.contains("pub fn shadcn_dark_override() -> ThemeOverride"));
    assert!(written.contains("pub fn shadcn_light() -> ThemeValues"));
    assert!(written.contains("pub fn shadcn_dark() -> ThemeValues"));
    assert!(written.contains("pub fn shadcn_pack() -> CssThemePack"));
    assert!(written.contains("xl2: 18.0"));
    syn::parse_file(&written).expect("emitted shadcn theme.rs must parse with syn");
}

#[test]
fn nv_theme_import_parses_uniwind_variants_and_deduplicates_colliding_variant_idents() {
    let tmp = TempDir::new().expect("tempdir");
    let css_path = tmp.path().join("2026-uniwind.css");
    let mut css = String::from(UNIWIND_CSS);
    css.push_str(
        r#"
[data-theme="ocean-blue"] { --color-primary: #0369a1; --color-primary-foreground: #ffffff; }
[data-theme="ocean_blue"] { --color-primary: #075985; --color-primary-foreground: #ffffff; }
"#,
    );
    fs::write(&css_path, &css).expect("write uniwind css");

    let report = run_theme_import_checked(&ThemeImportArgs {
        css_path,
        out: None,
        name: None,
        check_contrast: true,
        strict: true,
    })
    .expect("uniwind import succeeds");

    assert_eq!(report.ident, "theme_2026_uniwind");
    assert!(report.theme.variants.contains_key("ocean"));
    assert!(report.theme.variants.contains_key("midnight"));
    assert!(!report.theme.variants["ocean"].is_dark);
    assert!(report.theme.variants["midnight"].is_dark);

    let midnight = report.theme.variants["midnight"].to_theme_values();
    assert_eq!(midnight.color(SemanticColor::Background), ColorRgba::rgb(0x02, 0x06, 0x17));
    assert_eq!(midnight.color(SemanticColor::Primary), ColorRgba::rgb(0x38, 0xbd, 0xf8));

    assert!(report.rust_source.contains("pub fn theme_2026_uniwind_ocean_blue_override()"));
    assert!(report.rust_source.contains("pub fn theme_2026_uniwind_ocean_blue_2_override()"));
    assert!(report.rust_source.contains(".with_variant(\"ocean\""));
    assert!(report.rust_source.contains(".with_variant(\"midnight\""));
    syn::parse_file(&report.rust_source).expect("emitted uniwind theme.rs must parse with syn");
}

#[test]
fn nv_theme_import_reports_exact_file_line_col_on_invalid_css_and_cycles() {
    let err_syntax =
        resolve_css_theme(":root {\n    --color-primary: #zzzzzz;\n}\n", "broken.css")
            .expect_err("invalid hex must fail");
    assert!(
        err_syntax.starts_with("broken.css:2:"),
        "expected file:line:col prefix, got: {err_syntax}"
    );

    let err_cycle = resolve_css_theme(
        ":root {\n    --a: var(--b);\n    --b: var(--a);\n}\n",
        "cycle.css",
    )
    .expect_err("cyclic var must fail");
    assert!(err_cycle.starts_with("cycle.css:"));
    assert!(err_cycle.contains("cyclic"));

    let err_missing =
        resolve_css_theme(":root {\n    --color-primary: var(--missing);\n}\n", "miss.css")
            .expect_err("missing var must fail");
    assert!(err_missing.starts_with("miss.css:2:"));
    assert!(err_missing.contains("--missing"));
}

#[test]
fn nv_theme_import_composites_translucent_colors_before_wcag_contrast_audit() {
    let tmp = TempDir::new().expect("tempdir");
    let css_path = tmp.path().join("alpha.css");
    fs::write(
        &css_path,
        r#"
:root {
    --background: #ffffff;
    --foreground: rgba(0, 0, 0, 0.25);
}
"#,
    )
    .expect("write alpha css");

    let report = run_theme_import(&ThemeImportArgs {
        css_path,
        out: None,
        name: Some("alpha_theme".into()),
        check_contrast: true,
        strict: true,
    })
    .expect("alpha css parses");
    assert_eq!(report.audit.rows.len(), 1);
    assert_eq!(report.audit.failing_count(), 1);
    assert!(
        report.audit.rows[0].wcag_ratio < 2.0,
        "25% black on white must composite to ~#bfbfbf and fail contrast, got {}",
        report.audit.rows[0].wcag_ratio
    );
    syn::parse_file(&report.rust_source).expect("alpha theme.rs parses with syn");
}

#[test]
fn nv_theme_import_strict_fails_exit_code_on_low_contrast_and_passes_on_accessible_theme() {
    let tmp = TempDir::new().expect("tempdir");
    let bad_css = tmp.path().join("bad-contrast.css");
    let bad_out = tmp.path().join("bad_out.rs");
    fs::write(&bad_css, LOW_CONTRAST_CSS).expect("write bad css");

    let report = run_theme_import(&ThemeImportArgs {
        css_path: bad_css.clone(),
        out: Some(bad_out.clone()),
        name: Some("bad".into()),
        check_contrast: true,
        strict: true,
    })
    .expect("parse succeeds");
    assert_eq!(report.audit.failing_count(), 1);
    assert_eq!(report.audit.passing_count(), 1);
    assert!(!report.audit.all_pass_aa());
    let primary_row = report
        .audit
        .rows
        .iter()
        .find(|r| r.background_role == "primary")
        .expect("primary pair audited");
    assert_eq!(primary_row.grade, ContrastGrade::Fail);
    assert!(primary_row.wcag_ratio < 4.5);
    assert!(
        !bad_out.exists(),
        "--strict must not write output file when contrast fails"
    );

    let strict_fail = nv_bin()
        .args([
            "theme",
            "import",
            bad_css.to_str().expect("utf8 path"),
            "--out",
            bad_out.to_str().expect("utf8 path"),
            "--strict",
        ])
        .output()
        .expect("spawn nv theme import --strict");
    assert!(!strict_fail.status.success());
    let stderr = String::from_utf8(strict_fail.stderr).expect("utf8 stderr");
    assert!(stderr.contains("WCAG 2.1 Contrast Audit"));
    assert!(stderr.contains("primary / primary-foreground"));
    assert!(stderr.contains("FAIL (<4.5:1)"));
    assert!(!bad_out.exists());

    let non_strict = nv_bin()
        .args([
            "theme",
            "import",
            bad_css.to_str().expect("utf8 path"),
            "--check-contrast",
        ])
        .output()
        .expect("spawn nv theme import --check-contrast");
    assert!(non_strict.status.success());
    let stdout_rs = String::from_utf8(non_strict.stdout).expect("utf8 stdout");
    let stderr_tbl = String::from_utf8(non_strict.stderr).expect("utf8 stderr");
    assert!(stderr_tbl.contains("FAIL (<4.5:1)"));
    syn::parse_file(&stdout_rs).expect("stdout Rust output must parse cleanly with syn");

    let good_css = tmp.path().join("good.css");
    let good_out = tmp.path().join("good_theme.rs");
    fs::write(&good_css, SHADCN_V4_CSS).expect("write good css");
    let strict_ok = nv_bin()
        .args([
            "theme",
            "import",
            good_css.to_str().expect("utf8 path"),
            "--out",
            good_out.to_str().expect("utf8 path"),
            "--name",
            "good_theme",
            "--strict",
        ])
        .output()
        .expect("spawn nv theme import --strict on good theme");
    assert!(
        strict_ok.status.success(),
        "expected exit 0 on accessible theme; stderr: {}",
        String::from_utf8_lossy(&strict_ok.stderr)
    );
    let written = fs::read_to_string(&good_out).expect("read good_theme.rs");
    syn::parse_file(&written).expect("good_theme.rs parses with syn");
}

#[test]
fn nv_theme_import_rejects_invalid_explicit_name() {
    let tmp = TempDir::new().expect("tempdir");
    let css_path = tmp.path().join("ok.css");
    fs::write(
        &css_path,
        ":root { --background: #ffffff; --foreground: #000000; }",
    )
    .expect("write");

    for bad in ["123abc", "fn", "my-theme", ""] {
        let err = run_theme_import(&ThemeImportArgs {
            css_path: css_path.clone(),
            out: None,
            name: Some(bad.into()),
            check_contrast: false,
            strict: false,
        })
        .expect_err("invalid --name must fail");
        assert!(
            err.contains("invalid `--name`"),
            "unexpected error for `{bad}`: {err}"
        );
    }
}
