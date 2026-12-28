//! Motion's frame tick hooks for native hosts: [`install_tick_hooks`] registers
//! [`DeclarativeMotionTickHook`] (transitions, `@keyframes`, `@starting-style`, presence exits,
//! layout and shared-element projection) and [`MotionValueTickHook`] (motion values, `.drag`,
//! `Timeline`) from the app's own image, so they drive the app's statics: its presence-exit
//! registry and its [`MotionValues`] arena.

use nativeview_abi::{NvCommitView, NvRuntimeStatus};
use nativeview_engine::{
    AppTickHook, FrameTickHook, ParamOverrideSink, PublishOverrideSink, TickDemand,
    TickHookRegistrar, TickHookWaker, TickPriority,
};

use crate::declarative::{DeclarativeMotionHandle, DeclarativeMotionTickHook};
use crate::value::{MotionValueTickHook, MotionValues};

/// Registers motion's tick hooks for one surface from `NvApp::install_tick_hooks`, driving
/// `values` (use one arena per surface; [`MotionValues::global`] for a single-surface app).
/// Returns the declarative hook's handle (shared-element scrub / release commands, enter / exit
/// triggers).
///
/// ```rust,ignore
/// impl NvApp for MyApp {
///     fn install_tick_hooks(&mut self, hooks: &mut TickHookRegistrar<'_>) {
///         let _ = nativeview_motion::install_tick_hooks(hooks, MotionValues::global());
///     }
///     // ...
/// }
/// ```
pub fn install_tick_hooks(
    hooks: &mut TickHookRegistrar<'_>,
    values: MotionValues,
) -> Result<DeclarativeMotionHandle, NvRuntimeStatus> {
    let declarative = Box::new(DeclarativeMotionTickHook::with_motion_values(values));
    let handle = declarative.handle();
    hooks.add(declarative)?;
    hooks.add(Box::new(MotionValueTickHook::new(values)))?;
    Ok(handle)
}

impl AppTickHook for MotionValueTickHook {
    const PRIORITY: TickPriority = Self::PRIORITY;

    #[inline]
    fn demand(&self) -> TickDemand {
        FrameTickHook::demand(self)
    }

    /// Drops the bindings of removed nodes (the C ABI has no store to check liveness in `tick`).
    unsafe fn on_commit(&mut self, commit: &NvCommitView) -> TickDemand {
        if commit.removed_count > 0 && !commit.removed.is_null() {
            // SAFETY: The runtime passes `removed_count` readable ids for this call.
            let removed = unsafe { core::slice::from_raw_parts(commit.removed, commit.removed_count as usize) };
            let values = self.values();
            if values.with_arena_ref(|a| {
                a.bindings().iter().any(|b| removed.contains(&b.node))
                    || a.param_bindings().iter().any(|b| removed.contains(&b.node))
            }) {
                values.with_arena(|a| a.retain_bound_nodes(|n| !removed.contains(&n)));
            }
        }
        FrameTickHook::demand(self)
    }

    #[inline]
    fn tick(&mut self, dt_s: f32, _now_ms: u64) -> TickDemand {
        self.advance(dt_s, |_| true)
    }

    #[inline]
    fn set_reduced_motion(&mut self, reduced: bool) -> TickDemand {
        FrameTickHook::set_reduced_motion(self, reduced)
    }

    #[inline]
    fn has_publish_overrides(&self) -> bool {
        FrameTickHook::has_publish_overrides(self)
    }

    #[inline]
    fn take_publish_dirty(&mut self) -> bool {
        FrameTickHook::take_publish_dirty(self)
    }

    fn collect_publish_overrides(&mut self, out: &mut PublishOverrideSink<'_>) {
        let values = self.values();
        let scratch = self.scratch_mut();
        values.with_arena(|a| {
            a.for_each_override(|ov| out.emit(&ov));
            a.drain_released(scratch);
        });
        out.drain(scratch);
    }

    fn collect_param_overrides(&mut self, out: &mut ParamOverrideSink<'_>) {
        self.values().with_arena_ref(|a| {
            a.for_each_param_override(|ov| out.push(ov));
        });
    }

    #[inline]
    fn on_scene_reset(&mut self) {
        FrameTickHook::on_scene_reset(self);
    }

    fn bind_waker(&mut self, waker: TickHookWaker) {
        self.bind_driver(waker.into());
    }
}
