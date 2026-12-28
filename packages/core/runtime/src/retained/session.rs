//! Shared retained-host session primitives ([`RetainedSession`], [`RetainedFrameClock`],
//! [`dispatch_with_close_request`], and [`classify_unconsumed_key`]) reused across
//! `nativeview-backend-skia-desktop` and `nativeview-tui-app` without coupling either to winit, GPU,
//! AccessKit, or terminal I/O.

use std::sync::Arc;

use nativeview_abi::{
    DispatchResult, EventBatchBuf, FocusMove, FrameId, InteractionEvent, KeyOutcome, TimestampUs,
    ValidatedEvents, CLOSE_KEY_ESCAPE,
};
use nativeview_engine::ext::vsync::{TimerVsyncPacer, VsyncPacer};
use nativeview_layout::{LaidOutScene, StoreLayoutEngine};

use super::CoreHostServices;
#[cfg(all(feature = "wire", not(target_arch = "wasm32")))]
use super::HotReloadClient;

/// Default unconsumed keyboard action classified from a W3C `KeyboardEvent.key` string.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RetainedKeyDirective {
    /// Unconsumed `Escape` with no open overlay/dialog target (shell may quit or dismiss).
    EscapeExit,
    /// Unconsumed `Tab` / `Shift+Tab` focus traversal direction.
    TraverseFocus(FocusMove),
    /// Unconsumed keyboard scroll delta in logical lines (`< 0` up, `> 0` down).
    ScrollLines(i32),
    /// No default host action.
    None,
}

/// Classifies the default retained-host action for an unconsumed W3C `key` press.
///
/// Honors `[INV:close-request-single-path]` by checking `CLOSE_KEY_ESCAPE` against whether an
/// overlay/close-request target was open prior to dispatch.
#[inline]
pub fn classify_unconsumed_key(
    key: &str,
    shift: bool,
    had_open_overlay: bool,
    page_lines: i32,
) -> RetainedKeyDirective {
    if key == CLOSE_KEY_ESCAPE && !had_open_overlay {
        return RetainedKeyDirective::EscapeExit;
    }
    if key == "Tab" {
        return RetainedKeyDirective::TraverseFocus(if shift {
            FocusMove::Prev
        } else {
            FocusMove::Next
        });
    }
    match key {
        "PageDown" => RetainedKeyDirective::ScrollLines(page_lines.max(1)),
        "PageUp" => RetainedKeyDirective::ScrollLines(-(page_lines.max(1))),
        "ArrowDown" => RetainedKeyDirective::ScrollLines(1),
        "ArrowUp" => RetainedKeyDirective::ScrollLines(-1),
        _ => RetainedKeyDirective::None,
    }
}

/// Routes `events` through `scene`'s canonical close-request funnel
/// (`[INV:close-request-single-path]`), invoking `dispatch` with each validated slice and
/// returning `(dirty, combined_key_outcome)` (preserving [`KeyOutcome::DefaultPrevented`] if any
/// `KeyDown` slice prevented default, and [`KeyOutcome::Consumed`] when no `KeyDown` was present).
pub fn dispatch_with_close_request<L: StoreLayoutEngine>(
    scene: &LaidOutScene<L>,
    events: ValidatedEvents<'_>,
    close_buf: &mut EventBatchBuf,
    mut dispatch: impl FnMut(ValidatedEvents<'_>) -> (bool, bool, KeyOutcome),
) -> (bool, KeyOutcome) {
    let mut saw_key_down = false;
    let mut any_prevented = false;
    let mut last_outcome = KeyOutcome::Consumed;
    let dirty = scene.dispatch_routing_close_request(events, close_buf, |part| {
        let (d, close, key_outcome) = dispatch(part);
        if part
            .iter()
            .any(|e| e.interaction() == Some(InteractionEvent::KeyDown))
        {
            saw_key_down = true;
            if key_outcome == KeyOutcome::DefaultPrevented {
                any_prevented = true;
            }
            last_outcome = key_outcome;
        }
        DispatchResult::from_parts(d, close, key_outcome)
    });
    let outcome = if !saw_key_down {
        KeyOutcome::Consumed
    } else if any_prevented {
        KeyOutcome::DefaultPrevented
    } else {
        last_outcome
    };
    (dirty, outcome)
}

/// Frame pacing clock over [`TimerVsyncPacer`] tracking monotonic [`FrameId`] and due deadlines.
pub struct RetainedFrameClock {
    pacer: TimerVsyncPacer,
    frame_id: FrameId,
    last_frame_us: Option<TimestampUs>,
}

impl RetainedFrameClock {
    /// Creates a new active frame clock targeting `refresh_rate_millihertz` (e.g. `30_000` = 30 Hz).
    pub fn new(refresh_rate_millihertz: u32) -> Self {
        let mut pacer = TimerVsyncPacer::new(refresh_rate_millihertz);
        pacer.set_active(true);
        Self {
            pacer,
            frame_id: FrameId(0),
            last_frame_us: None,
        }
    }

    /// Returns `true` if a dirty frame is ready to render at monotonic timestamp `now_us`.
    #[inline]
    pub fn is_frame_due(&self, now_us: u64) -> bool {
        self.last_frame_us.is_none()
            || self
                .pacer
                .next_deadline_us(self.last_frame_us.map(TimestampUs::raw), now_us)
                .is_none_or(|deadline| now_us >= deadline)
    }

    /// Advances the frame counter and records `now_us` as the last rendered timestamp.
    #[inline]
    pub fn next_frame(&mut self, now_us: u64) -> FrameId {
        self.frame_id = self.frame_id.next();
        self.last_frame_us = Some(TimestampUs(now_us));
        self.frame_id
    }

    /// Returns the recommended poll wait in milliseconds before the next frame deadline.
    #[inline]
    pub fn next_poll_ms(&self, now_us: u64, dirty: bool, idle_ms: i32) -> i32 {
        if !dirty {
            return idle_ms;
        }
        self.pacer
            .next_deadline_us(self.last_frame_us.map(TimestampUs::raw), now_us)
            .map_or(16, |d| ((d.saturating_sub(now_us)) / 1000).clamp(1, 33) as i32)
    }
}

/// Shared retained-host session state bundling [`CoreHostServices`], [`RetainedFrameClock`],
/// reusable event scratch buffers, and an optional [`HotReloadClient`].
pub struct RetainedSession {
    services: Arc<CoreHostServices>,
    clock: RetainedFrameClock,
    /// Reusable primary event dispatch buffer.
    pub events_buf: EventBatchBuf,
    /// Reusable close-request routing scratch buffer.
    pub close_buf: EventBatchBuf,
    #[cfg(all(feature = "wire", not(target_arch = "wasm32")))]
    hot_reload: Option<HotReloadClient>,
}

impl RetainedSession {
    /// Creates a new [`RetainedSession`] with `refresh_rate_millihertz` pacing and empty host services.
    pub fn new(refresh_rate_millihertz: u32) -> Self {
        Self {
            services: CoreHostServices::new(),
            clock: RetainedFrameClock::new(refresh_rate_millihertz),
            events_buf: EventBatchBuf::new(),
            close_buf: EventBatchBuf::new(),
            #[cfg(all(feature = "wire", not(target_arch = "wasm32")))]
            hot_reload: None,
        }
    }

    /// Attaches a [`HotReloadClient`] subscribing to `ws_url` as `client_kind`.
    #[cfg(all(feature = "wire", not(target_arch = "wasm32")))]
    pub fn connect_hot_reload<F>(&mut self, ws_url: String, client_kind: impl Into<String>, on_wake: F)
    where
        F: Fn() + Send + 'static,
    {
        self.hot_reload = Some(HotReloadClient::spawn(ws_url, client_kind, on_wake));
    }

    /// Returns the shared [`CoreHostServices`].
    #[inline]
    pub fn services(&self) -> &Arc<CoreHostServices> {
        &self.services
    }

    /// Returns the frame pacing clock.
    #[inline]
    pub fn clock(&self) -> &RetainedFrameClock {
        &self.clock
    }

    /// Returns mutable access to the frame pacing clock.
    #[inline]
    pub fn clock_mut(&mut self) -> &mut RetainedFrameClock {
        &mut self.clock
    }

    /// Returns the attached [`HotReloadClient`], if any.
    #[cfg(all(feature = "wire", not(target_arch = "wasm32")))]
    #[inline]
    pub fn hot_reload(&self) -> Option<&HotReloadClient> {
        self.hot_reload.as_ref()
    }

    /// Returns `true` when an unread `HotPatchMsg` is buffered in the attached hot-reload client.
    #[inline]
    pub fn has_pending_hot_reload(&self) -> bool {
        #[cfg(all(feature = "wire", not(target_arch = "wasm32")))]
        {
            self.hot_reload
                .as_ref()
                .is_some_and(|ws| !ws.receiver().is_empty())
        }
        #[cfg(not(all(feature = "wire", not(target_arch = "wasm32"))))]
        {
            false
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use nativeview_abi::{KeyEventInput, NodeId, SurfaceId, TimestampUs};
    use nativeview_layout::TaffyStoreLayout;

    #[test]
    fn dispatch_with_close_request_preserves_default_prevented_across_slices() {
        let scene = LaidOutScene::new(TaffyStoreLayout::new());
        let mut batch = EventBatchBuf::new();
        batch.push_key_down(KeyEventInput {
            surface: SurfaceId::ROOT,
            node: NodeId::ROOT,
            timestamp: TimestampUs(1),
            key: CLOSE_KEY_ESCAPE,
            code: CLOSE_KEY_ESCAPE,
            flags: nativeview_abi::EventFlags::EMPTY,
            key_code: 0,
        });
        batch.push_key_down(KeyEventInput {
            surface: SurfaceId::ROOT,
            node: NodeId::ROOT,
            timestamp: TimestampUs(2),
            key: "a",
            code: "KeyA",
            flags: nativeview_abi::EventFlags::EMPTY,
            key_code: 0,
        });
        let mut close_buf = EventBatchBuf::new();
        let mut call = 0usize;
        let (dirty, outcome) =
            dispatch_with_close_request(&scene, batch.as_validated(), &mut close_buf, |_| {
            call += 1;
            if call == 1 {
                (true, false, KeyOutcome::DefaultPrevented)
            } else {
                (false, false, KeyOutcome::Unconsumed)
            }
        });
        assert!(dirty);
        assert_eq!(outcome, KeyOutcome::DefaultPrevented);
    }
}
