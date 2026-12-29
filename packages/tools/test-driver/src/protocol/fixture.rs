//! Declarative scene fixture builder and standalone headless runner for [`DriverSpec`].

use std::time::Instant;

use nativeview_backend_headless::AriaRole;
use nativeview_reactive::Signal;
use nativeview_store::Length;
use nativeview_view::{AriaProps, Node, Text};
use serde::{Deserialize, Serialize};

use crate::TestDriver;
use crate::suite::{DriverConfig, SuiteSummary, TestCaseOutcome, TestStatus, matches_filter};

use super::{DriverSession, DriverSpec};

/// Declarative UI tree fixture that mounts into a real [`crate::Headless`] surface for standalone
/// `--driver headless --spec <file.json>` tests.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct FixtureNode {
    /// Optional `test_id`.
    #[serde(default)]
    pub test_id: Option<String>,
    /// Optional WAI-ARIA role string (parsed via [`AriaRole::parse`]).
    #[serde(default)]
    pub role: Option<String>,
    /// Optional accessible label.
    #[serde(default)]
    pub label: Option<String>,
    /// Optional initial text content.
    #[serde(default)]
    pub text: Option<String>,
    /// Optional explicit width in logical points.
    #[serde(default)]
    pub width: Option<f32>,
    /// Optional explicit height in logical points.
    #[serde(default)]
    pub height: Option<f32>,
    /// Attach an interactive press handler (makes the node focusable/activatable).
    #[serde(default)]
    pub pressable: bool,
    /// Optional replacement text displayed after a press event fires.
    #[serde(default)]
    pub press_text: Option<String>,
    /// Child nodes.
    #[serde(default)]
    pub children: Vec<FixtureNode>,
}

fn validate_fixture(spec: &FixtureNode) -> Result<(), String> {
    if let Some(w) = spec.width
        && (!w.is_finite() || w < 0.0)
    {
        return Err(format!("invalid fixture width {w}: must be finite and >= 0"));
    }
    if let Some(h) = spec.height
        && (!h.is_finite() || h < 0.0)
    {
        return Err(format!("invalid fixture height {h}: must be finite and >= 0"));
    }
    if let Some(raw_role) = &spec.role
        && AriaRole::parse(raw_role).is_none()
    {
        return Err(format!("unknown fixture ARIA role '{raw_role}'"));
    }
    for child in &spec.children {
        validate_fixture(child)?;
    }
    Ok(())
}

fn build_fixture_node(spec: &FixtureNode) -> Result<Node, String> {
    let mut node = Node::new();
    if let Some(w) = spec.width {
        node = node.width(Length::points(w));
    }
    if let Some(h) = spec.height {
        node = node.height(Length::points(h));
    }
    if let Some(id) = &spec.test_id {
        node = node.test_id(id.clone());
    }
    if spec.role.is_some() || spec.label.is_some() {
        let mut aria = AriaProps::new();
        if let Some(raw_role) = &spec.role {
            let parsed = AriaRole::parse(raw_role)
                .ok_or_else(|| format!("unknown fixture ARIA role '{raw_role}'"))?;
            aria = aria.role(parsed);
        }
        if let Some(lbl) = &spec.label {
            aria = aria.label(lbl.clone());
        }
        node = node.aria(aria);
    }
    if spec.pressable || spec.press_text.is_some() {
        let pressed = Signal::new(false);
        let initial = spec.text.clone().unwrap_or_default();
        let after = spec.press_text.clone().unwrap_or_else(|| initial.clone());
        node = node.on_press(move |_| pressed.set(true));
        if !initial.is_empty() || spec.press_text.is_some() {
            node = node.child(Text(move || {
                if pressed.get() {
                    after.clone()
                } else {
                    initial.clone()
                }
            }));
        }
    } else if let Some(text) = &spec.text {
        node = node.child(Text(text.clone()));
    }
    for child in &spec.children {
        node = node.child(build_fixture_node(child)?);
    }
    Ok(node)
}

/// Executes a declarative [`DriverSpec`] in-process against fresh [`crate::Headless`] surfaces.
pub fn run_spec_headless(
    spec: &DriverSpec,
    config: DriverConfig,
    filter: Option<&str>,
) -> Result<SuiteSummary, String> {
    if let Some(scene) = &spec.scene {
        validate_fixture(scene)?;
    }
    for case in &spec.cases {
        if let Some(scene) = &case.scene {
            validate_fixture(scene)?;
        }
    }

    let start = Instant::now();
    let mut outcomes = Vec::new();
    for case in &spec.cases {
        if !matches_filter(&case.name, filter) {
            continue;
        }
        if case.skip {
            outcomes.push(TestCaseOutcome {
                name: case.name.clone(),
                status: TestStatus::Skipped,
                duration_ms: 0,
                message: Some("skipped".to_owned()),
            });
            continue;
        }
        let scene_spec = case
            .scene
            .clone()
            .or_else(|| spec.scene.clone())
            .unwrap_or_default();
        let driver = TestDriver::with_config(config, move || {
            build_fixture_node(&scene_spec).unwrap_or_else(|_| Node::new())
        });
        let mut session = DriverSession::new(driver, config.polarity);
        outcomes.push(session.run_case(case));
    }

    let elapsed = u64::try_from(start.elapsed().as_millis()).unwrap_or(u64::MAX);
    Ok(SuiteSummary::from_outcomes(
        "headless",
        config.viewport,
        config.polarity,
        elapsed,
        outcomes,
    ))
}
