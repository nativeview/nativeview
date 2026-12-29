//! Shared C-ABI struct packing and event-sink helpers for native desktop-menu FFI cores.

use std::ffi::c_void;
use std::sync::Mutex;

use nativeview_abi::{NvDirectEventSink, NvModStatus, SurfaceToken};
use nativeview_host_services::ServiceError;

use crate::c_abi::{
    NvDmCItemView, NvDmCTrayAnchorRect, NvDmCTrayFrameView, NvDmCTrayPatchView,
};
use crate::{
    emit_desktop_menu_menu_action, emit_desktop_menu_tray_activated,
    emit_desktop_menu_tray_availability_changed, BarEdge, MenuEventSource, MenuItemPatch,
    MenuItemSpec, TrayAnchorRect, TrayIconFrame, TrayIconPatch, TrayIconSpec, TrayTrigger,
};

pub type SinkBox = Mutex<Option<NvDirectEventSink>>;

pub(super) type RawItem = NvDmCItemView;
pub(super) type RawTrayFrame = NvDmCTrayFrameView;
pub(super) type RawTrayPatch = NvDmCTrayPatchView;
pub(super) type RawTrayAnchorRect = NvDmCTrayAnchorRect;

#[repr(C)]
pub(super) struct RawTraySpec {
    pub tray_id: u32,
    pub title: *const u8,
    pub title_len: usize,
    pub tooltip: *const u8,
    pub tooltip_len: usize,
    pub accessible_label: *const u8,
    pub accessible_label_len: usize,
    pub frames: *const RawTrayFrame,
    pub frame_count: usize,
    pub is_template: u8,
    pub visible: u8,
    pub menu_on_left_click: u8,
    pub menu_items: *const RawItem,
    pub menu_item_count: usize,
}

#[repr(C)]
pub(super) struct RawPatch {
    pub item_id: u32,
    pub has_label: u8,
    pub has_enabled: u8,
    pub has_checked: u8,
    pub enabled: u8,
    pub checked: u8,
    pub label: *const u8,
    pub label_len: usize,
}

#[inline]
pub(super) fn anchor_into_public(raw: NvDmCTrayAnchorRect) -> TrayAnchorRect {
    TrayAnchorRect {
        x: raw.x,
        y: raw.y,
        width: raw.width,
        height: raw.height,
        scale_factor: raw.scale_factor,
        display_id: raw.display_id,
        bar_edge: BarEdge::try_from_u8(raw.bar_edge).unwrap_or(BarEdge::Unknown),
        is_exact: raw.is_exact != 0,
        reserved0: 0,
        reserved1: 0,
    }
}

pub(super) fn pack_items(items: &[MenuItemSpec]) -> Vec<RawItem> {
    items
        .iter()
        .map(|s| RawItem {
            id: s.id,
            parent_id: s.parent_id,
            kind: s.kind as u8,
            role: s.role as u8,
            enabled: u8::from(s.enabled),
            checked: u8::from(s.checked),
            radio_group: s.radio_group,
            label: s.label.as_ptr(),
            label_len: s.label.len(),
            accelerator: s.accelerator.as_ptr(),
            accelerator_len: s.accelerator.len(),
        })
        .collect()
}

pub(super) fn pack_frames(frames: &[TrayIconFrame]) -> Vec<RawTrayFrame> {
    frames
        .iter()
        .map(|f| RawTrayFrame {
            width: f.width,
            height: f.height,
            scale_x100: f.scale_x100,
            rgba: f.rgba.as_ptr(),
            rgba_len: f.rgba.len(),
        })
        .collect()
}

pub(super) fn with_packed_tray_spec<R>(
    spec: &TrayIconSpec,
    f: impl FnOnce(&RawTraySpec) -> R,
) -> R {
    let packed_frames = pack_frames(&spec.icon_frames);
    let packed_items = pack_items(&spec.menu_items);
    let raw = RawTraySpec {
        tray_id: spec.tray_id,
        title: spec.title.as_ptr(),
        title_len: spec.title.len(),
        tooltip: spec.tooltip.as_ptr(),
        tooltip_len: spec.tooltip.len(),
        accessible_label: spec.accessible_label.as_ptr(),
        accessible_label_len: spec.accessible_label.len(),
        frames: packed_frames.as_ptr(),
        frame_count: packed_frames.len(),
        is_template: u8::from(spec.is_template),
        visible: u8::from(spec.visible),
        menu_on_left_click: u8::from(spec.menu_on_left_click),
        menu_items: packed_items.as_ptr(),
        menu_item_count: packed_items.len(),
    };
    f(&raw)
}

pub(super) fn pack_patch(patch: &MenuItemPatch) -> RawPatch {
    let (has_label, label, label_len) = match patch.label.as_deref() {
        Some(s) => (1u8, s.as_ptr(), s.len()),
        None => (0u8, core::ptr::null(), 0usize),
    };
    RawPatch {
        item_id: patch.item_id,
        has_label,
        has_enabled: u8::from(patch.enabled.is_some()),
        has_checked: u8::from(patch.checked.is_some()),
        enabled: u8::from(patch.enabled.unwrap_or(false)),
        checked: u8::from(patch.checked.unwrap_or(false)),
        label,
        label_len,
    }
}

pub(super) fn pack_tray_patch(patch: &TrayIconPatch) -> RawTrayPatch {
    let (has_title, title, title_len) = match patch.title.as_deref() {
        Some(s) => (1u8, s.as_ptr(), s.len()),
        None => (0u8, core::ptr::null(), 0usize),
    };
    let (has_tooltip, tooltip, tooltip_len) = match patch.tooltip.as_deref() {
        Some(s) => (1u8, s.as_ptr(), s.len()),
        None => (0u8, core::ptr::null(), 0usize),
    };
    RawTrayPatch {
        tray_id: patch.tray_id,
        has_title,
        has_tooltip,
        has_visible: u8::from(patch.visible.is_some()),
        visible: u8::from(patch.visible.unwrap_or(false)),
        title,
        title_len,
        tooltip,
        tooltip_len,
    }
}

pub fn new_sink_box(sink: NvDirectEventSink) -> Box<SinkBox> {
    Box::new(Mutex::new(sink.emit_fn.map(|_| sink)))
}

pub fn update_sink_box(slot: &SinkBox, sink: NvDirectEventSink) {
    *slot.lock().unwrap_or_else(|e| e.into_inner()) = sink.emit_fn.map(|_| sink);
}

pub fn clear_sink_box(slot: &SinkBox) {
    *slot.lock().unwrap_or_else(|e| e.into_inner()) = None;
}

pub fn snapshot_sink(ctx: *mut c_void) -> Option<NvDirectEventSink> {
    if ctx.is_null() {
        return None;
    }
    // SAFETY: `ctx` points to heap-pinned `Box<SinkBox>` alive until after C core destroy.
    let slot = unsafe { &*ctx.cast::<SinkBox>() };
    *slot.lock().unwrap_or_else(|e| e.into_inner())
}

pub fn status_to_result(rc: i32) -> Result<(), ServiceError> {
    if rc == 0 {
        return Ok(());
    }
    Err(match NvModStatus::from_i32(rc) {
        NvModStatus::Unsupported => ServiceError::Unsupported,
        NvModStatus::NotFound => ServiceError::NotFound,
        NvModStatus::Cancelled => ServiceError::Cancelled,
        NvModStatus::InvalidArg => ServiceError::InvalidArg(String::new()),
        NvModStatus::PermissionDenied => ServiceError::PermissionDenied,
        _ => ServiceError::InternalError(format!("desktop-menu core error {rc}")),
    })
}

pub fn emit_menu(
    ctx: *mut c_void,
    target: SurfaceToken,
    source_raw: u8,
    surface_id: u32,
    item_id: u32,
) {
    let Some(source) = MenuEventSource::try_from_u8(source_raw) else {
        return;
    };
    if let Some(sink) = snapshot_sink(ctx) {
        let _ = emit_desktop_menu_menu_action(sink, target, source, surface_id, item_id);
    }
}

pub(super) fn emit_tray(
    ctx: *mut c_void,
    target: SurfaceToken,
    tray_id: u32,
    trigger_raw: u8,
    anchor: *const RawTrayAnchorRect,
) {
    let Some(trigger) = TrayTrigger::try_from_u8(trigger_raw) else {
        return;
    };
    let rect = if anchor.is_null() {
        TrayAnchorRect::default()
    } else {
        // SAFETY: C core passes a valid stack-allocated `NvDmCTrayAnchorRect` for the callback.
        unsafe { anchor_into_public(*anchor) }
    };
    if let Some(sink) = snapshot_sink(ctx) {
        let _ = emit_desktop_menu_tray_activated(sink, target, tray_id, trigger, rect);
    }
}

pub fn emit_availability(ctx: *mut c_void, available: u8) {
    if let Some(sink) = snapshot_sink(ctx) {
        let _ = emit_desktop_menu_tray_availability_changed(
            sink,
            SurfaceToken::NULL,
            available != 0,
        );
    }
}
