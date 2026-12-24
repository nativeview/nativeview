//! The Kitchen Sink's Markdown section end to end: the GFM sample renders its table, titled code
//! block, and task list; the recipe-theme toggle restyles code blocks; and the `MarkdownInput`
//! split editor completes `@mentions`, updates its preview and stats, and submits on Cmd+Enter.
#![expect(clippy::panic, reason = "test helpers name the failing node in their message")]

use super::common;

use nativeview_abi::{
    EventBatchBuf, FrameId, KeyEventInput, NodeId, SurfaceId, TimestampUs,
};
use nativeview_app::ReactiveRuntimeApp;
use nativeview_backend_headless::HeadlessBackend;
use nativeview_engine::{RuntimeApp, StoreBackend, Viewport};
use nativeview_example_kitchen_sink_app::create_surface;
use nativeview_tables::tables::{Accessibility, AriaTriState, DebugId, Overflow, Visual};
use nativeview_tables::TestIdExt;
use nativeview_text_input::TextInputEventBufExt;

struct Gallery {
    app: ReactiveRuntimeApp,
    headless: HeadlessBackend,
    frame: u64,
}

impl Gallery {
    fn new(width: f32) -> Self {
        let mut g = Self { app: create_surface(SurfaceId::ROOT), headless: HeadlessBackend::new(), frame: 0 };
        g.headless.set_viewport(SurfaceId::ROOT, Viewport { width, height: 2400.0, scale_factor: 1.0 });
        g.commit();
        g
    }

    fn commit(&mut self) {
        self.frame += 1;
        self.app.reconcile(FrameId(self.frame));
        let store = self.app.surface().store();
        self.headless.commit(store, self.app.surface().last_changes()).expect("headless");
    }

    fn press(&mut self, test_id: &str) {
        common::dispatch_press(&mut self.app, &self.headless, test_id, self.frame + 1);
        self.commit();
    }

    fn node(&self, test_id: &str) -> NodeId {
        self.app.surface().store().get_by_test_id(test_id).unwrap_or_else(|e| panic!("no node {test_id}: {e:?}"))
    }

    fn has(&self, test_id: &str) -> bool {
        self.app.surface().store().get_by_test_id(test_id).is_ok()
    }

    fn ascii(&self) -> String {
        self.headless.render_ascii_tree(self.app.surface().store())
    }

    fn dispatch(&mut self, batch: &EventBatchBuf) {
        assert!(RuntimeApp::dispatch_events(&mut self.app, batch.as_validated()), "event not handled");
        self.commit();
    }

    fn type_text(&mut self, test_id: &str, text: &str) {
        let mut batch = EventBatchBuf::new();
        batch.push_text_change(SurfaceId::ROOT, self.node(test_id), TimestampUs(self.frame * 16_000), text);
        self.dispatch(&batch);
    }

    fn cmd_enter(&mut self, test_id: &str) {
        let mut batch = EventBatchBuf::new();
        batch.push_key_down(KeyEventInput {
            surface: SurfaceId::ROOT,
            node: self.node(test_id),
            timestamp: TimestampUs(self.frame * 16_000),
            key: "Enter",
            code: "Enter",
            flags: nativeview_ui::text_editing::editor_shortcut_modifier(),
            key_code: 0,
        });
        self.dispatch(&batch);
    }

    /// Nodes under `root_test_id` whose `data-slot` is `slot`.
    fn slots_under(&self, root_test_id: &str, slot: &str) -> Vec<NodeId> {
        let store = self.app.surface().store();
        let mut out = Vec::new();
        let mut stack = vec![self.node(root_test_id)];
        while let Some(id) = stack.pop() {
            if store.try_row::<DebugId>(id).is_some_and(|d| d.slot() == slot) {
                out.push(id);
            }
            stack.extend_from_slice(store.children(id));
        }
        out
    }

    fn assert_no_horizontal_overflow(&self, width: f32, label: &str) {
        let store = self.app.surface().store();
        let mut stack = vec![self.node("section-markdown")];
        while let Some(id) = stack.pop() {
            if let Some(r) = self.headless.layout_of(id)
                && r.width > 0.0
            {
                let slot = store.try_row::<DebugId>(id).map(|d| d.slot().to_owned());
                assert!(r.x >= -0.5 && r.x + r.width <= width + 1.0, "[{label}] node #{} ({slot:?}) overflows: {r:?}", id.raw());
            }
            // Content of a horizontal scroller (wide code lines, GFM tables) may extend past
            // the viewport.
            let scrolls_x = store
                .try_row::<Visual>(id)
                .is_some_and(|v| matches!(v.overflow_x(), Overflow::Auto | Overflow::Scroll));
            if !scrolls_x {
                stack.extend_from_slice(store.children(id));
            }
        }
    }
}

#[test]
fn markdown_section_renders_gfm_sample_and_swaps_recipe_theme() {
    let mut g = Gallery::new(1440.0);
    assert!(!g.has("section-markdown"), "section mounts lazily");
    g.press("ks-nav-markdown");
    assert!(g.has("ks-md-view") && g.has("ks-md-input-root"));

    let tree = g.ascii();
    for text in [
        "Markdown & Rich Text",
        "Editor shortcuts",
        "Cmd/Ctrl+Enter",
        "Inline code",
        "GFM tables with column alignment",
        "Task lists continued by",
    ] {
        assert!(tree.contains(text), "missing {text:?} in the rendered sample\n{tree}");
    }
    for slot in ["md-heading", "md-list-item", "md-blockquote", "md-code-block", "md-inline-code"] {
        assert!(!g.slots_under("ks-md-view", slot).is_empty(), "sample lacks a `{slot}` node");
    }
    // The title of a code block is its accessible name; there is no title bar.
    let code = g.slots_under("ks-md-view", "md-code-block")[0];
    let label = g.app.surface().store()
        .try_row::<Accessibility>(code)
        .expect("a11y row").label();
    assert!(label.contains("editor.rs"), "code block label {label:?}");
    g.assert_no_horizontal_overflow(1440.0, "markdown-1440");

    let radius = |g: &Gallery| {
        let block = g.slots_under("ks-md-view", "md-code-block")[0];
        g.app.surface().store().try_row::<Visual>(block).expect("code block visual").border_radius()
    };
    let default_radius = radius(&g);
    g.press("ks-md-theme-soft");
    let soft_radius = radius(&g);
    assert!(soft_radius > default_radius, "soft recipe rounds code blocks: {default_radius} -> {soft_radius}");
    g.press("ks-md-theme-default");
    assert_eq!(radius(&g), default_radius);
}

#[test]
fn markdown_view_task_checkbox_toggles_its_source() {
    let mut g = Gallery::new(1440.0);
    g.press("ks-nav-markdown");
    // The sample's third task is the only `md-task-checkbox-2` (the editor draft has two tasks).
    let checked = |g: &Gallery| {
        let store = g.app.surface().store();
        store.try_row::<Accessibility>(g.node("md-task-checkbox-2")).expect("a11y row").checked()
    };
    assert_eq!(checked(&g), Some(AriaTriState::False));
    g.press("md-task-checkbox-2");
    assert_eq!(checked(&g), Some(AriaTriState::True), "press checks the task");
    assert!(g.ascii().contains("Task lists continued by"), "the toggled document keeps its content");
    g.press("md-task-checkbox-2");
    assert_eq!(checked(&g), Some(AriaTriState::False), "second press unchecks it");
}

#[test]
fn markdown_input_split_editor_mentions_preview_stats_and_submit() {
    let mut g = Gallery::new(1440.0);
    g.press("ks-nav-markdown");
    for id in ["ks-md-input-textarea", "ks-md-input-preview", "ks-md-input-stats", "ks-md-input-fmt-heading"] {
        assert!(g.has(id), "missing `{id}`");
    }
    assert!(g.ascii().contains("Standup notes"), "split preview renders the initial draft");
    assert!(g.ascii().contains("Not submitted yet"));

    g.type_text("ks-md-input-textarea", "Hello @gr");
    assert!(g.has("ks-md-input-mention-grace"));
    assert!(!g.has("ks-md-input-mention-ada"), "mentions filter by prefix");
    g.press("ks-md-input-mention-grace");
    let tree = g.ascii();
    assert!(tree.contains("Hello @grace"), "{tree}");
    assert!(tree.contains("2 words"), "stats follow the text\n{tree}");
    assert!(!g.has("ks-md-input-mention-grace"), "completion closes the list");

    g.cmd_enter("ks-md-input-textarea");
    assert!(g.ascii().contains("Submitted 2 words"));
}

#[test]
fn markdown_section_fits_phone_width() {
    let mut g = Gallery::new(390.0);
    g.press("ks-mobile-tab-markdown");
    assert!(g.has("ks-md-view") && g.has("ks-md-input-textarea"));
    g.assert_no_horizontal_overflow(390.0, "markdown-390");
}
