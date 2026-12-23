//! Semantic HTML5 + deduplicated XXH64 structural/`@media`/state CSS Server-Side Rendering
//! (`render_ssr`, `render_ssr_document`, `render_html`) directly over `NodeStore` + `WebTableRegistry`,
//! sharing one recursive emitter with streaming shells and slot deltas (`crate::ssr_stream`).

pub mod islands;
pub mod ssg;
pub mod stream;
pub mod streaming;
pub mod variants;

pub use islands::{
    decode_island_props, encode_island_props, DiscoveredIsland, SsrIslandMode, SsrRenderOptions,
};

use core::fmt::Write as _;

use nativeview_abi::document_head::DOCUMENT_HEAD_META;
use nativeview_tables::tables::{
    is_node_display_none, SharedTransition, HeroTransitionMode, SharedTransitionRole,
    TextContent,
};
use crate::css::ViewTransitionNameScope;
use nativeview_store::{NodeId, NodeStore};

use crate::css::{write_compositor_css, NV_BASE_RESET_CSS};
use crate::event_replay::{pre_hydration_replay_script_tag, ReplayScope};
use crate::html::{
    close_html_element, is_void_html_tag, push_attr_escaped, push_style_css_escaped,
    push_stylesheet_links, push_text_escaped, write_attr, write_style_nonce_attr,
};
use crate::ssr_stream::{AncestorTag, StreamShellState};
use crate::streaming::StreamingError;
use crate::stylesheet::StyleSheetCache;
use crate::table_system::write_plugin_and_core_ssr_attrs;
use crate::WebBackend;

/// Marks the class list emitted on a custom element before it upgrades and appends tokens.
pub use crate::html::CUSTOM_CLASS_HASH_ATTR;

/// Output produced by [`WebBackend::render_ssr`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SsrOutput {
    /// Static base reset CSS emitted into `<style data-nv-base>`.
    pub base_css: &'static str,
    /// Deduplicated structural, `@media`, `@container`, and state CSS rules.
    pub style_css: String,
    /// Content-addressed CSS class hashes for zero-duplicate hydration seeding.
    pub rule_hashes: Vec<String>,
    /// Semantic HTML5 fragment emitted for the store root.
    pub html: String,
    /// Deterministic XXH64 structural tree hash (`data-nv-ssr-hash`).
    pub root_hash: u64,
    /// Discovered or explicit interactive island roots (populated when rendered with
    /// [`SsrIslandMode::Auto`]; empty for full-hydration or purely static pages).
    pub discovered_islands: Vec<DiscoveredIsland>,
}

impl SsrOutput {
    /// Returns `true` when at least one interactive island boundary was discovered or emitted.
    #[inline]
    pub fn has_islands(&self) -> bool {
        !self.discovered_islands.is_empty()
    }

    /// Serializes this output's `<style data-nv-ssr[ nonce] data-nv-hashes="...">...</style>`
    /// tag with `</style` breakout escaping (reused by embedded island Frame-0 SSR).
    pub fn style_tag(&self, nonce: Option<&str>) -> String {
        let mut out = String::with_capacity(self.style_css.len() + 96);
        push_ssr_style_tag(self, nonce, &mut out);
        out
    }
}

/// Document hydration mode controlling whether parent `#app` pre-hydration event replay is armed.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Hash)]
pub enum SsrHydrationMode {
    /// Default: full parent `#app` WASM hydration (honors [`SsrDocumentOptions::enable_event_replay`]).
    #[default]
    Full,
    /// Standalone islands-only document: parent `#app` never hydrates, so parent event replay is
    /// disabled automatically even when `enable_event_replay` is `true`.
    IslandsOnly,
    /// Static HTML document with no WASM hydration: parent event replay is disabled automatically.
    Static,
}

/// External content-hashed stylesheet emitted by build-time static CSS extraction
/// (`nativeview_web_pack::css::emit_static_css_asset`) and linked via `<link rel="stylesheet">`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExternalSsrStylesheet {
    /// Public URL of the extracted `.css` asset (e.g. `"/assets/app.a1b2c3d4e5f6.css"`).
    pub href: String,
    /// Optional `sha384-...` Subresource Integrity digest.
    pub integrity: Option<String>,
    /// Content-addressed CSS class hashes covered by this external stylesheet (stamped on
    /// `data-nv-hashes="..."` so `WebBackend::hydrate_into` seeds them with zero duplicates).
    pub rule_hashes: Vec<String>,
    /// When `true`, `NV_BASE_RESET_CSS` (and view-transition CSS) are already bundled in `href`,
    /// so inline `<style data-nv-base>` is omitted.
    pub includes_base_css: bool,
}

/// Options for [`WebBackend::render_ssr_document`] standalone HTML5 document emission.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SsrDocumentOptions {
    /// HTML `<title>` text.
    pub title: String,
    /// Optional `<meta name="description">` content.
    pub description: Option<String>,
    /// Optional `<link rel="canonical">` URL.
    pub canonical_url: Option<String>,
    /// Optional `<meta property="og:image">` URL.
    pub og_image: Option<String>,
    /// Optional `<link rel="icon" ...>` URL (e.g. `"/favicon.svg"`).
    pub favicon: Option<String>,
    /// Optional `<html lang="...">` tag (defaults to `"en"`).
    pub lang: Option<String>,
    /// External stylesheets in cascade order, before `head_extra`.
    pub stylesheet_links: Vec<String>,
    /// Optional build-time extracted external static stylesheet replacing inline `<style data-nv-base>`
    /// and/or `<style data-nv-ssr>` (with `data-nv-ssr` + `data-nv-hashes` for hydration seeding).
    pub external_ssr_css: Option<ExternalSsrStylesheet>,
    /// Optional raw HTML appended inside `<head>`.
    pub head_extra: Option<String>,
    /// Optional raw HTML `<script>` tags appended before `</body>`.
    pub body_scripts: Option<String>,
    /// When `true` and [`Self::hydration_mode`] is [`SsrHydrationMode::Full`], injects the inline
    /// `<script data-nv-replay>` pre-hydration capture script.
    pub enable_event_replay: bool,
    /// Hydration mode for `#app` (defaults to [`SsrHydrationMode::Full`]). Selecting
    /// [`SsrHydrationMode::IslandsOnly`] or [`SsrHydrationMode::Static`] disables parent `#app`
    /// event replay automatically.
    pub hydration_mode: SsrHydrationMode,
    /// When `true`, omits the default `@view-transition{navigation:auto}` rule from the document.
    pub disable_view_transitions: bool,
    /// Optional per-request CSP `nonce` stamped onto emitted `<style>` tags.
    pub style_nonce: Option<String>,
}

impl SsrDocumentOptions {
    /// Links a trusted app stylesheet before `head_extra`. Blank URLs are ignored.
    /// The renderer escapes each URL as an HTML attribute and preserves call order.
    pub fn with_stylesheet_link(mut self, href: impl Into<String>) -> Self {
        add_stylesheet_link(&mut self.stylesheet_links, href);
        self
    }

    /// Sets an optional `<link rel="icon" ...>` URL (e.g. `"/favicon.svg"`). Blank URLs and values
    /// containing ASCII control characters are ignored.
    pub fn with_favicon(mut self, href: impl Into<String>) -> Self {
        self.favicon = sanitize_favicon_href(href);
        self
    }

    /// Sets the document [`SsrHydrationMode`]. Selecting [`SsrHydrationMode::IslandsOnly`] or
    /// [`SsrHydrationMode::Static`] disables parent `#app` pre-hydration event replay automatically.
    pub const fn with_hydration_mode(mut self, mode: SsrHydrationMode) -> Self {
        self.hydration_mode = mode;
        self
    }

    /// Sets an opt-in per-request CSP `nonce` stamped onto emitted `<style>` elements.
    pub fn with_style_nonce(mut self, nonce: impl Into<String>) -> Self {
        self.style_nonce = non_empty_string(nonce);
        self
    }

    /// Attaches a build-time extracted external static `.css` stylesheet linked via
    /// `<link rel="stylesheet" data-nv-ssr ...>`.
    pub fn with_external_ssr_css(mut self, sheet: ExternalSsrStylesheet) -> Self {
        if !sheet.href.trim().is_empty() {
            self.external_ssr_css = Some(sheet);
        }
        self
    }
}

fn add_stylesheet_link(links: &mut Vec<String>, href: impl Into<String>) {
    let href = href.into();
    if !href.trim().is_empty() {
        links.push(href);
    }
}

#[inline]
pub(crate) fn non_empty_string(value: impl Into<String>) -> Option<String> {
    let s = value.into();
    (!s.is_empty()).then_some(s)
}

pub(crate) fn sanitize_favicon_href(href: impl Into<String>) -> Option<String> {
    let raw = href.into();
    let trimmed = raw.trim();
    (!trimmed.is_empty() && !trimmed.bytes().any(|b| b.is_ascii_control()))
        .then(|| trimmed.to_owned())
}

pub(crate) fn push_favicon_link_tag(favicon: Option<&str>, out: &mut String) -> bool {
    let Some(href) = favicon
        .map(str::trim)
        .filter(|s| !s.is_empty() && !s.bytes().any(|b| b.is_ascii_control()))
    else {
        return false;
    };
    out.push_str("<link rel=\"icon\"");
    if let Some(mime) = nativeview_codec::media_type::for_url(&href).filter(|m| m.starts_with("image/")) {
        out.push_str(" type=\"");
        out.push_str(mime);
        out.push('"');
    }
    out.push_str(" href=\"");
    push_attr_escaped(href, out);
    out.push_str("\">");
    true
}

/// Appends `hashes` comma-joined and attribute-escaped (`data-nv-hashes="..."` payload).
pub(crate) fn push_hashes_csv(hashes: &[String], out: &mut String) {
    for (i, h) in hashes.iter().enumerate() {
        if i > 0 {
            out.push(',');
        }
        push_attr_escaped(h, out);
    }
}

/// Spec-safe CSS minifier: strips comments outside strings, collapses whitespace, and trims
/// redundant spaces around structural punctuation while preserving UTF-8, descendant
/// pseudo-selectors (`div :hover`), and `calc(...)` arithmetic spacing.
pub fn minify_css(css: &str) -> String {
    let bytes = css.as_bytes();
    let mut out = String::with_capacity(css.len());
    let mut i = 0;
    let mut quote: Option<u8> = None;
    let mut pending_space = false;

    while i < bytes.len() {
        let b = bytes[i];
        if !b.is_ascii() {
            if pending_space && !out.is_empty() {
                let prev = out.as_bytes()[out.len() - 1];
                if !matches!(prev, b'{' | b'}' | b';' | b':' | b',' | b'>' | b'~' | b'(') {
                    out.push(' ');
                }
            }
            pending_space = false;
            let Some(ch) = css[i..].chars().next() else { break };
            out.push(ch);
            i += ch.len_utf8();
            continue;
        }
        if let Some(q) = quote {
            out.push(b as char);
            if b == b'\\' && i + 1 < bytes.len() {
                i += 1;
                let Some(ch) = css[i..].chars().next() else { break };
                out.push(ch);
                i += ch.len_utf8();
                continue;
            }
            if b == q {
                quote = None;
            }
            i += 1;
            continue;
        }
        if b == b'/' && i + 1 < bytes.len() && bytes[i + 1] == b'*' {
            i += 2;
            while i + 1 < bytes.len() && !(bytes[i] == b'*' && bytes[i + 1] == b'/') {
                i += 1;
            }
            i = (i + 2).min(bytes.len());
            continue;
        }
        if b.is_ascii_whitespace() {
            pending_space = true;
            i += 1;
            continue;
        }
        let no_space_before = matches!(b, b'{' | b'}' | b';' | b',' | b'>' | b'~' | b')');
        if b == b'}' && out.ends_with(';') {
            out.pop();
        }
        if pending_space && !out.is_empty() && !no_space_before {
            let prev = out.as_bytes()[out.len() - 1];
            let no_space_after_prev =
                matches!(prev, b'{' | b'}' | b';' | b':' | b',' | b'>' | b'~' | b'(');
            if !no_space_after_prev {
                out.push(' ');
            }
        }
        pending_space = false;
        if b == b'\'' || b == b'"' {
            quote = Some(b);
        }
        out.push(b as char);
        i += 1;
    }
    out
}

/// Cross-document Web View Transitions CSS emitted inside `<style data-nv-base>` unless
/// `disable_view_transitions` is `true`: enables automatic MPA transitions, directional forward /
/// back root animations (supporting both `:active-view-transition-type(...)` and
/// `html[data-nv-vt-dir="..."]`), and disables motion under `prefers-reduced-motion: reduce`.
pub const NV_VIEW_TRANSITION_CSS: &str = concat!(
    "@view-transition{navigation:auto}",
    "@keyframes nv-vt-out-l{to{opacity:0;transform:translateX(-24px)}}",
    "@keyframes nv-vt-in-r{from{opacity:0;transform:translateX(24px)}}",
    "@keyframes nv-vt-out-r{to{opacity:0;transform:translateX(24px)}}",
    "@keyframes nv-vt-in-l{from{opacity:0;transform:translateX(-24px)}}",
    ":active-view-transition-type(forward)::view-transition-old(root){animation:220ms cubic-bezier(.22,1,.36,1) both nv-vt-out-l}",
    ":active-view-transition-type(forward)::view-transition-new(root){animation:220ms cubic-bezier(.22,1,.36,1) both nv-vt-in-r}",
    ":active-view-transition-type(back)::view-transition-old(root){animation:220ms cubic-bezier(.22,1,.36,1) both nv-vt-out-r}",
    ":active-view-transition-type(back)::view-transition-new(root){animation:220ms cubic-bezier(.22,1,.36,1) both nv-vt-in-l}",
    "html[data-nv-vt-dir=\"forward\"]::view-transition-old(root){animation:220ms cubic-bezier(.22,1,.36,1) both nv-vt-out-l}",
    "html[data-nv-vt-dir=\"forward\"]::view-transition-new(root){animation:220ms cubic-bezier(.22,1,.36,1) both nv-vt-in-r}",
    "html[data-nv-vt-dir=\"back\"]::view-transition-old(root){animation:220ms cubic-bezier(.22,1,.36,1) both nv-vt-out-r}",
    "html[data-nv-vt-dir=\"back\"]::view-transition-new(root){animation:220ms cubic-bezier(.22,1,.36,1) both nv-vt-in-l}",
    "@media (prefers-reduced-motion:reduce){::view-transition-group(*),::view-transition-old(*),::view-transition-new(*){animation-duration:0.001s!important;animation-delay:0s!important}}"
);

/// Minified IIFE body (`pageswap` / `pagereveal` direction & `prefers-reduced-motion` coordinator)
/// compiled from `packages/backends/web/js/view_transition.js` via `oxc` at build time.
pub const VIEW_TRANSITION_SCRIPT_FN: &str =
    include_str!(concat!(env!("OUT_DIR"), "/view_transition.min.js"));

/// Emits the inline `<script data-nv-vt[ nonce="..."]>` tag wiring `pageswap` / `pagereveal`
/// navigation direction (`forward` / `back` / `traverse`) and `prefers-reduced-motion: reduce`.
pub fn view_transition_script_tag(nonce: Option<&str>) -> String {
    let mut out = String::with_capacity(VIEW_TRANSITION_SCRIPT_FN.len() + 64);
    out.push_str("<script data-nv-vt");
    write_style_nonce_attr(nonce, &mut out);
    out.push_str(">(");
    out.push_str(VIEW_TRANSITION_SCRIPT_FN);
    out.push_str(")();</script>");
    out
}

/// Appends `view-transition-name:<ident>;` into `inline` when `id` is visible and carries a
/// native-mode `SharedTransition` `Element` row, allocating a document-unique CSS `<custom-ident>`.
pub(crate) fn write_shared_transition_vt_css(
    store: &NodeStore,
    id: NodeId,
    node_hidden: bool,
    vt_names: &mut ViewTransitionNameScope,
    inline: &mut String,
) {
    if node_hidden {
        return;
    }
    if let Some(st) = store.try_row::<SharedTransition>(id)
        && st.mode() == HeroTransitionMode::Native
        && st.role() == SharedTransitionRole::Element
        && let Some(name) = vt_names.allocate(st.tag())
    {
        inline.push_str("view-transition-name:");
        inline.push_str(&name);
        inline.push(';');
    }
}

/// Appends `<style data-nv-base[ nonce]>` with breakout-escaped reset CSS.
pub(crate) fn push_base_style_tag(ssr: &SsrOutput, nonce: Option<&str>, out: &mut String) {
    push_base_style_tag_with_vt(ssr, nonce, true, out);
}

pub(crate) fn push_base_style_tag_with_vt(
    ssr: &SsrOutput,
    nonce: Option<&str>,
    view_transitions: bool,
    out: &mut String,
) {
    out.push_str("<style data-nv-base");
    write_style_nonce_attr(nonce, out);
    out.push('>');
    if view_transitions {
        out.push_str(NV_VIEW_TRANSITION_CSS);
    }
    push_style_css_escaped(ssr.base_css, out);
    out.push_str("</style>");
}

/// Appends `<style data-nv-ssr[ nonce] data-nv-hashes="...">` with breakout-escaped structural
/// CSS. Always emitted (even empty) so every SSR/SSG document exposes one stable hydration anchor.
pub(crate) fn push_ssr_style_tag(ssr: &SsrOutput, nonce: Option<&str>, out: &mut String) {
    out.push_str("<style data-nv-ssr");
    write_style_nonce_attr(nonce, out);
    out.push_str(" data-nv-hashes=\"");
    push_hashes_csv(&ssr.rule_hashes, out);
    out.push_str("\">");
    push_style_css_escaped(&ssr.style_css, out);
    out.push_str("</style>");
}

impl WebBackend {
    /// Emits a self-contained HTML fragment for `store` (used by tests, benchmarks, and fragments).
    pub fn render_html(&self, store: &NodeStore) -> String {
        self.render_ssr(store).html
    }

    /// Emits Semantic HTML5 + deduplicated CSS (`SsrOutput`) directly from `store` + registered
    /// `WebTableSystem` plugins.
    pub fn render_ssr(&self, store: &NodeStore) -> SsrOutput {
        self.render_ssr_with_options(store, &SsrRenderOptions::default())
    }

    /// Emits Semantic HTML5 + deduplicated CSS (`SsrOutput`) with configurable
    /// [`SsrRenderOptions`] (full hydration, automatic island partitioning, or pure static HTML).
    pub fn render_ssr_with_options(
        &self,
        store: &NodeStore,
        opts: &SsrRenderOptions,
    ) -> SsrOutput {
        let root_hash = self.compute_ssr_tree_hash(store);
        let discovery = islands::discover_islands(store, self.renderer.registry(), opts);
        let mut sheet = StyleSheetCache::new();
        sheet.set_id_scope(self.id_scope.clone());
        sheet.set_class_naming(self.css_class_naming());
        sheet.sync_token_palettes(store);
        let mut html = String::with_capacity(1024);
        let mut vt_names = ViewTransitionNameScope::new();
        let emit_ids = opts.island_mode == SsrIslandMode::Full;
        // Infallible: streaming-slot validation only runs with a `StreamShellState`.
        let _ = self.emit_ssr_node_with_islands(
            store,
            NodeId::ROOT,
            root_hash,
            &mut sheet,
            &mut vt_names,
            false,
            emit_ids,
            &discovery,
            &mut html,
            None,
        );
        let (style_css, rule_hashes) = sheet.serialize_css();
        SsrOutput {
            base_css: NV_BASE_RESET_CSS,
            style_css,
            rule_hashes,
            html,
            root_hash,
            discovered_islands: discovery.islands,
        }
    }

    /// Formats an already-rendered [`SsrOutput`] into a complete standalone HTML5 document
    /// (`<!doctype html>`) with opt-in CSP `nonce="..."` on every `<style>` tag and `</style`
    /// breakout escaping.
    pub fn format_ssr_document(ssr: &SsrOutput, opts: &SsrDocumentOptions) -> String {
        let lang = opts
            .lang
            .as_deref()
            .filter(|s| !s.trim().is_empty())
            .unwrap_or("en");
        let nonce = opts.style_nonce.as_deref();
        let mut doc = String::with_capacity(ssr.html.len() + ssr.style_css.len() + 1024);
        doc.push_str("<!doctype html><html lang=\"");
        push_attr_escaped(lang, &mut doc);
        doc.push_str("\"><head><meta charset=\"utf-8\">");
        doc.push_str(DOCUMENT_HEAD_META);
        doc.push_str("<title>");
        push_text_escaped(&opts.title, &mut doc);
        doc.push_str("</title>");
        for (prefix, val) in [
            ("<meta name=\"description\" content=\"", &opts.description),
            ("<link rel=\"canonical\" href=\"", &opts.canonical_url),
            ("<meta property=\"og:image\" content=\"", &opts.og_image),
        ] {
            if let Some(v) = val {
                doc.push_str(prefix);
                push_attr_escaped(v, &mut doc);
                doc.push_str("\">");
            }
        }
        push_favicon_link_tag(opts.favicon.as_deref(), &mut doc);
        if let Some(ref ext) = opts.external_ssr_css {
            if !ext.includes_base_css {
                push_base_style_tag_with_vt(ssr, nonce, !opts.disable_view_transitions, &mut doc);
            }
            doc.push_str("<link rel=\"stylesheet\" href=\"");
            push_attr_escaped(&ext.href, &mut doc);
            doc.push('"');
            if let Some(ref sri) = ext.integrity
                && !sri.is_empty()
            {
                doc.push_str(" integrity=\"");
                push_attr_escaped(sri, &mut doc);
                doc.push_str("\" crossorigin=\"anonymous\"");
            }
            doc.push_str(" data-nv-ssr");
            if !ext.rule_hashes.is_empty() {
                doc.push_str(" data-nv-hashes=\"");
                push_hashes_csv(&ext.rule_hashes, &mut doc);
                doc.push('"');
            }
            doc.push('>');
            if !ssr.style_css.is_empty() {
                doc.push_str("<style data-nv-ssr-chunk");
                write_style_nonce_attr(nonce, &mut doc);
                doc.push_str(" data-nv-hashes=\"");
                push_hashes_csv(&ssr.rule_hashes, &mut doc);
                doc.push_str("\">");
                push_style_css_escaped(&ssr.style_css, &mut doc);
                doc.push_str("</style>");
            }
        } else {
            push_base_style_tag_with_vt(ssr, nonce, !opts.disable_view_transitions, &mut doc);
            push_ssr_style_tag(ssr, nonce, &mut doc);
        }
        push_stylesheet_links(&opts.stylesheet_links, &mut doc);
        if let Some(ref extra) = opts.head_extra {
            doc.push_str(extra);
        }
        if !opts.disable_view_transitions && nonce.is_none() {
            doc.push_str(&view_transition_script_tag(None));
        }
        doc.push_str("</head><body><div id=\"");
        doc.push_str(crate::PAGE_MOUNT_ID);
        doc.push_str("\">");
        doc.push_str(&ssr.html);
        doc.push_str("</div>");
        if opts.enable_event_replay && opts.hydration_mode == SsrHydrationMode::Full {
            doc.push_str(&pre_hydration_replay_script_tag(
                crate::PAGE_MOUNT_ID,
                ReplayScope::Page,
            ));
        }
        if let Some(ref scripts) = opts.body_scripts {
            doc.push_str(scripts);
        }
        doc.push_str("</body></html>");
        doc
    }

    /// Emits a complete standalone HTML5 document (`<!doctype html>`) for `store` with opt-in
    /// CSP `nonce="..."` on every `<style>` tag and `</style` breakout escaping.
    pub fn render_ssr_document(&self, store: &NodeStore, opts: &SsrDocumentOptions) -> String {
        let ssr = self.render_ssr(store);
        Self::format_ssr_document(&ssr, opts)
    }

    /// Emits `id`'s element subtree. With `stream`, every `data-nv-stream-slot` root is wrapped in
    /// `<slot name="nv-slot-{id}">` after Declarative Shadow DOM placement validation.
    pub(crate) fn emit_ssr_node<'s>(
        &self,
        store: &'s NodeStore,
        id: NodeId,
        root_hash: u64,
        sheet: &mut StyleSheetCache,
        vt_names: &mut ViewTransitionNameScope,
        ancestor_hidden: bool,
        out: &mut String,
        stream: Option<&mut StreamShellState<'s>>,
    ) -> Result<(), StreamingError> {
        let empty = islands::IslandDiscovery::default();
        self.emit_ssr_node_with_islands(
            store,
            id,
            root_hash,
            sheet,
            vt_names,
            ancestor_hidden,
            true,
            &empty,
            out,
            stream,
        )
    }

    #[allow(clippy::too_many_arguments)]
    fn emit_ssr_node_with_islands<'s>(
        &self,
        store: &'s NodeStore,
        id: NodeId,
        root_hash: u64,
        sheet: &mut StyleSheetCache,
        vt_names: &mut ViewTransitionNameScope,
        ancestor_hidden: bool,
        in_hydrated_subtree: bool,
        discovery: &islands::IslandDiscovery,
        out: &mut String,
        mut stream: Option<&mut StreamShellState<'s>>,
    ) -> Result<(), StreamingError> {
        if !store.is_live(id) {
            return Ok(());
        }
        let island_root = discovery.root_for(id);
        let emit_hydration_id = in_hydrated_subtree || island_root.is_some();
        let node_hidden = ancestor_hidden || is_node_display_none(store, id);
        let registry = self.renderer.registry();
        let active = registry.active_mask(store, id);
        let (tag, _ns) = registry.resolve_tag_with_active(store, id, active);
        let wrapped_in_slot = match stream.as_deref_mut() {
            Some(state) => state.open_slot(registry, store, id, out)?,
            None => false,
        };
        let resolved = sheet.resolve_node_with_active(store, id, registry, active);

        out.push('<');
        out.push_str(tag);
        if emit_hydration_id {
            let _ = write!(out, " data-nv-id=\"{}\"", id.raw());
            if id == NodeId::ROOT {
                let _ = write!(out, " data-nv-ssr-hash=\"{root_hash:016x}\"");
            }
        }
        if let Some(island) = island_root {
            if !island.explicit {
                write_attr("data-nv-island", &island.id, out);
                write_attr("data-nv-hydrate", &island.trigger, out);
            }
            if let Some(ref props_b64) = island.props_b64 {
                write_attr("data-nv-props", props_b64, out);
            }
        }
        if !resolved.classes.is_empty() {
            write_attr("class", &resolved.classes, out);
            if tag.contains('-') {
                let hash = nativeview_abi::xxh64(resolved.classes.as_bytes(), 0);
                let _ = write!(out, " {CUSTOM_CLASS_HASH_ATTR}=\"{hash:016x}\"");
            }
        }

        // Inline style: compositor properties + fallback + plugin inline CSS
        let mut inline = String::new();
        if !resolved.inline_fallback.is_empty() {
            inline.push_str(&resolved.inline_fallback);
        }
        if !resolved.compositor_in_stylesheet {
            write_compositor_css(store, id, &mut inline);
        }
        write_shared_transition_vt_css(store, id, node_hidden, vt_names, &mut inline);
        registry.write_inline_css(store, id, active, &mut inline);
        if !inline.is_empty() {
            write_attr("style", &inline, out);
        }

        // Plugin attributes (`WebTableRegistry`) + deduplicated core attributes (`DebugId`,
        // `Accessibility`, `Interaction`), matching live DOM ownership.
        let id_scope = self.id_scope.as_deref();
        write_plugin_and_core_ssr_attrs(registry, store, id, tag, active, id_scope, out);
        // Buffer plugin inner HTML before closing `>` so SSR stamps `data-nv-html-hash="<xxh64>"`.
        let void_tag = is_void_html_tag(tag);
        let mut plugin_inner = String::new();
        let mut suppressed_children = false;
        let inner_mask = active & registry.ssr_inner_mask();
        if !void_tag && inner_mask != 0 {
            suppressed_children = registry
                .find_map_in_mask(inner_mask, |sys| {
                    sys.write_ssr_inner(store, id, id_scope, &mut plugin_inner).then_some(())
                })
                .is_some();
            if suppressed_children {
                let hash = nativeview_abi::xxh64(plugin_inner.as_bytes(), 0);
                let _ = write!(out, " {}=\"{hash:016x}\"", crate::table_system::INNER_HTML_HASH_ATTR);
            }
        }
        out.push('>');
        if !void_tag {
            if let Some(state) = stream.as_deref_mut() {
                state.ancestor_tags.push(AncestorTag {
                    tag,
                    is_suspense_wrapper: registry.is_ssr_stream_wrapper(store, id),
                });
            }
            let text_mask = active & registry.ssr_text_mask();
            let wrote_text = !suppressed_children
                && text_mask != 0
                && registry
                    .find_map_in_mask(text_mask, |sys| sys.write_ssr_text(store, id, out).then_some(()))
                    .is_some();
            if suppressed_children {
                out.push_str(&plugin_inner);
            } else if !wrote_text {
                if let Some(tc) = store.try_row::<TextContent>(id) && !tc.text().is_empty() {
                    push_text_escaped(tc.text(), out);
                }
                for &cid in store.children(id) {
                    self.emit_ssr_node_with_islands(
                        store,
                        cid,
                        root_hash,
                        sheet,
                        vt_names,
                        node_hidden,
                        emit_hydration_id,
                        discovery,
                        out,
                        stream.as_deref_mut(),
                    )?;
                }
            }
            close_html_element(tag, out);
            if let Some(state) = stream.as_deref_mut() { state.ancestor_tags.pop(); }
        }
        if wrapped_in_slot && let Some(state) = stream {
            state.close_slot(out);
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests;
