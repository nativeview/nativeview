//! App-owned route fixtures for nv verify. Each matrix cell mounts an independent surface.
use super::{Headless, HostDriver, LayoutRect, NodeId, SemanticStyleOracle, TestDriver, Viewport};
use nativeview_abi::InteractionEvent;
use nativeview_engine::{
    is_focusable_node, is_tabbable_self, is_within_subtree,
    semantics::resolve_effective_visibility_hidden, topmost_open_modal,
};
use nativeview_tables::tables::{Interaction, TextContent, Visual};
use nativeview_view::View;
use serde::{Deserialize, Serialize};
use std::{
    collections::{HashMap, HashSet},
    time::Duration,
};

pub const RESPONSE_LIMIT: Duration = Duration::from_millis(400);
const FRAME: Duration = Duration::from_millis(16);

#[derive(Debug, Serialize, Deserialize)]
pub struct Issue {
    pub code: String,
    pub node: u32,
    pub message: String,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct Report {
    pub route: String,
    pub width: u16,
    pub dark: bool,
    pub text_percent: u16,
    pub issues: Vec<Issue>,
    pub focus_order: Vec<u32>,
    pub max_shift_px: f32,
    pub max_response_ms: u64,
}

pub fn matrix() -> impl Iterator<Item = (u16, bool, u16)> {
    [390, 1024].into_iter().flat_map(|w| {
        [false, true]
            .into_iter()
            .flat_map(move |d| [100, 200].into_iter().map(move |s| (w, d, s)))
    })
}

impl Report {
    fn issue(&mut self, code: &str, node: NodeId, message: impl Into<String>) {
        if !self
            .issues
            .iter()
            .any(|i| i.code == code && i.node == node.raw())
        {
            self.issues.push(Issue {
                code: code.into(),
                node: node.raw(),
                message: message.into(),
            })
        }
    }
    fn layout(&mut self, driver: &TestDriver) -> HashMap<NodeId, LayoutRect> {
        let mut rects = HashMap::new();
        let host = driver.host();
        let store = host.surface.store();
        let scene = host.backend.scene();
        let cascade = scene.style_cascade();
        let mut stack = vec![(NodeId::ROOT, false)];
        while let Some((id, in_scroll)) = stack.pop() {
            if cascade.is_display_none(store, id)
                || nativeview_engine::is_subtree_closed_overlay(store, id)
            {
                continue;
            }
            let overflow = cascade
                .patched(store, id, Visual::OVERFLOW_X)
                .unwrap_or_else(|| store.row::<Visual>(id).overflow_x());
            let scroll = in_scroll || overflow.clips() || scene.scroll_axes_allow(store, id).0;
            stack.extend(store.children(id).iter().map(|&child| (child, scroll)));
            if resolve_effective_visibility_hidden(store, &cascade, id) {
                continue;
            }
            let Some(r) = driver.rect(id) else { continue };
            if !r.is_finite() {
                self.issue("invalid-layout", id, "Non-finite geometry");
                continue;
            }
            if !in_scroll
                && r.width > 0.
                && (r.x < -0.5 || r.x + r.width > f32::from(self.width) + 0.5)
            {
                self.issue(
                    "horizontal-overflow",
                    id,
                    format!(
                        "Horizontal extent {:.1}..{:.1} exceeds viewport",
                        r.x,
                        r.x + r.width
                    ),
                );
            }
            if self.text_percent == 200 && !store.is_inline(id) {
                let engine = host.backend.layout_engine();
                let (left, top, right, bottom) =
                    cascade.paragraph_content_insets(store, id, r.width);
                let width = (r.width - left - right).max(0.);
                let height = (r.height - top - bottom).max(0.);
                let measured =
                    if let Some(view) = engine.paragraphs().layout_paragraph_view(store, id) {
                        Some(scene.text_measurer().measure_paragraph(&view, Some(width)))
                    } else {
                        store
                            .try_row::<TextContent>(id)
                            .filter(|text| !text.text().trim().is_empty())
                            .map(|text| {
                                scene.text_measurer().measure(
                                    text.text(),
                                    &engine.resolved_text(id).in_store(store),
                                    Some(width),
                                )
                            })
                    };
                if let Some((w, h)) = measured
                    && (h > height + 0.5 || w > width + 0.5)
                {
                    self.issue(
                        "text-clipped",
                        id,
                        format!(
                            "Text needs {w:.1} × {h:.1} at 200%, got {:.1} × {:.1}",
                            width, height
                        ),
                    );
                }
            }
            rects.insert(id, r);
        }
        rects
    }
    fn shift(&mut self, before: &HashMap<NodeId, LayoutRect>, after: &HashMap<NodeId, LayoutRect>) {
        for (&id, r) in after {
            if let Some(old) = before.get(&id) {
                let shift = (r.x - old.x).hypot(r.y - old.y);
                self.max_shift_px = self.max_shift_px.max(shift);
                if shift > 0.5 {
                    self.issue(
                        "layout-shift",
                        id,
                        format!("Moved {shift:.1} logical pixels"),
                    )
                }
            }
        }
    }
    fn response(&mut self, node: NodeId, elapsed: Duration) {
        self.max_response_ms = self
            .max_response_ms
            .max(u64::try_from(elapsed.as_millis()).unwrap_or(u64::MAX));
        if elapsed > RESPONSE_LIMIT {
            self.issue(
                "slow-response",
                node,
                format!(
                    "No visible feedback within 400 ms ({:.1} ms observed). Show a pending state",
                    elapsed.as_secs_f64() * 1000.
                ),
            );
        }
    }
    fn keyboard(&mut self, driver: &mut TestDriver, mount: impl Fn() -> TestDriver) {
        let host = driver.host();
        let store = host.surface.store();
        let cascade = host.backend.scene().style_cascade();
        let modal = topmost_open_modal(store, &cascade, &mut Vec::new());
        let mut expected = HashSet::new();
        for id in store.live_nodes() {
            if !store.is_connected(id)
                || cascade.is_inert(store, id)
                || modal.is_some_and(|root| !is_within_subtree(store, id, root))
            {
                continue;
            }
            if is_tabbable_self(store, id) && is_focusable_node(store, &cascade, id) {
                expected.insert(id);
            } else if store.try_row::<Interaction>(id).is_some_and(|i| {
                i.listeners().contains(InteractionEvent::Press) && i.tab_index().is_none()
            }) && !nativeview_engine::is_subtree_disabled(store, id)
                && !cascade.is_subtree_display_none(store, id)
                && !nativeview_engine::is_subtree_closed_overlay(store, id)
                && !resolve_effective_visibility_hidden(store, &cascade, id)
            {
                self.issue(
                    "keyboard-unreachable",
                    id,
                    "Press target has no keyboard focus stop",
                );
            }
        }
        let mut seen = HashSet::new();
        for _ in 0..=expected.len() {
            driver.press_key("Tab");
            let Some(id) = driver.focused() else { break };
            if !seen.insert(id) {
                break;
            }
            self.focus_order.push(id.raw());
            if driver
                .rect(id)
                .is_none_or(|r| r.width <= 0. || r.height <= 0.)
            {
                self.issue("keyboard-invisible", id, "Focus moved to an empty target")
            }
        }
        for &id in expected.difference(&seen) {
            self.issue("keyboard-unreachable", id, "Tab did not reach this control")
        }
        // Probe each activation on a fresh route so a navigation or dialog cannot hide
        // controls later in the original tab order.
        driver.press_key("Escape");
        for index in 0..self.focus_order.len() {
            let mut probe = mount();
            probe.advance(RESPONSE_LIMIT);
            for _ in 0..=index {
                probe.press_key("Tab")
            }
            let Some(id) = probe.focused() else { continue };
            let store = probe.host().surface.store();
            if !store
                .try_row::<Interaction>(id)
                .is_some_and(|i| i.listeners().contains(InteractionEvent::Press))
                && !matches!(
                    probe.host().tree().semantic_role(id),
                    Some(crate::AriaRole::Button | crate::AriaRole::Link)
                )
            {
                continue;
            }
            let state = |driver: &TestDriver| {
                let host = driver.host();
                let store = host.surface.store();
                let paint = store
                    .live_nodes()
                    .filter(|&node| store.is_connected(node))
                    .map(|node| host.backend.effective_visual(store, node))
                    .collect::<Vec<_>>();
                (driver.snapshot(), paint)
            };
            let before = state(&probe);
            let start = probe.now();
            probe.press_key("Enter");
            while state(&probe) == before && probe.now() - start <= RESPONSE_LIMIT {
                probe.advance(FRAME);
            }
            self.response(id, probe.now() - start);
            probe.press_key("Escape");
        }
    }
}

/// Audit eight configurations with isolated keyboard activation probes. The factory must create fresh application state on every call.
pub fn audit_route<V: View + 'static>(
    route: &str,
    root: impl Fn() -> V + Clone + 'static,
) -> Vec<Report> {
    matrix()
        .map(|(width, dark, text_percent)| {
            let viewport = Viewport {
                width: f32::from(width),
                height: if width == 390 { 844. } else { 768. },
                scale_factor: 1.,
            };
            let mount = || {
                TestDriver::with_host(Headless::new(
                    viewport,
                    dark,
                    f32::from(text_percent) / 100.,
                    root.clone(),
                ))
            };
            let mut driver = mount();
            let mut report = Report {
                route: route.to_owned(),
                width,
                dark,
                text_percent,
                issues: Vec::new(),
                focus_order: vec![],
                max_shift_px: 0.,
                max_response_ms: 0,
            };
            let mut previous = report.layout(&driver);
            for _ in 0..25 {
                driver.advance(FRAME);
                let current = report.layout(&driver);
                report.shift(&previous, &current);
                previous = current;
            }
            for issue in driver.audit().issues {
                report.issues.push(Issue {
                    code: issue.code,
                    node: issue.node_id.raw(),
                    message: issue.message,
                });
            }
            report.keyboard(&mut driver, mount);
            report
                .issues
                .sort_by(|a, b| (a.node, &a.code).cmp(&(b.node, &b.code)));
            report
        })
        .collect()
}

/// Print the complete report on stdout. App logging should go to stderr.
pub fn emit(reports: &[Report]) -> serde_json::Result<()> {
    serde_json::to_writer(std::io::stdout().lock(), reports)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn response_threshold_is_strict_and_displacement_is_measured() {
        let mut report = Report {
            route: "/".into(),
            width: 390,
            dark: false,
            text_percent: 100,
            issues: vec![],
            focus_order: vec![],
            max_shift_px: 0.,
            max_response_ms: 0,
        };
        let id = NodeId::ROOT;
        report.response(id, Duration::from_millis(400));
        assert!(report.issues.is_empty());
        report.response(id, Duration::from_millis(401));
        assert_eq!(report.issues[0].code, "slow-response");
        report.shift(
            &HashMap::from([(id, LayoutRect::default())]),
            &HashMap::from([(
                id,
                LayoutRect {
                    x: 3.,
                    y: 4.,
                    ..Default::default()
                },
            )]),
        );
        assert_eq!(report.max_shift_px, 5.);
        assert_eq!(report.issues[1].code, "layout-shift");
    }
}
