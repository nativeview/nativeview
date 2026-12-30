//! The [`NvApp`] contract `export_nv_app!` exports over the modular C ABI.

use nativeview_abi::{
    FrameId, HostServiceId, NvDirectHostEnv, NvGestureDisposition, NvHostCallbacks,
    NvIntrinsicSize, NvPropsRef, NvSizeConstraints, SurfaceId, ValidatedEvents,
};

use crate::ext::frame::TickDemand;

/// C-ABI exportable application contract wrapped by `export_nv_app!` for `cdylib` modules.
pub trait NvApp: Sized + 'static {
    /// Creates a new application instance bound to `surface_id`.
    fn create(surface_id: SurfaceId) -> Self;

    /// Renders pending mutations into a binary `nativeview_abi::CommandBuffer` slice valid until the next call.
    fn render(&mut self, frame_id: FrameId) -> &[u8];

    /// Processes an ingress-validated event batch (`ValidatedEvents`); returns `true` if re-render is needed.
    fn dispatch_events(&mut self, events: ValidatedEvents<'_>) -> bool;

    /// Takes the close request of the last [`Self::dispatch_events`]: an `Escape` / `GoBack` key
    /// down no listener consumed, which the runtime routes to the topmost escapable overlay
    /// ([INV:close-request-single-path]).
    fn take_close_request(&mut self) -> bool {
        false
    }

    /// Takes the [`nativeview_abi::KeyOutcome`] of the last `KeyDown` of [`Self::dispatch_events`]
    /// (`Unconsumed` makes it eligible for post-dispatch runtime `DefaultAction`s).
    fn take_key_outcome(&mut self) -> nativeview_abi::KeyOutcome {
        nativeview_abi::KeyOutcome::Consumed
    }

    /// Takes and clears whether any listener called `prevent_default()` during [`Self::dispatch_events`].
    fn take_default_prevented(&mut self) -> bool {
        false
    }

    /// Supplies the resolved gesture settings of the hosting surface on attachment and OS changes.
    fn set_gesture_settings(&mut self, _settings: nativeview_abi::NvGestureSettings) {}

    /// Drains the W3C pointer capture requests listeners made during the last
    /// [`Self::dispatch_events`] (see `crate::RuntimeApp::drain_pointer_capture_requests`;
    /// `export_nv_app!` carries them over `NvPointerApi`).
    fn drain_pointer_capture_requests(
        &mut self,
        _sink: &mut dyn FnMut(crate::tracker::PointerCaptureRequest),
    ) {
    }

    /// Runs what the app scheduled up to frame-clock `now_ms` (a surface-local gesture engine's
    /// long-press and double-tap deadlines); returns `true` when a render must follow. Hosts
    /// call it on the frame [`Self::tick_demand`] asked for (`export_nv_app!` carries both over
    /// `NvFrameApi`).
    fn tick(&mut self, _now_ms: u64) -> bool {
        false
    }

    /// The frame the app needs next at frame-clock `now_ms`, running nothing (`Idle`: none).
    fn tick_demand(&self, _now_ms: u64) -> TickDemand {
        TickDemand::Idle
    }

    /// Registers the frame tick hooks that drive this app's own state (e.g. its animation
    /// drivers) on the surface runtime, once after the app is attached and before its first
    /// render. The runtime removes them before it destroys or hot-swaps the app
    /// (`export_nv_app!` carries this over `NvTickHooksApi`).
    fn install_tick_hooks(&mut self, _hooks: &mut super::tick_hooks::TickHookRegistrar<'_>) {}

    /// Polls the app's async tasks (timers, fetches) against `waker`, which a task woken later
    /// fires to request a frame. Returns `true` when work became ready and a render must follow.
    fn poll_work(&mut self, _waker: &core::task::Waker) -> bool {
        false
    }

    /// Delivers an OS memory-pressure level onto the UI owner thread so in-surface caches (such
    /// as keep-alive route slots) can dehydrate or trim cleanly.
    fn notify_memory_pressure(&mut self, _level: nativeview_abi::MemoryPressureLevel) {}

    /// Synchronizes an in-process host's active text measurer (type-erased `Arc<dyn TextMeasurer>`).
    fn set_host_text_measurer(&mut self, _measurer: Option<crate::HostTextMeasurer>) {}

    /// Intrinsic size measurement for embedded hosts (RN Yoga, Flutter RenderBox, SwiftUI, Compose).
    fn measure(&mut self, constraints: NvSizeConstraints) -> NvIntrinsicSize {
        super::default_measure_constraints(constraints)
    }

    /// Synchronous hit-test / gesture disposition query across framework boundaries.
    fn hit_test(&mut self, _x: f32, _y: f32, _pointer_phase: u8) -> NvGestureDisposition {
        NvGestureDisposition::PassThrough
    }

    /// Applies host-supplied direct typed props (`NvPropsRef`); returns `true` if re-render is needed.
    fn set_props(&mut self, _props: NvPropsRef<'_>) -> bool {
        false
    }

    /// Drains component-emitted outbound events as an ingress-validated zero-copy batch.
    fn drain_emitted_events(&mut self) -> ValidatedEvents<'_> {
        ValidatedEvents::EMPTY
    }

    /// Applies a Tier-1 hot-reload patch, decoded from the `NV_HOT_PATCH` bytes the host passed to
    /// `NvDevApi::apply_hot_patch`.
    fn apply_hot_patch(&mut self, _patch: &crate::HotPatchMsg) -> bool {
        false
    }

    /// Serializes state for preservation across a Tier-2 `cdylib` hot-swap.
    fn snapshot_state(&mut self) -> &[u8] {
        &[]
    }

    /// Restores previously snapshotted state after a Tier-2 `cdylib` hot-swap.
    fn restore_state(&mut self, _state: &[u8]) {}

    /// Answers a question of DevTools in the host (`NvInspectApi::inspect`). An app around a
    /// `ReactiveRuntimeApp` forwards this to it, like [`Self::apply_hot_patch`]; the empty default
    /// leaves DevTools without components, places and reactivity.
    fn inspect(&self, _query: &[u8]) -> Vec<u8> {
        Vec::new()
    }

    /// Binds host-provided binary capability callbacks (`NV_IFACE_HOST = 5`).
    /// Passing `None` unbinds any previously attached host callbacks.
    fn bind_host(&mut self, _callbacks: Option<NvHostCallbacks>) {}

    /// Dispatches a host-event payload buffer across `NV_IFACE_HOST = 5`.
    /// Returns `true` if the surface should re-render.
    fn dispatch_host_events(&mut self, _batch: &[u8]) -> bool {
        false
    }

    /// Binds or unbinds the non-reloaded `NV_IFACE_DIRECT_HOST = 6` direct host environment.
    fn bind_direct_host(&mut self, _env: Option<NvDirectHostEnv>) {}

    /// Dispatches one completed direct-FFI async reply on the owner thread.
    fn dispatch_direct_completion(
        &mut self,
        _local_req_id: u64,
        _status: i32,
        _payload: &[u8],
    ) -> bool {
        false
    }

    /// Dispatches one direct-FFI push event on the owner thread.
    fn dispatch_direct_event(
        &mut self,
        _service_id: HostServiceId,
        _event_id: u32,
        _flags: u32,
        _payload: &[u8],
    ) -> bool {
        false
    }

    /// Updates the host's ambient OS [`nativeview_abi::ColorScheme`] (`Light` / `Dark`).
    /// Returns `true` when the active color scheme changed and a re-render should follow.
    fn set_color_scheme(&mut self, _scheme: nativeview_abi::ColorScheme) -> bool {
        false
    }

    /// Updates the host's display scale factor (DPR).
    /// Returns `true` when the active scale factor changed and a re-render should follow.
    fn set_scale_factor(&mut self, _dpr: f32) -> bool {
        false
    }
}
