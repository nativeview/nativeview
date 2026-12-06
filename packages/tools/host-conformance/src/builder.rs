//! Authoring: a case builds its scene with the production `NodeStore` and records checks. Geometry
//! expectations (frames, hits) are computed by the reference — `LaidOutScene` over Taffy with the
//! runtime's default `HeuristicTextMeasurer` — never written by hand.

use nativeview_abi::InteractionEvent;
use nativeview_engine::Viewport;
use nativeview_layout::{LaidOutScene, TaffyStoreLayout};
use nativeview_store::wire::WireEncoder;
use nativeview_store::{ChangeSet, NodeId, NodeStore, Rgba, Transaction};
use nativeview_tables::tables::AriaRole;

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
        let displayed = self.store.is_live(node) && self.scene.is_displayed(&self.store, node);
        assert!(!displayed, "case `{}`: {node:?} is still displayed in the reference", self.name);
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

    #[must_use]
    pub fn finish(self) -> CaseVector {
        assert!(matches!(self.checks.first(), Some(Check::Frame(0))), "case `{}` starts without a frame", self.name);
        CaseVector { name: self.name, viewport: self.viewport, frames: self.frames, checks: self.checks }
    }
}
