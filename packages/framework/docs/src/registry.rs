//! Interactive playground registry and built-in `nativeview-mdx` component schema registry.

use std::collections::BTreeMap;
use std::fmt;
use std::sync::Arc;

use nativeview_mdx::{ComponentRegistry, ComponentSchema, MdxPropType, PropSchema, normalize_route};
use nativeview_view::{AnyView, View};

/// Metadata describing an interactive live playground embedded inside docs pages.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PlaygroundMeta {
    /// Unique identifier referenced by `:::demo{id="..."}` or `<LiveDemo id="..." />`.
    pub id: String,
    /// Display title shown in the playground header bar.
    pub title: String,
    /// Optional short subtitle or caption.
    pub description: Option<String>,
    /// Highlighted source code shown when switching to the `Code` tab.
    pub source_code: String,
    /// Syntax highlighting language tag (default `"rust"`).
    pub language: String,
    /// Optional default preview height in logical points.
    pub default_height: Option<u32>,
    /// Optional [`crate::DemoManifest`] identifier (e.g. `"camera"`, `"motion"`) for per-platform
    /// OS screenshot switching.
    pub demo_id: Option<String>,
}

impl PlaygroundMeta {
    /// Create metadata for an interactive playground with Rust source preview by default.
    pub fn new(
        id: impl Into<String>,
        title: impl Into<String>,
        source_code: impl Into<String>,
    ) -> Self {
        Self {
            id: id.into(),
            title: title.into(),
            description: None,
            source_code: source_code.into(),
            language: "rust".to_string(),
            default_height: None,
            demo_id: None,
        }
    }

    /// Sets the optional playground subtitle or caption.
    pub fn with_description(mut self, description: impl Into<String>) -> Self {
        self.description = Some(description.into());
        self
    }

    /// Overrides the syntax highlighting language tag for the `Code` tab.
    pub fn with_language(mut self, language: impl Into<String>) -> Self {
        self.language = language.into();
        self
    }

    /// Sets the default preview height in logical points.
    pub fn with_default_height(mut self, height: u32) -> Self {
        self.default_height = Some(height);
        self
    }

    /// Associates this playground with a [`crate::DemoManifest`] id for per-platform screenshot
    /// switching inside [`crate::InteractiveStage`] and [`crate::PlatformShowcase`].
    pub fn with_demo_id(mut self, demo_id: impl Into<String>) -> Self {
        self.demo_id = crate::non_blank(demo_id);
        self
    }
}

/// Thread-safe `nativeview-view` factory closure for rendering a live interactive playground.
pub type PlaygroundRenderer = Arc<dyn Fn() -> AnyView + Send + Sync>;

/// Registered interactive playground entry combining metadata and its view renderer.
#[derive(Clone)]
pub struct PlaygroundEntry {
    /// Display and source-code metadata for this playground.
    pub meta: PlaygroundMeta,
    /// View factory rendering the live interactive preview.
    pub render: PlaygroundRenderer,
}

impl fmt::Debug for PlaygroundEntry {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("PlaygroundEntry")
            .field("meta", &self.meta)
            .finish_non_exhaustive()
    }
}

/// Registry mapping `demo_id` strings to live interactive `nativeview-view` playgrounds.
///
/// Applications such as `examples/nativeview-docs-site` register interactive demos once and share
/// the `Arc<PlaygroundRegistry>` across Web SSR/hydration and native Skia/AppKit/UIKit hosts.
#[derive(Default, Clone)]
pub struct PlaygroundRegistry {
    entries: BTreeMap<String, PlaygroundEntry>,
}

impl fmt::Debug for PlaygroundRegistry {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("PlaygroundRegistry")
            .field("ids", &self.entries.keys().collect::<Vec<_>>())
            .finish()
    }
}

impl PlaygroundRegistry {
    /// Creates an empty playground registry.
    pub fn new() -> Self {
        Self::default()
    }

    /// Register a live playground under `meta.id`, returning `&mut Self` for chaining.
    pub fn register<V, F>(&mut self, meta: PlaygroundMeta, render: F) -> &mut Self
    where
        V: View + 'static,
        F: Fn() -> V + Send + Sync + 'static,
    {
        let id = meta.id.clone();
        self.entries.insert(
            id,
            PlaygroundEntry {
                meta,
                render: Arc::new(move || AnyView::new(render())),
            },
        );
        self
    }

    /// Convenience registration taking `(id, title, source_code, renderer)`.
    pub fn register_simple<V, F>(
        &mut self,
        id: impl Into<String>,
        title: impl Into<String>,
        source_code: impl Into<String>,
        render: F,
    ) -> &mut Self
    where
        V: View + 'static,
        F: Fn() -> V + Send + Sync + 'static,
    {
        self.register(PlaygroundMeta::new(id, title, source_code), render)
    }

    /// Look up a registered playground by `demo_id`.
    pub fn get(&self, id: &str) -> Option<&PlaygroundEntry> {
        self.entries.get(id)
    }

    /// Returns `true` if a playground with `id` is registered.
    pub fn contains(&self, id: &str) -> bool {
        self.entries.contains_key(id)
    }

    /// Number of registered playgrounds.
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    /// Returns `true` if no playgrounds are registered.
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// Sorted list of all registered playground IDs.
    pub fn ids(&self) -> Vec<&str> {
        self.entries.keys().map(String::as_str).collect()
    }
}

/// Thread-safe `nativeview-view` factory closure for rendering a full-bleed custom site route (such
/// as `/` landing pages or `/examples` galleries) inside [`crate::DocsShell`].
pub type CustomPageRenderer = Arc<dyn Fn() -> AnyView + Send + Sync>;

/// Registry mapping normalized application routes (e.g. `"/"`, `"/examples"`) to custom full-bleed
/// page renderers that share the global navbar, theme toggle, and `⌘K` search modal.
#[derive(Default, Clone)]
pub struct CustomPageRegistry {
    entries: BTreeMap<String, CustomPageRenderer>,
}

impl fmt::Debug for CustomPageRegistry {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("CustomPageRegistry")
            .field("routes", &self.entries.keys().collect::<Vec<_>>())
            .finish()
    }
}

impl CustomPageRegistry {
    /// Creates an empty custom-page registry.
    pub fn new() -> Self {
        Self::default()
    }

    /// Register a custom page renderer at `route` (normalized via `normalize_route`).
    pub fn register<V, F>(&mut self, route: impl AsRef<str>, render: F) -> &mut Self
    where
        V: View + 'static,
        F: Fn() -> V + Send + Sync + 'static,
    {
        self.entries.insert(
            normalize_route(route.as_ref()),
            Arc::new(move || AnyView::new(render())),
        );
        self
    }

    /// Look up a custom page renderer by route.
    pub fn get(&self, route: &str) -> Option<&CustomPageRenderer> {
        self.entries.get(&normalize_route(route))
    }

    /// Returns `true` when a custom page renderer is registered for `route`.
    pub fn contains(&self, route: &str) -> bool {
        self.entries.contains_key(&normalize_route(route))
    }

    /// Number of registered custom page routes.
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    /// Returns `true` if no custom page routes are registered.
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// Sorted list of all registered normalized routes.
    pub fn routes(&self) -> Vec<&str> {
        self.entries.keys().map(String::as_str).collect()
    }
}

/// Build the strict [`nativeview_mdx::ComponentRegistry`] covering all built-in `nativeview-docs` MDX components.
///
/// Registered components:
/// `Callout`, `Tabs`, `Tab`, `Steps`, `Step`, `Cards`, `Card`, `LiveDemo` (plus `Demo` alias),
/// `Badge`, `Kbd`, `ApiTable`, `CodeGroup`, `ModuleBento`, `PlatformShowcase`, and `LangTabs`.
pub fn default_component_registry() -> ComponentRegistry {
    let mut reg = ComponentRegistry::new();

    reg.register(
        ComponentSchema::new("Callout")
            .with_prop(PropSchema::optional("kind", MdxPropType::String))
            .with_prop(PropSchema::optional("title", MdxPropType::String))
            .allow_children(true),
    );

    reg.register(
        ComponentSchema::new("Tabs")
            .with_prop(PropSchema::optional("default", MdxPropType::String))
            .with_prop(PropSchema::optional("id", MdxPropType::String))
            .with_prop(PropSchema::optional("group", MdxPropType::String))
            .with_child_ref("default", "Tab", "label")
            .allow_children(true),
    );

    reg.register(
        ComponentSchema::new("Tab")
            .with_prop(PropSchema::required("label", MdxPropType::String))
            .with_prop(PropSchema::optional("value", MdxPropType::String))
            .allow_children(true),
    );

    reg.register(
        ComponentSchema::new("Steps")
            .with_prop(PropSchema::optional("start", MdxPropType::Int))
            .allow_children(true),
    );

    reg.register(
        ComponentSchema::new("Step")
            .with_prop(PropSchema::required("title", MdxPropType::String))
            .allow_children(true),
    );

    reg.register(
        ComponentSchema::new("Cards")
            .with_prop(PropSchema::optional("cols", MdxPropType::Int))
            .allow_children(true),
    );

    reg.register(
        ComponentSchema::new("Card")
            .with_prop(PropSchema::required("title", MdxPropType::String))
            .with_prop(PropSchema::optional("href", MdxPropType::String))
            .with_prop(PropSchema::optional("description", MdxPropType::String))
            .with_prop(PropSchema::optional("icon", MdxPropType::String))
            .with_prop(PropSchema::optional("badge", MdxPropType::String))
            .allow_children(true),
    );

    reg.register(
        ComponentSchema::new("LiveDemo")
            .with_prop(PropSchema::required("id", MdxPropType::String))
            .with_prop(PropSchema::optional("title", MdxPropType::String))
            .with_prop(PropSchema::optional("hydrate", MdxPropType::String))
            .with_prop(PropSchema::optional("height", MdxPropType::Int))
            .with_prop(PropSchema::optional("code", MdxPropType::String))
            .allow_children(true),
    );

    reg.register(
        ComponentSchema::new("Demo")
            .with_prop(PropSchema::required("id", MdxPropType::String))
            .with_prop(PropSchema::optional("title", MdxPropType::String))
            .with_prop(PropSchema::optional("hydrate", MdxPropType::String))
            .with_prop(PropSchema::optional("height", MdxPropType::Int))
            .allow_children(true),
    );

    reg.register(
        ComponentSchema::new("Badge")
            .with_prop(PropSchema::required("label", MdxPropType::String))
            .with_prop(PropSchema::optional("tone", MdxPropType::String))
            .with_prop(PropSchema::optional("variant", MdxPropType::String))
            .allow_children(false),
    );

    reg.register(
        ComponentSchema::new("Kbd")
            .with_prop(PropSchema::required("keys", MdxPropType::String))
            .allow_children(false),
    );

    reg.register(
        ComponentSchema::new("ApiTable")
            .with_prop(PropSchema::optional("title", MdxPropType::String))
            .with_prop(PropSchema::optional("caption", MdxPropType::String))
            .allow_children(true),
    );

    reg.register(
        ComponentSchema::new("CodeGroup")
            .with_prop(PropSchema::optional("title", MdxPropType::String))
            .with_prop(PropSchema::optional("default", MdxPropType::String))
            .allow_children(true),
    );

    reg.register(
        ComponentSchema::new("ModuleBento")
            .with_prop(PropSchema::required("id", MdxPropType::String))
            .with_prop(PropSchema::optional("hydrate", MdxPropType::String))
            .allow_children(false),
    );

    reg.register(
        ComponentSchema::new(crate::primitives::PLATFORM_SHOWCASE_TAG)
            .with_prop(PropSchema::required("demo", MdxPropType::String))
            .with_prop(PropSchema::optional("title", MdxPropType::String))
            .allow_children(false),
    );

    reg.register(ComponentSchema::new(crate::primitives::LANG_TABS_TAG).allow_children(true));

    reg.register(
        ComponentSchema::new(crate::primitives::LANG_ONLY_TAG)
            .with_prop(PropSchema::required("lang", MdxPropType::String))
            .allow_children(true),
    );

    reg
}
