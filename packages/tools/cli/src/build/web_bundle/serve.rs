//! Local dev HTTP serving and bundle-hash script injection for built Web PWA bundles
//! (split from `web_bundle/mod.rs` to stay under the 650-line file ceiling).

use std::net::TcpListener;
use std::path::PathBuf;
use std::sync::{Arc, RwLock};

/// Serves a built Web PWA bundle over `127.0.0.1:<http_port>`, redirecting bare `/` to
/// `initial_route` (without looping on query/fragment-only roots) and serving the SPA entry
/// document for client-side routes without a physical file on disk.
pub(crate) fn serve_web_bundle(
    pwa_dir: PathBuf,
    extension_dir: Option<PathBuf>,
    index: &str,
    http_port: u16,
    initial_route: Option<&str>,
) -> Result<(), String> {
    let listener = TcpListener::bind(("127.0.0.1", http_port))
        .map_err(|e| format!("failed to bind http://127.0.0.1:{http_port}: {e}"))?;
    let bound_port = listener.local_addr().map(|a| a.port()).unwrap_or(http_port);
    let url_suffix = initial_route.unwrap_or("/");
    println!("==> Serving {} at http://localhost:{bound_port}{url_suffix}", pwa_dir.display());
    if let Some(ext) = extension_dir {
        println!("    Extension (MV3): {}", ext.display());
    }
    let route_path_only = initial_route
        .map(|r| r.split(['?', '#']).next().unwrap_or(r))
        .unwrap_or("/");
    let redirect = if let Some(route) = initial_route
        && route_path_only != "/"
    {
        let target = route.to_owned();
        Some(Arc::new(move |req_target: &str, _host: Option<&str>| {
            // Only redirect bare `/` (without query) so `/`-scoped queries never self-loop.
            (req_target == "/").then(|| target.clone())
        }) as crate::static_http::Redirect)
    } else {
        crate::static_http::custom_index_redirect(index)
    };
    let spa_entry = pwa_dir.join(index);
    let spa_fallback = spa_entry.is_file().then_some(spa_entry);
    crate::static_http::serve_spa(
        listener,
        pwa_dir,
        Arc::new(RwLock::new(())),
        redirect,
        spa_fallback,
    );
    Ok(())
}

pub(super) fn inject_bundle_hash_script(html: &str, hash: &str) -> String {
    let cleaned = if let Some(start) = html.find("<script data-nv-bundle-hash>")
        && let Some(end_rel) = html[start..].find("</script>")
    {
        format!("{}{}", &html[..start], &html[start + end_rel + "</script>".len()..])
    } else {
        html.to_owned()
    };
    let tag = format!("<script data-nv-bundle-hash>window.__nvBundleHash=\"{hash}\";</script>");
    let bytes = cleaned.as_bytes();
    let find_tag = |needle: &[u8]| bytes.windows(needle.len()).position(|w| w.eq_ignore_ascii_case(needle));
    if let Some(pos) = find_tag(b"</head>").or_else(|| find_tag(b"</body>")) {
        format!("{}{tag}{}", &cleaned[..pos], &cleaned[pos..])
    } else {
        format!("{tag}{cleaned}")
    }
}
