//! Socket (`nativeview-test-driver::protocol::DriverClient`) and live `nv dev` DevTools
//! runners for `nv test`.

use std::time::{Duration, Instant};

use nativeview_engine::Viewport;
use nativeview_engine::devtools::{
    A11yAuditSnapshot, DevToolsRequest, DevToolsResponse, TreeNodeInfo, TreeSnapshot,
};
use nativeview_test_driver::AriaRole;
use nativeview_test_driver::protocol::{
    DriverClient, DriverSpec, DriverStep, Locator, check_rect_bounds, format_a11y_issues,
};
use nativeview_test_driver::suite::{
    SuiteSummary, TestCaseOutcome, TestStatus, format_viewport, matches_filter,
};

use crate::dev::control::ControlRequest;
use crate::dev::session::{DevSessionInfo, discover_live_session};
use crate::dev::wait::{resolve_dev_client_workspace_dirs, send_control_request};

use super::{Args, ResolvedTestConfig};

const LIVE_DEFAULT_CHECKS: [&str; 3] = [
    "live::tree_present",
    "live::no_layout_warnings",
    "live::a11y_audit",
];

pub(crate) fn list_live_checks(filter: Option<&str>) -> Vec<String> {
    LIVE_DEFAULT_CHECKS
        .into_iter()
        .filter(|name| matches_filter(name, filter))
        .map(str::to_owned)
        .collect()
}

pub(crate) fn run_socket_spec(
    addr: &str,
    spec: &DriverSpec,
    resolved: &ResolvedTestConfig,
    filter: Option<&str>,
) -> Result<SuiteSummary, String> {
    let mut client = DriverClient::connect(addr, resolved.timeout)?;
    let start = Instant::now();
    let mut outcomes = Vec::new();
    for case in &spec.cases {
        if !matches_filter(&case.name, filter) {
            continue;
        }
        let outcome = client.run_case(case.clone())?;
        outcomes.push(outcome);
    }
    client.close();
    let elapsed = u64::try_from(start.elapsed().as_millis()).unwrap_or(u64::MAX);
    Ok(SuiteSummary::from_outcomes(
        "socket",
        resolved.driver_config.viewport,
        resolved.driver_config.polarity,
        elapsed,
        outcomes,
    ))
}

struct LiveContext<'a> {
    session: DevSessionInfo,
    host_id: Option<&'a str>,
    deadline: Instant,
    timeout_secs: u64,
    observed_viewport: Option<String>,
}

impl<'a> LiveContext<'a> {
    fn connect(args: &'a Args, timeout: Duration) -> Result<Self, String> {
        let (repo_root, target_dir) = resolve_dev_client_workspace_dirs(args.path.as_deref(), &[]);
        let session = discover_live_session(&target_dir, &repo_root, args.package.as_deref())?;
        Ok(Self {
            session,
            host_id: args.host.as_deref(),
            deadline: Instant::now() + timeout,
            timeout_secs: timeout.as_secs(),
            observed_viewport: None,
        })
    }

    fn remaining(&self) -> Result<Duration, String> {
        let rem = self.deadline.saturating_duration_since(Instant::now());
        if rem.is_zero() {
            return Err(format!(
                "live test suite timed out after {}s",
                self.timeout_secs
            ));
        }
        Ok(rem)
    }

    fn record_tree_viewport(&mut self, tree: &TreeSnapshot) {
        if tree.viewport_w.is_finite()
            && tree.viewport_h.is_finite()
            && tree.viewport_w > 0.0
            && tree.viewport_h > 0.0
        {
            let scale = if tree.scale_factor.is_finite() && tree.scale_factor > 0.0 {
                tree.scale_factor
            } else {
                1.0
            };
            self.observed_viewport = Some(format_viewport(Viewport {
                width: tree.viewport_w,
                height: tree.viewport_h,
                scale_factor: scale,
            }));
        }
    }

    fn viewport_label(&self) -> &str {
        self.observed_viewport.as_deref().unwrap_or("live")
    }

    fn send(&self, request: DevToolsRequest) -> Result<DevToolsResponse, String> {
        let rem = self.remaining()?;
        let timeout_ms = u64::try_from(rem.as_millis()).unwrap_or(u64::MAX).max(1);
        let ctrl = send_control_request(
            &self.session,
            &ControlRequest::Debug {
                host_id: self.host_id.map(str::to_owned),
                request,
                timeout_ms,
            },
            rem.saturating_add(Duration::from_millis(250)),
        )?;
        ctrl.debug_response.ok_or_else(|| {
            ctrl.error
                .unwrap_or_else(|| format!("dev daemon returned status `{}`", ctrl.status))
        })
    }

    fn fetch_tree(&mut self) -> Result<TreeSnapshot, String> {
        match self.send(DevToolsRequest::GetTree {
            root: None,
            max_depth: 0,
        })? {
            DevToolsResponse::Tree(tree) => {
                self.record_tree_viewport(&tree);
                Ok(tree)
            }
            DevToolsResponse::Error { message, .. } => Err(message),
            other => Err(format!("unexpected DevTools tree response: {other:?}")),
        }
    }

    fn fetch_a11y(&self) -> Result<A11yAuditSnapshot, String> {
        match self.send(DevToolsRequest::GetA11yAudit)? {
            DevToolsResponse::A11yAudit(audit) => Ok(audit),
            DevToolsResponse::Error { message, .. } => Err(message),
            other => Err(format!("unexpected DevTools a11y response: {other:?}")),
        }
    }

    fn locate(
        &mut self,
        locator: &Locator,
    ) -> Result<Option<(u32, Option<nativeview_engine::LayoutRect>)>, String> {
        match locator {
            Locator::TestId { id } => {
                let tree = self.fetch_tree()?;
                Ok(tree
                    .nodes
                    .iter()
                    .find(|n: &&TreeNodeInfo| n.test_id.as_deref() == Some(id.as_str()))
                    .map(|n| (n.node_id.raw(), n.rect)))
            }
            Locator::Text { value } => {
                let tree = self.fetch_tree()?;
                Ok(tree
                    .nodes
                    .iter()
                    .find(|n| n.text_preview.as_deref() == Some(value.as_str()))
                    .map(|n| (n.node_id.raw(), n.rect)))
            }
            Locator::Label { value } => {
                let a11y = self.fetch_a11y()?;
                Ok(a11y
                    .nodes
                    .iter()
                    .find(|n| n.name == *value)
                    .map(|n| (n.node_id.raw(), n.rect)))
            }
            Locator::Role { role, label } => {
                if AriaRole::parse(role).is_none() {
                    return Err(format!("unknown ARIA role '{role}'"));
                }
                let a11y = self.fetch_a11y()?;
                Ok(a11y
                    .nodes
                    .iter()
                    .find(|n| {
                        n.role.eq_ignore_ascii_case(role)
                            && label.as_deref().is_none_or(|l| n.name == l)
                    })
                    .map(|n| (n.node_id.raw(), n.rect)))
            }
        }
    }

    fn execute_step(&mut self, step: &DriverStep) -> Result<(), String> {
        match step {
            DriverStep::AssertExists { target } => {
                if self.locate(target)?.is_some() {
                    Ok(())
                } else {
                    Err(format!("target not found on live host: {target:?}"))
                }
            }
            DriverStep::AssertNotExists { target } => {
                if let Some((id, _)) = self.locate(target)? {
                    Err(format!(
                        "expected target not to exist on live host, found node #{id}"
                    ))
                } else {
                    Ok(())
                }
            }
            DriverStep::AssertText { text } => {
                let found = self.locate(&Locator::Text {
                    value: text.clone(),
                })?;
                if found.is_some() {
                    Ok(())
                } else {
                    Err(format!("text '{text}' not found on live host"))
                }
            }
            DriverStep::AssertAccessible => {
                let audit = self.fetch_a11y()?;
                if audit.issues.is_empty() {
                    Ok(())
                } else {
                    Err(format_a11y_issues(&audit))
                }
            }
            DriverStep::AssertRect {
                target,
                min_width,
                min_height,
                max_width,
                max_height,
            } => {
                let Some((id, rect)) = self.locate(target)? else {
                    return Err(format!("target not found on live host: {target:?}"));
                };
                let Some(rect) = rect else {
                    return Err(format!("live node #{id} has no layout rect"));
                };
                check_rect_bounds(id, rect, *min_width, *min_height, *max_width, *max_height)
            }
            DriverStep::Snapshot => {
                let _ = self.fetch_tree()?;
                Ok(())
            }
            other => Err(format!(
                "step `{other:?}` requires `--driver headless` or `--driver socket:<addr>` (live DevTools hosts support inspection & assertion steps)"
            )),
        }
    }
}

pub(crate) fn run_live_default_checks(
    args: &Args,
    resolved: &ResolvedTestConfig,
    filter: Option<&str>,
) -> Result<SuiteSummary, String> {
    let mut ctx = LiveContext::connect(args, resolved.timeout)?;
    let start = Instant::now();
    let mut outcomes = Vec::new();

    for check in LIVE_DEFAULT_CHECKS {
        if !matches_filter(check, filter) {
            continue;
        }
        let case_start = Instant::now();
        let res = match check {
            "live::tree_present" => {
                let tree = ctx.fetch_tree()?;
                if tree.total_live_nodes > 0 {
                    Ok(())
                } else {
                    Err("live host tree has 0 mounted nodes".to_owned())
                }
            }
            "live::no_layout_warnings" => match ctx.send(DevToolsRequest::GetWarnings)? {
                DevToolsResponse::Warnings(warnings) if warnings.is_empty() => Ok(()),
                DevToolsResponse::Warnings(warnings) => {
                    let details: Vec<String> = warnings
                        .iter()
                        .map(|w| {
                            format!(
                                "#{} ({}) [{}]",
                                w.node_id.raw(),
                                w.primary_table,
                                crate::debug::format_warnings(w.warnings)
                            )
                        })
                        .collect();
                    Err(format!(
                        "{} layout warning(s): {}",
                        warnings.len(),
                        details.join("; ")
                    ))
                }
                DevToolsResponse::Error { message, .. } => Err(message),
                other => Err(format!("unexpected DevTools response: {other:?}")),
            },
            "live::a11y_audit" => {
                let audit = ctx.fetch_a11y()?;
                if audit.issues.is_empty() {
                    Ok(())
                } else {
                    Err(format_a11y_issues(&audit))
                }
            }
            _ => Ok(()),
        };
        let duration_ms = u64::try_from(case_start.elapsed().as_millis()).unwrap_or(u64::MAX);
        outcomes.push(match res {
            Ok(()) => TestCaseOutcome {
                name: check.to_owned(),
                status: TestStatus::Passed,
                duration_ms,
                message: None,
            },
            Err(msg) => TestCaseOutcome {
                name: check.to_owned(),
                status: TestStatus::Failed,
                duration_ms,
                message: Some(msg),
            },
        });
    }

    let elapsed = u64::try_from(start.elapsed().as_millis()).unwrap_or(u64::MAX);
    Ok(SuiteSummary::from_raw_metadata(
        "live",
        ctx.viewport_label(),
        None,
        elapsed,
        outcomes,
    ))
}

pub(crate) fn run_live_spec(
    args: &Args,
    spec: &DriverSpec,
    resolved: &ResolvedTestConfig,
    filter: Option<&str>,
) -> Result<SuiteSummary, String> {
    let mut ctx = LiveContext::connect(args, resolved.timeout)?;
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
        let case_start = Instant::now();
        let mut failure = None;
        for (idx, step) in case.steps.iter().enumerate() {
            if let Err(err) = ctx.execute_step(step) {
                failure = Some(format!("step {}: {err}", idx + 1));
                break;
            }
        }
        let duration_ms = u64::try_from(case_start.elapsed().as_millis()).unwrap_or(u64::MAX);
        outcomes.push(match failure {
            None => TestCaseOutcome {
                name: case.name.clone(),
                status: TestStatus::Passed,
                duration_ms,
                message: None,
            },
            Some(msg) => TestCaseOutcome {
                name: case.name.clone(),
                status: TestStatus::Failed,
                duration_ms,
                message: Some(msg),
            },
        });
    }
    let elapsed = u64::try_from(start.elapsed().as_millis()).unwrap_or(u64::MAX);
    Ok(SuiteSummary::from_raw_metadata(
        "live",
        ctx.viewport_label(),
        None,
        elapsed,
        outcomes,
    ))
}
