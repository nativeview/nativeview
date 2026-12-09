//! `nv theme` — Tailwind v4 / shadcn / Uniwind CSS theme importer and WCAG contrast auditor.

mod calc_eval;
mod color_eval;
pub mod contrast;
pub mod emit;
pub mod resolve;

use std::fs;
use std::path::PathBuf;

use clap::{Args, Subcommand};

use self::contrast::{audit_theme_contrast, ContrastAuditReport};
use self::emit::{emit_rust_theme_module, resolve_theme_ident};
use self::resolve::{resolve_css_theme, ImportedTheme};

/// Subcommands under `nv theme`.
#[derive(Subcommand, Debug, Clone, PartialEq, Eq)]
pub enum ThemeAction {
    /// Import a Tailwind v4 / shadcn / Uniwind CSS theme into typed Rust tokens with WCAG contrast checks.
    Import(ThemeImportArgs),
}

/// CLI arguments for `nv theme import`.
#[derive(Args, Debug, Clone, PartialEq, Eq)]
pub struct ThemeImportArgs {
    /// Path to the input CSS theme stylesheet (for example `globals.css`).
    pub css_path: PathBuf,
    /// Optional output Rust source file path (writes generated Rust to stdout when omitted).
    #[arg(short, long)]
    pub out: Option<PathBuf>,
    /// Rust identifier prefix for emitted theme functions (defaults to CSS file stem).
    #[arg(long)]
    pub name: Option<String>,
    /// Print the tabular WCAG 2.1 / APCA contrast audit report.
    #[arg(long, default_value_t = false)]
    pub check_contrast: bool,
    /// Exit non-zero if any audited foreground/background pair falls below 4.5:1 WCAG AA contrast.
    #[arg(long, default_value_t = false)]
    pub strict: bool,
}

/// Structured result returned by [`run_theme_import`].
#[derive(Debug, Clone)]
pub struct ThemeImportReport {
    /// Resolved Rust identifier prefix used in generated function names.
    pub ident: String,
    /// Parsed and resolved CSS theme layers.
    pub theme: ImportedTheme,
    /// WCAG 2.1 and APCA contrast audit across all resolved layers.
    pub audit: ContrastAuditReport,
    /// Generated Rust module source code.
    pub rust_source: String,
    /// Output file path written (when `--out` was specified).
    pub written_path: Option<PathBuf>,
}

/// CLI entrypoint for `nv theme`.
pub fn cmd_theme(action: ThemeAction) {
    match action {
        ThemeAction::Import(args) => cmd_theme_import(args),
    }
}

fn cmd_theme_import(args: ThemeImportArgs) {
    let report = match run_theme_import(&args) {
        Ok(r) => r,
        Err(err) => {
            eprintln!("error: {err}");
            std::process::exit(1);
        }
    };

    let strict_failed = args.strict && !report.audit.all_pass_aa();
    let show_table = args.check_contrast || args.strict || args.out.is_some();

    if strict_failed {
        eprint!("{}", report.audit.format_table());
        eprintln!(
            "error: strict contrast check failed ({} pair(s) below 4.5:1 WCAG AA)",
            report.audit.failing_count()
        );
        std::process::exit(1);
    }

    if let Some(ref out_path) = report.written_path {
        println!(
            "wrote {} ({} mode(s), {} custom variant(s))",
            out_path.display(),
            if report.theme.has_dark_rules { 2 } else { 1 },
            report.theme.variants.len()
        );
        if show_table {
            print!("{}", report.audit.format_table());
        }
    } else {
        // Keep stdout clean valid Rust when emitting to stdout; send audit/warnings to stderr.
        if show_table || !report.audit.all_pass_aa() {
            eprint!("{}", report.audit.format_table());
        }
        print!("{}", report.rust_source);
    }
}

/// Executes `nv theme import` without exiting the process.
///
/// When `--strict` is set and any audited pair fails WCAG AA (`< 4.5:1`), no output file is
/// written (`written_path == None`) so callers can inspect `report.audit` and `report.rust_source`;
/// the CLI entrypoint [`cmd_theme`] enforces the non-zero exit code (or use
/// [`run_theme_import_checked`] to turn strict failures into `Err`).
pub fn run_theme_import(args: &ThemeImportArgs) -> Result<ThemeImportReport, String> {
    let ident = resolve_theme_ident(args.name.as_deref(), &args.css_path)?;
    let css_src = fs::read_to_string(&args.css_path)
        .map_err(|e| format!("failed to read `{}`: {e}", args.css_path.display()))?;
    let source_label = args.css_path.display().to_string();

    let theme = resolve_css_theme(&css_src, &source_label)?;
    let audit = audit_theme_contrast(&theme);
    let rust_source = emit_rust_theme_module(&theme, &audit, &ident);

    let strict_failed = args.strict && !audit.all_pass_aa();
    let written_path = if !strict_failed
        && let Some(ref out_path) = args.out
    {
        if let Some(parent) = out_path.parent()
            && !parent.as_os_str().is_empty()
        {
            fs::create_dir_all(parent)
                .map_err(|e| format!("failed to create directory `{}`: {e}", parent.display()))?;
        }
        fs::write(out_path, &rust_source)
            .map_err(|e| format!("failed to write `{}`: {e}", out_path.display()))?;
        Some(out_path.clone())
    } else {
        None
    };

    Ok(ThemeImportReport {
        ident,
        theme,
        audit,
        rust_source,
        written_path,
    })
}

/// Convenience wrapper over [`run_theme_import`] that returns `Err` when `--strict` is enabled and
/// any audited pair falls below WCAG AA (`4.5:1`).
pub fn run_theme_import_checked(args: &ThemeImportArgs) -> Result<ThemeImportReport, String> {
    let report = run_theme_import(args)?;
    if args.strict && !report.audit.all_pass_aa() {
        return Err(format!(
            "strict contrast check failed: {} pair(s) below 4.5:1 WCAG AA\n{}",
            report.audit.failing_count(),
            report.audit.format_table()
        ));
    }
    Ok(report)
}
