//! HTML and JS entry rewriting helpers for standalone web apps (`nv build -t web --release`).

mod boot_module;
#[cfg(test)]
mod tests;

use std::collections::HashSet;
use std::sync::LazyLock;

use regex::{NoExpand, Regex};

use nativeview_web_delivery::boot_plan::WebBootPlan;
use nativeview_web_delivery::manifest::AssetManifest;

pub(crate) use boot_module::asset_filename;
pub use boot_module::{emit_js_fallback_boot_module, render_js_fallback_boot_module};

static LINK_TAG_RE: LazyLock<Option<Regex>> =
    LazyLock::new(|| Regex::new(r"(?is)<link\b[^>]*>").ok());
static LINK_HREF_ATTR_RE: LazyLock<Option<Regex>> = LazyLock::new(|| {
    Regex::new(r#"(?is)\bhref\s*=\s*(?:"([^"]*)"|'([^']*)'|([^\s"'=<>`]+))"#).ok()
});
static LINK_REL_ATTR_RE: LazyLock<Option<Regex>> = LazyLock::new(|| {
    Regex::new(r#"(?is)\brel\s*=\s*(?:"([^"]*)"|'([^']*)'|([^\s"'=<>`]+))"#).ok()
});
static FONT_STYLE_RE: LazyLock<Option<Regex>> =
    LazyLock::new(|| Regex::new(r"(?is)<style\b[^>]*\bdata-nv-fonts\b").ok());
static INITIAL_CHUNKS_SCRIPT_RE: LazyLock<Option<Regex>> =
    LazyLock::new(|| Regex::new(r"(?is)<script\b[^>]*\bdata-nv-chunks\b").ok());
static DUAL_WASM_PRELOAD_SCRIPT_RE: LazyLock<Option<Regex>> =
    LazyLock::new(|| Regex::new(r"(?is)<script\b[^>]*\bdata-nv-wasm-preload\b").ok());
static EARLY_START_SCRIPT_RE: LazyLock<Option<Regex>> =
    LazyLock::new(|| Regex::new(r"(?is)<script\b[^>]*\bdata-nv-early\b").ok());
static SPECULATION_SCRIPT_RE: LazyLock<Option<Regex>> = LazyLock::new(|| {
    Regex::new(r#"(?is)<script\b[^>]*\btype\s*=\s*(?:"speculationrules"|'speculationrules'|speculationrules\b)"#).ok()
});
static ADAPTIVE_BOOT_SCRIPT_RE: LazyLock<Option<Regex>> =
    LazyLock::new(|| Regex::new(r"(?is)<script\b[^>]*\bdata-nv-device-tier\b").ok());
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
    if plan.hydration_mode == nativeview_web_delivery::boot_plan::WebHydrationMode::Full
        && let Some(ref manifest) = plan.manifest
    {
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

    let existing_links = collect_existing_link_rel_hrefs(&rewritten);
    let mut missing_tags: Vec<String> = plan
        .head_link_entries()
        .into_iter()
        .filter(|(raw_href, escaped_href, tag)| {
            if rewritten.contains(tag.as_str()) {
                return false;
            }
            let rels = extract_link_rels(tag);
            if rels.is_empty() {
                return true;
            }
            !rels.into_iter().all(|rel| {
                existing_links.contains(&(rel.clone(), raw_href.clone()))
                    || existing_links.contains(&(rel, escaped_href.clone()))
            })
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

    if let Some(wasm_preload_tag) = plan.dual_wasm_preload_script_tag() {
        let has_wasm_preload = DUAL_WASM_PRELOAD_SCRIPT_RE
            .as_ref()
            .is_some_and(|re| re.is_match(&rewritten));
        if !has_wasm_preload {
            missing_tags.push(wasm_preload_tag);
        }
    }

    if let Some(chunks_tag) = plan.initial_chunks_script_tag() {
        let has_chunks = INITIAL_CHUNKS_SCRIPT_RE
            .as_ref()
            .is_some_and(|re| re.is_match(&rewritten));
        if !has_chunks {
            missing_tags.push(chunks_tag);
        }
    }

    if let Some(early_tag) = plan.early_start_script_tag() {
        let has_early = EARLY_START_SCRIPT_RE
            .as_ref()
            .is_some_and(|re| re.is_match(&rewritten));
        if !has_early {
            missing_tags.push(early_tag);
        }
    }

    if let Some(spec_tag) = plan.speculation_script_tag() {
        let has_speculation = SPECULATION_SCRIPT_RE
            .as_ref()
            .is_some_and(|re| re.is_match(&rewritten));
        if !has_speculation {
            missing_tags.push(spec_tag);
        }
    }

    if let Some(adaptive_tag) = plan.adaptive_boot_script_tag(None) {
        let has_adaptive = ADAPTIVE_BOOT_SCRIPT_RE
            .as_ref()
            .is_some_and(|re| re.is_match(&rewritten));
        if !has_adaptive {
            missing_tags.push(adaptive_tag);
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

fn extract_attr_value<'a>(re: Option<&Regex>, tag: &'a str) -> Option<&'a str> {
    let caps = re?.captures(tag)?;
    caps.get(1)
        .or_else(|| caps.get(2))
        .or_else(|| caps.get(3))
        .map(|m| m.as_str())
}

fn extract_link_rels(tag: &str) -> Vec<String> {
    extract_attr_value(LINK_REL_ATTR_RE.as_ref(), tag)
        .map(|raw| {
            raw.split_ascii_whitespace()
                .map(|rel| {
                    let mut rel = rel.to_owned();
                    rel.make_ascii_lowercase();
                    rel
                })
                .collect()
        })
        .unwrap_or_default()
}

fn collect_existing_link_rel_hrefs(html: &str) -> HashSet<(String, String)> {
    let mut pairs = HashSet::new();
    let Some(tag_re) = LINK_TAG_RE.as_ref() else {
        return pairs;
    };
    for m in tag_re.find_iter(html) {
        let tag = m.as_str();
        let Some(href) = extract_attr_value(LINK_HREF_ATTR_RE.as_ref(), tag) else {
            continue;
        };
        for rel in extract_link_rels(tag) {
            pairs.insert((rel, href.to_owned()));
        }
    }
    pairs
}

pub(crate) fn inject_head_links(html: &str, indented: &str) -> String {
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
