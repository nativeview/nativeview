//! HTML and JS entry rewriting helpers for standalone web apps (`nv build -t web --release`).

use std::collections::HashSet;
use std::sync::LazyLock;

use regex::{NoExpand, Regex};

use crate::boot_plan::WebBootPlan;
use crate::manifest::AssetManifest;

static LINK_HREF_RE: LazyLock<Option<Regex>> = LazyLock::new(|| {
    Regex::new(r#"(?is)<link\b[^>]*\bhref\s*=\s*(?:"([^"]*)"|'([^']*)')"#).ok()
});
static FONT_STYLE_RE: LazyLock<Option<Regex>> =
    LazyLock::new(|| Regex::new(r"(?is)<style\b[^>]*\bdata-nv-fonts\b").ok());
static SPECULATION_SCRIPT_RE: LazyLock<Option<Regex>> = LazyLock::new(|| {
    Regex::new(r#"(?is)<script\b[^>]*\btype\s*=\s*(?:"speculationrules"|'speculationrules'|speculationrules\b)"#).ok()
});
static CLOSE_HEAD_RE: LazyLock<Option<Regex>> = LazyLock::new(|| Regex::new(r"(?i)</head>").ok());
static OPEN_HEAD_RE: LazyLock<Option<Regex>> =
    LazyLock::new(|| Regex::new(r"(?is)<head(?:\s[^>]*)?>").ok());
static OPEN_HTML_RE: LazyLock<Option<Regex>> =
    LazyLock::new(|| Regex::new(r"(?is)<html(?:\s[^>]*)?>").ok());
static DOCTYPE_RE: LazyLock<Option<Regex>> =
    LazyLock::new(|| Regex::new(r"(?is)<!doctype\b[^>]*>").ok());

/// Rewrites unhashed `pkg/<stem>.js` module specifiers (supporting `./pkg/`, `/pkg/`, `pkg/`,
/// `../pkg/`, `../../pkg/`, etc. and stripping optional `?query`/`#hash` suffixes) to
/// `new_entry_url` inside HTML or JS source text.
pub fn rewrite_pkg_entry_specifiers(
    source: &str,
    legacy_stem: &str,
    new_entry_url: &str,
) -> String {
    rewrite_pkg_quoted_asset(source, &format!("{legacy_stem}.js"), new_entry_url)
}

/// Rewrites a standalone app's `index.html` using a [`WebBootPlan`]:
/// 1. Replaces `...pkg/<legacy_stem>.js` references (including `../pkg/`, `../../pkg/`, `./pkg/`,
///    `/pkg/`, `pkg/`, and optional `?query`/`#hash` suffixes) with the hashed entry URL from
///    `plan.manifest` (when present).
/// 2. Rewrites any existing `...pkg/<legacy_stem>_bg.wasm` preload/URL references to the hashed
///    `.wasm` URL (when present in `plan.manifest`) so stale unhashed preloads never linger.
/// 3. Injects each missing `preconnect` / `modulepreload` / `preload` `<link>` tag and optional
///    `<script type="speculationrules">` block from `plan` individually (idempotently) before
///    `</head>`, or after `<head ...>`, `<html ...>`, or `<!doctype ...>` when `</head>` is
///    absent — never before `<!doctype html>`.
pub fn rewrite_standalone_html_with_plan(
    html: &str,
    legacy_stem: &str,
    plan: &WebBootPlan,
) -> String {
    let mut rewritten = html.to_owned();
    if let Some(ref manifest) = plan.manifest {
        let entry_url = manifest.entry_url(&plan.base_path);
        rewritten = rewrite_pkg_entry_specifiers(&rewritten, legacy_stem, &entry_url);

        if let Some(wasm_url) = manifest.wasm_url(&plan.base_path) {
            rewritten = rewrite_pkg_quoted_asset(
                &rewritten,
                &format!("{legacy_stem}_bg.wasm"),
                &wasm_url,
            );
        }
    }

    let existing_hrefs = collect_existing_link_hrefs(&rewritten);
    let mut missing_tags: Vec<String> = plan
        .head_link_entries()
        .into_iter()
        .filter(|(raw_href, escaped_href, _)| {
            !existing_hrefs.contains(raw_href.as_str())
                && !existing_hrefs.contains(escaped_href.as_str())
        })
        .map(|(_, _, tag)| tag)
        .collect();

    let has_font_style = FONT_STYLE_RE
        .as_ref()
        .is_some_and(|re| re.is_match(&rewritten));
    if !has_font_style
        && let Some(ref manifest) = plan.manifest
        && let Some(style_tag) = manifest.font_style_tag(&plan.base_path, None)
    {
        missing_tags.push(style_tag);
    }

    if let Some(spec_tag) = plan.speculation_script_tag() {
        let has_speculation = SPECULATION_SCRIPT_RE
            .as_ref()
            .is_some_and(|re| re.is_match(&rewritten));
        if !has_speculation {
            missing_tags.push(spec_tag);
        }
    }

    if missing_tags.is_empty() {
        return rewritten;
    }

    let indented = missing_tags
        .iter()
        .map(|line| format!("  {line}\n"))
        .collect::<String>();

    inject_head_links(&rewritten, &indented)
}

/// Rewrites a standalone app's `index.html` for a packed release bundle using the default
/// [`WebBootPlan::from_manifest`] (entry/chunk `modulepreload`, `.wasm` `preload`, and default
/// `ModeratePrefetch` speculation rules).
pub fn rewrite_standalone_html(
    html: &str,
    legacy_stem: &str,
    manifest: &AssetManifest,
    base_prefix: &str,
) -> String {
    let plan = WebBootPlan::from_manifest(manifest, base_prefix);
    rewrite_standalone_html_with_plan(html, legacy_stem, &plan)
}

fn rewrite_pkg_quoted_asset(source: &str, filename: &str, replacement_url: &str) -> String {
    let escaped = regex::escape(filename);
    let dq_pattern = format!(r#""(?:(?:\.\./)+|\./|/)?pkg/{escaped}(?:[?#][^"]*)?""#);
    let sq_pattern = format!(r#"'(?:(?:\.\./)+|\./|/)?pkg/{escaped}(?:[?#][^']*)?'"#);

    let mut out = source.to_owned();
    if let Ok(re) = Regex::new(&dq_pattern) {
        let rep = format!("\"{replacement_url}\"");
        if re.is_match(&out) {
            out = re.replace_all(&out, NoExpand(&rep)).into_owned();
        }
    }
    if let Ok(re) = Regex::new(&sq_pattern) {
        let rep = format!("'{replacement_url}'");
        if re.is_match(&out) {
            out = re.replace_all(&out, NoExpand(&rep)).into_owned();
        }
    }
    out
}

fn collect_existing_link_hrefs(html: &str) -> HashSet<String> {
    let mut hrefs = HashSet::new();
    let Some(re) = LINK_HREF_RE.as_ref() else {
        return hrefs;
    };
    for caps in re.captures_iter(html) {
        if let Some(m) = caps.get(1).or_else(|| caps.get(2)) {
            hrefs.insert(m.as_str().to_owned());
        }
    }
    hrefs
}

fn inject_head_links(html: &str, indented: &str) -> String {
    if let Some(m) = CLOSE_HEAD_RE.as_ref().and_then(|re| re.find(html)) {
        let pos = m.start();
        let mut out = String::with_capacity(html.len() + indented.len());
        out.push_str(&html[..pos]);
        out.push_str(indented);
        out.push_str(&html[pos..]);
        return out;
    }

    for re in [
        OPEN_HEAD_RE.as_ref(),
        OPEN_HTML_RE.as_ref(),
        DOCTYPE_RE.as_ref(),
    ]
    .into_iter()
    .flatten()
    {
        if let Some(m) = re.find(html) {
            let mut pos = m.end();
            let needs_leading_nl = if html[pos..].starts_with("\r\n") {
                pos += 2;
                false
            } else if html[pos..].starts_with('\n') {
                pos += 1;
                false
            } else {
                true
            };
            let mut out = String::with_capacity(html.len() + indented.len() + 1);
            out.push_str(&html[..pos]);
            if needs_leading_nl {
                out.push('\n');
            }
            out.push_str(indented);
            out.push_str(&html[pos..]);
            return out;
        }
    }

    format!("{indented}{html}")
}
