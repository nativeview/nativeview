//! Per-thread `CountingAlloc` zero-allocation guards for `nativeview-desktop-menu` v2:
//! - `capabilities()` (8-byte POD across `ServiceSlots`, Direct C-ABI, and Zero-Waste Wire)
//! - `remove_tray_icon()` and `get_tray_anchor_rect()` (`Ok(Some(28B POD))` / `Ok(None)`)
//! - `menu_action`, `tray_activated` (28B `TrayAnchorRect`), and `tray_availability_changed`
//!   event emit (`with_stack_writer`) + decode (`<= 64 B` inline payload)
//! - `Accelerator::parse` + `Accelerator::matches_str` shortcut matching
//!
//! Includes a mandatory positive control probe proving `CountingAlloc` detects real allocations.

use std::ffi::c_void;
use std::hint::black_box;
use std::sync::Arc;

use nativeview_abi::codec::{ByteTransport, TransportDoneFn, TransportError};
use nativeview_abi::{HostServiceId, NvDirectEventSink, NvModStatus, SurfaceToken};
use nativeview_desktop_menu::spec::wire::{dispatch_desktop_menu_wire, WireDesktopMenuClient};
use nativeview_desktop_menu::spec::DesktopMenuBackend as GeneratedDesktopMenuBackend;
use nativeview_desktop_menu::{
    box_desktop_menu_backend_host_ops, decode_desktop_menu_menu_action,
    decode_desktop_menu_tray_activated, decode_desktop_menu_tray_availability_changed,
    emit_desktop_menu_menu_action, emit_desktop_menu_tray_activated,
    emit_desktop_menu_tray_availability_changed, Accelerator, AcceleratorPlatform, BarEdge,
    ContextMenuRequest, DesktopMenuBackend, DesktopMenuCapabilities, DirectDesktopMenuClient,
    MenuEventSource, MenuItemPatch, MenuItemSpec, TrayAnchorRect, TrayIconPatch, TrayIconSpec,
    TrayTrigger, EVENT_MENU_ACTION, EVENT_TRAY_ACTIVATED, EVENT_TRAY_AVAILABILITY_CHANGED,
    NV_MOD_DESKTOP_MENU_SERVICE_ID,
};
use nativeview_host_services::{ServiceError, ServiceSlotsBuilder};

use nativeview_test_support::count_allocs;
nativeview_test_support::install_counting_allocator!();

struct NoAllocDesktopMenu {
    caps: DesktopMenuCapabilities,
    anchor: TrayAnchorRect,
}

impl DesktopMenuBackend for NoAllocDesktopMenu {
    fn capabilities(&self) -> Result<DesktopMenuCapabilities, ServiceError> {
        Ok(self.caps)
    }
    fn set_app_menu(&self, _items: Vec<MenuItemSpec>) -> Result<(), ServiceError> {
        Ok(())
    }
    fn set_window_menu(&self, _surface_id: u32, _items: Vec<MenuItemSpec>) -> Result<(), ServiceError> {
        Ok(())
    }
    fn update_item(&self, _patch: MenuItemPatch) -> Result<(), ServiceError> {
        Ok(())
    }
    fn show_context_menu(&self, _req: ContextMenuRequest) -> Result<(), ServiceError> {
        Ok(())
    }
    fn set_tray_icon(&self, _spec: TrayIconSpec) -> Result<(), ServiceError> {
        Ok(())
    }
    fn update_tray_icon(&self, _patch: TrayIconPatch) -> Result<(), ServiceError> {
        Ok(())
    }
    fn remove_tray_icon(&self, tray_id: u32) -> Result<(), ServiceError> {
        if tray_id == 0 {
            Err(ServiceError::InvalidArg(String::new()))
        } else {
            Ok(())
        }
    }
    fn get_tray_anchor_rect(&self, tray_id: u32) -> Result<Option<TrayAnchorRect>, ServiceError> {
        if tray_id == 0 {
            Err(ServiceError::InvalidArg(String::new()))
        } else if tray_id == 7 {
            Ok(Some(self.anchor))
        } else {
            Ok(None)
        }
    }
}

struct GenAdapter(Arc<NoAllocDesktopMenu>);

impl GeneratedDesktopMenuBackend for GenAdapter {
    fn capabilities(&self) -> Result<DesktopMenuCapabilities, NvModStatus> {
        self.0.capabilities().map_err(NvModStatus::from)
    }
    fn set_app_menu(&self, items: Vec<MenuItemSpec>) -> Result<(), NvModStatus> {
        self.0.set_app_menu(items).map_err(NvModStatus::from)
    }
    fn set_window_menu(&self, surface_id: u32, items: Vec<MenuItemSpec>) -> Result<(), NvModStatus> {
        self.0
            .set_window_menu(surface_id, items)
            .map_err(NvModStatus::from)
    }
    fn update_item(&self, patch: MenuItemPatch) -> Result<(), NvModStatus> {
        self.0.update_item(patch).map_err(NvModStatus::from)
    }
    fn show_context_menu(&self, req: ContextMenuRequest) -> Result<(), NvModStatus> {
        self.0.show_context_menu(req).map_err(NvModStatus::from)
    }
    fn set_tray_icon(&self, spec: TrayIconSpec) -> Result<(), NvModStatus> {
        self.0.set_tray_icon(spec).map_err(NvModStatus::from)
    }
    fn update_tray_icon(&self, patch: TrayIconPatch) -> Result<(), NvModStatus> {
        self.0.update_tray_icon(patch).map_err(NvModStatus::from)
    }
    fn remove_tray_icon(&self, tray_id: u32) -> Result<(), NvModStatus> {
        self.0.remove_tray_icon(tray_id).map_err(NvModStatus::from)
    }
    fn get_tray_anchor_rect(&self, tray_id: u32) -> Result<Option<TrayAnchorRect>, NvModStatus> {
        self.0
            .get_tray_anchor_rect(tray_id)
            .map_err(NvModStatus::from)
    }
}

struct InlineWireTransport(GenAdapter);

impl ByteTransport for InlineWireTransport {
    fn call_sync(
        &self,
        _service_id: u32,
        method_id: u32,
        req: &[u8],
        on_reply: &mut dyn FnMut(&[u8]),
    ) -> Result<(), TransportError> {
        dispatch_desktop_menu_wire(&self.0, method_id, req, on_reply)
    }

    fn call_async(
        &self,
        _service_id: u32,
        _method_id: u32,
        _req: &[u8],
        on_done: TransportDoneFn,
    ) {
        on_done(Err(TransportError::Unsupported));
    }
}

#[test]
fn desktop_menu_hot_paths_capabilities_anchor_rect_events_and_accelerator_are_zero_alloc() {
    let (_, probe) = count_allocs(|| black_box(Box::new(1u8)));
    assert!(
        probe >= 1,
        "CountingAlloc positive control must observe >= 1 allocation"
    );

    let expected_caps = DesktopMenuCapabilities {
        has_app_menu_bar: true,
        has_window_menu_bar: false,
        has_native_context_menu: true,
        has_system_tray: true,
        has_tray_title: true,
        has_tray_anchor_rect: true,
        has_tray_split_clicks: true,
        reserved: 0,
    };
    let expected_anchor = TrayAnchorRect {
        x: 1120.0,
        y: 0.0,
        width: 24.0,
        height: 24.0,
        scale_factor: 2.0,
        display_id: 1,
        bar_edge: BarEdge::Top,
        is_exact: true,
        reserved0: 0,
        reserved1: 0,
    };
    let backend = Arc::new(NoAllocDesktopMenu {
        caps: expected_caps,
        anchor: expected_anchor,
    });
    let slots = ServiceSlotsBuilder::new()
        .set::<dyn DesktopMenuBackend>(backend.clone())
        .build();
    let owned_ops = box_desktop_menu_backend_host_ops(backend.clone());
    let direct = DirectDesktopMenuClient::from_owned_ops(&owned_ops, SurfaceToken::NULL)
        .expect("valid host ops");
    let wire = WireDesktopMenuClient::new(InlineWireTransport(GenAdapter(backend)));

    // 1. capabilities(), remove_tray_icon(), and get_tray_anchor_rect() across all 3 transports.
    let (_, call_allocs) = count_allocs(|| {
        for _ in 0..64 {
            let svc = slots.get::<dyn DesktopMenuBackend>().expect("slot");
            assert_eq!(black_box(svc.capabilities().expect("slot caps")), expected_caps);
            svc.remove_tray_icon(black_box(7)).expect("slot remove_tray");
            assert_eq!(
                black_box(svc.get_tray_anchor_rect(black_box(7)).expect("slot anchor")),
                Some(expected_anchor)
            );
            assert_eq!(
                black_box(svc.get_tray_anchor_rect(black_box(8)).expect("slot anchor none")),
                None
            );

            assert_eq!(black_box(direct.capabilities().expect("direct caps")), expected_caps);
            direct
                .remove_tray_icon(black_box(7))
                .expect("direct remove_tray");
            assert_eq!(
                black_box(direct.get_tray_anchor_rect(black_box(7)).expect("direct anchor")),
                Some(expected_anchor)
            );
            assert_eq!(
                black_box(direct.get_tray_anchor_rect(black_box(8)).expect("direct anchor none")),
                None
            );

            assert_eq!(black_box(wire.capabilities().expect("wire caps")), expected_caps);
            wire.remove_tray_icon(black_box(7))
                .expect("wire remove_tray");
            assert_eq!(
                black_box(wire.get_tray_anchor_rect(black_box(7)).expect("wire anchor")),
                Some(expected_anchor)
            );
            assert_eq!(
                black_box(wire.get_tray_anchor_rect(black_box(8)).expect("wire anchor none")),
                None
            );
        }
    });
    assert_eq!(
        call_allocs, 0,
        "capabilities(), remove_tray_icon(), and get_tray_anchor_rect() must perform 0 heap allocations (got {call_allocs})"
    );

    // 2. menu_action, tray_activated, and tray_availability_changed emit + decode = 0 heap allocations.
    struct StackSinkState {
        last_item_id: u32,
        last_len: usize,
        count: usize,
    }
    unsafe extern "C" fn stack_sink_emit(
        ctx: *mut c_void,
        _target: SurfaceToken,
        service_id: HostServiceId,
        event_id: u32,
        _flags: u32,
        ptr: *const u8,
        len: usize,
    ) -> i32 {
        if service_id != NV_MOD_DESKTOP_MENU_SERVICE_ID || len > 64 {
            return NvModStatus::InvalidArg.as_i32();
        }
        // SAFETY: `ctx` points to stack-local `StackSinkState` for the duration of `emit`.
        let st = unsafe { &mut *(ctx as *mut StackSinkState) };
        // SAFETY: `(ptr, len)` is valid for reads during this callback.
        let bytes = unsafe { core::slice::from_raw_parts(ptr, len) };
        match event_id {
            EVENT_MENU_ACTION => {
                let Ok(ev) = decode_desktop_menu_menu_action(bytes) else {
                    return NvModStatus::Codec.as_i32();
                };
                st.last_item_id = ev.item_id;
            }
            EVENT_TRAY_ACTIVATED => {
                let Ok(ev) = decode_desktop_menu_tray_activated(bytes) else {
                    return NvModStatus::Codec.as_i32();
                };
                st.last_item_id = ev.tray_id;
            }
            EVENT_TRAY_AVAILABILITY_CHANGED => {
                let Ok(ev) = decode_desktop_menu_tray_availability_changed(bytes) else {
                    return NvModStatus::Codec.as_i32();
                };
                st.last_item_id = u32::from(ev.available);
            }
            _ => return NvModStatus::InvalidArg.as_i32(),
        }
        st.last_len = len;
        st.count += 1;
        NvModStatus::Ok.as_i32()
    }
    let mut sink_state = StackSinkState {
        last_item_id: 0,
        last_len: 0,
        count: 0,
    };
    let sink = NvDirectEventSink {
        sink_ctx: (&mut sink_state as *mut StackSinkState).cast::<c_void>(),
        emit_fn: Some(stack_sink_emit),
    };
    let (_, event_allocs) = count_allocs(|| {
        for i in 1..=64u32 {
            assert_eq!(
                emit_desktop_menu_menu_action(
                    sink,
                    SurfaceToken::NULL,
                    MenuEventSource::AppMenuBar,
                    42,
                    black_box(i),
                ),
                NvModStatus::Ok
            );
            assert_eq!(
                emit_desktop_menu_tray_activated(
                    sink,
                    SurfaceToken::NULL,
                    black_box(i),
                    TrayTrigger::LeftClick,
                    expected_anchor,
                ),
                NvModStatus::Ok
            );
            assert_eq!(
                emit_desktop_menu_tray_availability_changed(sink, SurfaceToken::NULL, true),
                NvModStatus::Ok
            );
        }
    });
    assert_eq!(sink_state.count, 192);
    assert!(
        sink_state.last_len <= 64,
        "event payload ({} B) must fit inside 64 B SmallBytes inline buffer",
        sink_state.last_len
    );
    assert_eq!(
        event_allocs, 0,
        "desktop-menu event emit + decode must perform 0 heap allocations (got {event_allocs})"
    );

    // 3. Accelerator parsing & matching = 0 heap allocations.
    let (_, acc_allocs) = count_allocs(|| {
        for _ in 0..64 {
            assert!(black_box(Accelerator::matches_str(
                "CmdOrCtrl+Shift+P",
                "p",
                false,
                true,
                false,
                true,
                AcceleratorPlatform::MacOs,
            )));
            assert!(black_box(Accelerator::matches_str(
                "CmdOrCtrl+Shift+P",
                "KeyP",
                true,
                true,
                false,
                false,
                AcceleratorPlatform::Windows,
            )));
            assert!(!black_box(Accelerator::matches_str(
                "Alt+F4",
                "F5",
                false,
                false,
                true,
                false,
                AcceleratorPlatform::Linux,
            )));
        }
    });
    assert_eq!(
        acc_allocs, 0,
        "Accelerator::matches_str must perform 0 heap allocations (got {acc_allocs})"
    );
}
