//! Pure occlusion, visibility, deferred-damage, and reload-ACK presentation gates shared by
//! `SurfaceWindow`, `WindowEvent::{Occluded, RedrawRequested}`, and macOS AppKit visibility
//! observers.

/// Explicit damage can still reach a covered macOS window backed by a CPU presenter
/// (`IOSurface` / `Softbuffer`) while it remains visible, non-minimized, and on the active
/// Space. Hardware swapchains (Metal `CAMetalLayer`) stay gated while occluded so asleep
/// displays, inactive Spaces, or covered windows never stall the main thread in `nextDrawable`
/// or trip `SurfaceLost`. Visibility and active-Space queries involve AppKit, so avoid them on
/// the normal (unoccluded) path.
#[inline]
pub(crate) fn drawable(
    occluded: bool,
    cpu_presenter: bool,
    shown_on_active_space: impl FnOnce() -> bool,
) -> bool {
    drawable_for_platform(
        cfg!(target_os = "macos"),
        occluded,
        cpu_presenter,
        shown_on_active_space,
    )
}

#[inline]
pub(crate) fn drawable_for_platform(
    is_macos: bool,
    occluded: bool,
    cpu_presenter: bool,
    shown_on_active_space: impl FnOnce() -> bool,
) -> bool {
    !occluded || (is_macos && cpu_presenter && shown_on_active_space())
}

#[inline]
pub(crate) fn claim_redraw(pending: &mut bool) -> bool {
    !std::mem::replace(pending, true)
}

/// Pure outcome of an occlusion or visibility transition on a desktop window.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct OccludedOutcome {
    /// True when the window cannot currently present, so pending frames/reloads must ACK.
    pub(crate) ack_pending_frame: bool,
    /// True when the host should schedule an OS `window.request_redraw()`.
    pub(crate) request_redraw: bool,
}

/// Coalesces explicit invalidations while `can_present`, or records deferred damage while
/// `!can_present` so deminiaturize/unhide/space-activation behind a covering window repaints.
#[inline]
pub(crate) fn request_redraw_gate(
    can_present: bool,
    redraw_pending: &mut bool,
    deferred_redraw: &mut bool,
) -> bool {
    if can_present {
        *deferred_redraw = false;
        claim_redraw(redraw_pending)
    } else {
        *deferred_redraw = true;
        false
    }
}

/// Schedules a single redraw if explicit damage was deferred while `!can_present`.
#[inline]
pub(crate) fn flush_deferred_redraw_gate(
    can_present: bool,
    redraw_pending: &mut bool,
    deferred_redraw: &mut bool,
) -> bool {
    if can_present && *deferred_redraw {
        *deferred_redraw = false;
        claim_redraw(redraw_pending)
    } else {
        false
    }
}

/// Handles `WindowEvent::Occluded(occluded)` without prematurely clearing `redraw_pending`
/// or ACKing unpresented frames/reloads when the window can still present while occluded.
#[inline]
pub(crate) fn on_occluded_change(
    occluded: bool,
    can_present: bool,
    redraw_pending: &mut bool,
    deferred_redraw: &mut bool,
) -> OccludedOutcome {
    if !can_present {
        if std::mem::replace(redraw_pending, false) {
            *deferred_redraw = true;
        }
        OccludedOutcome { ack_pending_frame: true, request_redraw: false }
    } else if !occluded {
        OccludedOutcome {
            ack_pending_frame: false,
            request_redraw: request_redraw_gate(true, redraw_pending, deferred_redraw),
        }
    } else {
        OccludedOutcome {
            ack_pending_frame: false,
            request_redraw: flush_deferred_redraw_gate(true, redraw_pending, deferred_redraw),
        }
    }
}

/// Handles OS visibility / Space-activation notifications where `occluded` itself did not
/// change (e.g. deminiaturizing or switching Spaces directly behind a covering window).
#[inline]
pub(crate) fn on_visibility_changed(
    can_present: bool,
    redraw_pending: &mut bool,
    deferred_redraw: &mut bool,
) -> OccludedOutcome {
    if can_present {
        OccludedOutcome {
            ack_pending_frame: false,
            request_redraw: flush_deferred_redraw_gate(true, redraw_pending, deferred_redraw),
        }
    } else {
        if std::mem::replace(redraw_pending, false) {
            *deferred_redraw = true;
        }
        OccludedOutcome { ack_pending_frame: true, request_redraw: false }
    }
}

/// Returns `true` when `RedrawRequested` may ACK pending frames/reloads (either pixels were
/// actually presented, the window cannot currently present, or its presenter is vacant).
#[inline]
pub(crate) const fn redraw_ack_ready(
    did_present: bool,
    can_present: bool,
    presenter_vacant: bool,
) -> bool {
    did_present || !can_present || presenter_vacant
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::recovery::{plugin_invalidation_action, PluginInvalidationAction};

    #[test]
    fn drawable_gates_occluded_bypass_to_macos_cpu_presenters_on_active_space() {
        // Unoccluded windows are always drawable on all platforms and presenters without probing AppKit.
        for is_macos in [false, true] {
            for is_cpu in [false, true] {
                let mut probed = false;
                assert!(drawable_for_platform(is_macos, false, is_cpu, || {
                    probed = true;
                    false
                }));
                assert!(!probed, "unoccluded path must not query AppKit");
            }
        }

        // Non-macOS occluded windows are never drawable (neither CPU nor Hardware).
        for is_cpu in [false, true] {
            let mut probed = false;
            assert!(!drawable_for_platform(false, true, is_cpu, || {
                probed = true;
                true
            }));
            assert!(!probed);
        }

        // macOS occluded Hardware (Metal) windows must NOT present while occluded even when visible,
        // non-minimized, and on the active Space (avoids 1s nextDrawable stalls and false SurfaceLost).
        let mut probed = false;
        assert!(!drawable_for_platform(true, true, false, || {
            probed = true;
            true
        }));
        assert!(!probed, "occluded Metal presenter must short-circuit before AppKit queries");

        // macOS occluded CPU presenters require visible && !minimized && isOnActiveSpace.
        let active_space_shown = |visible: bool, minimized: bool, on_active_space: bool| {
            drawable_for_platform(true, true, true, || visible && !minimized && on_active_space)
        };
        assert!(active_space_shown(true, false, true), "covered CPU window on active Space is drawable");
        assert!(!active_space_shown(true, false, false), "off-Space CPU window must NOT present");
        assert!(!active_space_shown(true, true, true), "minimized CPU window must NOT present");
        assert!(!active_space_shown(false, false, true), "hidden CPU window must NOT present");
    }

    #[test]
    fn occluded_and_redraw_ack_gate_on_can_present_not_raw_occluded_flag() {
        // 1. Covered macOS CPU window (occluded=true, can_present=true) with an in-flight reload redraw:
        //    must NOT clear redraw_pending and must NOT prematurely ACK!
        let mut redraw_pending = true;
        let mut deferred_redraw = false;
        let outcome = on_occluded_change(true, true, &mut redraw_pending, &mut deferred_redraw);
        assert_eq!(outcome, OccludedOutcome { ack_pending_frame: false, request_redraw: false });
        assert!(redraw_pending, "in-flight redraw_pending must stay set when can_present is true");
        assert!(!deferred_redraw);

        // RedrawRequested where present_pixels returned false while can_present=true and !vacant
        // must NOT prematurely ACK even though occluded=true.
        assert!(!redraw_ack_ready(false, true, false));
        // Once present_pixels succeeds, RedrawRequested ACKs.
        assert!(redraw_ack_ready(true, true, false));
        // Vacant presenter still ACKs even if did_present is false.
        assert!(redraw_ack_ready(false, true, true));

        // 2. Occluded non-presentable window (Metal / minimized / off-Space / non-macOS) with an
        //    in-flight redraw: clears redraw_pending, records deferred_redraw, and ACKs pending reload.
        let mut redraw_pending = true;
        let mut deferred_redraw = false;
        let outcome = on_occluded_change(true, false, &mut redraw_pending, &mut deferred_redraw);
        assert_eq!(outcome, OccludedOutcome { ack_pending_frame: true, request_redraw: false });
        assert!(!redraw_pending);
        assert!(deferred_redraw, "cleared in-flight redraw must be preserved as deferred damage");
        assert!(redraw_ack_ready(false, false, false));

        // 3. Uncovering (occluded=false, can_present=true) schedules one redraw and clears deferred flag.
        let outcome = on_occluded_change(false, true, &mut redraw_pending, &mut deferred_redraw);
        assert_eq!(outcome, OccludedOutcome { ack_pending_frame: false, request_redraw: true });
        assert!(redraw_pending);
        assert!(!deferred_redraw);

        // 4. Occluded(false) while still hibernated/suspended (can_present=false) must NOT schedule redraw.
        let mut redraw_pending = false;
        let mut deferred_redraw = false;
        let outcome = on_occluded_change(false, false, &mut redraw_pending, &mut deferred_redraw);
        assert_eq!(outcome, OccludedOutcome { ack_pending_frame: true, request_redraw: false });
        assert!(!redraw_pending);
    }

    #[test]
    fn deminiaturize_unhide_and_space_activation_behind_covering_window_flush_single_deferred_redraw() {
        // Window is minimized (occluded=true, can_present=false).
        let mut redraw_pending = false;
        let mut deferred_redraw = false;

        // Repeated explicit invalidations while minimized do not schedule OS redraws, but latch deferred damage.
        assert!(!request_redraw_gate(false, &mut redraw_pending, &mut deferred_redraw));
        assert!(!request_redraw_gate(false, &mut redraw_pending, &mut deferred_redraw));
        assert!(!redraw_pending);
        assert!(deferred_redraw);

        // Window deminiaturizes / unhides / switches to active Space directly behind a covering window:
        // `occluded` remains true, `can_present` flips false -> true, AppKit fires visibility observer.
        let outcome = on_visibility_changed(true, &mut redraw_pending, &mut deferred_redraw);
        assert_eq!(outcome, OccludedOutcome { ack_pending_frame: false, request_redraw: true });
        assert!(redraw_pending);
        assert!(!deferred_redraw);

        // Duplicate visibility notifications while redraw is already pending (or after present) do not
        // schedule redundant redraws.
        let dup = on_visibility_changed(true, &mut redraw_pending, &mut deferred_redraw);
        assert_eq!(dup, OccludedOutcome { ack_pending_frame: false, request_redraw: false });
        redraw_pending = false; // RedrawRequested presented
        let clean = on_visibility_changed(true, &mut redraw_pending, &mut deferred_redraw);
        assert_eq!(clean, OccludedOutcome { ack_pending_frame: false, request_redraw: false });
        assert!(!redraw_pending);

        // Leaving active Space while a covered redraw was pending clears redraw_pending, flushes ACK,
        // and preserves deferred_redraw so returning to the Space repaints once.
        assert!(request_redraw_gate(true, &mut redraw_pending, &mut deferred_redraw));
        let left_space = on_visibility_changed(false, &mut redraw_pending, &mut deferred_redraw);
        assert_eq!(left_space, OccludedOutcome { ack_pending_frame: true, request_redraw: false });
        assert!(!redraw_pending);
        assert!(deferred_redraw);

        // Returning to active Space flushes exactly one redraw.
        assert!(flush_deferred_redraw_gate(true, &mut redraw_pending, &mut deferred_redraw));
        assert!(redraw_pending);
        assert!(!deferred_redraw);
    }

    #[test]
    fn plugin_invalidation_redraws_covered_presentable_window_and_defers_non_presentable() {
        // Covered macOS CPU window (occluded=true, can_present=true) with direct-paint ops must redraw!
        assert_eq!(
            plugin_invalidation_action(true, false, true),
            PluginInvalidationAction::RequestRedraw
        );
        // Non-presentable (minimized / off-Space / Metal occluded) non-hibernated window records deferred damage.
        assert_eq!(
            plugin_invalidation_action(false, false, true),
            PluginInvalidationAction::DeferRedraw
        );
        // Hibernated or no direct-paint ops -> ignore.
        assert_eq!(
            plugin_invalidation_action(false, true, true),
            PluginInvalidationAction::Ignore
        );
        assert_eq!(
            plugin_invalidation_action(true, false, false),
            PluginInvalidationAction::Ignore
        );
    }
}
