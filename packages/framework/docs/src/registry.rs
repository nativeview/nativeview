//! Interactive playground registry and built-in `nativeview-mdx` component schema registry.

use std::collections::BTreeMap;
use std::fmt;
use std::sync::Arc;

use nativeview_mdx::{ComponentNode, ComponentProp, PropValue, normalize_route};
#[cfg(feature = "compile")]
use nativeview_mdx::{ComponentRegistry, ComponentSchema, MdxPropType, PropSchema};
use nativeview_view::{AnyView, View};

pub use crate::render::live_demo::{split_chunk_error_boundary, split_chunk_page_error_boundary};

use crate::state::DocsState;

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

    /// Register a lazily code-split playground view (e.g. a function defined via
    /// `nativeview_view::define_split_view!`) under `meta.id`.
    ///
    /// Keeps the split chunk entrypoint outside the Primary bundle's eager call graph while
    /// preserving full metadata (`title`, `source_code`, `default_height`) for SSR, Markdown
    /// twins, and the `Code` tab.
    pub fn register_split<V, F>(&mut self, meta: PlaygroundMeta, chunk_fn: F) -> &mut Self
    where
        V: View + 'static,
        F: Fn() -> V + Send + Sync + 'static,
    {
        let chunk_fn = Arc::new(chunk_fn);
        self.register(meta, move || {
            let render = Arc::clone(&chunk_fn);
            split_chunk_error_boundary(move || render())
        })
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

/// Context passed to a user-registered MDX component renderer inside [`crate::DocsMarkdownHost`].
pub struct DocsComponentContext<'a> {
    /// Mounted reactive documentation state.
    pub state: DocsState,
    /// Parsed MDX component node (tag name, typed props, and nested children blocks).
    pub component: &'a ComponentNode,
    /// Deterministic scope key prefix for nested keys/tab groups.
    pub scope_key: &'a str,
}

impl DocsComponentContext<'_> {
    /// Returns the typed [`PropValue`] for `name` when present.
    #[must_use]
    pub fn prop(&self, name: &str) -> Option<&PropValue> {
        self.component.prop(name)
    }

    /// Returns all parsed props on this MDX component node for forwarding or inspection.
    #[must_use]
    pub fn props(&self) -> &[ComponentProp] {
        &self.component.props
    }

    /// Returns the string value of `name` when present as a string prop.
    #[must_use]
    pub fn prop_str(&self, name: &str) -> Option<&str> {
        self.component.prop_str(name)
    }

    /// Returns the boolean value of `name` when present as a boolean prop.
    #[must_use]
    pub fn prop_bool(&self, name: &str) -> Option<bool> {
        match self.component.prop(name) {
            Some(PropValue::Bool(b)) => Some(*b),
            _ => None,
        }
    }

    /// Returns the integer value of `name` when present as an integer prop.
    #[must_use]
    pub fn prop_int(&self, name: &str) -> Option<i64> {
        match self.component.prop(name) {
            Some(PropValue::Int(i)) => Some(*i),
            _ => None,
        }
    }

    /// Returns the floating-point value of `name` when present as a float or int prop.
    #[must_use]
    pub fn prop_float(&self, name: &str) -> Option<f64> {
        match self.component.prop(name) {
            Some(PropValue::Float(v)) => Some(*v),
            Some(PropValue::Int(i)) => Some(*i as f64),
            _ => None,
        }
    }

    /// Renders `self.component.children` through the standard docs Markdown block renderer.
    #[must_use]
    pub fn render_children(&self) -> AnyView {
        if self.component.children.is_empty() {
            return AnyView::empty();
        }
        AnyView::new(crate::render::BlocksView::new(
            self.component.children.clone(),
            format!("{}-{}", self.scope_key, self.component.name),
        ))
    }
}

/// Extensible trait for rendering arbitrary user-registered MDX components inside `nativeview-docs`.
pub trait DocsComponentRenderer: Send + Sync {
    /// Renders `ctx.component` into a `nativeview-view` [`AnyView`].
    fn render(&self, ctx: &DocsComponentContext<'_>) -> AnyView;

    /// Optionally renders `ctx.component`, returning `None` to fall back to built-in docs
    /// components or the default component renderer.
    fn try_render(&self, ctx: &DocsComponentContext<'_>) -> Option<AnyView> {
        Some(self.render(ctx))
    }
}

struct OptionalComponentRenderer<F>(F);

impl<F> DocsComponentRenderer for OptionalComponentRenderer<F>
where
    F: Fn(&DocsComponentContext<'_>) -> Option<AnyView> + Send + Sync,
{
    fn render(&self, ctx: &DocsComponentContext<'_>) -> AnyView {
        (self.0)(ctx).unwrap_or_else(AnyView::empty)
    }

    fn try_render(&self, ctx: &DocsComponentContext<'_>) -> Option<AnyView> {
        (self.0)(ctx)
    }
}

/// Alias for [`DocsComponentRegistry`].
pub type CustomMdxRegistry = DocsComponentRegistry;

impl<F> DocsComponentRenderer for F
where
    F: Fn(&DocsComponentContext<'_>) -> AnyView + Send + Sync,
{
    fn render(&self, ctx: &DocsComponentContext<'_>) -> AnyView {
        self(ctx)
    }
}

/// Registry mapping custom MDX component tag names (e.g. `"PricingTable"`, `"StatusBadge"`) to
/// typed [`DocsComponentRenderer`] implementations invoked by [`crate::DocsMarkdownHost`].
#[derive(Default, Clone)]
pub struct DocsComponentRegistry {
    entries: BTreeMap<String, Arc<dyn DocsComponentRenderer>>,
}

impl fmt::Debug for DocsComponentRegistry {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("DocsComponentRegistry")
            .field("names", &self.entries.keys().collect::<Vec<_>>())
            .finish()
    }
}

impl DocsComponentRegistry {
    /// Creates an empty MDX component registry.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Registers a [`DocsComponentRenderer`] under `name`.
    pub fn register<R: DocsComponentRenderer + 'static>(
        &mut self,
        name: impl Into<String>,
        renderer: R,
    ) -> &mut Self {
        self.entries.insert(name.into(), Arc::new(renderer));
        self
    }

    /// Registers a closure rendering any [`View`] under `name`.
    pub fn register_fn<V, F>(&mut self, name: impl Into<String>, render: F) -> &mut Self
    where
        V: View + 'static,
        F: Fn(&DocsComponentContext<'_>) -> V + Send + Sync + 'static,
    {
        self.entries.insert(
            name.into(),
            Arc::new(move |ctx: &DocsComponentContext<'_>| AnyView::new(render(ctx))),
        );
        self
    }

    /// Registers a custom MDX component renderer under `name` (ergonomic alias for [`Self::register_fn`]).
    pub fn register_component<V, F>(&mut self, name: impl Into<String>, render: F) -> &mut Self
    where
        V: View + 'static,
        F: Fn(&DocsComponentContext<'_>) -> V + Send + Sync + 'static,
    {
        self.register_fn(name, render)
    }

    /// Registers an optional renderer under `name` that may return `None` to fall back cleanly to
    /// built-in docs components or default rendering.
    pub fn register_optional<F>(&mut self, name: impl Into<String>, render: F) -> &mut Self
    where
        F: Fn(&DocsComponentContext<'_>) -> Option<AnyView> + Send + Sync + 'static,
    {
        self.entries
            .insert(name.into(), Arc::new(OptionalComponentRenderer(render)));
        self
    }

    /// Looks up a registered component renderer by tag name.
    #[must_use]
    pub fn get(&self, name: &str) -> Option<&Arc<dyn DocsComponentRenderer>> {
        self.entries.get(name)
    }

    /// Returns `true` if a renderer is registered for `name`.
    #[must_use]
    pub fn contains(&self, name: &str) -> bool {
        self.entries.contains_key(name)
    }

    /// Sorted list of all registered MDX component tag names.
    #[must_use]
    pub fn names(&self) -> Vec<&str> {
        self.entries.keys().map(String::as_str).collect()
    }

    /// Number of registered custom MDX components.
    #[must_use]
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    /// Returns `true` when no custom MDX components are registered.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// Registers permissive validation schemas for every component in this registry on `target`
    /// so `compile_site_with_validation` accepts custom tags alongside built-in docs components.
    #[cfg(feature = "compile")]
    pub fn extend_component_registry(&self, target: &mut ComponentRegistry) {
        for name in self.entries.keys() {
            if target.get(name).is_none() {
                target.register(
                    ComponentSchema::new(name.clone())
                        .allow_children(true)
                        .allow_unknown_props(true),
                );
            }
        }
    }
}

/// Build the strict [`nativeview_mdx::ComponentRegistry`] covering all built-in `nativeview-docs` MDX components.
///
/// Registered components:
/// `Callout`, `Tabs`, `Tab`, `Steps`, `Step`, `Cards`, `Card`, `LiveDemo` (plus `Demo` alias),
/// `Badge`, `Kbd`, `ApiTable`, `CodeGroup`, `ModuleBento`, `LangTabs`, and `LangOnly`.
#[cfg(feature = "compile")]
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

    reg.register(ComponentSchema::new(crate::primitives::LANG_TABS_TAG).allow_children(true));

    reg.register(
        ComponentSchema::new(crate::primitives::LANG_ONLY_TAG)
            .with_prop(PropSchema::required("lang", MdxPropType::String))
            .allow_children(true),
    );

    reg
}
