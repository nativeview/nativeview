//! Typed [`SystemEnvEvent`] callbacks over a `WebSystemEnvHost` event subscription, for hosts
//! without a Direct-FFI event queue (standalone shells, docs sites).

use core::ffi::c_void;

use nativeview_abi::{HostServiceId, NvDirectEventSink, NvModStatus, SurfaceToken};
use nativeview_hybrid_web::EventSubscription;
use nativeview_system_env::{
    decode_locale_changed_event, SystemEnvEvent, ThemeSnapshot, EVENT_LOCALE_CHANGED, EVENT_THEME_CHANGED,
    NV_MOD_SYSTEM_ENV_SERVICE_ID,
};

use crate::WebSystemEnvHost;

type Observer = Box<dyn Fn(SystemEnvEvent)>;

/// Delivers events to its callback until dropped.
#[must_use = "dropping the observation stops the callbacks"]
pub struct SystemEnvObservation {
    // Field order: the subscription (holding a pointer to `_observer`) drops first.
    _subscription: EventSubscription,
    _observer: Box<Observer>,
}

/// Calls `observer` with every theme / locale change of the browser host.
pub fn observe(observer: impl Fn(SystemEnvEvent) + 'static) -> Result<SystemEnvObservation, NvModStatus> {
    let observer: Box<Observer> = Box::new(Box::new(observer));
    let sink = NvDirectEventSink { sink_ctx: core::ptr::from_ref(&*observer).cast_mut().cast(), emit_fn: Some(deliver) };
    Ok(SystemEnvObservation { _subscription: WebSystemEnvHost::subscribe(sink, SurfaceToken::NULL)?, _observer: observer })
}

unsafe extern "C" fn deliver(
    ctx: *mut c_void,
    _target: SurfaceToken,
    service_id: HostServiceId,
    event_id: u32,
    _flags: u32,
    ptr: *const u8,
    len: usize,
) -> i32 {
    if service_id != NV_MOD_SYSTEM_ENV_SERVICE_ID || ptr.is_null() {
        return NvModStatus::InvalidArg.as_i32();
    }
    // SAFETY: the emitter keeps `(ptr, len)` readable for this call.
    let bytes = unsafe { core::slice::from_raw_parts(ptr, len) };
    let event = match event_id {
        EVENT_THEME_CHANGED => ThemeSnapshot::from_repr_c_bytes(bytes).ok().map(SystemEnvEvent::ThemeChanged),
        EVENT_LOCALE_CHANGED => decode_locale_changed_event(bytes).ok().map(SystemEnvEvent::LocaleChanged),
        _ => return NvModStatus::NotFound.as_i32(),
    };
    let Some(event) = event else { return NvModStatus::Codec.as_i32() };
    // SAFETY: `ctx` is the observer boxed in a live `SystemEnvObservation`; its subscription is
    // removed before the box drops.
    unsafe { (*ctx.cast_const().cast::<Observer>())(event) };
    NvModStatus::Ok.as_i32()
}
