//! Heap-allocation guards for the Studio hot paths ([INV:bench-and-alloc-guards]): typing into a
//! composer costs the same whatever the size of the collections beside it (copy-on-write
//! collections compared by pointer, drafts in their own domains), and resolving a view's style
//! (theme table lookup, X-Ray overlay, metrics, author and status tones) never allocates.

use std::ffi::c_void;
use std::hint::black_box;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use nativeview_abi::{
    FrameId, HostServiceId, InterfaceId, NvDirectHostEnv, NvModStatus, OwnedHostOps, SurfaceId,
    SurfaceToken, NV_DIRECT_ABI_VERSION, NV_DIRECT_EVENT_FLAG_RETAINED,
};
use nativeview_engine::RuntimeApp;
use nativeview_haptics::{
    HapticsBackend, ImpactStyle, NotificationHaptic, NvModHapticsHostOps,
    NV_MOD_HAPTICS_SCHEMA_HASH, NV_MOD_HAPTICS_SERVICE_ID, box_haptics_host_ops,
};
use nativeview_studio_workspace_app::direct_host;
use nativeview_studio_workspace_app::theme::{
    LayoutMetrics, XRayPalette, author_tone, studio_theme, task_status_tone,
};
use nativeview_studio_workspace_app::ui::store::{DomainMask, StudioStore};
use nativeview_studio_workspace_app::{
    AccentTheme, ChannelKind, ChatMessage, StudioConfig, TaskStatus, WorkspaceState,
    create_surface_with_store,
};
use nativeview_system_env::{ColorScheme, ContrastLevel};
use nativeview_ui::Appearance;

use nativeview_test_support::count_allocs;
nativeview_test_support::install_counting_allocator!();

#[test]
fn counting_allocator_detects_allocations() {
    let (b, allocs) = count_allocs(|| black_box(Box::new(1u8)));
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
    let (((), mask), allocs) = surface.in_root_scope(|| {
        count_allocs(|| store.update_masked(|st| st.set_channel_draft(ChannelKind::Design, "ab")))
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
    let ((), allocs) = count_allocs(|| {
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
    fn impact(&self, _style: ImpactStyle) -> Result<(), NvModStatus> {
        self.impacts.fetch_add(1, Ordering::Relaxed);
        Ok(())
    }

    fn notification(&self, _kind: NotificationHaptic) -> Result<(), NvModStatus> {
        self.notifications.fetch_add(1, Ordering::Relaxed);
        Ok(())
    }

    fn selection(&self) -> Result<(), NvModStatus> {
        self.selections.fetch_add(1, Ordering::Relaxed);
        Ok(())
    }

    fn interaction(&self, _kind: nativeview_haptics::InteractionHaptic) -> Result<(), NvModStatus> {
        self.selections.fetch_add(1, Ordering::Relaxed);
        Ok(())
    }

    fn prepare(&self, _style: nativeview_haptics::HapticStyle) -> Result<(), NvModStatus> {
        Ok(())
    }
}

struct HapticsOnlyDirectEnv {
    haptics_ops: OwnedHostOps<NvModHapticsHostOps>,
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
    if interface_id == InterfaceId(NV_MOD_HAPTICS_SERVICE_ID.raw())
        && schema_hash == NV_MOD_HAPTICS_SCHEMA_HASH
        && std::mem::size_of::<NvModHapticsHostOps>() >= expected_size
    {
        return ctx.haptics_ops.as_ptr().cast();
    }
    std::ptr::null()
}

#[test]
fn direct_haptics_batch_and_direct_event_dispatch_zero_alloc() {
    let haptics = Arc::new(NoAllocHaptics::default());
    let ctx = Box::new(HapticsOnlyDirectEnv {
        haptics_ops: box_haptics_host_ops(Arc::clone(&haptics)),
    });
    let env = NvDirectHostEnv {
        abi_version: NV_DIRECT_ABI_VERSION,
        struct_size: std::mem::size_of::<NvDirectHostEnv>() as u32,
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

    let ((), haptic_allocs) = count_allocs(|| {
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
        NV_DIRECT_EVENT_FLAG_RETAINED,
        &payload,
    ));
    let (handled, bus_allocs) = count_allocs(|| {
        let a = surface.dispatch_direct_event(custom_svc, 1, 0, &payload);
        let b = surface.dispatch_direct_event(
            custom_svc,
            1,
            NV_DIRECT_EVENT_FLAG_RETAINED,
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
