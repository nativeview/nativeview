//! [`InProcessApp`]: a [`RuntimeApp`] of the host's own binary with its host bindings, the
//! counterpart of [`super::ManagedHotApp`] for apps that are not a loaded library.

use std::sync::Arc;

use nativeview_abi::{SurfaceId, SurfaceToken};
use nativeview_engine::{RuntimeApp, WakeBridge};

use super::{CoreHostServices, HostBindingState};

/// Holds an in-process [`RuntimeApp`] together with everything it borrows from its host: the wake
/// bridge of its async work and the slot and direct host interfaces.
pub struct InProcessApp<A: RuntimeApp> {
    // `Option` so `Drop` can end the app while `bindings` and `wake` still live: the app must
    // never observe a dangling `env_ctx` or `host_ctx`.
    app: Option<A>,
    surface_id: SurfaceId,
    wake: Arc<WakeBridge>,
    bindings: HostBindingState,
}

impl<A: RuntimeApp> InProcessApp<A> {
    /// Takes `app` over for the surface `surface_id` and routes its async wakes to
    /// [`Self::set_wake`].
    pub fn new(mut app: A, surface_id: SurfaceId) -> Self {
        let wake = Arc::new(WakeBridge::new());
        if app.install_wake_bridge(Arc::clone(&wake)) {
            wake.trigger();
        }
        Self {
            app: Some(app),
            surface_id,
            wake,
            bindings: HostBindingState::default(),
        }
    }

    /// Borrows the app.
    pub fn app(&self) -> &A {
        self.app.as_ref().expect("InProcessApp app live until drop")
    }

    /// Mutably borrows the app.
    pub fn app_mut(&mut self) -> &mut A {
        self.app.as_mut().expect("InProcessApp app live until drop")
    }

    /// Assigns the surface the app is bound to. Takes effect with the next
    /// [`Self::bind_host_services`].
    pub fn set_surface_id(&mut self, surface_id: SurfaceId) {
        self.surface_id = surface_id;
    }

    /// Installs what wakes the host loop when async work of the app is ready.
    pub fn set_wake(&self, wake: Arc<dyn Fn() + Send + Sync>) {
        self.wake.set_sink(wake);
    }

    /// Binds both host interfaces of the app to `services`, or unbinds them with `None`.
    pub fn bind_host_services(&mut self, services: Option<Arc<CoreHostServices>>) -> bool {
        let attaching = services.is_some();
        let bound = self.bindings.bind(
            self.surface_id,
            services,
            self.app.as_mut(),
            |app, callbacks, env| {
                if let (Some(callbacks), Some(env)) = (callbacks, env) {
                    app.bind_host(Some(callbacks));
                    app.bind_direct_host(Some(env));
                } else {
                    app.bind_direct_host(None);
                    app.bind_host(None);
                }
                true
            },
        );
        if attaching && bound {
            let _ = self.drain_direct_host_events();
        }
        bound
    }

    /// Runs the async work that is ready. Returns `true` when a render should follow.
    pub fn poll_async_work(&mut self) -> bool {
        let _ = self.wake.take_pending();
        self.app_mut().poll_async_work()
    }

    /// Delivers queued Direct-FFI completions and events. Returns `true` when a render should
    /// follow.
    pub fn drain_direct_host_events(&mut self) -> bool {
        self.bindings.drain_direct(
            self.app.as_mut(),
            RuntimeApp::dispatch_direct_completion,
            RuntimeApp::dispatch_direct_event,
        )
    }

    /// The owner tag of the app's host slots (`0` if unbound).
    pub fn host_owner_tag(&self) -> u64 {
        self.bindings.owner_tag()
    }

    /// The token of the app's direct binding (`SurfaceToken::NULL` if unbound).
    pub fn direct_surface_token(&self) -> SurfaceToken {
        self.bindings.surface_token()
    }
}

impl<A: RuntimeApp> Drop for InProcessApp<A> {
    fn drop(&mut self) {
        self.bindings.deactivate_direct();
        if let Some(app) = self.app.as_mut() {
            app.bind_direct_host(None);
            app.bind_host(None);
        }
        self.app.take();
        self.bindings.take_and_discard();
        self.wake.clear_sink();
    }
}
