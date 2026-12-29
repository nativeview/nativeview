//! Keep the module in charge of its app-specific state while sharing the web runtime.

use nativeview_abi::{
    EventBatchBuf, FrameId, HostServiceId, NvDirectHostEnv, NvHostCallbacks, NvPropsRef, SurfaceId,
    ValidatedEvents,
};
use nativeview_app::ReactiveRuntimeApp;
use nativeview_backend_web::{WebBackend, WebTableRegistry};
use nativeview_backend_web_runtime::session_app::ReactiveWebOwner;
use nativeview_backend_web_runtime::{ReactiveWebApp, WebAppSession, WebSessionApp};
use nativeview_engine::{BackendApplyStats, BackendError, NvApp, Viewport};

use crate::WebAppDescriptor;

type FrameCommit = Result<(u64, BackendApplyStats), BackendError>;

/// The hooks an in-process reactive module provides in addition to the portable [`NvApp`] API.
pub(super) struct ModuleHooks<M> {
    pub runtime: fn(&M) -> &ReactiveRuntimeApp,
    pub runtime_mut: fn(&mut M) -> &mut ReactiveRuntimeApp,
    pub commit: fn(&mut M, FrameId, &mut WebBackend) -> FrameCommit,
    pub bind_direct: fn(&mut M, Option<NvDirectHostEnv>) -> bool,
    pub restore: fn(&mut M, &[u8]) -> bool,
    pub register: fn(&mut WebTableRegistry),
}

pub(super) trait WebModule: NvApp {
    const WEB: ModuleHooks<Self>;

    fn create_web(surface: SurfaceId) -> Self {
        Self::create(surface)
    }
}

pub(super) struct Module<M>(pub(super) M);

impl<M: WebModule> ReactiveWebOwner for Module<M> {
    fn runtime(&self) -> &ReactiveRuntimeApp {
        (M::WEB.runtime)(&self.0)
    }
    fn runtime_mut(&mut self) -> &mut ReactiveRuntimeApp {
        (M::WEB.runtime_mut)(&mut self.0)
    }
    fn input(&mut self, batch: ValidatedEvents<'_>) -> bool {
        self.0.dispatch_events(batch)
    }
    fn commit(
        &mut self,
        frame: FrameId,
        backend: &mut WebBackend,
        _: Option<EventBatchBuf>,
    ) -> FrameCommit {
        // Modules consume viewport events before mount and install their own first-frame state.
        (M::WEB.commit)(&mut self.0, frame, backend)
    }
    fn host_callbacks(&mut self, callbacks: Option<NvHostCallbacks>) {
        self.0.bind_host(callbacks);
    }
    fn host_events(&mut self, batch: &[u8]) -> bool {
        self.0.dispatch_host_events(batch)
    }
    fn direct_binding(&mut self, env: Option<NvDirectHostEnv>) -> bool {
        (M::WEB.bind_direct)(&mut self.0, env)
    }
    fn direct_completion(&mut self, id: u64, status: i32, payload: &[u8]) -> bool {
        self.0.dispatch_direct_completion(id, status, payload)
    }
    fn direct_event(
        &mut self,
        service: HostServiceId,
        event: u32,
        flags: u32,
        payload: &[u8],
    ) -> bool {
        self.0.dispatch_direct_event(service, event, flags, payload)
    }
    fn apply_props(&mut self, props: NvPropsRef<'_>) -> bool {
        self.0.set_props(props)
    }
    fn snapshot(&mut self, _: bool) -> &[u8] {
        self.0.snapshot_state()
    }
    fn restore(&mut self, bytes: &[u8]) -> bool {
        (M::WEB.restore)(&mut self.0, bytes)
    }
}

pub(super) fn session<M: WebModule>(
    descriptor: WebAppDescriptor,
    sid: SurfaceId,
    backend: WebBackend,
    vp: Viewport,
    state: Option<&[u8]>,
) -> (WebAppSession, bool) {
    let create = |surface| Module(M::create_web(surface));
    let mut app = ReactiveWebApp::new(create(sid), M::WEB.register)
        .with_backend_setup(crate::install_input_systems)
        .with_persistence(descriptor.slug, descriptor.schema_version, create);
    let restored = state.is_some_and(|bytes| app.try_restore_state(bytes));
    (
        WebAppSession::with_app(sid, Box::new(app), backend, vp),
        restored,
    )
}
