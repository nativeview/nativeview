//! Heap-allocation guards for the Studio hot paths ([INV:bench-and-alloc-guards]): typing into a
//! composer costs the same whatever the size of the collections beside it (copy-on-write
//! collections compared by pointer, drafts in their own domains), and resolving a view's style
//! (theme table lookup, X-Ray overlay, metrics, author and status tones) never allocates.

use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;
use std::ffi::c_void;
use std::hint::black_box;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use nve_abi::{
    FrameId, HostServiceId, InterfaceId, NveDirectHostEnv, OwnedHostOps, SurfaceId, SurfaceToken,
    NVE_DIRECT_ABI_VERSION, NVE_DIRECT_EVENT_FLAG_RETAINED,
};
use nve_haptics::{
    HapticsBackend, ImpactStyle, NotificationHaptic, NveModHapticsHostOps,
    NVE_MOD_HAPTICS_SCHEMA_HASH, NVE_MOD_HAPTICS_SERVICE_ID, box_haptics_backend_host_ops,
};
use nve_host_services::ServiceError;
use nve_studio_workspace::direct_host;
use nve_studio_workspace::theme::{
    LayoutMetrics, XRayPalette, author_tone, studio_theme, task_status_tone,
};
use nve_studio_workspace::ui::store::{DomainMask, StudioStore};
use nve_studio_workspace::{
    AccentTheme, ChannelKind, ChatMessage, StudioConfig, TaskStatus, WorkspaceState,
    create_surface_with_store,
};
use nve_system_env::{ColorScheme, ContrastLevel};
use nve_ui::Appearance;

thread_local! {
    static TRACKING: Cell<bool> = const { Cell::new(false) };
    static ALLOCS: Cell<usize> = const { Cell::new(0) };
}

struct CountingAlloc;

#[global_allocator]
static GLOBAL: CountingAlloc = CountingAlloc;

fn record() {
    // `try_with` keeps allocation during thread teardown safe.
    let _ = TRACKING.try_with(|t| {
        if t.get() {
            let _ = ALLOCS.try_with(|a| a.set(a.get() + 1));
        }
    });
}

// SAFETY: Delegates directly to `std::alloc::System`; only a thread-local counter is touched.
unsafe impl GlobalAlloc for CountingAlloc {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        record();
        // SAFETY: Caller upholds `GlobalAlloc::alloc` preconditions; delegated to `System`.
        unsafe { System.alloc(layout) }
    }

    unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, new_size: usize) -> *mut u8 {
        record();
        // SAFETY: Caller upholds `GlobalAlloc::realloc` preconditions; delegated to `System`.
        unsafe { System.realloc(ptr, layout, new_size) }
    }

    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        // SAFETY: Caller upholds `GlobalAlloc::dealloc` preconditions; delegated to `System`.
        unsafe { System.dealloc(ptr, layout) }
    }
}

fn allocs_during<R>(f: impl FnOnce() -> R) -> (usize, R) {
    ALLOCS.with(|a| a.set(0));
    TRACKING.with(|t| t.set(true));
    let out = f();
    TRACKING.with(|t| t.set(false));
    (ALLOCS.with(Cell::get), out)
}

#[test]
fn counting_allocator_detects_allocations() {
    let (allocs, b) = allocs_during(|| black_box(Box::new(1u8)));
    drop(b);
    assert!(
        allocs > 0,
        "CountingAlloc self-check: a Box must be counted"
    );
}

/// Allocations of one keystroke into the design-channel composer of a mounted workspace whose
/// channel holds `messages` messages, and the domains that keystroke republished.
fn channel_keystroke(messages: usize) -> (usize, DomainMask) {
    let mut state = WorkspaceState::default();
    let seed = state.current.design_messages[0].clone();
    state.current.design_messages = (0..messages)
        .map(|i| ChatMessage {
            id: 1_000 + i as u32,
            body: format!("message {i}"),
            ..seed.clone()
        })
        .collect();
    let mut surface = create_surface_with_store(SurfaceId::ROOT, Arc::new(Mutex::new(state)));
    surface.reconcile(FrameId(1));
    let store = surface
        .in_root_scope(StudioStore::from_root)
        .expect("mounted Studio store");
    // Warm-up: the first keystroke sizes the draft buffers.
    surface.in_root_scope(|| store.update(|st| st.set_channel_draft(ChannelKind::Design, "a")));
    let (allocs, ((), mask)) = surface.in_root_scope(|| {
        allocs_during(|| store.update_masked(|st| st.set_channel_draft(ChannelKind::Design, "ab")))
    });
    (allocs, mask)
}

#[test]
fn a_composer_keystroke_costs_the_same_for_5_and_500_messages() {
    let (small, small_mask) = channel_keystroke(5);
    let (large, large_mask) = channel_keystroke(500);
    let expected = DomainMask::CHANNEL_DRAFTS.union(DomainMask::INSPECTOR);
    assert_eq!(
        small_mask, expected,
        "a keystroke republishes only the draft and the frame counter"
    );
    assert_eq!(large_mask, expected);
    assert_eq!(
        small, large,
        "keystroke allocations must not grow with the message count"
    );
    // The new draft and its projection, the inspector's action label, and the dirty marks.
    assert!(small <= 8, "a keystroke allocated {small} times");
}

#[test]
fn resolving_a_view_style_never_allocates() {
    let polarities = [
        (ColorScheme::Light, ContrastLevel::Standard),
        (ColorScheme::Dark, ContrastLevel::Standard),
        (ColorScheme::Light, ContrastLevel::High),
        (ColorScheme::Dark, ContrastLevel::High),
    ];
    let config = StudioConfig {
        xray: true,
        ..StudioConfig::default()
    };
    let (allocs, ()) = allocs_during(|| {
        for (scheme, contrast) in polarities {
            for accent in AccentTheme::ALL {
                let theme = black_box(studio_theme(
                    black_box(&config),
                    accent,
                    Appearance { scheme, contrast },
                ));
                black_box(XRayPalette::for_theme(&theme));
                black_box(LayoutMetrics::from_studio(&config));
                black_box(author_tone(&theme, black_box("Ada Lovelace")));
                black_box(task_status_tone(&theme, TaskStatus::Todo));
            }
        }
    });
    assert_eq!(
        allocs, 0,
        "Studio style resolution allocated {allocs} times"
    );
}

#[derive(Default)]
struct NoAllocHaptics {
    selections: AtomicUsize,
    impacts: AtomicUsize,
    notifications: AtomicUsize,
}

impl HapticsBackend for NoAllocHaptics {
    fn impact(&self, _style: ImpactStyle) -> Result<(), ServiceError> {
        self.impacts.fetch_add(1, Ordering::Relaxed);
        Ok(())
    }

    fn notification(&self, _kind: NotificationHaptic) -> Result<(), ServiceError> {
        self.notifications.fetch_add(1, Ordering::Relaxed);
        Ok(())
    }

    fn selection(&self) -> Result<(), ServiceError> {
        self.selections.fetch_add(1, Ordering::Relaxed);
        Ok(())
    }
}

struct HapticsOnlyDirectEnv {
    haptics_ops: OwnedHostOps<NveModHapticsHostOps>,
}

unsafe extern "C" fn haptics_only_get_ops(
    env_ctx: *mut c_void,
    interface_id: InterfaceId,
    schema_hash: u64,
    expected_size: usize,
) -> *const c_void {
    if env_ctx.is_null() {
        return std::ptr::null();
    }
    // SAFETY: `env_ctx` points to a pinned `Box<HapticsOnlyDirectEnv>` outliving the binding.
    let ctx = unsafe { &*(env_ctx as *const HapticsOnlyDirectEnv) };
    if interface_id == InterfaceId(NVE_MOD_HAPTICS_SERVICE_ID.raw())
        && schema_hash == NVE_MOD_HAPTICS_SCHEMA_HASH
        && std::mem::size_of::<NveModHapticsHostOps>() >= expected_size
    {
        return ctx.haptics_ops.as_ptr().cast();
    }
    std::ptr::null()
}

#[test]
fn direct_haptics_batch_and_direct_event_dispatch_zero_alloc() {
    let haptics = Arc::new(NoAllocHaptics::default());
    let ctx = Box::new(HapticsOnlyDirectEnv {
        haptics_ops: box_haptics_backend_host_ops(Arc::clone(&haptics)),
    });
    let env = NveDirectHostEnv {
        abi_version: NVE_DIRECT_ABI_VERSION,
        struct_size: std::mem::size_of::<NveDirectHostEnv>() as u32,
        surface: SurfaceToken::new(SurfaceId::ROOT, 1),
        env_ctx: (&*ctx as *const HapticsOnlyDirectEnv).cast_mut().cast(),
        get_host_ops: Some(haptics_only_get_ops),
        alloc_async_slot: None,
        cancel_async_slot: None,
        async_done: None,
        wake: None,
    };

    let mut surface = create_surface_with_store(
        SurfaceId::ROOT,
        Arc::new(Mutex::new(WorkspaceState::default())),
    );
    surface.bind_direct_host(Some(env));
    surface.reconcile(FrameId(1));

    // Warm up once, then verify stack-first `#[batchable]` haptic batch and scalar haptics allocate 0 bytes.
    direct_host::haptic_confirm_batch(Some(surface.direct_host()), None);
    assert_eq!(haptics.selections.load(Ordering::Relaxed), 1);
    assert_eq!(haptics.notifications.load(Ordering::Relaxed), 1);

    let (haptic_allocs, ()) = allocs_during(|| {
        direct_host::haptic_confirm_batch(Some(surface.direct_host()), None);
        direct_host::haptic_selection(Some(surface.direct_host()), None);
        direct_host::haptic_impact(Some(surface.direct_host()), None, ImpactStyle::Light);
        direct_host::haptic_notification(
            Some(surface.direct_host()),
            None,
            NotificationHaptic::Warning,
        );
    });
    assert_eq!(
        haptic_allocs, 0,
        "Direct-FFI haptics (including #[batchable] batch) allocated {haptic_allocs} times"
    );
    assert_eq!(haptics.selections.load(Ordering::Relaxed), 3);
    assert_eq!(haptics.impacts.load(Ordering::Relaxed), 1);
    assert_eq!(haptics.notifications.load(Ordering::Relaxed), 3);

    // Steady-state `DirectEventBus::dispatch` (non-retained and same-size retained update) must allocate 0 times.
    let custom_svc = HostServiceId(0x9999_0001);
    let rx_bytes = Arc::new(AtomicUsize::new(0));
    let rx_cb = Arc::clone(&rx_bytes);
    let _sub = surface.direct_events().subscribe(custom_svc, 1, move |bytes| {
        rx_cb.fetch_add(bytes.len(), Ordering::Relaxed);
    });
    let payload = [0x11u8; 12];
    // Warm retained snapshot buffer once.
    assert!(surface.dispatch_direct_event(
        custom_svc,
        1,
        NVE_DIRECT_EVENT_FLAG_RETAINED,
        &payload,
    ));
    let (bus_allocs, handled) = allocs_during(|| {
        let a = surface.dispatch_direct_event(custom_svc, 1, 0, &payload);
        let b = surface.dispatch_direct_event(
            custom_svc,
            1,
            NVE_DIRECT_EVENT_FLAG_RETAINED,
            &payload,
        );
        a && b
    });
    assert!(handled);
    assert_eq!(
        bus_allocs, 0,
        "steady-state DirectEventBus dispatch allocated {bus_allocs} times"
    );
    assert_eq!(rx_bytes.load(Ordering::Relaxed), 36);

    surface.bind_direct_host(None);
}
