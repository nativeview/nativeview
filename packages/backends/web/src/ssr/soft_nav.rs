//! Progressive soft navigation (`soft_nav.js`), Speculation Rules emission, and reader
//! enhancement assets (`reader_enhance.js` + `NV_READER_ENHANCE_CSS`) for SSR documents.

use crate::html::{push_style_css_escaped, write_style_nonce_attr};
use crate::ssr::{SsrDocumentOptions, SsrHydrationMode};

/// Controls progressive client-side soft navigation on standalone SSR documents.
///
/// A page that is swapped in never runs its scripts. A change is therefore soft only when the next page has no
/// declarative shadow roots and each of its scripts already runs and carries a mark that one run serves every page;
/// anything else is a normal load. For a script of the application that mark is `data-nv-persist`: it then has to set
/// up the page that was swapped in on the window's `nv:navigate` event.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Hash)]
pub enum SsrSoftNavigation {
    /// Default: enabled for [`SsrHydrationMode::Static`] and [`SsrHydrationMode::IslandsOnly`],
    /// disabled for [`SsrHydrationMode::Full`] (where the client router owns navigation).
    #[default]
    Auto,
    /// Force progressive soft navigation on regardless of hydration mode.
    Enabled,
    /// Disable progressive soft navigation (standard full-page navigations).
    Disabled,
}

impl SsrSoftNavigation {
    /// Returns `true` when progressive soft navigation should be emitted for `mode`.
    #[inline]
    #[must_use]
    pub const fn is_enabled_for(self, mode: SsrHydrationMode) -> bool {
        match self {
            Self::Auto => matches!(mode, SsrHydrationMode::Static | SsrHydrationMode::IslandsOnly),
            Self::Enabled => true,
            Self::Disabled => false,
        }
    }
}

/// Minified progressive soft-navigation IIFE compiled from `js/soft_nav.js` via `oxc`.
pub const SOFT_NAV_SCRIPT_FN: &str =
    include_str!(concat!(env!("OUT_DIR"), "/soft_nav.min.js"));

/// Minified reader enhancement IIFE compiled from `js/reader_enhance.js` via `oxc`.
pub const READER_ENHANCE_SCRIPT_FN: &str =
    include_str!(concat!(env!("OUT_DIR"), "/reader_enhance.min.js"));

/// Default moderate-eagerness Speculation Rules JSON matching `SpeculationPolicy::ModeratePrefetch`.
const SOFT_NAV_SPECULATION_JSON: &str = r#"{"prefetch":[{"where":{"and":[{"href_matches":"/*"},{"not":{"href_matches":"/rpc/*"}},{"not":{"selector_matches":"[data-nv-hard-nav], [data-nv-hard-nav=\"true\"], [download], [rel~=nofollow]"}}]},"eagerness":"moderate"}]}"#;

/// Adaptive Light/Dark CSS for `[data-nv-bleed-table]`, `.nv-bleed-dialog`,
/// `[data-nv-fn-popover]`, and `.nv-footnotes` (zero vendor-prefixed selectors).
pub const NV_READER_ENHANCE_CSS: &str = concat!(
    ":root{color-scheme:light dark;--nv-r-bg:Canvas;--nv-r-fg:CanvasText;",
    "--nv-r-surface:light-dark(#fff,#14171c);--nv-r-surface-2:light-dark(#f6f7f9,#1c2028);",
    "--nv-r-border:light-dark(rgba(15,23,42,.12),rgba(255,255,255,.14));",
    "--nv-r-muted:light-dark(#526071,#9aa4b2);--nv-r-accent:light-dark(#1d4ed8,#60a5fa);",
    "--nv-r-shadow:light-dark(0 12px 32px rgba(15,23,42,.14),0 16px 40px rgba(0,0,0,.55));",
    "--nv-r-fade:light-dark(rgba(15,23,42,.12),rgba(0,0,0,.48))}",
    "html[data-nv-theme=\"dark\"],html.dark,html[data-theme=\"dark\"]{color-scheme:dark}",
    "html[data-nv-theme=\"light\"],html.light,html[data-theme=\"light\"]{color-scheme:light}",
    "[data-nv-bleed-table]{position:relative;box-sizing:border-box;margin-block:1.25rem;",
    "border:1px solid var(--nv-r-border);border-radius:12px;background:var(--nv-r-surface);",
    "color:var(--nv-r-fg);overflow:hidden}",
    "@media (max-width:1023px){[data-nv-bleed-table]{width:100vw;max-width:none;",
    "margin-left:calc(50% - 50vw);margin-right:calc(50% - 50vw);border-radius:0;",
    "border-left:0;border-right:0}}",
    "@media (min-width:1024px){[data-nv-bleed-table]{width:max-content;min-width:100%;",
    "max-width:var(--nv-bleed-max,min(calc(100vw - 64px),1200px))}}",
    "[data-nv-bleed-toolbar]{position:relative;z-index:4;display:flex;align-items:center;justify-content:space-between;",
    "gap:8px;padding:8px 12px;border-bottom:1px solid var(--nv-r-border);",
    "background:var(--nv-r-surface-2);font-size:.8125rem;color:var(--nv-r-muted)}",
    "[data-nv-bleed-expand]{appearance:none;border:1px solid var(--nv-r-border);",
    "background:var(--nv-r-surface);color:var(--nv-r-fg);border-radius:6px;padding:4px 10px;",
    "font:500 .75rem/1.3 inherit;cursor:pointer;white-space:nowrap}",
    "[data-nv-bleed-expand]:hover{border-color:var(--nv-r-accent)}",
    "[data-nv-bleed-expand]:focus-visible{outline:2px solid var(--nv-r-accent);outline-offset:2px}",
    "[data-nv-bleed-scroll]{overflow-x:auto;max-width:100%;scrollbar-width:thin;position:relative}",
    "[data-nv-bleed-table]::before,[data-nv-bleed-table]::after{content:\"\";position:absolute;",
    "top:0;bottom:0;width:28px;pointer-events:none;z-index:3;opacity:0;transition:opacity 160ms ease}",
    "[data-nv-bleed-table]::before{left:0;background:linear-gradient(to right,var(--nv-r-fade),transparent)}",
    "[data-nv-bleed-table]::after{right:0;background:linear-gradient(to left,var(--nv-r-fade),transparent)}",
    "[data-nv-bleed-table][data-nv-scroll-left=\"1\"]::before,",
    "[data-nv-bleed-table][data-nv-scroll-right=\"1\"]::after{opacity:1}",
    "[data-nv-bleed-table] table,.nv-bleed-dialog-body table{border-collapse:separate;border-spacing:0;",
    "width:max-content;min-width:100%}",
    "[data-nv-bleed-table] thead th,.nv-bleed-dialog-body thead th{position:sticky;top:0;z-index:2;",
    "background:var(--nv-r-surface-2)}",
    "[data-nv-sticky-first-col] th:first-child,[data-nv-sticky-first-col] td:first-child{position:sticky;",
    "inset-inline-start:0;z-index:1;background:var(--nv-r-surface);box-shadow:1px 0 0 var(--nv-r-border)}",
    "[data-nv-sticky-first-col] thead th:first-child{z-index:3;background:var(--nv-r-surface-2)}",
    "dialog.nv-bleed-dialog[open]{width:min(96vw,1600px);height:90vh;max-width:96vw;max-height:90vh;",
    "margin:auto;padding:0;border:1px solid var(--nv-r-border);border-radius:14px;",
    "background:var(--nv-r-surface);color:var(--nv-r-fg);box-shadow:var(--nv-r-shadow);",
    "overflow:hidden;display:flex;flex-direction:column}",
    "dialog.nv-bleed-dialog::backdrop{background:rgba(10,14,22,.56);backdrop-filter:blur(4px)}",
    ".nv-bleed-dialog-hdr{display:flex;align-items:center;justify-content:space-between;gap:12px;",
    "padding:12px 16px;border-bottom:1px solid var(--nv-r-border);background:var(--nv-r-surface-2)}",
    ".nv-bleed-dialog-title{font-weight:600;font-size:.9375rem}",
    ".nv-bleed-dialog-close{appearance:none;border:1px solid var(--nv-r-border);",
    "background:var(--nv-r-surface);color:var(--nv-r-fg);border-radius:8px;min-width:32px;",
    "min-height:32px;font-size:1.125rem;line-height:1;cursor:pointer}",
    ".nv-bleed-dialog-close:focus-visible{outline:2px solid var(--nv-r-accent);outline-offset:2px}",
    ".nv-bleed-dialog-body{flex:1;overflow:auto;padding:16px;scrollbar-width:thin}",
    "[data-nv-fn-popover]{position:fixed;margin:0;inset:auto;max-width:min(360px,calc(100vw - 24px));",
    "padding:12px 14px;border:1px solid var(--nv-r-border);border-radius:12px;",
    "background:var(--nv-r-surface);color:var(--nv-r-fg);box-shadow:var(--nv-r-shadow);",
    "font-size:.875rem;line-height:1.5;box-sizing:border-box}",
    ".nv-fn-popover-body{margin:0}",
    ".nv-fn-popover-body a{color:var(--nv-r-accent);text-decoration:underline}",
    ".nv-fn-popover-foot{margin-top:8px;padding-top:8px;border-top:1px solid var(--nv-r-border);display:flex;justify-content:flex-end}",
    ".nv-fn-popover-jump{font-size:.75rem;font-weight:500;color:var(--nv-r-muted);text-decoration:none}",
    ".nv-fn-popover-jump:hover,.nv-fn-popover-jump:focus-visible{color:var(--nv-r-accent);text-decoration:underline}",
    ".nv-footnotes{margin-top:2rem;padding-top:1rem;border-top:1px solid var(--nv-r-border);font-size:.875rem}",
    ".nv-footnotes [data-nv-fn-item]:target,[data-nv-fn-item]:target{",
    "background:light-dark(rgba(29,78,216,.08),rgba(96,165,250,.14));",
    "border-radius:8px;outline:1px solid var(--nv-r-accent);outline-offset:2px}",
    "@media (prefers-reduced-motion:reduce){[data-nv-bleed-table]::before,[data-nv-bleed-table]::after{transition:none}}"
);

/// Emits `<script data-nv-soft-nav[ nonce="..."]>(...fn...)();</script>`.
#[must_use]
pub fn soft_nav_script_tag(nonce: Option<&str>) -> String {
    let mut out = String::with_capacity(SOFT_NAV_SCRIPT_FN.len() + 64);
    out.push_str("<script data-nv-soft-nav");
    write_style_nonce_attr(nonce, &mut out);
    out.push_str(">(");
    out.push_str(SOFT_NAV_SCRIPT_FN);
    out.push_str(")();</script>");
    out
}

/// Emits `<script data-nv-reader-enhance[ nonce="..."]>(...fn...)();</script>`.
#[must_use]
pub fn reader_enhance_script_tag(nonce: Option<&str>) -> String {
    let mut out = String::with_capacity(READER_ENHANCE_SCRIPT_FN.len() + 64);
    out.push_str("<script data-nv-reader-enhance");
    write_style_nonce_attr(nonce, &mut out);
    out.push_str(">(");
    out.push_str(READER_ENHANCE_SCRIPT_FN);
    out.push_str(")();</script>");
    out
}

impl SsrDocumentOptions {
    /// Sets the [`SsrSoftNavigation`] policy for this document.
    #[must_use]
    pub const fn with_soft_navigation(mut self, policy: SsrSoftNavigation) -> Self {
        self.soft_navigation = policy;
        self
    }

    /// Enables or disables automatic Speculation Rules emission when soft navigation is active.
    #[must_use]
    pub const fn with_speculation_rules(mut self, enabled: bool) -> Self {
        self.disable_speculation_rules = !enabled;
        self
    }

    /// Enables or disables automatic reader enhancement CSS/JS emission.
    #[must_use]
    pub const fn with_reader_enhancements(mut self, enabled: bool) -> Self {
        self.disable_reader_enhancements = !enabled;
        self
    }
}

#[inline]
pub(crate) fn should_emit_reader_enhancements(
    opts: &SsrDocumentOptions,
    ssr_html: &str,
    soft_nav_active: bool,
) -> bool {
    !opts.disable_reader_enhancements
        && (soft_nav_active
            || ssr_html.contains("data-nv-bleed-table")
            || ssr_html.contains("data-nv-fn-ref"))
}

pub(crate) fn push_soft_nav_head_tags(
    opts: &SsrDocumentOptions,
    ssr_html: &str,
    out: &mut String,
) {
    let nonce = opts.style_nonce.as_deref();
    let soft_nav_active = opts.soft_navigation.is_enabled_for(opts.hydration_mode);
    if should_emit_reader_enhancements(opts, ssr_html, soft_nav_active) {
        out.push_str("<style data-nv-reader");
        write_style_nonce_attr(nonce, out);
        out.push('>');
        push_style_css_escaped(NV_READER_ENHANCE_CSS, out);
        out.push_str("</style>");
    }
    let already_has_spec = opts
        .head_extra
        .as_deref()
        .is_some_and(|e| e.contains("type=\"speculationrules\""));
    if soft_nav_active && !opts.disable_speculation_rules && !already_has_spec {
        out.push_str("<script type=\"speculationrules\"");
        write_style_nonce_attr(nonce, out);
        out.push('>');
        out.push_str(SOFT_NAV_SPECULATION_JSON);
        out.push_str("</script>");
    }
}

pub(crate) fn push_soft_nav_body_scripts(
    opts: &SsrDocumentOptions,
    ssr_html: &str,
    out: &mut String,
) {
    let nonce = opts.style_nonce.as_deref();
    let soft_nav_active = opts.soft_navigation.is_enabled_for(opts.hydration_mode);
    if should_emit_reader_enhancements(opts, ssr_html, soft_nav_active) {
        out.push_str(&reader_enhance_script_tag(nonce));
    }
    if soft_nav_active {
        out.push_str(&soft_nav_script_tag(nonce));
    }
}

#[cfg(test)]
#[path = "soft_nav_tests.rs"]
mod tests;
