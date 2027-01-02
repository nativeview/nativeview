//! Declarative scripted assertions and newline-delimited JSON loopback TCP transport for
//! driving [`TestDriver`] sessions from `nv test` or external automation.

mod fixture;
mod socket;

use nativeview_abi::ColorScheme;
use std::time::{Duration, Instant};

use nativeview_abi::NodeId;
use nativeview_backend_headless::{AriaRole, TextMatch};
use nativeview_engine::LayoutRect;
use nativeview_engine::devtools::A11yAuditSnapshot;
use serde::{Deserialize, Serialize};

use crate::suite::{SuiteSummary, TestCaseOutcome, TestStatus};
use crate::{Headless, HostDriver, TestDriver};

pub use fixture::{FixtureNode, run_spec_headless};
pub use socket::{BoxedDriverTest, DriverClient, DriverServer, MAX_FRAME_BYTES};

/// Validates a laid-out rectangle against optional min/max width and height bounds, rejecting
/// non-finite rectangles, non-finite bounds, and inverted (`min > max`) ranges.
pub fn check_rect_bounds(
    node_id: u32,
    rect: LayoutRect,
    min_width: Option<f32>,
    min_height: Option<f32>,
    max_width: Option<f32>,
    max_height: Option<f32>,
) -> Result<(), String> {
    if !rect.is_finite() {
        return Err(format!("node #{node_id} has non-finite layout rect"));
    }
    for (name, bound) in [
        ("min_width", min_width),
        ("min_height", min_height),
        ("max_width", max_width),
        ("max_height", max_height),
    ] {
        if let Some(val) = bound
            && !val.is_finite()
        {
            return Err(format!("assert_rect bound `{name}` must be finite"));
        }
    }
    if let (Some(lo), Some(hi)) = (min_width, max_width)
        && lo > hi
    {
        return Err(format!(
            "assert_rect min_width ({lo:.1}) exceeds max_width ({hi:.1})"
        ));
    }
    if let (Some(lo), Some(hi)) = (min_height, max_height)
        && lo > hi
    {
        return Err(format!(
            "assert_rect min_height ({lo:.1}) exceeds max_height ({hi:.1})"
        ));
    }
    if let Some(min_w) = min_width
        && rect.width < min_w
    {
        return Err(format!(
            "node #{node_id} width {:.1} < min_width {:.1}",
            rect.width, min_w
        ));
    }
    if let Some(min_h) = min_height
        && rect.height < min_h
    {
        return Err(format!(
            "node #{node_id} height {:.1} < min_height {:.1}",
            rect.height, min_h
        ));
    }
    if let Some(max_w) = max_width
        && rect.width > max_w
    {
        return Err(format!(
            "node #{node_id} width {:.1} > max_width {:.1}",
            rect.width, max_w
        ));
    }
    if let Some(max_h) = max_height
        && rect.height > max_h
    {
        return Err(format!(
            "node #{node_id} height {:.1} > max_height {:.1}",
            rect.height, max_h
        ));
    }
    Ok(())
}

/// Formats DevTools accessibility audit issues into a compact human-readable error message.
#[must_use]
pub fn format_a11y_issues(audit: &A11yAuditSnapshot) -> String {
    let details: Vec<String> = audit
        .issues
        .iter()
        .map(|i| format!("#{} [{}] {}", i.node_id.raw(), i.code, i.message))
        .collect();
    format!(
        "accessibility audit failed ({} issue(s)): {}",
        audit.issues.len(),
        details.join("; ")
    )
}

/// Semantic target locator for scripted [`DriverStep`] operations.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "by", rename_all = "snake_case")]
pub enum Locator {
    /// Locate by explicit `test_id(...)`.
    TestId { id: String },
    /// Locate by computed accessible label.
    Label { value: String },
    /// Locate by visible text content.
    Text { value: String },
    /// Locate by WAI-ARIA role and optional label.
    Role {
        role: String,
        #[serde(default)]
        label: Option<String>,
    },
}

/// Declarative interaction or assertion executed against a [`DriverSession`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case")]
pub enum DriverStep {
    /// Tap the center of `target`.
    Tap { target: Locator },
    /// Double-tap the center of `target`.
    DoubleTap { target: Locator },
    /// Drag from the center of `target` by `(dx, dy)` logical points.
    Drag { target: Locator, dx: f32, dy: f32 },
    /// Scroll `target` by `(dx, dy)` logical points.
    Scroll { target: Locator, dx: f32, dy: f32 },
    /// Replace text inside focused/focusable `TextInput` `target`.
    TypeText { target: Locator, value: String },
    /// Dispatch a keyboard key (e.g. `"Tab"`, `"Enter"`, `"Escape"`, `"Shift+Tab"`).
    PressKey { key: String },
    /// Advance virtual clock by `ms` milliseconds and commit a frame.
    Advance { ms: u64 },
    /// Assert that `target` resolves to a live node.
    AssertExists { target: Locator },
    /// Assert that `target` does not resolve to any live node.
    AssertNotExists { target: Locator },
    /// Assert that visible text matching `text` exists in the scene.
    AssertText { text: String },
    /// Assert that `target` is currently focused.
    AssertFocused { target: Locator },
    /// Assert that the DevTools accessibility audit produces zero issues.
    AssertAccessible,
    /// Assert that `target`'s laid-out rectangle satisfies optional width/height bounds.
    AssertRect {
        target: Locator,
        #[serde(default)]
        min_width: Option<f32>,
        #[serde(default)]
        min_height: Option<f32>,
        #[serde(default)]
        max_width: Option<f32>,
        #[serde(default)]
        max_height: Option<f32>,
    },
    /// Capture the formatted headless tree dump.
    Snapshot,
}

/// One named declarative test case inside a [`DriverSpec`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ScriptedCase {
    /// Test case name.
    pub name: String,
    /// Mark this case skipped without executing its steps.
    #[serde(default)]
    pub skip: bool,
    /// Optional per-case headless scene fixture overriding [`DriverSpec::scene`].
    #[serde(default)]
    pub scene: Option<FixtureNode>,
    /// Ordered interaction and assertion steps.
    pub steps: Vec<DriverStep>,
}

/// Top-level JSON specification accepted by `nv test --spec <file.json>`.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct DriverSpec {
    /// Optional default headless fixture tree mounted for cases that omit `scene`.
    #[serde(default)]
    pub scene: Option<FixtureNode>,
    /// Named scripted test cases.
    pub cases: Vec<ScriptedCase>,
}

/// Outcome of executing one [`DriverStep`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DriverStepResult {
    /// `true` when the step succeeded.
    pub ok: bool,
    /// Diagnostic detail on failure (or informational note).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub detail: Option<String>,
    /// Captured tree snapshot for [`DriverStep::Snapshot`].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub snapshot: Option<String>,
    /// Resolved node ID when applicable.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub node_id: Option<u32>,
    /// Resolved layout rectangle when applicable.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rect: Option<LayoutRect>,
}

impl DriverStepResult {
    fn pass() -> Self {
        Self {
            ok: true,
            detail: None,
            snapshot: None,
            node_id: None,
            rect: None,
        }
    }

    fn fail(message: impl Into<String>) -> Self {
        Self {
            ok: false,
            detail: Some(message.into()),
            snapshot: None,
            node_id: None,
            rect: None,
        }
    }
}

/// Newline-delimited JSON request sent by [`DriverClient`] (`nv test --driver socket:<addr>`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "cmd", rename_all = "snake_case")]
pub enum DriverRequest {
    /// Probe server readiness and active viewport/polarity.
    Ping,
    /// List registered test case names served by this endpoint.
    List,
    /// Execute registered test cases matching `filter`.
    RunSuite {
        #[serde(default)]
        filter: Option<String>,
        #[serde(default)]
        viewport: Option<String>,
        #[serde(default)]
        polarity: Option<ColorScheme>,
    },
    /// Execute one interactive/assertion step on the active session.
    Step { step: DriverStep },
    /// Execute a full [`ScriptedCase`] on the active session.
    RunCase { case: ScriptedCase },
    /// Gracefully close the client connection.
    Close,
}

/// Newline-delimited JSON response returned by [`DriverServer`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum DriverResponse {
    /// Reply to [`DriverRequest::Ping`].
    Pong {
        viewport: String,
        polarity: ColorScheme,
    },
    /// Reply to [`DriverRequest::List`].
    List { tests: Vec<String> },
    /// Reply to [`DriverRequest::RunSuite`].
    Suite { summary: SuiteSummary },
    /// Reply to [`DriverRequest::Step`].
    StepResult { result: DriverStepResult },
    /// Reply to [`DriverRequest::RunCase`].
    CaseResult { outcome: TestCaseOutcome },
    /// Protocol or execution error.
    Error { message: String },
    /// Reply to [`DriverRequest::Close`].
    Closed,
}

/// Scriptable session wrapper around any [`TestDriver<H>`].
pub struct DriverSession<H: HostDriver = Headless> {
    driver: TestDriver<H>,
    polarity: ColorScheme,
}

impl<H: HostDriver> DriverSession<H> {
    /// Wraps an existing [`TestDriver`] with its configured [`ColorScheme`].
    #[must_use]
    pub fn new(driver: TestDriver<H>, polarity: ColorScheme) -> Self {
        Self { driver, polarity }
    }

    /// Borrows the underlying [`TestDriver`].
    #[must_use]
    pub fn driver(&self) -> &TestDriver<H> {
        &self.driver
    }

    /// Mutably borrows the underlying [`TestDriver`].
    pub fn driver_mut(&mut self) -> &mut TestDriver<H> {
        &mut self.driver
    }

    /// Polarity configured for this session.
    #[must_use]
    pub const fn polarity(&self) -> ColorScheme {
        self.polarity
    }

    /// Resolves `locator` to a live [`NodeId`] without panicking.
    pub fn locate(&self, locator: &Locator) -> Result<Option<NodeId>, String> {
        match locator {
            Locator::TestId { id } => Ok(self.driver.find_by_test_id(id)),
            Locator::Label { value } => Ok(self.driver.find_by_label(value.as_str())),
            Locator::Text { value } => Ok(self.driver.find_by_text(value.as_str())),
            Locator::Role { role, label } => {
                let parsed = AriaRole::parse(role)
                    .ok_or_else(|| format!("unknown ARIA role '{role}'"))?;
                match label.as_deref() {
                    Some(text) => Ok(self.driver.find_by_role(parsed, text)),
                    None => Ok(self.driver.find_by_role(parsed, TextMatch::Any)),
                }
            }
        }
    }

    fn require_target(&self, locator: &Locator) -> Result<NodeId, DriverStepResult> {
        match self.locate(locator) {
            Ok(Some(id)) => Ok(id),
            Ok(None) => Err(DriverStepResult::fail(format!(
                "target not found: {locator:?}"
            ))),
            Err(err) => Err(DriverStepResult::fail(err)),
        }
    }

    fn require_non_empty_rect(&self, id: NodeId) -> Result<LayoutRect, DriverStepResult> {
        let Some(rect) = self.driver.rect(id) else {
            return Err(DriverStepResult::fail(format!(
                "target node {} has no layout rect",
                id.raw()
            )));
        };
        if !rect.is_finite() || rect.width <= 0.0 || rect.height <= 0.0 {
            return Err(DriverStepResult::fail(format!(
                "target node {} has non-interactive rect ({:.1}x{:.1})",
                id.raw(),
                rect.width,
                rect.height
            )));
        }
        Ok(rect)
    }

    /// Executes a single [`DriverStep`] safely (never panicking on missing or zero-sized nodes).
    pub fn execute(&mut self, step: &DriverStep) -> DriverStepResult {
        match step {
            DriverStep::Tap { target } => {
                let id = match self.require_target(target) {
                    Ok(id) => id,
                    Err(fail) => return fail,
                };
                if let Err(fail) = self.require_non_empty_rect(id) {
                    return fail;
                }
                self.driver.tap(id);
                DriverStepResult {
                    node_id: Some(id.raw()),
                    ..DriverStepResult::pass()
                }
            }
            DriverStep::DoubleTap { target } => {
                let id = match self.require_target(target) {
                    Ok(id) => id,
                    Err(fail) => return fail,
                };
                if let Err(fail) = self.require_non_empty_rect(id) {
                    return fail;
                }
                self.driver.tap(id);
                self.driver.advance(Duration::from_millis(100));
                if let Err(fail) = self.require_non_empty_rect(id) {
                    return fail;
                }
                self.driver.tap(id);
                DriverStepResult {
                    node_id: Some(id.raw()),
                    ..DriverStepResult::pass()
                }
            }
            DriverStep::Drag { target, dx, dy } => {
                if !dx.is_finite() || !dy.is_finite() {
                    return DriverStepResult::fail("drag delta must be finite");
                }
                let id = match self.require_target(target) {
                    Ok(id) => id,
                    Err(fail) => return fail,
                };
                if let Err(fail) = self.require_non_empty_rect(id) {
                    return fail;
                }
                self.driver.drag(id, *dx, *dy);
                DriverStepResult {
                    node_id: Some(id.raw()),
                    ..DriverStepResult::pass()
                }
            }
            DriverStep::Scroll { target, dx, dy } => {
                if !dx.is_finite() || !dy.is_finite() {
                    return DriverStepResult::fail("scroll delta must be finite");
                }
                let id = match self.require_target(target) {
                    Ok(id) => id,
                    Err(fail) => return fail,
                };
                self.driver.scroll(id, *dx, *dy);
                DriverStepResult {
                    node_id: Some(id.raw()),
                    ..DriverStepResult::pass()
                }
            }
            DriverStep::TypeText { target, value } => {
                let id = match self.require_target(target) {
                    Ok(id) => id,
                    Err(fail) => return fail,
                };
                self.driver.type_text(id, value);
                DriverStepResult {
                    node_id: Some(id.raw()),
                    ..DriverStepResult::pass()
                }
            }
            DriverStep::PressKey { key } => {
                self.driver.press_key(key);
                DriverStepResult::pass()
            }
            DriverStep::Advance { ms } => {
                self.driver.advance(Duration::from_millis(*ms));
                DriverStepResult::pass()
            }
            DriverStep::AssertExists { target } => match self.require_target(target) {
                Ok(id) => DriverStepResult {
                    node_id: Some(id.raw()),
                    rect: self.driver.rect(id),
                    ..DriverStepResult::pass()
                },
                Err(fail) => fail,
            },
            DriverStep::AssertNotExists { target } => match self.locate(target) {
                Ok(None) => DriverStepResult::pass(),
                Ok(Some(id)) => DriverStepResult::fail(format!(
                    "expected target not to exist, but found node {}",
                    id.raw()
                )),
                Err(err) => DriverStepResult::fail(err),
            },
            DriverStep::AssertText { text } => match self.driver.find_by_text(text.as_str()) {
                Some(id) => DriverStepResult {
                    node_id: Some(id.raw()),
                    ..DriverStepResult::pass()
                },
                None => DriverStepResult::fail(format!("text '{text}' not found in scene")),
            },
            DriverStep::AssertFocused { target } => {
                let id = match self.require_target(target) {
                    Ok(id) => id,
                    Err(fail) => return fail,
                };
                if self.driver.focused() == Some(id) {
                    DriverStepResult {
                        node_id: Some(id.raw()),
                        ..DriverStepResult::pass()
                    }
                } else {
                    DriverStepResult::fail(format!(
                        "expected node {} to be focused, got {:?}",
                        id.raw(),
                        self.driver.focused().map(NodeId::raw)
                    ))
                }
            }
            DriverStep::AssertAccessible => {
                let audit = self.driver.audit();
                if audit.issues.is_empty() {
                    DriverStepResult::pass()
                } else {
                    DriverStepResult::fail(format_a11y_issues(&audit))
                }
            }
            DriverStep::AssertRect {
                target,
                min_width,
                min_height,
                max_width,
                max_height,
            } => {
                let id = match self.require_target(target) {
                    Ok(id) => id,
                    Err(fail) => return fail,
                };
                let Some(rect) = self.driver.rect(id) else {
                    return DriverStepResult::fail(format!("node {} has no layout rect", id.raw()));
                };
                if let Err(msg) = check_rect_bounds(
                    id.raw(),
                    rect,
                    *min_width,
                    *min_height,
                    *max_width,
                    *max_height,
                ) {
                    return DriverStepResult::fail(msg);
                }
                DriverStepResult {
                    node_id: Some(id.raw()),
                    rect: Some(rect),
                    ..DriverStepResult::pass()
                }
            }
            DriverStep::Snapshot => DriverStepResult {
                snapshot: Some(self.driver.snapshot()),
                ..DriverStepResult::pass()
            },
        }
    }

    /// Executes all steps of `case` against this session and returns its [`TestCaseOutcome`].
    pub fn run_case(&mut self, case: &ScriptedCase) -> TestCaseOutcome {
        if case.skip {
            return TestCaseOutcome {
                name: case.name.clone(),
                status: TestStatus::Skipped,
                duration_ms: 0,
                message: Some("skipped".to_owned()),
            };
        }
        let start = Instant::now();
        for (idx, step) in case.steps.iter().enumerate() {
            let res = self.execute(step);
            if !res.ok {
                return TestCaseOutcome {
                    name: case.name.clone(),
                    status: TestStatus::Failed,
                    duration_ms: u64::try_from(start.elapsed().as_millis()).unwrap_or(u64::MAX),
                    message: Some(format!(
                        "step {}: {}",
                        idx + 1,
                        res.detail.unwrap_or_else(|| "assertion failed".to_owned())
                    )),
                };
            }
        }
        TestCaseOutcome {
            name: case.name.clone(),
            status: TestStatus::Passed,
            duration_ms: u64::try_from(start.elapsed().as_millis()).unwrap_or(u64::MAX),
            message: None,
        }
    }
}
