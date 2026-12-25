//! Static SSR of the official docs whose first paint already matches the visitor's appearance.
//!
//! Pages render once in the base appearance (dark, standard contrast). The same route is rendered
//! again for every other appearance and diffed into unlayered override rules carrying only the
//! changed properties ([`nativeview_backend_web::ssr_variants`]), scoped on
//! `<html data-nv-appearance>`. [`THEME_MODE_BOOT_SCRIPT`] sets that attribute before first paint
//! from the persisted user mode and `prefers-color-scheme` / `prefers-contrast`, so a light-OS
//! visitor never sees a dark flash, and hydration adopts every node unchanged (only colors differ
//! between the variants). The client removes the node overrides (`<style
//! data-nv-docs-appearance>`) after its first frame. The document chrome (canvas, ink) also
//! follows the media queries directly, so it is right without JavaScript too, and keeps following
//! `<html data-theme-mode>` after hydration.

use std::sync::Arc;

use nativeview_abi::{FrameId, SurfaceId};
use nativeview_backend_web::ssr_variants::{
    SsrBaseStyleSnapshot, SsrStyleOverride, ssr_style_overrides_with_naming, write_scoped_overrides,
};
use nativeview_backend_web::{SsrOutput, WebBackend};
use nativeview_docs::{DocsViewport, docs_theme_config};
use nativeview_mdx::{ApiIndex, CompiledSite};
use nativeview_system_env::{ColorScheme, ContrastLevel, ThemeSnapshot};
use nativeview_ui::{Appearance, ColorHex, ThemeMode};
use nativeview_interop::traits::reactive::provide_root_host_traits;
use nativeview_interop::traits::PlatformOs;
use nativeview_view::ReactiveSurface;

use crate::host::DocsHost;
use crate::site::embedded_compiled_site;

/// Before first paint: `<html data-theme-mode>` from the persisted user mode (key
/// [`crate::THEME_MODE_STORAGE_KEY`]) and `<html data-nv-appearance>` (see [`appearance_token`])
/// from that mode and the OS appearance.
pub const THEME_MODE_BOOT_SCRIPT: &str = "<script>try{var d=document.documentElement,q=function(x){return matchMedia(x).matches},\
m=localStorage.getItem(\"nv-docs-theme-mode\");if(m===\"light\"||m===\"dark\")d.setAttribute(\"data-theme-mode\",m);else m=null;\
d.setAttribute(\"data-nv-appearance\",(m||(q(\"(prefers-color-scheme: dark)\")?\"dark\":\"light\"))+(q(\"(prefers-contrast: more)\")?\"-hc\":\"\"))}catch(e){}</script>";

pub use crate::host::{APPEARANCE_STYLE_ATTR, appearance_token};

/// The appearance static pages render in; every other one is emitted as overrides.
const BASE: Appearance = Appearance { scheme: ColorScheme::Dark, contrast: ContrastLevel::Standard };

const VARIANTS: [Appearance; 3] = [
    Appearance { scheme: ColorScheme::Light, contrast: ContrastLevel::Standard },
    Appearance { scheme: ColorScheme::Dark, contrast: ContrastLevel::High },
    Appearance { scheme: ColorScheme::Light, contrast: ContrastLevel::High },
];

/// A statically rendered docs page, plus the `<head>` markup that makes it appearance-correct
/// before hydration.
pub struct DocsSsr {
    pub output: SsrOutput,
    pub head: String,
    /// Split chunks mounted on Frame 0, sorted.
    pub chunks: Vec<&'static str>,
}

/// Constructs a docs [`WebBackend`] with all docs web table systems registered (reusable across
/// static SSR pages on a thread via [`render_docs_ssr_with_backend`]).
pub fn new_docs_web_backend(island_frame0: Option<nativeview_island_web::IslandFrame0>) -> WebBackend {
    let mut backend = WebBackend::new();
    let island = match island_frame0 {
        Some(f) => nativeview_island_web::IslandWebSystem::new().with_frame0(f),
        None => nativeview_island_web::IslandWebSystem::new(),
    };
    crate::register_web_systems_with_island(backend.table_registry_mut(), island);
    backend
}

/// Mounts and reconciles `route` for the browser that hydrates it: the app sees the toolkit and
/// realized tables `backend` reports to the hydrating client, so controls pick the same native
/// leaf or own drawing on the server as in the browser.
fn render_store(
    backend: &WebBackend,
    host: &DocsHost,
    site: &Arc<CompiledSite>,
    route: &str,
    base_path: &str,
    viewport: DocsViewport,
) -> ReactiveSurface {
    let mut surface =
        host.mount_eager(SurfaceId::ROOT, Arc::clone(site), route, base_path, viewport);
    {
        let _enter = surface.runtime().enter();
        provide_root_host_traits(PlatformOs::Web, &backend.host_environment_batch());
    }
    let _ = surface.reconcile_frame(FrameId(1));
    surface
}

fn os_theme(appearance: Appearance) -> ThemeSnapshot {
    ThemeSnapshot { color_scheme: Some(appearance.scheme), contrast: appearance.contrast, ..ThemeSnapshot::default() }
}

fn os_host(appearance: Appearance, api_index: Option<&Arc<ApiIndex>>) -> DocsHost {
    let mut host = DocsHost::new(os_theme(appearance), ThemeMode::System, true);
    if let Some(api) = api_index {
        host = host.with_api_index(Arc::clone(api));
    }
    host
}

/// Renders `route` of `site` for static output: base page plus appearance `<head>` markup.
pub fn render_docs_ssr(site: &Arc<CompiledSite>, route: &str, base_path: &str, viewport: DocsViewport) -> Result<DocsSsr, String> {
    render_docs_ssr_with_api(site, None, route, base_path, viewport, None)
}

/// Renders `route` of `site` with an optional island Frame-0 SSR renderer (`IslandFrame0`).
pub fn render_docs_ssr_with_island(
    site: &Arc<CompiledSite>,
    route: &str,
    base_path: &str,
    viewport: DocsViewport,
    island_frame0: Option<nativeview_island_web::IslandFrame0>,
) -> Result<DocsSsr, String> {
    render_docs_ssr_with_api(site, None, route, base_path, viewport, island_frame0)
}

/// Renders `route` of `site` against an existing [`WebBackend`] (avoiding per-page backend +
/// 25-system registration overhead across multi-thousand-page static builds).
#[allow(clippy::too_many_arguments)]
pub fn render_docs_ssr_with_backend(
    backend: &WebBackend,
    site: &Arc<CompiledSite>,
    api_index: Option<&Arc<ApiIndex>>,
    route: &str,
    base_path: &str,
    viewport: DocsViewport,
) -> Result<(SsrOutput, String), String> {
    let (output, head, _) = render_docs_ssr_with_chunks(
        backend,
        site,
        api_index,
        route,
        base_path,
        viewport,
    )?;
    Ok((output, head))
}

/// Like [`render_docs_ssr_with_backend`], also returning the sorted list of split chunk IDs
/// mounted on Frame 0 so static HTML preloads only the chunks required for this route.
#[allow(clippy::too_many_arguments)]
pub fn render_docs_ssr_with_chunks(
    backend: &WebBackend,
    site: &Arc<CompiledSite>,
    api_index: Option<&Arc<ApiIndex>>,
    route: &str,
    base_path: &str,
    viewport: DocsViewport,
) -> Result<(SsrOutput, String, Vec<&'static str>), String> {
    let page = render_page(backend, site, api_index, route, base_path, viewport)?;
    Ok((page.output, page.head, page.chunks))
}

#[allow(clippy::too_many_arguments)]
fn render_page(
    backend: &WebBackend,
    site: &Arc<CompiledSite>,
    api_index: Option<&Arc<ApiIndex>>,
    route: &str,
    base_path: &str,
    viewport: DocsViewport,
) -> Result<DocsSsr, String> {
    let host = os_host(BASE, api_index);
    let mut surface = render_store(backend, &host, site, route, base_path, viewport);
    let chunks = surface.mounted_split_chunks().iter().copied().collect();
    let output = backend.render_ssr(surface.store());
    let base_snapshot = SsrBaseStyleSnapshot::new(
        surface.store(),
        backend.table_registry(),
        backend.css_class_naming(),
    );
    let mut nodes = String::new();
    let mut chrome = String::new();
    write_chrome(&mut chrome, "html", BASE);
    for (appearance, frame) in VARIANTS.into_iter().zip(2..) {
        // The mounted page follows the OS appearance, as it does in the browser.
        host.publish_theme(os_theme(appearance));
        let _ = surface.reconcile_frame(FrameId(frame));
        let rules = base_snapshot
            .overrides_for(surface.store())
            .map_err(|e| format!("docs SSR '{route}': {e}"))?;
        let scope = format!("html[data-nv-appearance=\"{}\"]", appearance_token(appearance));
        write_scoped_overrides(&rules, &scope, &mut nodes);
        write_variant(&mut chrome, appearance, |scope, out| write_chrome(out, scope, appearance));
    }
    for appearance in [BASE, VARIANTS[0], VARIANTS[1], VARIANTS[2]] {
        let scope = format!("html[data-nv-appearance=\"{}\"]", appearance_token(appearance));
        write_chrome(&mut chrome, &scope, appearance);
    }
    let head = format!(
        "{metas}{THEME_MODE_BOOT_SCRIPT}<style data-nv-docs-chrome-theme>{chrome}</style><style {APPEARANCE_STYLE_ATTR}>{nodes}</style>",
        metas = theme_color_metas(),
    );
    Ok(DocsSsr { output, head, chunks })
}

/// Renders `route` of `site` with optional cached [`ApiIndex`] and island Frame-0 SSR renderer.
pub fn render_docs_ssr_with_api(
    site: &Arc<CompiledSite>,
    api_index: Option<&Arc<ApiIndex>>,
    route: &str,
    base_path: &str,
    viewport: DocsViewport,
    island_frame0: Option<nativeview_island_web::IslandFrame0>,
) -> Result<DocsSsr, String> {
    let backend = new_docs_web_backend(island_frame0);
    render_page(&backend, site, api_index, route, base_path, viewport)
}

/// Renders the base appearance of an embedded route (tests and tooling).
pub fn render_nv_docs_ssr(route: &str, base_path: &str, viewport: DocsViewport) -> Result<SsrOutput, String> {
    let backend = new_docs_web_backend(None);
    let surface = render_store(&backend, &os_host(BASE, None), &embedded_compiled_site(), route, base_path, viewport);
    Ok(backend.render_ssr(surface.store()))
}

/// Wraps `body` (called with the `html` selector scope) in the conditions under which
/// `appearance` applies, without JavaScript: the OS contrast preference, and either a pinned
/// user mode of that scheme or the OS scheme when the user has not pinned the other one.
///
/// Standard contrast is unconditional and High contrast sits under `(prefers-contrast: more)`;
/// [`VARIANTS`] lists Standard first, so High contrast wins by source order. A browser that does
/// not know `prefers-contrast` thus keeps the Standard chrome instead of dropping a
/// `not all and (…)` query, and with it every Standard rule.
fn write_variant(out: &mut String, appearance: Appearance, body: impl Fn(&str, &mut String)) {
    let (scheme, other) = match appearance.scheme {
        ColorScheme::Light => ("light", "dark"),
        ColorScheme::Dark => ("dark", "light"),
    };
    let high = matches!(appearance.contrast, ContrastLevel::High);
    if high {
        out.push_str("@media (prefers-contrast: more){");
    }
    body(&format!("html[data-theme-mode=\"{scheme}\"]"), out);
    out.push_str("@media (prefers-color-scheme: ");
    out.push_str(scheme);
    out.push_str("){");
    body(&format!("html:not([data-theme-mode=\"{other}\"])"), out);
    out.push('}');
    if high {
        out.push('}');
    }
}

/// Document canvas, ink, native control scheme, focus ring, and landing hero glow for
/// `appearance` on `scope` and its body.
fn write_chrome(out: &mut String, scope: &str, appearance: Appearance) {
    let theme = docs_theme_config(ThemeMode::System).resolve(appearance);
    let scheme = if theme.is_dark() { "dark" } else { "light" };
    let glow = theme
        .status
        .accent
        .text
        .with_alpha(if theme.is_dark() { 28 } else { 20 })
        .hex();
    out.push_str(&format!(
        "{scope},{scope} body{{background:{};color:{};color-scheme:{scheme};}}\
         {scope} :focus-visible{{outline:2px solid {};outline-offset:2px;}}\
         {scope} [data-testid=\"landing-hero-glow\"]{{background:radial-gradient(ellipse 68% 58% at 50% 0%,{glow},transparent 72%);}}",
        theme.surface.canvas.hex(),
        theme.text.primary.hex(),
        theme.border.focus.hex(),
    ));
}

fn theme_color_metas() -> String {
    [ColorScheme::Light, ColorScheme::Dark]
        .into_iter()
        .map(|scheme| {
            let canvas = docs_theme_config(ThemeMode::System).resolve(Appearance { scheme, contrast: ContrastLevel::Standard }).surface.canvas;
            let media = if scheme == ColorScheme::Light { "light" } else { "dark" };
            format!("<meta name=\"theme-color\" media=\"(prefers-color-scheme: {media})\" content=\"{}\">", canvas.hex())
        })
        .collect()
}

/// Override rules restyling the base render of `route` into `appearance` (tests and tooling).
pub fn appearance_overrides(route: &str, appearance: Appearance) -> Result<Vec<SsrStyleOverride>, String> {
    let site = embedded_compiled_site();
    let viewport = DocsViewport::desktop_default();
    let backend = new_docs_web_backend(None);
    let base = render_store(&backend, &os_host(BASE, None), &site, route, "", viewport);
    let variant = render_store(&backend, &os_host(appearance, None), &site, route, "", viewport);
    ssr_style_overrides_with_naming(
        base.store(),
        variant.store(),
        backend.table_registry(),
        backend.css_class_naming(),
    )
    .map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reconcile_only_ssr_matches_full_web_backend_commit_byte_for_byte() {
        let site = embedded_compiled_site();
        let viewport = DocsViewport::desktop_default();
        for route in [
            "/docs/getting-started/installation",
            "/",
            "/progress",
            "/examples",
            "/docs/guides/ui-components",
            "/docs/modules/button",
            "/docs/api",
        ] {
            // Reference path: full `WebBackend::commit_to` on base and every appearance variant.
            let mut ref_base = os_host(BASE, None).mount_eager(SurfaceId::ROOT, Arc::clone(&site), route, "", viewport);
            let mut ref_backend = new_docs_web_backend(None);
            {
                let _enter = ref_base.runtime().enter();
                provide_root_host_traits(PlatformOs::Web, &ref_backend.host_environment_batch());
            }
            ref_base.commit_to(FrameId(1), &mut ref_backend).expect("ref base commit");
            let ref_out = ref_backend.render_ssr(ref_base.store());

            let mut ref_nodes = String::new();
            for appearance in VARIANTS {
                let mut var_surface = os_host(appearance, None).mount_eager(SurfaceId::ROOT, Arc::clone(&site), route, "", viewport);
                let mut var_backend = new_docs_web_backend(None);
                {
                    let _enter = var_surface.runtime().enter();
                    provide_root_host_traits(PlatformOs::Web, &var_backend.host_environment_batch());
                }
                var_surface.commit_to(FrameId(1), &mut var_backend).expect("ref variant commit");
                let rules = ssr_style_overrides_with_naming(
                    ref_base.store(),
                    var_surface.store(),
                    ref_backend.table_registry(),
                    ref_backend.css_class_naming(),
                )
                .expect("ref overrides");
                let scope = format!("html[data-nv-appearance=\"{}\"]", appearance_token(appearance));
                write_scoped_overrides(&rules, &scope, &mut ref_nodes);
            }

            // Fast path: `reconcile_frame`-only stores + cached `SsrBaseStyleSnapshot` + reused backend.
            let shared_backend = new_docs_web_backend(None);
            let (fast_out, fast_head) =
                render_docs_ssr_with_backend(&shared_backend, &site, None, route, "", viewport)
                    .expect("fast SSR");

            assert_eq!(fast_out, ref_out, "{route}: SSR HTML/CSS output must be byte-identical");
            let expected_tag = format!("<style {APPEARANCE_STYLE_ATTR}>{ref_nodes}</style>");
            assert!(
                fast_head.ends_with(&expected_tag),
                "{route}: appearance override CSS must be byte-identical"
            );
        }
    }

    #[test]
    fn split_routes_discover_expected_initial_chunks_and_hydrate_cleanly() {
        let site = embedded_compiled_site();
        let viewport = DocsViewport::desktop_default();
        let backend = new_docs_web_backend(None);

        let expected: &[(&str, &[&str])] = &[
            ("/", &["docs_landing"]),
            ("/examples", &["docs_examples", "pg_systems"]),
            ("/download", &["docs_download"]),
            ("/progress", &["docs_progress"]),
            ("/benchmarks", &["docs_benchmarks"]),
            #[cfg(feature = "devtools")]
            ("/docs/guides/devtools", &["pg_devtools"]),
        ];

        for &(route, required_chunks) in expected {
            let (ssr_out, _head, chunks) =
                render_docs_ssr_with_chunks(&backend, &site, None, route, "", viewport)
                    .unwrap_or_else(|e| panic!("SSR failed for {route}: {e}"));
            for &chunk in required_chunks {
                assert!(
                    chunks.contains(&chunk),
                    "route {route} must record initial split chunk '{chunk}' for pre-hydration preloading; got {chunks:?}"
                );
            }
            #[cfg(feature = "devtools")]
            if route == "/examples" {
                assert!(
                    !chunks.contains(&"pg_devtools"),
                    "/examples Frame 0 mounts ui-components and must not eagerly pull pg_devtools: {chunks:?}"
                );
            }

            let mut hydrated = WebBackend::hydrate_from_ssr(&ssr_out);
            crate::register_web_systems(hydrated.table_registry_mut());
            let mut surface =
                os_host(BASE, None).mount_eager(SurfaceId::ROOT, Arc::clone(&site), route, "", viewport);
            {
                let _enter = surface.runtime().enter();
                provide_root_host_traits(PlatformOs::Web, &hydrated.host_environment_batch());
            }
            surface
                .commit_to(FrameId(1), &mut hydrated)
                .unwrap_or_else(|e| panic!("hydrate commit_to failed for {route}: {e}"));

            let report = hydrated.hydration_report();
            assert!(
                report.adopted_nodes > 50,
                "route {route}: expected adopted_nodes > 50, got {}",
                report.adopted_nodes
            );
            assert!(
                report.is_clean(),
                "route {route}: expected 0 hydration mismatches, got {:?}",
                report.mismatches
            );
            assert_eq!(
                report.replaced_nodes, 0,
                "route {route}: expected 0 replaced nodes"
            );
        }
    }
}
