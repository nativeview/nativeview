//! Shared harness helpers for inline rich-text, selection, code-block, and task-list tests.

use nativeview_abi::{
    EventBatchBuf, EventFlags, FrameId, KeyEventInput, NodeId, SurfaceId, TimestampUs,
};
use nativeview_backend_headless::HeadlessBackend;
use nativeview_backend_web::WebBackend;
use nativeview_engine::{StoreBackend, Viewport};
use nativeview_linking_web::install_linking_web;
use nativeview_web_html_web::register_web_html_systems;
use nativeview_markdown::MarkdownView;
use nativeview_store::NodeStore;
use nativeview_tables::tables::{TextContent, Typography, UserSelect};
use nativeview_tables::test_id::visit_by_test_id;
use nativeview_ui::{AppBrand, Appearance, ThemeConfig, ThemeProvider};
use nativeview_view::{ReactiveSurface, View};
use std::ops::ControlFlow;

/// Mounts `build()` under a light `ThemeProvider` and commits one frame into a headless backend
/// with a `width x 800` viewport.
pub fn mount<V: View + 'static>(
    width: f32,
    build: impl FnOnce() -> V + 'static,
) -> (ReactiveSurface, HeadlessBackend) {
    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
        let theme = ThemeConfig::new(AppBrand::Default).resolve(Appearance::LIGHT);
        ThemeProvider::new().theme(theme).children(build())
    });
    let mut backend = HeadlessBackend::new();
    backend.set_viewport(
        SurfaceId::ROOT,
        Viewport {
            width,
            height: 800.0,
            scale_factor: 1.0,
        },
    );
    surface
        .commit_to(FrameId(1), &mut backend)
        .expect("commit markdown surface");
    (surface, backend)
}

/// Mounts a static [`MarkdownView`] over `src`.
pub fn mount_markdown(src: &'static str) -> (ReactiveSurface, HeadlessBackend) {
    mount(720.0, move || MarkdownView::new(src.to_owned()))
}

/// Every node in pre-order DFS (document order).
pub fn dfs(store: &NodeStore) -> Vec<NodeId> {
    let mut out = Vec::new();
    let mut stack = vec![NodeId::ROOT];
    while let Some(id) = stack.pop() {
        out.push(id);
        for &child in store.children(id).iter().rev() {
            stack.push(child);
        }
    }
    out
}

/// All nodes carrying `test_id`, in document order.
pub fn all_by_test_id(store: &NodeStore, test_id: &str) -> Vec<NodeId> {
    let mut out = Vec::new();
    visit_by_test_id(store, test_id, &mut Vec::new(), |id| {
        out.push(id);
        ControlFlow::Continue(())
    });
    out
}

/// The first node whose own `TextContent` equals `text` exactly.
pub fn text_node(store: &NodeStore, text: &str) -> NodeId {
    dfs(store)
        .into_iter()
        .find(|&id| {
            store
                .try_row::<TextContent>(id)
                .is_some_and(|t| t.text() == text)
        })
        .unwrap_or_else(|| panic!("expected a text run `{text}`"))
}

/// First code text run starting with `token`: the token run itself with a syntax highlighter
/// (`highlight-core`), or the whole plain line run without one.
pub fn code_run(store: &NodeStore, token: &str) -> NodeId {
    dfs(store)
        .into_iter()
        .find(|&id| {
            store
                .try_row::<TextContent>(id)
                .is_some_and(|t| t.text().starts_with(token))
        })
        .unwrap_or_else(|| panic!("expected a code run starting with `{token}`"))
}

/// Nearest ancestor-or-self of `id` satisfying `pred`.
pub fn ancestor_where(
    store: &NodeStore,
    mut id: NodeId,
    pred: impl Fn(NodeId) -> bool,
) -> Option<NodeId> {
    loop {
        if pred(id) {
            return Some(id);
        }
        id = store.parent(id).filter(|&p| p != id)?;
    }
}

/// Paragraph root (inline formatting context) owning text run `text`.
pub fn paragraph_root_of(store: &NodeStore, text: &str) -> NodeId {
    let run = text_node(store, text);
    ancestor_where(store, run, |id| store.is_inline_context_root(id))
        .unwrap_or_else(|| panic!("text run `{text}` must sit inside an inline paragraph root"))
}

/// Inherited (`Typography::user_select`) selection policy of `id`: nearest explicit non-`Auto`.
pub fn effective_user_select(store: &NodeStore, id: NodeId) -> UserSelect {
    ancestor_where(store, id, |n| {
        store
            .try_row::<Typography>(n)
            .is_some_and(|t| t.user_select() != UserSelect::Auto)
    })
    .and_then(|n| store.try_row::<Typography>(n).map(|t| t.user_select()))
    .unwrap_or(UserSelect::Auto)
}

/// Explicit `Typography::user_select` on `id` itself.
pub fn own_user_select(store: &NodeStore, id: NodeId) -> UserSelect {
    store
        .try_row::<Typography>(id)
        .map_or(UserSelect::Auto, |t| t.user_select())
}

/// Concatenated compiled paragraph text of root `id` from the headless scene.
pub fn compiled_text(backend: &HeadlessBackend, id: NodeId) -> String {
    let paragraphs = backend.scene().paragraphs().expect("paragraph store");
    let runs = paragraphs.paragraph_runs_slice(id);
    let slab = paragraphs.text_slab();
    let mut out = String::new();
    for r in runs {
        let start = r.text_off.0 as usize;
        out.push_str(
            std::str::from_utf8(&slab[start..start + r.text_len.0 as usize]).expect("utf-8 run"),
        );
    }
    out
}

/// Dispatches a pointer press on `id`.
pub fn press(surface: &mut ReactiveSurface, id: NodeId) {
    let mut batch = EventBatchBuf::with_capacity(1, 0);
    batch.push_press(SurfaceId::ROOT, id, TimestampUs::ZERO, 2.0, 2.0);
    surface.dispatch_events(batch.as_validated());
}

/// Dispatches a context-menu action on `id` at `(x, y)`.
pub fn context_menu(surface: &mut ReactiveSurface, id: NodeId, x: f32, y: f32) {
    let mut batch = EventBatchBuf::with_capacity(1, 0);
    batch.push_context_menu(SurfaceId::ROOT, id, TimestampUs::ZERO, x, y);
    surface.dispatch_events(batch.as_validated());
}

/// Dispatches an unmodified `KeyDown` of `key` on `id`.
pub fn key_down(surface: &mut ReactiveSurface, id: NodeId, key: &str) {
    let mut batch = EventBatchBuf::new();
    batch.push_key_down(KeyEventInput {
        surface: SurfaceId::ROOT,
        node: id,
        timestamp: TimestampUs(1),
        key,
        code: "",
        flags: EventFlags::EMPTY,
        key_code: 0,
    });
    surface.dispatch_events(batch.as_validated());
}

/// Commits `build()` under a light theme into a [`WebBackend`] and returns `(html, css)` SSR.
pub fn web_ssr<V: View + 'static>(build: impl FnOnce() -> V + 'static) -> (String, String) {
    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
        let theme = ThemeConfig::new(AppBrand::Default).resolve(Appearance::LIGHT);
        ThemeProvider::new().theme(theme).children(build())
    });
    let mut web = WebBackend::new();
    register_web_html_systems(web.table_registry_mut());
    install_linking_web(&mut web);
    surface.commit_to(FrameId(1), &mut web).expect("web commit");
    let ssr = web.render_ssr(surface.store());
    (ssr.html, ssr.style_css)
}
