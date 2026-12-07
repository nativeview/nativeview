//! Authoring: a case builds its scene with the production `NodeStore` and records checks. Geometry
//! expectations (frames, hits) are computed by the reference — `LaidOutScene` over Taffy with the
//! runtime's default `HeuristicTextMeasurer` — never written by hand.

use nativeview_abi::InteractionEvent;
use nativeview_engine::Viewport;
use nativeview_layout::{LaidOutScene, TaffyStoreLayout};
use nativeview_store::wire::WireEncoder;
use nativeview_store::{ChangeSet, NodeId, NodeStore, Rgba, Transaction};
use nativeview_tables::semantics::SemanticStyleOracle;
use nativeview_tables::tables::{AriaRole, AriaTriState};

use crate::model::{CaseVector, Check, Rect};

pub struct CaseBuilder {
    name: &'static str,
    store: NodeStore,
    enc: WireEncoder,
    scene: LaidOutScene<TaffyStoreLayout>,
    viewport: (f32, f32),
    frames: Vec<Vec<u8>>,
    checks: Vec<Check>,
}

impl CaseBuilder {
    #[must_use]
    pub fn new(name: &'static str, width: f32, height: f32) -> Self {
        nativeview_tables::tables::register_core_tables();
        nativeview_web_html::register_web_html_tables();
        let mut scene = LaidOutScene::new(TaffyStoreLayout::new());
        let _ = scene.set_viewport(Viewport { width, height, scale_factor: 1.0 });
        Self {
            name,
            store: NodeStore::new(),
            enc: WireEncoder::default(),
            scene,
            viewport: (width, height),
            frames: Vec::new(),
            checks: Vec::new(),
        }
    }

    /// Commits one frame, encodes it as `NV02`, delivers it, and relayouts the reference.
    pub fn frame<R>(&mut self, f: impl FnOnce(&mut Transaction<'_>) -> R) -> R {
        let mut changes = ChangeSet::default();
        let mut tx = self.store.tx();
        let out = f(&mut tx);
        tx.commit_into(&mut changes);
        let mut bytes = Vec::new();
        self.enc.encode(&self.store, &changes, &mut bytes);
        let _ = self.scene.commit_frame(&self.store, &changes);
        let _ = self.scene.recompute_layout(&self.store);
        let index = u32::try_from(self.frames.len()).expect("frame count fits u32");
        self.frames.push(bytes);
        self.checks.push(Check::Frame(index));
        out
    }

    /// The reference rect of a laid-out, displayed node.
    #[must_use]
    pub fn rect(&self, node: NodeId) -> Rect {
        let r = self.scene.layout_of(node).expect("an asserted node is laid out and displayed");
        Rect { x: r.x, y: r.y, width: r.width, height: r.height }
    }

    pub fn expect_frames(&mut self, nodes: &[NodeId]) -> &mut Self {
        for &node in nodes {
            let rect = self.rect(node);
            self.checks.push(Check::ExpectFrame { node: node.raw(), rect });
        }
        self
    }

    pub fn expect_absent(&mut self, node: NodeId) -> &mut Self {
        let mut cur = node;
        let mut has_box = self.store.is_live(cur) && !self.scene.style_cascade().is_display_contents(&self.store, cur);
        while has_box && !cur.is_null() {
            if !self.scene.is_displayed(&self.store, cur) {
                has_box = false;
                break;
            }
            cur = self.store.parent(cur).unwrap_or(NodeId::NULL);
        }
        assert!(!has_box, "case `{}`: {node:?} still has a displayed box in the reference", self.name);
        self.checks.push(Check::ExpectAbsent { node: node.raw() });
        self
    }

    /// The reference's deepest painted node at `(x, y)`; `want` documents (and checks) the author's intent.
    pub fn expect_hit(&mut self, x: f32, y: f32, want: NodeId) -> &mut Self {
        let got = self.scene.hit_test_painted(&self.store, x, y).unwrap_or(NodeId::NULL);
        assert_eq!(got, want, "case `{}`: reference hit at ({x}, {y})", self.name);
        self.checks.push(Check::ExpectHit { x, y, node: got.raw() });
        self
    }

    pub fn click(&mut self, x: f32, y: f32) -> &mut Self {
        self.checks.push(Check::Click { x, y });
        self
    }

    /// Clicks the reference centre of `node`.
    pub fn click_node(&mut self, node: NodeId) -> &mut Self {
        let (x, y) = self.rect(node).center();
        self.click(x, y)
    }

    pub fn key(&mut self, node: NodeId, key: &'static str) -> &mut Self {
        self.checks.push(Check::Key { node: node.raw(), key });
        self
    }

    pub fn expect_events(&mut self, events: &[(NodeId, InteractionEvent)]) -> &mut Self {
        self.checks.push(Check::ExpectEvents(events.iter().map(|&(n, e)| (n.raw(), e as u32)).collect()));
        self
    }

    pub fn expect_a11y(&mut self, node: NodeId, role: AriaRole, label: &'static str) -> &mut Self {
        self.checks.push(Check::ExpectA11y { node: node.raw(), role: role as u8, label });
        self
    }

    pub fn expect_a11y_checked(&mut self, node: NodeId, checked: AriaTriState) -> &mut Self {
        self.checks.push(Check::ExpectA11yChecked { node: node.raw(), checked: checked as u8 });
        self
    }

    pub fn expect_a11y_value(&mut self, node: NodeId, value: f32) -> &mut Self {
        self.checks.push(Check::ExpectA11yValue { node: node.raw(), value });
        self
    }

    pub fn expect_pixel(&mut self, x: f32, y: f32, color: Rgba) -> &mut Self {
        let rgba = u32::from_be_bytes([color.r(), color.g(), color.b(), color.a()]);
        self.checks.push(Check::ExpectPixel { x, y, rgba });
        self
    }

    /// Expects `color` at the reference centre of `node`.
    pub fn expect_pixel_at(&mut self, node: NodeId, color: Rgba) -> &mut Self {
        let (x, y) = self.rect(node).center();
        self.expect_pixel(x, y, color)
    }

    pub fn focus(&mut self, node: NodeId) -> &mut Self {
        self.checks.push(Check::Focus { node: node.raw() });
        self
    }

    pub fn expect_focus(&mut self, node: NodeId) -> &mut Self {
        self.checks.push(Check::ExpectFocus { node: node.raw() });
        self
    }

    pub fn expect_close_events(&mut self, nodes: &[NodeId]) -> &mut Self {
        self.checks.push(Check::ExpectCloseEvents(nodes.iter().map(|n| n.raw()).collect()));
        self
    }

    /// Scrolls `node` by `(dx, dy)` in the reference scene and emits a `Scroll` check.
    pub fn scroll(&mut self, node: NodeId, dx: f32, dy: f32) -> &mut Self {
        let _ = self.scene.apply_scroll_delta(&self.store, node, dx, dy);
        self.checks.push(Check::Scroll { node: node.raw(), dx, dy });
        self
    }

    /// Asserts `node`'s reference-clamped scroll offset matches `(want_x, want_y)` and records it.
    pub fn expect_scroll_offset(&mut self, node: NodeId, want_x: f32, want_y: f32) -> &mut Self {
        let (x, y) = self.scene.scroll_offset(node);
        assert!(
            (x - want_x).abs() <= 0.5 && (y - want_y).abs() <= 0.5,
            "case `{}`: reference scroll_offset({node:?}) = ({x}, {y}), want ({want_x}, {want_y})",
            self.name
        );
        self.checks.push(Check::ExpectScrollOffset { node: node.raw(), x, y });
        self
    }

    #[must_use]
    pub fn finish(self) -> CaseVector {
        assert!(matches!(self.checks.first(), Some(Check::Frame(0))), "case `{}` starts without a frame", self.name);
        CaseVector { name: self.name, viewport: self.viewport, frames: self.frames, checks: self.checks }
    }
}
