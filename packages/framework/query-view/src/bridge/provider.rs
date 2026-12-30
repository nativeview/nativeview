//! Declarative [`QueryClientProvider`] wiring [`ErasedQueryClient`], [`EntityStore`], optional
//! [`OutboxDispatcher`], optional [`RealtimeSource`], and centralized `401 Unauthorized` handling
//! into a single reactive scope.

use core::marker::PhantomData;
use core::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::rc::Rc;

use nativeview_query::{
    EntityStore, ErasedQueryClient, OutboxDispatcher, OutboxFlushConfig, RealtimeBridgeConfig,
    RealtimeDecoder, RealtimeSource, Shared, UnauthorizedCallback, UnauthorizedEvent,
    UnauthorizedSource, run_outbox_flusher,
};
use nativeview_reactive::{
    create_child_scope, current_scope_id, current_surface_waker, in_scope, on_cleanup_in_scope,
    provide_context_in_scope, register_drain_hook,
};
use nativeview_view::{ChildTarget, MountCx, View};

use crate::sleep::{SleepHandle, default_sleep_callback};

use super::QueryBridge;
use super::session::{
    UiRemoteClearCallback, UiUnauthorizedCallback, new_unauth_queue, push_unauth_event,
};

struct OutboxProviderConfig {
    dispatcher: Shared<dyn OutboxDispatcher>,
    config: OutboxFlushConfig,
}

struct RealtimeProviderConfig {
    source: Shared<dyn RealtimeSource>,
    decoder: RealtimeDecoder,
    config: RealtimeBridgeConfig,
}

/// Provides an [`ErasedQueryClient`], [`EntityStore`], optional outbox flusher, optional
/// [`nativeview_query::RealtimeBridge`], and zero-polling [`QueryBridge`] to descendant views.
///
/// `children` is a lazy `FnOnce() -> V` closure invoked inside the provider's child scope after
/// [`QueryBridge`] context is installed, so hooks called inside `children` always see the bridge.
pub struct QueryClientProvider<F, V> {
    client: ErasedQueryClient,
    entity_store: Option<EntityStore>,
    outbox: Option<OutboxProviderConfig>,
    realtime: Option<RealtimeProviderConfig>,
    on_unauthorized: Option<UiUnauthorizedCallback>,
    on_remote_clear: Option<UiRemoteClearCallback>,
    auto_reset_on_unauthorized: bool,
    sleep: Option<SleepHandle>,
    ssr_hydration: bool,
    children: F,
    _marker: PhantomData<fn() -> V>,
}

impl<V: View + 'static, F: FnOnce() -> V + 'static> QueryClientProvider<F, V> {
    /// Creates a [`QueryClientProvider`] wrapping lazy `children` with `client`.
    ///
    /// Constructs a default portable [`EntityStore`] sharing `client.clock()` unless overridden
    /// via [`Self::entity_store`]. On browser `wasm32` (`feature = "web-dom"`), automatic `NV0Q`
    /// SSR query hydration is enabled by default; call [`Self::ssr_hydration`] with `false` to opt
    /// out.
    #[inline]
    pub fn new(client: ErasedQueryClient, children: F) -> Self {
        Self {
            client,
            entity_store: None,
            outbox: None,
            realtime: None,
            on_unauthorized: None,
            on_remote_clear: None,
            auto_reset_on_unauthorized: false,
            sleep: None,
            ssr_hydration: true,
            children,
            _marker: PhantomData,
        }
    }

    /// Overrides the provider-scoped [`EntityStore`] (defaults to
    /// `EntityStore::with_clock(client.clock())`).
    #[inline]
    pub fn entity_store(mut self, store: EntityStore) -> Self {
        self.entity_store = Some(store);
        self
    }

    /// Spawns a provider-scoped zero-polling [`run_outbox_flusher`] task backed by `dispatcher`
    /// and `config`, forwarding `401 Unauthorized` responses into [`QueryClientProvider`]'s
    /// centralized unauthorized handler.
    #[inline]
    pub fn outbox_dispatcher(
        mut self,
        dispatcher: Shared<dyn OutboxDispatcher>,
        config: OutboxFlushConfig,
    ) -> Self {
        self.outbox = Some(OutboxProviderConfig { dispatcher, config });
        self
    }

    /// Attaches a [`RealtimeSource`] immediately upon mount, wiring burst tag coalescing,
    /// entity row patches, reconnect catch-up, and `401 Unauthorized` propagation into this
    /// provider.
    #[inline]
    pub fn realtime(
        mut self,
        source: Shared<dyn RealtimeSource>,
        decoder: RealtimeDecoder,
        config: RealtimeBridgeConfig,
    ) -> Self {
        self.realtime = Some(RealtimeProviderConfig {
            source,
            decoder,
            config,
        });
        self
    }

    /// Registers a UI-thread callback invoked at most once per `clear_epoch` whenever any query,
    /// action, outbox dispatch, or realtime stream reports `401 Unauthorized`.
    #[inline]
    pub fn on_unauthorized(mut self, cb: impl Fn(UnauthorizedEvent) + 'static) -> Self {
        self.on_unauthorized = Some(Rc::new(cb));
        self
    }

    /// Registers a UI-thread callback invoked whenever a remote multi-tab sync peer delivers
    /// `ClearAll`, receiving the newly advanced `clear_epoch`.
    ///
    /// Executes AFTER detaching realtime and clearing the provider's [`EntityStore`], and BEFORE
    /// `clear_trigger` and reactive query slots notify so apps can disable auth-gated queries
    /// before mounted hooks re-evaluate.
    #[inline]
    pub fn on_remote_clear(mut self, cb: impl Fn(u64) + 'static) -> Self {
        self.on_remote_clear = Some(Rc::new(cb));
        self
    }

    /// When `true`, automatically calls [`QueryBridge::reset_session`] BEFORE invoking the user's
    /// [`Self::on_unauthorized`] callback so stale session data is wiped immediately on 401.
    #[inline]
    pub fn auto_reset_on_unauthorized(mut self, enabled: bool) -> Self {
        self.auto_reset_on_unauthorized = enabled;
        self
    }

    /// Overrides the exponential retry-backoff and coalescing timer (defaults to
    /// [`nativeview_timer::default_sleep_callback`]).
    #[inline]
    pub fn sleep(mut self, sleep: SleepHandle) -> Self {
        self.sleep = Some(sleep);
        self
    }

    /// Enables or disables automatic browser `NV0Q` SSR query hydration (enabled by default).
    #[inline]
    pub fn ssr_hydration(mut self, enabled: bool) -> Self {
        self.ssr_hydration = enabled;
        self
    }
}

impl<V: View + 'static, F: FnOnce() -> V + 'static> View for QueryClientProvider<F, V> {
    fn mount(self, cx: &mut MountCx<'_>, target: &mut ChildTarget<'_>) {
        let parent_scope = current_scope_id();
        let Some(provider_scope) = create_child_scope(parent_scope) else {
            return;
        };
        let client = self.client;
        let entity_store = self
            .entity_store
            .unwrap_or_else(|| EntityStore::with_clock(client.clock()));
        let outbox_cfg = self.outbox;
        let realtime_cfg = self.realtime;
        let on_unauthorized = self.on_unauthorized;
        let on_remote_clear = self.on_remote_clear;
        let auto_reset_on_unauthorized = self.auto_reset_on_unauthorized;
        let sleep_handle = self
            .sleep
            .unwrap_or_else(|| SleepHandle(default_sleep_callback()));
        let ssr_hydration = self.ssr_hydration;
        let children = self.children;

        in_scope(provider_scope, || {
            let surface_waker = current_surface_waker();
            let pending_unauth = new_unauth_queue();
            let has_pending_unauth = Shared::new(AtomicBool::new(false));
            let pending_remote_clear_epoch = Shared::new(AtomicU64::new(0));
            let register_unauth = on_unauthorized.is_some() || auto_reset_on_unauthorized;

            let bridge = QueryBridge::new_full(
                client.clone(),
                entity_store.clone(),
                provider_scope,
                surface_waker.clone(),
                sleep_handle.clone(),
                pending_unauth.clone(),
                Shared::clone(&has_pending_unauth),
                Shared::clone(&pending_remote_clear_epoch),
                on_unauthorized,
                on_remote_clear,
                auto_reset_on_unauthorized,
            );
            bridge.self_value.set(Some(bridge.clone()));

            let waker_for_query = surface_waker.clone();
            let wake_token = client.set_wake_callback(Shared::new(move || {
                waker_for_query.wake();
            }));

            let remote_clear_token = {
                let pending = pending_remote_clear_epoch;
                let w = surface_waker.clone();
                client.set_remote_clear_callback(Shared::new(move |epoch| {
                    pending.fetch_max(epoch, Ordering::AcqRel);
                    w.wake();
                }))
            };

            let waker_for_entities = surface_waker.clone();
            let entity_wake_token = entity_store.set_wake_callback(Shared::new(move || {
                waker_for_entities.wake();
            }));

            let unauth_token = register_unauth.then(|| {
                let q = pending_unauth;
                let flag = has_pending_unauth;
                let w = surface_waker.clone();
                client.set_unauthorized_callback(Shared::new(move |ev| {
                    push_unauth_event(&q, ev);
                    flag.store(true, Ordering::Release);
                    w.wake();
                }))
            });

            if let Some(rt_cfg) = realtime_cfg {
                let _ = bridge.attach_realtime(rt_cfg.source, rt_cfg.decoder, rt_cfg.config);
            }

            if let Some(ob_cfg) = outbox_cfg {
                let client_for_outbox = client.clone();
                let store_for_cb = entity_store.clone();
                let outbox_unauth_cb: UnauthorizedCallback = Shared::new(move |ev| {
                    if store_for_cb.clear_epoch() == ev.clear_epoch {
                        let _ = client_for_outbox.notify_unauthorized(
                            UnauthorizedSource::Outbox,
                            client_for_outbox.clear_epoch(),
                        );
                    }
                });
                let store_for_flusher = entity_store.clone();
                if let Some(task) = bridge.spawn_in_provider(async move {
                    run_outbox_flusher(
                        store_for_flusher,
                        ob_cfg.dispatcher,
                        sleep_handle,
                        ob_cfg.config,
                        Some(outbox_unauth_cb),
                    )
                    .await;
                }) {
                    bridge.set_outbox_flusher_task(task);
                }
            }

            let bridge_for_hook = bridge.clone();
            let _ = register_drain_hook(provider_scope, move || {
                let _ = bridge_for_hook.flush_dirty_slots();
            });

            let ssr_guard =
                ssr_hydration.then(|| crate::ssr_hydrate::attach_ssr_query_hydration(&client));

            let bridge_for_drop = bridge.clone();
            let client_for_drop = client.clone();
            let entities_for_drop = entity_store.clone();
            on_cleanup_in_scope(provider_scope, move || {
                // Detaches SSR hydration (a no-op guard off the web DOM) when the provider unmounts.
                let _detach_ssr_hydration = ssr_guard;
                let _ = bridge_for_drop.self_value.try_write(|slot| *slot = None);
                bridge_for_drop.mark_unmounted();
                client_for_drop.clear_wake_callback(wake_token);
                client_for_drop.clear_remote_clear_callback(remote_clear_token);
                entities_for_drop.clear_wake_callback(entity_wake_token);
                if let Some(tok) = unauth_token {
                    client_for_drop.clear_unauthorized_callback(tok);
                }
            });

            provide_context_in_scope(provider_scope, bridge);
            (children)().mount(cx, target);
        });
    }
}

/// Report configuration errors through the nearest native error boundary. Infallible hooks
/// still need an inert handle while the faulted subtree unwinds (including abort-only WASM).
#[cold]
pub(super) fn missing_provider() -> QueryBridge {
    use nativeview_query::{ManualClock, QueryClientConfig, erased_query_client_with_clock};
    use nativeview_rpc::{BoxFuture, RawCall, RawReply, Transport, TransportError};

    const MISSING: &str = "nativeview-query-view hooks must be called inside a QueryClientProvider";
    struct MissingProvider;
    impl Transport for MissingProvider {
        fn call_raw<'a>(&'a self, _: RawCall) -> BoxFuture<'a, Result<RawReply, TransportError>> {
            Box::pin(std::future::ready(Err(TransportError::new(MISSING))))
        }
    }

    nativeview_reactive::throw_ui_error(MISSING);
    let scope = current_scope_id();
    let client = erased_query_client_with_clock(
        MissingProvider,
        Shared::new(ManualClock::new(0)),
        QueryClientConfig::default(),
    );
    let entities = EntityStore::with_clock(client.clock());
    let bridge = QueryBridge::new_full(
        client,
        entities,
        scope,
        current_surface_waker(),
        SleepHandle(default_sleep_callback()),
        new_unauth_queue(),
        Shared::new(AtomicBool::new(false)),
        Shared::new(AtomicU64::new(0)),
        None,
        None,
        false,
    );
    bridge.self_value.set(Some(bridge.clone()));
    bridge.mark_unmounted();
    provide_context_in_scope(scope, bridge.clone());
    bridge
}
