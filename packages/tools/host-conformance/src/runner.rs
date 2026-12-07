//! The Rust runner (Rust hosts implement [`Probe`]); `nv codegen abi` renders the same loop for the
//! C++ and Java runners.

use crate::hosts::{Host, skip_reason};
use crate::model::{A11y, CaseVector, Check, Event, FRAME_TOLERANCE, Rect, WATCHED_EVENTS, pixel_near};

/// What one host observes. A fresh probe (fresh host + replay app) serves each case.
pub trait Probe {
    /// Delivers `frame` (`NV02`); the first delivery attaches the replay app at the case viewport.
    fn deliver(&mut self, frame: &[u8]);
    /// The surface-space rect of `node`'s native object; `None` when it has no visible one.
    fn frame(&mut self, node: u32) -> Option<Rect>;
    /// The deepest node whose native object contains `(x, y)` (`0`: none).
    fn hit(&mut self, x: f32, y: f32) -> u32;
    /// Primary pointer down + up at `(x, y)`, through the host's native input path.
    fn click(&mut self, x: f32, y: f32);
    /// Focuses `node`, then key down + up of W3C `key`.
    fn key(&mut self, node: u32, key: &str);
    /// Every interaction event the app received since the last call, in order.
    fn take_events(&mut self) -> Vec<Event>;
    /// Accessible semantics (`AriaRole`, name, optional checked/value) of `node`.
    fn a11y(&mut self, node: u32) -> Option<A11y>;
    /// Rendered colour at `(x, y)`, packed `0xRRGGBBAA`.
    fn pixel(&mut self, x: f32, y: f32) -> Option<u32>;
    /// Moves native focus to `node` without synthesizing a key press.
    fn focus(&mut self, node: u32);
    /// Currently focused raw node id (`0`: none).
    fn focused(&mut self) -> u32;
    /// Custom `"close"` events received since the last call, as raw node ids in order.
    fn take_close_events(&mut self) -> Vec<u32>;
    /// Scrolls scroll container `node` by `(dx, dy)` DIPs (clamped natively by the host).
    fn scroll(&mut self, node: u32, dx: f32, dy: f32);
    /// Current scroll offset `(x, y)` of scroll container `node` in DIPs.
    fn scroll_offset(&mut self, node: u32) -> Option<(f32, f32)>;
}

/// The outcome of running every case on one host.
#[derive(Debug, Default)]
pub struct Report {
    pub cases: usize,
    pub ran: usize,
    pub skipped: Vec<(&'static str, &'static str)>,
    pub failures: Vec<String>,
}

impl Report {
    /// Panics unless every case ran or was skipped with a reason, and none failed.
    pub fn assert_complete(&self, host: Host) {
        assert!(
            self.failures.is_empty() && self.ran + self.skipped.len() == self.cases,
            "[INV:host-conformance-single-source] {}: ran {} + skipped {} of {} cases; failures:\n{}",
            host.id(),
            self.ran,
            self.skipped.len(),
            self.cases,
            self.failures.join("\n")
        );
    }
}

/// Runs every case on `host`, building a fresh probe per case.
pub fn run<P: Probe>(host: Host, cases: &[CaseVector], mut new_probe: impl FnMut(&CaseVector) -> P) -> Report {
    let mut report = Report { cases: cases.len(), ..Report::default() };
    for case in cases {
        if let Some(reason) = skip_reason(host, case.name) {
            report.skipped.push((case.name, reason));
            continue;
        }
        let mut probe = new_probe(case);
        let before = report.failures.len();
        for (i, check) in case.checks.iter().enumerate() {
            if let Some(why) = run_check(&mut probe, case, check) {
                report.failures.push(format!("{} #{i} {}: {why}", case.name, check.kind()));
            }
        }
        if report.failures.len() == before {
            report.ran += 1;
        }
    }
    report
}

fn run_check<P: Probe>(p: &mut P, case: &CaseVector, check: &Check) -> Option<String> {
    let fail = |ok: bool, why: String| (!ok).then_some(why);
    match check {
        Check::Frame(i) => {
            p.deliver(&case.frames[*i as usize]);
            None
        }
        Check::ExpectFrame { node, rect } => match p.frame(*node) {
            Some(got) => fail(got.near(rect, FRAME_TOLERANCE), format!("node {node:#x}: {got:?} != {rect:?}")),
            None => Some(format!("node {node:#x}: no native object, want {rect:?}")),
        },
        Check::ExpectAbsent { node } => p.frame(*node).map(|got| format!("node {node:#x} still shown at {got:?}")),
        Check::ExpectHit { x, y, node } => {
            let got = p.hit(*x, *y);
            fail(got == *node, format!("hit ({x}, {y}) = {got:#x}, want {node:#x}"))
        }
        Check::Click { x, y } => {
            p.click(*x, *y);
            None
        }
        Check::Key { node, key } => {
            p.key(*node, key);
            None
        }
        Check::ExpectEvents(want) => {
            let got: Vec<Event> =
                p.take_events().into_iter().filter(|&(_, e)| WATCHED_EVENTS.iter().any(|&w| w as u32 == e)).collect();
            fail(got == *want, format!("events {got:?}, want {want:?}"))
        }
        Check::ExpectA11y { node, role, label } => match p.a11y(*node) {
            Some(a) => fail(
                a.role == *role && a.label == *label,
                format!("node {node:#x}: ({}, {:?}), want ({role}, {label:?})", a.role, a.label),
            ),
            None => Some(format!("node {node:#x}: no accessible object")),
        },
        Check::ExpectA11yChecked { node, checked } => match p.a11y(*node) {
            Some(a) => fail(a.checked == Some(*checked), format!("node {node:#x}: checked {:?}, want Some({checked})", a.checked)),
            None => Some(format!("node {node:#x}: no accessible object")),
        },
        Check::ExpectA11yValue { node, value } => match p.a11y(*node) {
            Some(a) => match a.value_now {
                Some(got) => fail((got - value).abs() <= 0.01, format!("node {node:#x}: value_now {got}, want {value}")),
                None => Some(format!("node {node:#x}: no accessible numeric value, want {value}")),
            },
            None => Some(format!("node {node:#x}: no accessible object")),
        },
        Check::ExpectPixel { x, y, rgba } => match p.pixel(*x, *y) {
            Some(got) => fail(pixel_near(got, *rgba), format!("pixel ({x}, {y}) = {got:#010x}, want {rgba:#010x}")),
            None => Some(format!("pixel ({x}, {y}) unreadable")),
        },
        Check::Focus { node } => {
            p.focus(*node);
            None
        }
        Check::ExpectFocus { node } => {
            let got = p.focused();
            fail(got == *node, format!("focused = {got:#x}, want {node:#x}"))
        }
        Check::ExpectCloseEvents(want) => {
            let got = p.take_close_events();
            fail(got == *want, format!("close events {got:?}, want {want:?}"))
        }
        Check::Scroll { node, dx, dy } => {
            p.scroll(*node, *dx, *dy);
            None
        }
        Check::ExpectScrollOffset { node, x, y } => match p.scroll_offset(*node) {
            Some((gx, gy)) => fail(
                (gx - x).abs() <= FRAME_TOLERANCE && (gy - y).abs() <= FRAME_TOLERANCE,
                format!("scroll_offset({node:#x}) = ({gx}, {gy}), want ({x}, {y})"),
            ),
            None => Some(format!("scroll_offset({node:#x}) unreadable")),
        },
    }
}
