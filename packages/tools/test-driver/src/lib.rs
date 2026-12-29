//! Semantic UI tests against the same view, event and layout implementations as an app.
mod headless;
pub mod protocol;
pub mod suite;
pub mod verify;
pub use headless::Headless;
pub use nativeview_abi::NodeId;
pub use nativeview_backend_headless::{AriaRole, SemanticStyleOracle, SemanticTree, TextMatch};
use nativeview_engine::devtools::{
    A11yAuditSnapshot, DevToolsAgent, DevToolsContext, DevToolsRequest, DevToolsResponse,
    ReadOnlyStore,
};
pub use nativeview_engine::{LayoutRect, Viewport};
use nativeview_tables::TestIdExt;
use nativeview_view::View;
use std::time::Duration;
pub use suite::{DriverConfig, Polarity, SuiteSummary, TestCaseOutcome, TestStatus};

/// An input sample in logical surface coordinates, or a request to process a frame.
#[derive(Debug, Clone, Copy)]
pub enum Input<'a> {
    Touch(nativeview_abi::InteractionEvent, f32, f32),
    Scroll(NodeId, f32, f32),
    ReplaceText(NodeId, &'a str),
    Key(&'a str),
    Frame,
}

/// A mounted host. Implementations commit after each input and expose the resulting live scene.
/// The driver owns time and all semantic locators, including for non-headless implementations.
pub trait HostDriver {
    fn tree(&self) -> SemanticTree<'_, impl SemanticStyleOracle + '_>;
    fn viewport(&self) -> Viewport;
    fn rect(&self, id: NodeId) -> Option<LayoutRect>;
    fn focused(&self) -> Option<NodeId>;
    fn dispatch(&mut self, now: Duration, input: Input<'_>);
    fn snapshot(&self) -> String;
    fn background(&self, _id: NodeId) -> Option<nativeview_store::Rgba> {
        None
    }
}

/// Test controller with a monotonic virtual frame and gesture clock.
pub struct TestDriver<H = Headless> {
    host: H,
    now: Duration,
}

impl TestDriver {
    /// Mount with an 800 × 600 logical viewport, light theme and default text size.
    pub fn new<V: View + 'static>(root: impl FnOnce() -> V + 'static) -> Self {
        Self::with_config(DriverConfig::default(), root)
    }

    /// Mount using an explicit [`DriverConfig`] (viewport, polarity, and text scale).
    pub fn with_config<V: View + 'static>(
        config: DriverConfig,
        root: impl FnOnce() -> V + 'static,
    ) -> Self {
        Self::with_host(Headless::new(
            config.viewport,
            config.polarity.is_dark(),
            config.text_scale,
            root,
        ))
    }

    /// Mount using `NV_TEST_VIEWPORT`, `NV_TEST_POLARITY`, and `NV_TEST_TEXT_SCALE` from the
    /// environment (set automatically by `nv test`), falling back to [`DriverConfig::default`].
    pub fn from_env<V: View + 'static>(
        root: impl FnOnce() -> V + 'static,
    ) -> Result<Self, String> {
        let config = DriverConfig::from_env()?;
        Ok(Self::with_config(config, root))
    }
}
impl<H: HostDriver> TestDriver<H> {
    pub fn with_host(host: H) -> Self {
        Self {
            host,
            now: Duration::ZERO,
        }
    }
    pub fn host(&self) -> &H {
        &self.host
    }
    pub fn now(&self) -> Duration {
        self.now
    }
    pub fn focused(&self) -> Option<NodeId> {
        self.host.focused()
    }
    pub fn find_by_role<'a>(
        &self,
        role: AriaRole,
        label: impl Into<TextMatch<'a>>,
    ) -> Option<NodeId> {
        self.host.tree().find_by_role(role, label)
    }
    pub fn find_by_label<'a>(&self, label: impl Into<TextMatch<'a>>) -> Option<NodeId> {
        self.host.tree().find_by_label(label)
    }
    pub fn find_by_text<'a>(&self, text: impl Into<TextMatch<'a>>) -> Option<NodeId> {
        self.host.tree().find_by_text(text)
    }
    pub fn find_by_test_id(&self, id: &str) -> Option<NodeId> {
        self.host.tree().store().find_by_test_id(id)
    }
    pub fn rect(&self, id: NodeId) -> Option<LayoutRect> {
        self.host.rect(id)
    }
    #[track_caller]
    pub fn assert_rect(&self, id: NodeId, expected: LayoutRect) {
        assert_eq!(self.rect(id), Some(expected), "geometry of {id:?}")
    }
    pub fn snapshot(&self) -> String {
        self.host.snapshot()
    }
    #[track_caller]
    pub fn assert_snapshot(&self, expected: &str) {
        assert_eq!(self.snapshot(), expected)
    }
    /// Run the engine's DevTools audit directly against this frame.
    pub fn audit(&self) -> A11yAuditSnapshot {
        let tree = self.host.tree();
        let ctx = DevToolsContext {
            layout_of: &|id| self.host.rect(id),
            background_of: &|_, id| self.host.background(id),
            ..DevToolsContext::noop(self.host.viewport())
        };
        let (response, _) = DevToolsAgent::new().handle(
            &DevToolsRequest::GetA11yAudit,
            &mut ReadOnlyStore(tree.store()),
            &ctx,
        );
        let DevToolsResponse::A11yAudit(audit) = response else {
            unreachable!("unexpected DevTools audit response")
        };
        audit
    }
    /// Fail on warnings as well as errors, including text contrast just below AA.
    #[track_caller]
    pub fn assert_accessible(&self) {
        let audit = self.audit();
        assert!(
            audit.issues.is_empty(),
            "accessibility issues: {:#?}",
            audit.issues
        )
    }

    fn send(&mut self, input: Input<'_>) {
        self.host.dispatch(self.now, input)
    }
    /// Advance the virtual clock and commit a frame. Does not sleep or change wall-clock timers.
    pub fn advance(&mut self, by: Duration) {
        self.now = self.now.saturating_add(by);
        self.send(Input::Frame);
    }
    #[track_caller]
    fn center(&self, id: NodeId) -> (f32, f32) {
        let r = self.rect(id).expect("target is not laid out");
        assert!(
            r.is_finite() && r.width > 0. && r.height > 0.,
            "empty target {id:?}: {r:?}"
        );
        (r.x + r.width / 2., r.y + r.height / 2.)
    }
    pub fn tap(&mut self, id: NodeId) {
        use nativeview_abi::InteractionEvent::*;
        let (x, y) = self.center(id);
        self.send(Input::Touch(PointerDown, x, y));
        self.send(Input::Touch(PointerUp, x, y));
    }
    pub fn double_tap(&mut self, id: NodeId) {
        self.tap(id);
        self.advance(Duration::from_millis(100));
        self.tap(id);
    }
    /// Drag from the target center by a signed distance in logical points.
    pub fn drag(&mut self, id: NodeId, dx: f32, dy: f32) {
        use nativeview_abi::InteractionEvent::*;
        let (x, y) = self.center(id);
        assert!(dx.is_finite() && dy.is_finite());
        self.send(Input::Touch(PointerDown, x, y));
        for step in 1..=8 {
            self.advance(Duration::from_millis(16));
            let t = step as f32 / 8.;
            self.send(Input::Touch(PointerMove, x + t * dx, y + t * dy));
        }
        self.send(Input::Touch(PointerUp, x + dx, y + dy));
    }
    pub fn scroll(&mut self, id: NodeId, dx: f32, dy: f32) {
        assert!(dx.is_finite() && dy.is_finite());
        self.send(Input::Scroll(id, dx, dy))
    }
    /// Send an input change with the complete new text, including an empty string to clear it.
    pub fn type_text(&mut self, id: NodeId, value: &str) {
        self.send(Input::ReplaceText(id, value))
    }
    /// Dispatch to the current focus. Tab and Shift+Tab follow the host's focus policy.
    pub fn press_key(&mut self, key: &str) {
        self.send(Input::Key(key))
    }
}
