//! Motion module guards: the web leaf never requests animation frames and the Skia leaf never
//! runs its own physics solvers.

use nativeview_arch_invariants::{assert_no_violations, motion_guard, repo_index};

const REASON: &str = "test";

/// Enforces [INV:motion-web-zero-raf].
#[test]
fn motion_web_never_requests_animation_frames() {
    let violations = motion_guard::check_motion_web_zero_raf(repo_index());
    assert_no_violations(
        "nativeview-motion-web plays CSS / WAAPI with event-driven completion, never requestAnimationFrame ([INV:motion-web-zero-raf])",
        &violations,
    );
    // The scanner catches both spellings in code and strings, and skips comments and tests.
    let src = r#"
// window.request_animation_frame(cb) is banned
fn tick(w: &web_sys::Window, cb: &js_sys::Function) {
    let _ = w.request_animation_frame(cb);
    let _ = js_sys::Reflect::get(w, &"requestAnimationFrame".into());
    let _ = w.cancel_request_animation_frame_soon();
    let request_animation_frame_count = 0; // a longer identifier, not a frame request
}
#[cfg(test)]
mod tests {
    fn probe(w: &web_sys::Window) { let _ = w.request_animation_frame(&f); }
}
"#;
    let hits = motion_guard::scan_source("web/src/x.rs", src, motion_guard::RAF_TOKENS, REASON);
    assert_eq!(hits.iter().map(|v| v.line).collect::<Vec<_>>(), [4, 5], "{hits:?}");

    // Bundled JS / TS is scanned with the same tokens (comments skipped).
    let js = "// requestAnimationFrame is banned\nexport function loop(cb) {\n  window.requestAnimationFrame(cb);\n  const requestAnimationFrameCount = 0;\n}\n";
    for rel in ["web/src/glue.js", "web/src/glue.ts"] {
        let hits = motion_guard::scan_source(rel, js, motion_guard::RAF_TOKENS, REASON);
        assert_eq!(hits.iter().map(|v| v.line).collect::<Vec<_>>(), [3], "{rel}: {hits:?}");
    }
}

/// Enforces [INV:motion-single-engine].
#[test]
fn motion_skia_evaluates_physics_only_through_the_shared_engine() {
    let violations = motion_guard::check_motion_single_engine(repo_index());
    assert_no_violations(
        "nativeview-motion::compositor constructs no SpringState / DecayState / TimedTransition of its own ([INV:motion-single-engine])",
        &violations,
    );
    let src = r#"
use nativeview_motion::engine::NodeChannels;
fn step(s: &mut Driver) {
    let spring = SpringState::new(0.0, 1.0);
    let decay = nativeview_physics::DecayState::with(0.0, 10.0);
    let t = TimedTransition::new(spec, 0.0, 1.0);
    let ok = MySpringState::new(); // another type that merely ends with the name
    let literal = SpringState { value: 0.0, velocity: 0.0, target: 1.0 };
    let turbofish = <TimedTransition>::new(spec, 0.0, 1.0);
    let also_ok = SpringStateLike::new(); // another type that merely starts with the name
}
type Solver = nativeview_physics::DecayState;
#[cfg(test)]
mod tests {
    fn reference() { let _ = SpringState::new(0.0, 1.0); }
}
"#;
    let hits = motion_guard::scan_source("skia/src/x.rs", src, motion_guard::SOLVER_TOKENS, REASON);
    assert_eq!(hits.iter().map(|v| v.line).collect::<Vec<_>>(), [4, 5, 6, 8, 9, 12], "{hits:?}");
}
