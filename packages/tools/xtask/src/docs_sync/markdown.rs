//! Rustdoc-to-Markdown transformation helpers for [`super::render_readme`].

use std::collections::HashMap;

const DOCS_ASSET_PREFIX: &str = "https://nativeview.org/assets/docs/";

/// Converts rustdoc markdown into GitHub / crates.io markdown:
/// - Strips hidden `# ` lines inside Rust code fences and normalizes fence tags (`rust,no_run` → `rust`).
/// - Expands themed `https://nativeview.org/assets/docs/<name>.{svg,png}` images into dark + light `<picture>` sets.
/// - Rewrites Rust intra-doc links to `https://docs.rs/<crate>/latest/<lib_name>/?search=<item>`
///   (or sibling crate / `doc.rust-lang.org` URLs for cross-crate and stdlib paths).
///
/// Emits `docs.rs` links for local items only when `self_publishable` is `true` (unpublished
/// workspace modules keep clean inline code without broken `docs.rs` URLs).
pub fn transform_rustdoc_to_markdown_with_publish(
    input: &str,
    crate_name: &str,
    lib_name: &str,
    self_publishable: bool,
    siblings: &HashMap<&str, (&str, &str)>,
) -> String {
    let mut out = Vec::new();
    let mut in_fence = false;
    let mut in_rust_fence = false;
    let mut fence_delim = "```";

    for line in input.lines() {
        let trimmed = line.trim_start();
        if !in_fence {
            if trimmed.starts_with("```") || trimmed.starts_with("~~~") {
                fence_delim = if trimmed.starts_with("~~~") { "~~~" } else { "```" };
                let info = trimmed[3..].trim();
                in_fence = true;
                in_rust_fence = is_rust_fence_info(info);
                if in_rust_fence {
                    let indent = &line[..line.len() - trimmed.len()];
                    out.push(format!("{indent}{fence_delim}rust"));
                } else {
                    out.push(line.to_owned());
                }
                continue;
            }
            if let Some(picture) = expand_themed_docs_picture(trimmed) {
                out.push(picture);
                continue;
            }
            out.push(rewrite_intradoc_links(
                line,
                crate_name,
                lib_name,
                self_publishable,
                siblings,
            ));
        } else {
            if trimmed.starts_with(fence_delim) && trimmed[3..].trim().is_empty() {
                in_fence = false;
                in_rust_fence = false;
                out.push(line.to_owned());
                continue;
            }
            if in_rust_fence && is_hidden_doctest_line(line) {
                continue;
            }
            if in_rust_fence
                && let Some(unescaped) = line.strip_prefix("##")
            {
                out.push(format!("#{unescaped}"));
                continue;
            }
            out.push(line.to_owned());
        }
    }

    out.join("\n")
}

/// Expands a standalone `![Alt](https://nativeview.org/assets/docs/<base>.{svg,png})` line into
/// a GitHub/crates.io/VS Code-compatible dark + light `<picture>` image set.
fn expand_themed_docs_picture(trimmed: &str) -> Option<String> {
    let rest = trimmed.strip_prefix("![")?;
    let (alt, url_part) = rest.split_once("](")?;
    let url = url_part.strip_suffix(')')?;
    if url.contains(')') || url.contains(' ') {
        return None;
    }
    let asset = url.strip_prefix(DOCS_ASSET_PREFIX)?;
    let (base, ext) = if let Some(stem) = asset.strip_suffix(".svg") {
        (stem, "svg")
    } else if let Some(stem) = asset.strip_suffix(".png") {
        (stem, "png")
    } else {
        return None;
    };
    if base.is_empty()
        || base == "logo"
        || base == "favicon"
        || base.ends_with("-dark")
        || base.ends_with("-light")
        || base.ends_with("-og")
    {
        return None;
    }
    let escaped_alt = escape_html_attr(alt);
    Some(format!(
        "<picture>\n  \
         <source media=\"(prefers-color-scheme: dark)\" srcset=\"{DOCS_ASSET_PREFIX}{base}-dark.{ext}\">\n  \
         <source media=\"(prefers-color-scheme: light)\" srcset=\"{DOCS_ASSET_PREFIX}{base}-light.{ext}\">\n  \
         <img alt=\"{escaped_alt}\" src=\"{DOCS_ASSET_PREFIX}{base}-light.{ext}\">\n\
         </picture>"
    ))
}

fn escape_html_attr(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for ch in s.chars() {
        match ch {
            '&' => out.push_str("&amp;"),
            '"' => out.push_str("&quot;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            _ => out.push(ch),
        }
    }
    out
}

fn is_rust_fence_info(info: &str) -> bool {
    if info.is_empty() {
        return true;
    }
    let tokens: Vec<&str> = info.split([',', ' ']).filter(|s| !s.is_empty()).collect();
    if tokens.contains(&"rust") {
        return true;
    }
    tokens.iter().all(|t| {
        matches!(
            *t,
            "no_run" | "ignore" | "should_panic" | "compile_fail" | "edition2021" | "edition2024"
        )
    })
}

fn is_hidden_doctest_line(line: &str) -> bool {
    if line == "#" {
        return true;
    }
    line.starts_with("# ") && !line.starts_with("##")
}

fn percent_encode_query(s: &str) -> String {
    s.bytes()
        .map(|b| match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' => (b as char).to_string(),
            _ => format!("%{b:02X}"),
        })
        .collect()
}

fn docs_rs_url(
    crate_name: &str,
    lib_name: &str,
    self_publishable: bool,
    target: &str,
    siblings: &HashMap<&str, (&str, &str)>,
) -> Option<String> {
    let trimmed = target.trim().trim_matches('`');
    let without_disambig = trimmed
        .split_once('@')
        .map_or(trimmed, |(_, rest)| rest);
    let stripped_local = without_disambig
        .strip_prefix("crate::")
        .or_else(|| without_disambig.strip_prefix("self::"));
    let (is_local, raw_path) = match stripped_local {
        Some(rest) => (true, rest),
        None => (false, without_disambig),
    };
    let cleaned = raw_path.trim_end_matches("()").trim_end_matches('!');

    if !is_local {
        let (first, rest_opt) = match cleaned.split_once("::") {
            Some((head, tail)) => (head, Some(tail)),
            None => (cleaned, None),
        };
        if matches!(first, "std" | "core" | "alloc") {
            return Some(match rest_opt {
                Some(rest) => format!(
                    "https://doc.rust-lang.org/{first}/?search={}",
                    percent_encode_query(rest)
                ),
                None => format!("https://doc.rust-lang.org/{first}/"),
            });
        }
        if let Some(&(target_pkg, target_lib)) = siblings.get(first) {
            return Some(match rest_opt {
                Some(rest) => format!(
                    "https://docs.rs/{target_pkg}/latest/{target_lib}/?search={}",
                    percent_encode_query(rest)
                ),
                None => format!("https://docs.rs/{target_pkg}/latest/{target_lib}/"),
            });
        }
        if first.starts_with("nativeview_") && self_publishable {
            let target_pkg = first.replace('_', "-");
            return Some(match rest_opt {
                Some(rest) => format!(
                    "https://docs.rs/{target_pkg}/latest/{first}/?search={}",
                    percent_encode_query(rest)
                ),
                None => format!("https://docs.rs/{target_pkg}/latest/{first}/"),
            });
        }
    }

    if !self_publishable {
        return None;
    }
    let encoded = percent_encode_query(cleaned);
    Some(format!(
        "https://docs.rs/{crate_name}/latest/{lib_name}/?search={encoded}"
    ))
}

fn looks_like_rust_path(s: &str) -> bool {
    let inner = s.trim().trim_matches('`');
    if inner.is_empty()
        || inner.contains(' ')
        || inner.starts_with("http://")
        || inner.starts_with("https://")
        || inner.starts_with('#')
        || inner.starts_with('/')
        || inner.contains(".md")
    {
        return false;
    }
    inner.bytes().all(|b| {
        b.is_ascii_alphanumeric() || matches!(b, b'_' | b':' | b'!' | b'(' | b')' | b'@')
    })
}

/// Rewrites `[`Item`]` and `[label](crate::Item)` intra-doc links outside inline code spans.
fn rewrite_intradoc_links(
    line: &str,
    crate_name: &str,
    lib_name: &str,
    self_publishable: bool,
    siblings: &HashMap<&str, (&str, &str)>,
) -> String {
    let bytes = line.as_bytes();
    let mut out = String::with_capacity(line.len() + 32);
    let mut i = 0;

    while i < bytes.len() {
        // Preserve inline code spans verbatim.
        if bytes[i] == b'`' {
            let start = i;
            let mut ticks = 0;
            while i < bytes.len() && bytes[i] == b'`' {
                ticks += 1;
                i += 1;
            }
            let close = find_closing_ticks(line, i, ticks);
            match close {
                Some(end) => {
                    out.push_str(&line[start..end]);
                    i = end;
                }
                None => {
                    out.push_str(&line[start..i]);
                }
            }
            continue;
        }

        // Preserve image syntax `![alt](url)`.
        if bytes[i] == b'!' && i + 1 < bytes.len() && bytes[i + 1] == b'[' {
            out.push('!');
            i += 1;
            continue;
        }

        if bytes[i] == b'['
            && let Some(close_bracket) = find_matching_bracket(line, i)
        {
            let label = &line[i + 1..close_bracket];
            let after = close_bracket + 1;

            // Explicit link `[label](target)`
            if after < bytes.len()
                && bytes[after] == b'('
                && let Some(close_paren) = line[after + 1..].find(')')
            {
                let target = &line[after + 1..after + 1 + close_paren];
                if looks_like_rust_path(target) {
                    match docs_rs_url(crate_name, lib_name, self_publishable, target, siblings) {
                        Some(url) => out.push_str(&format!("[{label}]({url})")),
                        None => out.push_str(label),
                    }
                } else {
                    out.push_str(&line[i..after + 2 + close_paren]);
                }
                i = after + 2 + close_paren;
                continue;
            }

            // Reference link `[label][target]`
            if after < bytes.len()
                && bytes[after] == b'['
                && let Some(close_ref) = line[after + 1..].find(']')
            {
                let target = &line[after + 1..after + 1 + close_ref];
                if looks_like_rust_path(target) {
                    match docs_rs_url(crate_name, lib_name, self_publishable, target, siblings) {
                        Some(url) => out.push_str(&format!("[{label}]({url})")),
                        None => out.push_str(label),
                    }
                    i = after + 2 + close_ref;
                    continue;
                }
            }

            // Shortcut intra-doc link `` [`Type`] `` or `` [`mod::Type`] ``
            if label.starts_with('`')
                && label.ends_with('`')
                && label.len() > 2
                && looks_like_rust_path(label)
            {
                match docs_rs_url(crate_name, lib_name, self_publishable, label, siblings) {
                    Some(url) => out.push_str(&format!("[{label}]({url})")),
                    None => out.push_str(label),
                }
                i = after;
                continue;
            }
        }

        let ch = line[i..].chars().next().unwrap_or(' ');
        out.push(ch);
        i += ch.len_utf8();
    }

    out
}

fn find_closing_ticks(s: &str, mut i: usize, ticks: usize) -> Option<usize> {
    let bytes = s.as_bytes();
    while i < bytes.len() {
        if bytes[i] == b'`' {
            let mut count = 0;
            while i < bytes.len() && bytes[i] == b'`' {
                count += 1;
                i += 1;
            }
            if count == ticks {
                return Some(i);
            }
        } else {
            i += 1;
        }
    }
    None
}

fn find_matching_bracket(s: &str, open: usize) -> Option<usize> {
    let bytes = s.as_bytes();
    let mut i = open + 1;
    let mut in_tick = false;
    while i < bytes.len() {
        match bytes[i] {
            b'`' => in_tick = !in_tick,
            b']' if !in_tick => return Some(i),
            b'[' if !in_tick => return None,
            _ => {}
        }
        i += 1;
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    fn transform_rustdoc_to_markdown(
        input: &str,
        crate_name: &str,
        lib_name: &str,
        siblings: &HashMap<&str, (&str, &str)>,
    ) -> String {
        transform_rustdoc_to_markdown_with_publish(input, crate_name, lib_name, true, siblings)
    }

    #[test]
    fn strips_hidden_doctest_lines_and_normalizes_rust_fence() {
        let doc = "Intro [`NodeStore`] and [tx](crate::Transaction).\n\n```rust,no_run\n# fn main() {\nlet x = 1;\n##[derive(Debug)]\n# }\n```\n";
        let md = transform_rustdoc_to_markdown(
            doc,
            "nativeview-store",
            "nativeview_store",
            &HashMap::new(),
        );
        assert!(md.contains("[`NodeStore`](https://docs.rs/nativeview-store/latest/nativeview_store/?search=NodeStore)"));
        assert!(md.contains("[tx](https://docs.rs/nativeview-store/latest/nativeview_store/?search=Transaction)"));
        assert!(md.contains("```rust\nlet x = 1;\n#[derive(Debug)]\n```"), "{md}");
        assert!(!md.contains("# fn main()"));
    }

    #[test]
    fn preserves_external_links_explicit_variant_images_and_inline_code() {
        let doc = "![Hero](https://nativeview.org/assets/docs/hero-dark.svg)\nSee `[`NotALink`]` and [Docs](https://nativeview.org/docs).";
        let md = transform_rustdoc_to_markdown(doc, "nativeview", "nativeview", &HashMap::new());
        assert_eq!(md, doc);
    }

    #[test]
    fn expands_themed_docs_svg_into_dark_and_light_picture() {
        let doc = "![Gauge & \"Linear\"](https://nativeview.org/assets/docs/module-gauge.svg)";
        let md = transform_rustdoc_to_markdown(doc, "nativeview-gauge", "nativeview_gauge", &HashMap::new());
        assert!(md.contains("<picture>"), "{md}");
        assert!(md.contains("media=\"(prefers-color-scheme: dark)\" srcset=\"https://nativeview.org/assets/docs/module-gauge-dark.svg\""), "{md}");
        assert!(md.contains("media=\"(prefers-color-scheme: light)\" srcset=\"https://nativeview.org/assets/docs/module-gauge-light.svg\""), "{md}");
        assert!(md.contains("alt=\"Gauge &amp; &quot;Linear&quot;\""), "{md}");
    }

    #[test]
    fn expands_themed_docs_png_bento_into_dark_and_light_picture() {
        let doc = "![Camera bento](https://nativeview.org/assets/docs/bento/camera.png)";
        let md = transform_rustdoc_to_markdown(doc, "nativeview-camera", "nativeview_camera", &HashMap::new());
        assert!(md.contains("<picture>"), "{md}");
        assert!(md.contains("media=\"(prefers-color-scheme: dark)\" srcset=\"https://nativeview.org/assets/docs/bento/camera-dark.png\""), "{md}");
        assert!(md.contains("media=\"(prefers-color-scheme: light)\" srcset=\"https://nativeview.org/assets/docs/bento/camera-light.png\""), "{md}");
        assert!(md.contains("src=\"https://nativeview.org/assets/docs/bento/camera-light.png\""), "{md}");
    }

    #[test]
    fn resolves_cross_crate_and_stdlib_links_to_target_docs() {
        let mut siblings = HashMap::new();
        siblings.insert("nv_runtime", ("nativeview-runtime", "nv_runtime"));
        siblings.insert("nativeview_store", ("nativeview-store", "nativeview_store"));

        let doc = "Uses [`core::hash::Hasher`], [`nv_runtime::SurfaceRuntime`], [`nativeview_store`], and [view](mod@view).";
        let md = transform_rustdoc_to_markdown(
            doc,
            "nativeview-hash",
            "nativeview_hash",
            &siblings,
        );
        assert!(md.contains("[`core::hash::Hasher`](https://doc.rust-lang.org/core/?search=hash%3A%3AHasher)"), "{md}");
        assert!(md.contains("[`nv_runtime::SurfaceRuntime`](https://docs.rs/nativeview-runtime/latest/nv_runtime/?search=SurfaceRuntime)"), "{md}");
        assert!(md.contains("[`nativeview_store`](https://docs.rs/nativeview-store/latest/nativeview_store/)"), "{md}");
        assert!(md.contains("[view](https://docs.rs/nativeview-hash/latest/nativeview_hash/?search=view)"), "{md}");
    }

    #[test]
    fn unpublished_crate_keeps_local_symbols_as_inline_code() {
        let mut siblings = HashMap::new();
        siblings.insert("nativeview_store", ("nativeview-store", "nativeview_store"));

        let doc = "Uses [`CameraBackend`] with [`nativeview_store::NodeStore`] and [`std::sync::Arc`].";
        let md = transform_rustdoc_to_markdown_with_publish(
            doc,
            "nativeview-camera",
            "nativeview_camera",
            false,
            &siblings,
        );
        assert!(md.contains("Uses `CameraBackend` with"), "{md}");
        assert!(!md.contains("docs.rs/nativeview-camera"), "{md}");
        assert!(md.contains("[`nativeview_store::NodeStore`](https://docs.rs/nativeview-store/latest/nativeview_store/?search=NodeStore)"), "{md}");
        assert!(md.contains("[`std::sync::Arc`](https://doc.rust-lang.org/std/?search=sync%3A%3AArc)"), "{md}");
    }
}
