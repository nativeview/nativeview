//! HTML and JS entry rewriting helpers for standalone web apps (`nv build -t web --release`).

use crate::manifest::AssetManifest;

/// Rewrites unhashed `./pkg/<stem>.js` (or `pkg/<stem>.js`, `/pkg/<stem>.js`) module specifiers
/// to `new_entry_url` inside HTML or JS source text.
pub fn rewrite_pkg_entry_specifiers(
    source: &str,
    legacy_stem: &str,
    new_entry_url: &str,
) -> String {
    let mut out = source.to_owned();
    for quote in ['"', '\''] {
        for prefix in ["./pkg/", "/pkg/", "pkg/"] {
            let needle = format!("{quote}{prefix}{legacy_stem}.js{quote}");
            let replacement = format!("{quote}{new_entry_url}{quote}");
            if out.contains(&needle) {
                out = out.replace(&needle, &replacement);
            }
        }
    }
    out
}

/// Rewrites a standalone app's `index.html` for a packed release bundle:
/// 1. Replaces `./pkg/<legacy_stem>.js` references with the hashed entry URL from `manifest`.
/// 2. Injects `manifest.head_preload_tags(base_prefix)` immediately before `</head>` (idempotently).
pub fn rewrite_standalone_html(
    html: &str,
    legacy_stem: &str,
    manifest: &AssetManifest,
    base_prefix: &str,
) -> String {
    let entry_url = manifest.entry_url(base_prefix);
    let rewritten = rewrite_pkg_entry_specifiers(html, legacy_stem, &entry_url);

    // Idempotency: if the hashed entry preload is already present, do not inject again.
    if rewritten.contains(&format!("href=\"{entry_url}\"")) {
        return rewritten;
    }

    let preloads = manifest.head_preload_tags(base_prefix);
    let indented = preloads
        .lines()
        .map(|line| format!("  {line}\n"))
        .collect::<String>();

    if let Some(pos) = find_ascii_case_insensitive(&rewritten, b"</head>") {
        let mut out = String::with_capacity(rewritten.len() + indented.len());
        out.push_str(&rewritten[..pos]);
        out.push_str(&indented);
        out.push_str(&rewritten[pos..]);
        out
    } else {
        format!("{indented}{rewritten}")
    }
}

fn find_ascii_case_insensitive(haystack: &str, needle: &[u8]) -> Option<usize> {
    haystack
        .as_bytes()
        .windows(needle.len())
        .position(|w| w.eq_ignore_ascii_case(needle))
}
