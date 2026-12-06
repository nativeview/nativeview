//! Evaluates the host conformance spec (`nativeview-host-conformance`,
//! [INV:host-conformance-single-source]) into the plain data `nativeview-codegen` renders for the C++
//! and Java host runners. Nothing here decides a verdict.

use nativeview_codegen::{ConformanceCase, ConformanceCheck, HostConformanceVectors};
use nativeview_host_conformance::{Check, FRAME_TOLERANCE, Host, PIXEL_TOLERANCE, SKIPS, WATCHED_EVENTS, cases};

pub(crate) fn host_conformance_vectors() -> HostConformanceVectors {
    HostConformanceVectors {
        cases: cases()
            .into_iter()
            .map(|c| ConformanceCase {
                name: c.name,
                width: c.viewport.0,
                height: c.viewport.1,
                checks: c.checks.iter().map(flatten).collect(),
                frames: c.frames,
            })
            .collect(),
        skips: SKIPS.iter().map(|s| (s.host.id(), s.case, s.reason)).collect(),
        hosts: Host::ALL.iter().map(|h| h.id()).collect(),
        frame_tolerance: FRAME_TOLERANCE,
        pixel_tolerance: PIXEL_TOLERANCE,
        watched_events: WATCHED_EVENTS.iter().map(|&e| e as u32).collect(),
    }
}

fn flatten(check: &Check) -> ConformanceCheck {
    let base = ConformanceCheck { kind: check.kind(), ..ConformanceCheck::default() };
    match *check {
        Check::Frame(i) => ConformanceCheck { value: i, ..base },
        Check::ExpectFrame { node, rect } => {
            ConformanceCheck { node, rect: [rect.x, rect.y, rect.width, rect.height], ..base }
        }
        Check::ExpectAbsent { node } => ConformanceCheck { node, ..base },
        Check::ExpectHit { x, y, node } => ConformanceCheck { node, x, y, ..base },
        Check::Click { x, y } => ConformanceCheck { x, y, ..base },
        Check::Key { node, key } => ConformanceCheck { node, text: key, ..base },
        Check::ExpectEvents(ref events) => ConformanceCheck { events: events.clone(), ..base },
        Check::ExpectA11y { node, role, label } => ConformanceCheck { node, value: u32::from(role), text: label, ..base },
        Check::ExpectPixel { x, y, rgba } => ConformanceCheck { x, y, value: rgba, ..base },
    }
}
