//! Fumadocs-inspired documentation site framework built natively on Native View Engine.
//!
//! `nativeview-docs` renders a responsive 3-column documentation shell — sticky navbar,
//! collapsible sidebar, article renderer, scroll-spy "On This Page" table of contents, `⌘K`
//! full-text search modal, clipboard copy buttons with timed reset, and interactive live
//! playgrounds — identically across Web SSR + progressive hydration and native Desktop/Mobile
//! hosts. Re-exported from the [`nativeview`](https://crates.io/crates/nativeview) umbrella crate
//! as `nativeview::docs` (behind the `docs` feature).
//!
//! **Rust-only crate:** `nativeview-docs` is a Rust `view!` and `nativeview-ui` documentation site
//! application framework and does not ship Swift, Kotlin, Dart, C++, or TypeScript client
//! bindings. Multi-language apps that need Markdown/MDX compilation, incremental streaming
//! parsing, syntax highlighting, or binary full-text search should use the
//! [`nativeview-mdx`](https://github.com/nativeview/nativeview/tree/main/packages/framework/mdx)
//! SDK (`MdxClient`); see [Language SDKs](https://nativeview.org/docs/sdks).
//!
//! ![MDX and NativeView Docs Pipeline](https://nativeview.org/assets/docs/framework-docs-mdx.svg)
//!
//! ## Quick Start
//!
//! Add `nativeview-docs` directly or enable `features = ["docs"]` on `nativeview`:
//!
//! ```toml
//! [dependencies]
//! nativeview-docs = "0.1"
//! ```
//!
//! Compile a site with `nativeview-mdx`, configure [`DocsSiteConfig`], register interactive
//! playgrounds via [`PlaygroundRegistry`], and mount a [`ReactiveSurface`] with
//! [`create_docs_surface`]:
//!
//! ```rust
//! use std::sync::Arc;
//! use nativeview_abi::SurfaceId;
//! use nativeview_docs::{
//!     DocsHostServices, DocsRoute, DocsSiteConfig, PlaygroundRegistry, create_docs_surface,
//! };
//! use nativeview_mdx::{CompileOptions, SiteSource, compile_site};
//!
//! let mut source = SiteSource::new();
//! source.insert("index.mdx", "---\ntitle: Welcome\n---\n\n# Welcome\n\nHello docs!");
//! let site = Arc::new(compile_site(&source, &CompileOptions::default()));
//!
//! let config = DocsSiteConfig::new("My Docs")
//!     .with_tagline("Fast cross-platform docs");
//! let route = DocsRoute::new("/getting-started/");
//! assert_eq!(route.as_str(), "/getting-started");
//!
//! let _surface = create_docs_surface(
//!     SurfaceId::ROOT,
//!     config,
//!     site,
//!     Arc::new(PlaygroundRegistry::new()),
//!     DocsHostServices::new(),
//! );
//! ```
//!
//! ## Architecture & Key Modules
//!
//! - **Entrypoints**: [`DocsApp`], [`create_docs_surface`], [`create_docs_surface_at_route`],
//!   [`create_docs_surface_with_viewport`], and [`create_docs_surface_with_pages`].
//! - **Configuration & Routes** ([`config`], [`route`]): [`DocsSiteConfig`], [`DocsNavSection`],
//!   and normalized [`DocsRoute`].
//! - **Application State & Hooks** ([`state`], [`hooks`], [`scroll_spy`], [`search_helpers`]):
//!   [`DocsAppState`], fine-grained [`DocsState`], host-thread-safe [`DocsStateHandle`], and
//!   cross-platform [`DocsScrollSpyState`].
//! - **Shell & AST Rendering** ([`shell`], [`render`], [`registry`], [`theme`]): [`DocsShell`],
//!   [`DocsNavbar`], [`DocsSidebar`], [`DocsToc`], [`SearchModal`], [`MarkdownView`],
//!   [`StreamingMarkdownView`], [`StreamingMarkdownHandle`], [`MarkdownCallbacks`],
//!   [`PlaygroundRegistry`], [`CustomPageRegistry`], and [`DocsHostServices`].

#![cfg_attr(docsrs, feature(doc_cfg))]
#![doc(html_logo_url = "https://nativeview.org/assets/docs/logo.svg")]
#![doc(html_favicon_url = "https://nativeview.org/assets/docs/favicon.svg")]
#![warn(missing_docs)]
#![cfg_attr(not(test), deny(clippy::unwrap_used, clippy::expect_used))]

pub mod api_view;
pub mod config;
pub mod hooks;
#[cfg(feature = "compile")]
pub mod llms;
pub mod locale;
pub mod primitives;
pub mod registry;
pub mod render;
pub mod route;
pub mod scroll_spy;
pub mod search_helpers;
pub mod search_provider;
pub mod shell;
pub mod state;
pub mod theme;
pub mod tokens;
pub mod walkthrough;

use std::sync::Arc;

use nativeview_abi::SurfaceId;
use nativeview_interop::traits::reactive::{
    provide_root_trait_store, use_trait_store, ReactiveTraitStore,
};
use nativeview_interop::traits::{TextScale, TraitStore};
pub use nativeview_mdx::{CodeHighlighter, LimnHighlighter};
use nativeview_mdx::CompiledSite;
use nativeview_reactive::{create_effect, on_cleanup, provide_context};
use nativeview_router::view_ui::{use_route, RouterProvider};
use nativeview_view::{component, ReactiveSurface, View};

pub use config::{normalize_base_path, DocsBranding, DocsNavSection, DocsShellConfig, DocsSiteConfig};
pub use hooks::{try_use_docs_state, DocsUiSignals, DocsUiSignalsStore};
#[cfg(feature = "compile")]
pub use llms::{
    LLMS_FULL_TXT, LLMS_TXT, LlmsBundle, LlmsEmitSummary, LlmsExtraLink, LlmsExtraSection,
    LlmsOptions, canonical_html_url, markdown_alternate_link_tag, markdown_url_for,
    nav_ordered_pages, out_path_for,
};
pub use locale::{
    DocsLocaleConfig, DocsUiStrings, apply_locale_prefix, filter_nav_for_locale,
    resolve_localized_page, strip_locale_prefix,
};
#[cfg(feature = "compile")]
pub use registry::default_component_registry;
pub use registry::{
    CustomMdxRegistry, CustomPageRegistry, CustomPageRenderer, DocsComponentContext,
    DocsComponentRegistry, DocsComponentRenderer, PlaygroundEntry, PlaygroundMeta,
    PlaygroundRegistry, PlaygroundRenderer,
};
pub use search_provider::{
    AsyncSearchProvider, DocsSearchContext, DocsSearchEntity, IntentRule, IntentSynonymIndex,
};
pub use walkthrough::{
    SpotlightPlacement, SpotlightRect, WalkthroughDriver, WalkthroughHandle, WalkthroughLocator,
    WalkthroughOverlay, WalkthroughStep, use_walkthrough,
};
pub use primitives::{
    demo_action, demo_choice, demo_range, demo_toggle, module_zoom_key, page_module, parse_lang_only_list,
    try_use_zoom_handoff, zoom_part_id, CrateDoc, CrateDocSource, CrateItemDoc, CrateItemGroup,
    DemoPanel, DemoStat, DeviceHandoffQr, DocsLinkExt, FilterBar, InteractiveStage, LangOnly,
    LangTabs, LanguageMenu, PageModule, Popover, PopoverPlacement, QrCodeView, QrMatrix, SpanGrid,
    SpanItem, SplitStageLayout, SurfaceCard, TabIndicator, TabItem, TabView, ZoomHandoff,
    ZoomNodeExt, LANG_ONLY_TAG, LANG_TABS_TAG, STAGE_SPLIT_MIN_PX, ZOOM_LAYOUT_GROUP,
};
pub use render::{
    focusable_mod, try_use_markdown_callbacks, BlocksView, CodeBlockView, ComponentBlockView,
    DirectiveBlockView, DocsMarkdownHost, DocsMarkdownHostProvider, HighlightedCodeView,
    InlineComponentView, InlineMathView, InlinesView, LiveDemoView, MarkdownCallbacks,
    MarkdownCopyCallback, MarkdownCustomBlockFn, MarkdownLinkCallback, MarkdownLinkContext,
    MarkdownLinkContextCallback, MathBlockView, ModuleBentoView, MODULE_BENTO_REGISTRY_PREFIX,
};
#[cfg(feature = "compile")]
pub use render::{MarkdownView, StreamingMarkdownHandle, StreamingMarkdownView};
pub use route::DocsRoute;
pub use scroll_spy::{
    use_copy_reset_timer, DocsScrollSpyState, PageScroll, DEFAULT_COPY_RESET_MS, SCROLL_JUMP_TOP_PADDING_PT,
    SCROLL_SPY_OFFSET_PT,
};
pub use search_helpers::{active_heading_for_scroll, search_match_segments};
pub use shell::{
    Breadcrumbs, DocsNavbar, DocsShell, DocsShellOptions, DocsSidebar, DocsToc, DocsTocMobile,
    DocsWorkbench, PageFooter, SearchModal,
};
pub use state::{
    api_crate_for_public_route, api_page_title, category_key, docs_language_for_sdk_route,
    docs_language_sdk_route, is_api_content_route, navigate_to, navigate_to_target, use_docs_state,
    DocsAppState, DocsLanguage, DocsLanguageCell, DocsState, DocsStateHandle, DocsViewport,
    RemoteLoad, RemoteLoadError, SearchIndexSource, SidebarDisclosure, MOBILE_BREAKPOINT_PT,
    TOC_BREAKPOINT_PT,
};
pub use theme::{
    callout_tone, docs_theme, docs_theme_config, snapshot_appearance, syntax_color,
    system_appearance, BytePref, CalloutTone, DocsHostServices, LayoutInspectorHook, PrefCell,
    ThemeModeCell,
};

#[component]
fn RouterRouteSync(state: DocsState) -> impl View {
    let route = use_route::<DocsRoute>();
    create_effect(move || {
        let current = route.get();
        state::sync_route_from_router(state, &current);
    });
}

/// Root `nativeview-view` component for a mounted `nativeview-docs` documentation application.
///
/// Wraps [`DocsShell`] inside `nativeview_router::view_ui::RouterProvider<DocsRoute>`, ensures a
/// root [`ReactiveTraitStore`] carries [`TextScale`], binds [`DocsStateHandle`], and follows live
/// OS appearance + Dynamic Type changes via `nativeview-system-env`.
#[component]
pub fn DocsApp(initial: DocsAppState) -> impl View {
    let initial_route = initial.active_route.clone();
    let initial_scale = initial.text_scale;
    let state_handle = initial.config.state_handle.clone();
    if let Some(highlighter) = initial.config.code_highlighter.clone() {
        render::code_block::provide_ambient_code_highlighter(Some(highlighter), false);
    }
    if let Some(linking) = initial
        .host_services
        .slots()
        .get::<nativeview_ui::LinkingService>()
    {
        nativeview_ui::provide_linking_backend(linking.clone());
    }

    if let Some(store) = use_trait_store() {
        let _ = store.set::<TextScale>(initial_scale);
    } else {
        let mut ts = TraitStore::for_current_host();
        let _ = ts.set::<TextScale>(initial_scale);
        provide_root_trait_store(ReactiveTraitStore::new(ts));
    }

    let (docs_state, shared_sig) = DocsState::mount_from(initial);
    provide_context(docs_state);
    nativeview_motion::projection::LayoutGroup::provide(ZOOM_LAYOUT_GROUP);
    let zoom_handoff = ZoomHandoff::new();
    provide_context(zoom_handoff);
    create_effect(move || zoom_handoff.retain_for(&docs_state.active_route()));
    nativeview_markdown::provide_markdown_host_context(DocsMarkdownHost::context(docs_state));
    let bind_token = state_handle.bind(shared_sig);
    on_cleanup(move || {
        state_handle.unbind_if_same(bind_token);
    });
    state::use_follow_os_appearance(docs_state);
    if let Some(hook) = docs_state.with_untracked(|s| s.host_services.layout_inspector().cloned()) {
        let reset = hook.clone();
        create_effect(move || (hook.0)(docs_state.inspector_open()));
        // The host overlay must not outlive the app that turned it on.
        on_cleanup(move || (reset.0)(false));
    }
    scroll_spy::use_copy_reset_timer(docs_state);

    RouterProvider::new(initial_route, |_route: &DocsRoute| ())
        .child((RouterRouteSync::new(docs_state), DocsShell::new()))
}

/// Embeddable documentation view designed to mount cleanly inside an existing application's
/// `ThemeProvider`, `FocusScopeProvider`, `ShortcutProvider`, and router without claiming root
/// providers or installing a second `RouterProvider<DocsRoute>`.
#[component]
pub fn EmbeddedDocsView(
    /// Initial documentation state for the embedded docs instance.
    initial: DocsAppState,
    /// Controls which shell providers and chrome are mounted (defaults to [`DocsShellOptions::embedded`]).
    #[prop(default = DocsShellOptions::embedded())]
    options: DocsShellOptions,
) -> impl View {
    let state_handle = initial.config.state_handle.clone();
    if let Some(highlighter) = initial.config.code_highlighter.clone() {
        render::code_block::provide_ambient_code_highlighter(Some(highlighter), false);
    }
    let sync_host_traits = !options.inherit_theme && options.provide_root_providers;
    let (docs_state, shared_sig) = DocsState::mount_from_with_trait_sync(initial, sync_host_traits);
    provide_context(docs_state);
    nativeview_motion::projection::LayoutGroup::provide(ZOOM_LAYOUT_GROUP);
    let zoom_handoff = ZoomHandoff::new();
    provide_context(zoom_handoff);
    create_effect(move || zoom_handoff.retain_for(&docs_state.active_route()));
    nativeview_markdown::provide_markdown_host_context(DocsMarkdownHost::context(docs_state));
    let bind_token = state_handle.bind(shared_sig);
    on_cleanup(move || {
        state_handle.unbind_if_same(bind_token);
    });
    hooks::use_sync_docs_state_handle(docs_state);
    scroll_spy::use_copy_reset_timer(docs_state);

    DocsShell::new().options(options)
}

/// Create a mounted [`ReactiveSurface`] for a compiled documentation site at the root route `"/"`.
pub fn create_docs_surface(
    surface_id: SurfaceId,
    config: DocsSiteConfig,
    site: Arc<CompiledSite>,
    playgrounds: Arc<PlaygroundRegistry>,
    host_services: DocsHostServices,
) -> ReactiveSurface {
    create_docs_surface_with_viewport(
        surface_id,
        "/",
        DocsViewport::desktop_default(),
        config,
        site,
        playgrounds,
        host_services,
    )
}

/// Create a [`ReactiveSurface`] initialized directly at `initial_route` (ideal for per-route static SSR).
pub fn create_docs_surface_at_route(
    surface_id: SurfaceId,
    initial_route: impl AsRef<str>,
    config: DocsSiteConfig,
    site: Arc<CompiledSite>,
    playgrounds: Arc<PlaygroundRegistry>,
    host_services: DocsHostServices,
) -> ReactiveSurface {
    create_docs_surface_with_viewport(
        surface_id,
        initial_route,
        DocsViewport::desktop_default(),
        config,
        site,
        playgrounds,
        host_services,
    )
}

/// Create a [`ReactiveSurface`] initialized at `initial_route` with an explicit responsive [`DocsViewport`].
pub fn create_docs_surface_with_viewport(
    surface_id: SurfaceId,
    initial_route: impl AsRef<str>,
    viewport: DocsViewport,
    config: DocsSiteConfig,
    site: Arc<CompiledSite>,
    playgrounds: Arc<PlaygroundRegistry>,
    host_services: DocsHostServices,
) -> ReactiveSurface {
    create_docs_surface_with_pages(
        surface_id,
        initial_route,
        viewport,
        config,
        site,
        playgrounds,
        Arc::new(CustomPageRegistry::new()),
        host_services,
    )
}

/// Create a [`ReactiveSurface`] with full-bleed custom routes (e.g. `/` landing and `/examples`
/// gallery) sharing the unified navbar, theme toggle, and `⌘K` search modal with MDX docs pages.
#[allow(clippy::too_many_arguments)]
pub fn create_docs_surface_with_pages(
    surface_id: SurfaceId,
    initial_route: impl AsRef<str>,
    viewport: DocsViewport,
    config: DocsSiteConfig,
    site: Arc<CompiledSite>,
    playgrounds: Arc<PlaygroundRegistry>,
    custom_pages: Arc<CustomPageRegistry>,
    host_services: DocsHostServices,
) -> ReactiveSurface {
    let initial_state = DocsAppState::new_with_pages(
        config,
        site,
        playgrounds,
        custom_pages,
        host_services,
        DocsRoute::new(initial_route),
        viewport,
    );
    create_docs_surface_with_state(surface_id, initial_state)
}

/// Create a [`ReactiveSurface`] directly from a pre-configured [`DocsAppState`] (e.g. carrying a
/// cached `SearchIndex` across `popstate` remounts).
pub fn create_docs_surface_with_state(
    surface_id: SurfaceId,
    initial_state: DocsAppState,
) -> ReactiveSurface {
    ReactiveSurface::new(surface_id, move || DocsApp::new(initial_state))
}

/// `Some(value)` unless it is empty or whitespace-only (optional builder strings).
pub(crate) fn non_blank(value: impl Into<String>) -> Option<String> {
    let value = value.into();
    (!value.trim().is_empty()).then_some(value)
}
