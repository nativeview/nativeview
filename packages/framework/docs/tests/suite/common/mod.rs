//! Shared fixture site and headless test harness for `nativeview-docs` integration tests.

use std::sync::Arc;

use nativeview_abi::{
    ColorRgba, EventBatchBuf, EventFlags, FlexAlign, FrameId, NodeId, SurfaceId, TimestampUs,
};
use nativeview_backend_headless::HeadlessBackend;
use nativeview_engine::{StoreBackend, Viewport};
use nativeview_linking::Link;
use nativeview_reactive::Signal;
use nativeview_style::TypedStyle;
use nativeview_tables::media::MediaQuery;
use nativeview_tables::tables::{
    Accessibility, AriaRelations, AriaRole, AriaTriState, DebugId, Display, Layout, Responsive,
    ResponsiveRules, TextContent, Visual,
};
use nativeview_view::{component, AriaProps, Node, ReactiveSurface, Text, View};
use nativeview_web_html::{DataAttrList, HtmlDataAttrs};
use nativeview_docs::{
    DocsHostServices, DocsNavSection, DocsSiteConfig, DocsViewport, PlaygroundMeta,
    PlaygroundRegistry, create_docs_surface_with_viewport, default_component_registry,
};
use nativeview_clipboard::{ClipboardService, MemoryClipboard};
use nativeview_host_services::ServiceSlots;
use nativeview_mdx::{CompileOptions, CompiledSite, SiteSource, compile_site_with_validation};
use nativeview_system_env::{ColorScheme, ContrastLevel, MemorySystemEnv, SystemEnvService, ThemeSnapshot};
use nativeview_ui::audit::{indicator_contrast_violations, text_contrast_violations};

pub const RUST_SNIPPET: &str =
    "fn main() {\n    let surface = create_docs_surface();\n    println!(\"ready\");\n}";

#[component]
fn LiveCounterDemo() -> impl View {
    let count = Signal::new(0i32);
    Node::new()
        .test_id("demo-counter-root")
        .style(TypedStyle::new().flex_row().align_items(FlexAlign::Center).gap(12.0))
        .child(
            Text(move || format!("Count: {}", count.get()))
                .test_id("demo-counter-value"),
        )
        .child(
            Node::new()
                .test_id("demo-counter-inc")
                .aria(AriaProps::new().role(AriaRole::Button))
                .on_press(move |_| count.set(count.peek() + 1))
                .child(Text("+1")),
        )
}

pub fn build_fixture_site() -> Arc<CompiledSite> {
    let mut src = SiteSource::new();
    src.insert(
        "_meta.toml",
        r#"
index = { title = "Overview", badge = "ABI v5" }
guides = { title = "Guides", badge = "New" }
"#,
    );
    src.insert(
        "guides/_meta.toml",
        r#"
quickstart = { title = "Quickstart", badge = "Zero-Copy" }
components = "Interactive Components"
"#,
    );
    src.insert(
        "index.mdx",
        format!(
            r#"---
title: "Native View Engine Docs"
description: "Single binary IR across Web SSR, Desktop Skia, and Native Mobile hosts."
badge: "ABI v5"
tags: ["rust", "zero-copy"]
---

# Native View Engine Docs

Welcome to **native-view-engine** — explore the [Quickstart Guide](/guides/quickstart) or inspect the architecture.

## Architecture Overview

Every frame crosses the FFI boundary as one flat `CommandBuffer`.

| Target | Backend | Overhead |
| :--- | :---: | ---: |
| Web | WASM DOM | Binary ABI |
| Desktop | Skia GPU | Batched |

### Binary Pipeline

```rust title="main.rs" {{2}} showLineNumbers
{RUST_SNIPPET}
```

:::callout{{kind="tip" title="Zero-Copy Guarantee"}}
No per-prop FFI crossings or JSON serialization anywhere on the hot path.
:::

:::tabs
::tab{{label="Cargo"}}
Run `cargo test --workspace` to verify every crate.
::tab{{label="CMake"}}
Run `ctest --test-dir cxx/build` for the C++20 native host suites.
:::

<LiveDemo id="counter" title="Interactive Counter" hydrate="interaction" height={{160}} />
"#
        ),
    );
    src.insert(
        "guides/quickstart.mdx",
        r#"---
title: "Quickstart"
description: "Launch your first cross-platform NV surface in 60 seconds."
---

# Quickstart

Follow the steps below to boot a surface and jump to [Interactive Components](/guides/components).

## Install Toolchain

:::steps
::step{title="Build workspace"}
Run `cargo build --workspace`.
::step{title="Run Skia shell"}
Execute `cargo run -p nativeview-skia-shell`.
:::

## Next Steps

:::cards
::card{title="Components" href="/guides/components" description="Callouts, tabs, and live playgrounds"}
:::
"#,
    );
    src.insert(
        "guides/components.mdx",
        r#"---
title: "Interactive Components"
description: "Built-in MDX components validated at compile time."
---

# Interactive Components

Check out the <Badge label="Zero-Copy" tone="success" /> badge and press <Kbd keys="⌘K" /> to search!

## Quantum Telemetry Index

Unique searchable token `quantum-flux-capacitor` lives exclusively on this components reference page.

<Callout kind="warning" title="Strict Schema">
All props are validated by `default_component_registry()`.
</Callout>
"#,
    );

    let registry = default_component_registry();
    let (site, diagnostics) =
        compile_site_with_validation(&src, &CompileOptions::default(), &registry);
    assert!(
        diagnostics.is_empty(),
        "fixture MDX site must validate cleanly, got diagnostics: {diagnostics:#?}"
    );
    Arc::new(site)
}

pub fn build_config() -> DocsSiteConfig {
    DocsSiteConfig::new("NV Docs")
        .with_tagline("Zero-copy native & web UI engine")
        .with_brand_mark("NV")
        .with_github_repo("https://github.com/example/native-view-engine")
        .with_edit_base_url("https://github.com/example/native-view-engine/edit/main/docs")
        .with_sections(vec![
            DocsNavSection::new("overview", "Overview", "/", "/"),
            DocsNavSection::new("guides", "Guides", "/guides", "/guides/quickstart")
                .with_badge("v5"),
        ])
}

pub fn build_playgrounds() -> Arc<PlaygroundRegistry> {
    let mut reg = PlaygroundRegistry::new();
    reg.register(
        PlaygroundMeta::new(
            "counter",
            "Interactive Counter",
            "let count = Signal::new(0);\nview! { Button(on_press: move |_| count.set(count.get() + 1)) { Text(\"{count}\") } }",
        )
        .with_default_height(140),
        LiveCounterDemo::new,
    );
    Arc::new(reg)
}

pub fn find_visible_test_id_where(
    store: &nativeview_store::NodeStore,
    pred: impl Fn(&str) -> bool,
) -> Option<NodeId> {
    fn is_in_hidden_subtree(store: &nativeview_store::NodeStore, mut id: NodeId) -> bool {
        loop {
            if store
                .try_row::<Layout>(id)
                .is_some_and(|l| l.display() == Display::None)
            {
                return true;
            }
            let Some(parent) = store.parent(id) else {
                return false;
            };
            id = parent;
        }
    }

    let mut hidden_fallback = None;
    for id in store.live_nodes() {
        if store
            .try_row::<DebugId>(id)
            .is_some_and(|d| pred(d.test_id()))
        {
            if !is_in_hidden_subtree(store, id) {
                return Some(id);
            }
            hidden_fallback.get_or_insert(id);
        }
    }
    hidden_fallback
}

pub struct DocsHarness {
    pub surface: ReactiveSurface,
    pub backend: HeadlessBackend,
    pub services: DocsHostServices,
    pub clipboard: Arc<MemoryClipboard>,
    pub sys_env: Arc<MemorySystemEnv>,
    frame_id: u64,
    ts: u64,
}

impl DocsHarness {
    pub fn mount(route: &str, viewport: DocsViewport) -> Self {
        Self::mount_with(route, viewport, build_config(), None)
    }

    /// [`Self::mount`] with an explicit `config` and optional layout-inspector host hook.
    pub fn mount_with(
        route: &str,
        viewport: DocsViewport,
        config: DocsSiteConfig,
        inspector: Option<nativeview_docs::LayoutInspectorHook>,
    ) -> Self {
        let (mut services, clipboard, sys_env) = Self::host();
        if let Some(hook) = inspector {
            services = services.with_layout_inspector(hook);
        }
        let surface = create_docs_surface_with_viewport(
            SurfaceId::ROOT,
            route,
            viewport,
            config,
            build_fixture_site(),
            build_playgrounds(),
            services.clone(),
        );
        Self::start(surface, viewport, services, clipboard, sys_env)
    }

    /// Mounts `root` alone (no docs app, so no `DocsState`) on a desktop-sized surface.
    pub fn mount_view<V: View + 'static>(root: impl FnOnce() -> V + 'static) -> Self {
        let (services, clipboard, sys_env) = Self::host();
        let surface = ReactiveSurface::new(SurfaceId::ROOT, root);
        Self::start(surface, DocsViewport::desktop_default(), services, clipboard, sys_env)
    }

    fn host() -> (DocsHostServices, Arc<MemoryClipboard>, Arc<MemorySystemEnv>) {
        let clipboard = Arc::new(MemoryClipboard::new());
        let sys_env = Arc::new(MemorySystemEnv::new());
        let slots = ServiceSlots::builder()
            .set_value(ClipboardService::new(Arc::clone(&clipboard)))
            .set_value(SystemEnvService::new(Arc::clone(&sys_env)))
            .build();
        (DocsHostServices::from_slots(slots), clipboard, sys_env)
    }

    fn start(
        surface: ReactiveSurface,
        viewport: DocsViewport,
        services: DocsHostServices,
        clipboard: Arc<MemoryClipboard>,
        sys_env: Arc<MemorySystemEnv>,
    ) -> Self {
        let mut backend = HeadlessBackend::new();
        backend.set_viewport(
            SurfaceId::ROOT,
            Viewport {
                width: viewport.width,
                height: viewport.height,
                scale_factor: 1.0,
            },
        );
        let mut h = Self {
            surface,
            backend,
            services,
            clipboard,
            sys_env,
            frame_id: 0,
            ts: 0,
        };
        h.render();
        h
    }

    /// Switches the host OS appearance through the live path (state + typed event bus publish),
    /// then renders.
    pub fn set_os_theme(&mut self, scheme: ColorScheme, contrast: ContrastLevel) {
        let snapshot = ThemeSnapshot { color_scheme: Some(scheme), contrast, ..ThemeSnapshot::default() };
        self.sys_env.set_theme_and_publish(self.services.typed_events(), snapshot);
        self.render();
    }

    /// [`nativeview_ui::audit::text_contrast_violations`] on the mounted tree, formatted.
    /// Checked/selected controls (theme segments, tabs, selected search result) whose visible
    /// boundary is below `min` (WCAG 1.4.11).
    pub fn indicator_contrast_violations(&self, min: f64) -> Vec<String> {
        let store = self.surface.store();
        indicator_contrast_violations(store, min)
            .into_iter()
            .map(|v| {
                let tid = store.try_row::<DebugId>(v.node).map(|d| d.test_id().to_string()).unwrap_or_default();
                format!("{} indicator {tid:?} {:?}: {:.2} (fg {:?} on {:?})", v.text, v.node, v.ratio, v.fg, v.bg)
            })
            .collect()
    }

    /// `aria-pressed` of a node (`None` when the node does not declare it).
    pub fn aria_pressed(&self, id: NodeId) -> Option<bool> {
        tri_bool(self.surface.store().try_row::<Accessibility>(id)?.pressed()?)
    }

    /// `aria-selected` of a node (`None` when the node does not declare it).
    pub fn aria_selected(&self, id: NodeId) -> Option<bool> {
        tri_bool(self.surface.store().try_row::<Accessibility>(id)?.selected()?)
    }

    pub fn text_contrast_violations(&self, min: f64) -> Vec<String> {
        text_contrast_violations(self.surface.store(), min)
            .into_iter()
            .map(|v| format!("{:?}: {:.2} (fg {:?} on {:?})", v.text, v.ratio, v.fg, v.bg))
            .collect()
    }

    pub fn render(&mut self) {
        self.frame_id += 1;
        self.surface
            .commit_to(FrameId(self.frame_id), &mut self.backend)
            .expect("headless commit_to");
    }

    pub fn maybe_find(&self, tid: &str) -> Option<NodeId> {
        self.find_matching(|candidate| candidate == tid)
    }

    pub fn find(&self, tid: &str) -> NodeId {
        let found = self.maybe_find(tid);
        assert!(
            found.is_some(),
            "expected node with testID='{tid}' in tree:\n{}",
            self.backend.dump_tree(self.surface.store())
        );
        found.expect("checked above")
    }

    pub fn find_prefix(&self, prefix: &str) -> NodeId {
        self.find_matching(|tid| tid.starts_with(prefix))
            .unwrap_or_else(|| {
                #[expect(clippy::panic, reason = "test helper fails when expected testID prefix is missing")]
                {
                    panic!("expected node with testID prefix '{prefix}'")
                }
            })
    }

    pub fn find_matching(&self, pred: impl Fn(&str) -> bool) -> Option<NodeId> {
        find_visible_test_id_where(self.surface.store(), pred)
    }

    pub fn bg(&self, id: NodeId) -> ColorRgba {
        self.surface
            .store()
            .try_row::<Visual>(id)
            .map_or(ColorRgba::TRANSPARENT, |v| ColorRgba::from(v.background()))
    }

    pub fn node_show_on(&self, id: NodeId) -> Option<MediaQuery> {
        self.surface
            .store()
            .try_row::<Responsive>(id)
            .and_then(|r| r.show_on())
    }

    pub fn node_has_responsive_query(&self, id: NodeId, query: MediaQuery) -> bool {
        let store = self.surface.store();
        store
            .try_row::<Responsive>(id)
            .and_then(|r| store.resource::<ResponsiveRules>(r.rules()))
            .is_some_and(|rules| rules.iter().any(|(q, _)| q == query))
    }

    /// `(id, trigger)` of `node`'s `IslandRegion` row.
    pub fn island_region(&self, node: NodeId) -> Option<(String, nativeview_island::IslandTrigger)> {
        let row = self.surface.store().try_row::<nativeview_island::IslandRegion>(node)?;
        Some((row.id().to_owned(), row.trigger()))
    }

    pub fn raw_str(&self, id: NodeId, key: &str) -> Option<String> {
        let store = self.surface.store();
        let nid = id;
        if let Some(dk) = key.strip_prefix("data-") {
            let res = store.try_row::<HtmlDataAttrs>(nid)?.entries();
            if res.is_none() {
                return None;
            }
            let list = store.resource::<DataAttrList>(res)?;
            return list
                .iter()
                .find(|(k, _)| *k == dk)
                .map(|(_, v)| v.to_owned());
        }
        match key {
            "viewport-mode" => {
                let res = store.try_row::<HtmlDataAttrs>(nid)?.entries();
                if res.is_none() {
                    return None;
                }
                let list = store.resource::<DataAttrList>(res)?;
                list.iter()
                    .find(|(k, _)| *k == "viewport-mode")
                    .map(|(_, v)| v.to_owned())
            }
            "href" => store
                .try_row::<Link>(nid)
                .map(|l| l.href().to_owned())
                .filter(|s| !s.is_empty()),
            "aria-checked" | "aria-pressed" | "aria-selected" => {
                let a = store.try_row::<Accessibility>(nid)?;
                let state = match key {
                    "aria-checked" => a.checked(),
                    "aria-pressed" => a.pressed(),
                    _ => a.selected(),
                };
                state.map(|s| s.as_aria_str().to_owned())
            }
            "aria-level" => store
                .try_row::<Accessibility>(nid)?
                .level()
                .map(|lvl| lvl.to_string()),
            "accessibilityRole" => store
                .try_row::<Accessibility>(nid)?
                .role()
                .map(|r| r.as_aria_str().to_owned()),
            "accessibilityLabel" => store
                .try_row::<Accessibility>(nid)
                .map(|a| a.label().to_owned())
                .filter(|s| !s.is_empty()),
            "id" => store
                .try_row::<DebugId>(nid)
                .map(|d| d.id().to_owned())
                .filter(|s| !s.is_empty()),
            "aria-controls" | "aria-labelledby" => {
                let res = store.try_row::<Accessibility>(nid)?.relations();
                if res.is_none() {
                    return None;
                }
                let rel = store.resource::<AriaRelations>(res)?;
                let val = if key == "aria-controls" { rel.controls() } else { rel.labelled_by() };
                (!val.is_empty()).then(|| val.to_owned())
            }
            _ => None,
        }
    }

    pub fn collect_text(&self, id: NodeId) -> String {
        self.collect_text_store(id)
    }

    fn collect_text_store(&self, id: NodeId) -> String {
        let store = self.surface.store();
        let mut out = String::new();
        if let Some(tc) = store.try_row::<TextContent>(id) {
            out.push_str(tc.text());
        }
        for &cid in store.children(id) {
            out.push_str(&self.collect_text_store(cid));
        }
        out
    }

    pub fn text_of(&self, tid: &str) -> String {
        let id = self.find(tid);
        self.collect_text(id)
    }

    fn next_ts(&mut self) -> u64 {
        self.ts += 1_000;
        self.ts
    }

    pub fn press(&mut self, tid: &str) {
        let id = self.find(tid);
        self.press_id(id);
    }

    pub fn press_id(&mut self, id: NodeId) {
        let ts = TimestampUs(self.next_ts());
        let mut batch = EventBatchBuf::new();
        batch.push_press(SurfaceId::ROOT, id, ts, 8.0, 8.0);
        let handled = self.surface.dispatch_events(batch.as_validated());
        assert!(handled, "press on node {id} should be handled");
        self.render();
    }

    pub fn type_text(&mut self, tid: &str, value: &str) {
        use nativeview_text_input::TextInputEventBufExt;
        let id = self.find(tid);
        let ts = TimestampUs(self.next_ts());
        let mut batch = EventBatchBuf::new();
        batch.push_text_change(SurfaceId::ROOT, id, ts, value);
        let handled = self.surface.dispatch_events(batch.as_validated());
        assert!(handled, "text change on '{tid}' should be handled");
        self.render();
    }

    pub fn custom_event(&mut self, tid: &str, name: &str) {
        let id = self.find(tid);
        let ts = TimestampUs(self.next_ts());
        let mut batch = EventBatchBuf::new();
        batch.push_custom(SurfaceId::ROOT, id, ts, name, &[]);
        let handled = self.surface.dispatch_events(batch.as_validated());
        assert!(handled, "custom '{name}' on '{tid}' should be handled");
        self.render();
    }

    pub fn keydown(&mut self, tid: &str, key: &str, meta: bool, ctrl: bool, shift: bool, alt: bool) {
        let id = self.find(tid);
        let ts = TimestampUs(self.next_ts());
        let mut batch = EventBatchBuf::new();
        batch.push_key_down(nativeview_abi::KeyEventInput { surface: SurfaceId::ROOT, node: id, timestamp: ts, key, code: "", flags: EventFlags::from_modifiers(meta, ctrl, shift, alt, false), key_code: 0 });
        let handled = self.surface.dispatch_events(batch.as_validated());
        assert!(handled, "keydown '{key}' on '{tid}' should be handled");
        self.render();
    }
}

fn tri_bool(state: AriaTriState) -> Option<bool> {
    match state {
        AriaTriState::True => Some(true),
        AriaTriState::False => Some(false),
        AriaTriState::Mixed => None,
    }
}
