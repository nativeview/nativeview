//! Source checks for portable apps. Keep host policy here and source ranges in the LSP library.
use crate::{build::target::BuildTarget, source::commit::commit_disk_ops};
use nativeview_edit::DiskOp;
use nativeview_style_syntax::{PlatformVariant as P, Variant, line_col_at};
use nativeview_view_syntax::Lex;
use serde::Serialize;
use std::{
    fs,
    ops::Range,
    path::{Path, PathBuf},
};

#[derive(clap::Args)]
pub(crate) struct Args {
    /// App directory or an individual Rust file.
    #[arg(default_value = ".")]
    path: PathBuf,
    /// Host targets, overriding package.metadata.nativeview.targets.
    #[arg(long, value_delimiter = ',')]
    target: Vec<String>,
    #[arg(long, value_enum, default_value = "text")]
    format: Format,
    /// Apply validated spelling repairs and report the remaining issues.
    #[arg(long)]
    fix: bool,
}
#[derive(clap::ValueEnum, Clone, Copy)]
enum Format {
    Text,
    Json,
}

#[derive(Serialize)]
struct Issue {
    file: PathBuf,
    line: usize,
    col: usize,
    code: &'static str,
    message: String,
    hint: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    replacement: Option<String>,
    #[serde(skip)]
    range: Range<usize>,
}

fn targets(args: &Args) -> Result<Vec<BuildTarget>, String> {
    let mut names = args.target.clone();
    if names.is_empty() {
        let absolute = std::env::current_dir()
            .map_err(|e| e.to_string())?
            .join(&args.path);
        let root = if args.path.is_file() {
            absolute.parent().unwrap_or(Path::new("."))
        } else {
            &absolute
        };
        if let Some(path) = root
            .ancestors()
            .map(|p| p.join("Cargo.toml"))
            .find(|p| p.is_file())
        {
            let text = fs::read_to_string(&path).map_err(|e| format!("{}: {e}", path.display()))?;
            let config: toml::Value = toml::from_str(&text).map_err(|e| e.to_string())?;
            if let Some(v) = config
                .get("package")
                .and_then(|v| v.get("metadata"))
                .and_then(|v| v.get("nativeview"))
                .and_then(|v| v.get("targets"))
            {
                names = v
                    .clone()
                    .try_into()
                    .map_err(|e: toml::de::Error| e.to_string())?;
            }
        }
    }
    names.iter().map(|s| BuildTarget::parse(s)).collect()
}

fn supports(host: BuildTarget, platform: P) -> bool {
    use BuildTarget::*;
    match platform {
        P::Ios => matches!(host, Ios | IosSim),
        P::Android => matches!(host, Android | AndroidSim),
        P::Macos => host == Macos,
        P::Windows => host == Windows,
        P::Linux => host == Linux,
        P::Web => matches!(host, Web | WebPkg),
        P::Desktop => matches!(host, Macos | Windows | Linux),
        P::Mobile => matches!(host, Ios | IosSim | Android | AndroidSim),
        P::Tv => false,
    }
}

fn host_api(name: &str) -> Option<P> {
    Some(match name {
        "web_sys"
        | "js_sys"
        | "wasm_bindgen"
        | "nativeview_web_html"
        | "nativeview_backend_web" => P::Web,
        "android_activity" | "ndk" | "nativeview_backend_android" => P::Android,
        "objc2_ui_kit" | "nativeview_backend_uikit" => P::Ios,
        "objc2_app_kit" | "nativeview_backend_appkit" => P::Macos,
        "windows" | "windows_sys" | "nativeview_backend_windows" => P::Windows,
        "nativeview_backend_gtk" | "gtk4" => P::Linux,
        _ if name.starts_with("nativeview_") && name.ends_with("_web") => P::Web,
        _ => return None,
    })
}

#[derive(Default)]
struct Content {
    text: bool,
    icon: bool,
}
#[derive(Default)]
struct Views {
    missing: Vec<Range<usize>>,
    text_styles: Vec<Range<usize>>,
}

fn nonempty(raw: &str) -> bool {
    nativeview_view_syntax::unescape_rust_string(raw, raw.starts_with('r'))
        .is_ok_and(|s| !s.trim().is_empty())
}

impl Views {
    fn scan(lex: &Lex<'_>) -> Self {
        // A pasted file with thousands of nested groups must never exhaust the Rust parser stack.
        let mut depth = 0usize;
        for i in 0..lex.len() {
            match lex.punct_byte(i) {
                Some(b'(' | b'{' | b'[') => {
                    depth += 1;
                    if depth > 128 {
                        return Self::default();
                    }
                }
                Some(b')' | b'}' | b']') => depth = depth.saturating_sub(1),
                _ => {}
            }
        }
        let mut result = Self::default();
        for site in nativeview_view_syntax::scan_lex_views(lex) {
            if let Ok(block) = site.body {
                result.block(&block);
            }
        }
        result
    }
    fn block(&mut self, block: &nativeview_view_syntax::ViewBlock) -> Content {
        use nativeview_view_syntax::ViewNode::*;
        let mut content = Content::default();
        for child in &block.children {
            let mut add = |c: Content| {
                content.text |= c.text;
                content.icon |= c.icon;
            };
            match child {
                Element(e) => add(self.element(e)),
                TextLit(t) => content.text |= nonempty(&t.raw),
                If(v) => {
                    for b in &v.branches {
                        add(self.block(&b.body))
                    }
                    if let Some(b) = &v.else_branch {
                        add(self.block(b))
                    }
                }
                Match(m) => {
                    for a in &m.arms {
                        add(self.block(&a.body))
                    }
                }
                For(f) => add(self.block(&f.body)),
                Expr(_) => {}
            }
        }
        content
    }
    fn element(&mut self, e: &nativeview_view_syntax::ElementNode) -> Content {
        use nativeview_view_syntax::ViewArg;
        let tag = e.tag_name();
        let mut content = e
            .children
            .as_ref()
            .map(|b| self.block(b))
            .unwrap_or_default();
        content.icon |= matches!(tag, "Icon" | "Image" | "Svg" | "IconButton");
        let mut named = false;
        let mut interactive = matches!(tag, "IconButton" | "Button" | "Pressable" | "Link");
        for arg in e.args.iter().flatten() {
            let raw = &arg.value().raw;
            let value = arg.analyze_string_literal().ok().flatten().is_none() || nonempty(raw);
            match arg {
                ViewArg::Named { name, .. } => match name.as_str() {
                    "icon" => content.icon = true,
                    "on_press" | "on_click" | "on_tap" => interactive = true,
                    "label" | "labelled_by" | "aria_label" | "accessibility_label" => {
                        named |= value
                    }
                    "text" | "title" => content.text |= value,
                    "aria" => named |= raw.contains(".label(") || raw.contains(".labelled_by("),
                    _ => {}
                },
                ViewArg::Positional { .. } if matches!(tag, "Text" | "Button" | "Link") => {
                    content.text |= value
                }
                _ => {}
            }
        }
        if interactive && content.icon && !content.text && !named {
            self.missing.push(e.tag_span.start..e.tag_span.end)
        }
        if (content.text || matches!(tag, "Text" | "TextInput" | "TextField" | "Button" | "Label"))
            && let Some(s) = e.args_span
        {
            self.text_styles.push(s.start..s.end)
        }
        content
    }
}

fn inspect(path: &Path, src: &str, hosts: &[BuildTarget]) -> Vec<Issue> {
    let mut issues = vec![];
    let mut report = |range: Range<usize>, code, message: String, hint: String, replacement| {
        let pos = line_col_at(src, range.start);
        issues.push(Issue {
            file: path.to_owned(),
            line: pos.line,
            col: pos.col,
            range,
            code,
            message,
            hint,
            replacement,
        });
    };
    let mut guarded_until = 0;
    let mut views = None;
    let analysis = nativeview_lsp::analyze(src, |lex, i| {
        let views = views.get_or_insert_with(|| Views::scan(lex));
        let Some(name) = lex.ident(i) else { return };
        let span = lex.span(i);
        let range = span.start..span.end;
        if name == "cfg" && i > 0 && lex.is_punct(i - 1, b'[') && lex.is_punct(i + 1, b'(') {
            let mut j = lex.close(i - 1) + 1;
            while j < lex.len()
                && !lex.is_punct(j, b';')
                && !lex.is_punct(j, b',')
                && !lex.is_punct(j, b'{')
            {
                j = lex.step_over(j);
            }
            guarded_until = guarded_until.max(if lex.is_punct(j, b'{') {
                lex.close(j)
            } else {
                j
            });
        }
        if name == "height_px"
            && (views.text_styles.iter().any(|r| r.contains(&span.start))
                || (0..i)
                    .rev()
                    .take_while(|&j| !matches!(lex.punct_byte(j), Some(b';' | b'{' | b'}')))
                    .any(|j| {
                        matches!(
                            lex.ident(j),
                            Some("Text" | "TextInput" | "TextField" | "Label" | "Button")
                        )
                    }))
            && i > 0
            && lex.is_punct(i - 1, b'.')
            && lex.is_punct(i + 1, b'(')
        {
            report(
                range,
                "fixed-height",
                "A fixed height can clip scaled text".into(),
                "Use min_height_px and allow the content to grow".into(),
                None,
            );
        } else if views.missing.iter().any(|r| r.start == span.start) {
            report(
                range,
                "missing-label",
                "Icon-only control has no accessible name".into(),
                "Set label or labelled_by on the control".into(),
                None,
            );
        } else if i >= guarded_until
            && !(i >= 2 && lex.is_punct(i - 2, b':') && lex.is_punct(i - 1, b':'))
            && lex.is_punct(i + 1, b':')
            && lex.is_punct(i + 2, b':')
            && let Some(platform) = host_api(name)
        {
            let unsupported = hosts
                .iter()
                .filter(|&&h| !supports(h, platform))
                .map(|h| h.as_str())
                .collect::<Vec<_>>();
            if !unsupported.is_empty() {
                report(
                    range,
                    "host-api",
                    format!("{name} unavailable on {}", unsupported.join(", ")),
                    "Use a portable module or guard the platform-specific import with cfg".into(),
                    None,
                );
            }
        }
    });
    if let Some(e) = analysis.error {
        report(
            e.offset..e.offset,
            "rust-syntax",
            e.message,
            "Complete the Rust literal or delimiter before checking classes".into(),
            None,
        );
    }
    for c in analysis.classes {
        if let Some(d) = c.diagnostic(src) {
            let hint = d.replacement.as_ref().map_or_else(
                || "Check the utility and its variants".into(),
                |s| format!("Replace with {s}"),
            );
            report(d.range, "invalid-class", d.message, hint, d.replacement);
        } else if let Ok(p) = c.parsed
            && !hosts.is_empty()
            && !hosts.iter().any(|&host| {
                p.variants.iter().all(|v| match v.kind {
                    Variant::Platform(platform) => supports(host, platform),
                    _ => true,
                })
            })
        {
            report(
                c.range,
                "host-style",
                "No configured target can apply this class".into(),
                "Check the platform prefix or configure an additional target".into(),
                None,
            );
        }
    }
    issues.sort_by_key(|i| i.range.start);
    issues
}

fn files(path: &Path, into: &mut Vec<PathBuf>) -> std::io::Result<()> {
    if path.is_file() {
        if path.extension().is_some_and(|ext| ext == "rs")
            && !path.to_string_lossy().ends_with(".generated.rs")
        {
            into.push(path.to_owned())
        }
    } else {
        for entry in fs::read_dir(path)? {
            let entry = entry?;
            let kind = entry.file_type()?;
            if (kind.is_file() || kind.is_dir())
                && !matches!(
                    entry.file_name().to_str(),
                    Some("target" | ".git" | "node_modules")
                )
            {
                files(&entry.path(), into)?;
            }
        }
    }
    Ok(())
}

pub(crate) fn run(args: Args) -> Result<bool, String> {
    let hosts = targets(&args)?;
    let mut paths = vec![];
    let src = args.path.join("src");
    files(if src.is_dir() { &src } else { &args.path }, &mut paths).map_err(|e| e.to_string())?;
    if paths.is_empty() {
        return Err(format!("No Rust files in {}", args.path.display()));
    }
    paths.sort();
    let mut ops = vec![];
    let mut result = vec![];
    for path in paths {
        let expected = fs::read_to_string(&path).map_err(|e| format!("{}: {e}", path.display()))?;
        let mut issues = inspect(&path, &expected, &hosts);
        if args.fix && issues.iter().any(|i| i.replacement.is_some()) {
            let mut text = expected.clone();
            for issue in issues.iter().rev() {
                if let Some(to) = &issue.replacement {
                    text.replace_range(issue.range.clone(), to)
                }
            }
            issues = inspect(&path, &text, &hosts);
            ops.push(DiskOp::Replace {
                path,
                expected,
                text,
            });
        }
        result.extend(issues);
    }
    commit_disk_ops(&ops, &Default::default()).map_err(|e| e.to_string())?;
    match args.format {
        Format::Json => println!(
            "{}",
            serde_json::to_string(&result).map_err(|e| e.to_string())?
        ),
        Format::Text => {
            for i in &result {
                println!(
                    "{}:{}:{} [{}] {}. {}",
                    i.file.display(),
                    i.line,
                    i.col,
                    i.code,
                    i.message,
                    i.hint
                )
            }
        }
    }
    Ok(result.is_empty())
}
