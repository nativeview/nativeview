//! Zero-allocation flyout placement and toggle-debounce C ABI (`nve_wm_*`).

use nve_interop::{
    compute_flyout_placement, BarEdge, FlyoutEdge, ToggleDebounce, WindowRect,
    DEFAULT_TRAY_TOGGLE_DEBOUNCE_MS,
};

use super::types::{NveWmRect, NveWmToggleDebounce};

/// Zero-allocation C ABI wrapper for [`nve_interop::compute_flyout_placement`].
///
/// # Safety
/// `out_rect` must be non-null and writable; non-null `out_resolved_edge` / `out_flipped` must be writable.
#[unsafe(no_mangle)]
#[allow(clippy::too_many_arguments)]
pub unsafe extern "C" fn nve_wm_compute_flyout_rect(
    anchor: NveWmRect,
    content_width: f32,
    content_height: f32,
    work_area: NveWmRect,
    preferred_edge: u8,
    bar_edge: u8,
    anchor_gap: f32,
    clamp_margin: f32,
    out_rect: *mut NveWmRect,
    out_resolved_edge: *mut u8,
    out_flipped: *mut u8,
) -> u8 {
    if out_rect.is_null() {
        return 0;
    }
    let pref = FlyoutEdge::try_from_u8(preferred_edge).unwrap_or(FlyoutEdge::Auto);
    let bar = BarEdge::try_from_u8(bar_edge).unwrap_or(BarEdge::Unknown);
    let placed = compute_flyout_placement(
        WindowRect::from(anchor),
        content_width,
        content_height,
        WindowRect::from(work_area),
        pref,
        bar,
        anchor_gap,
        clamp_margin,
    );
    // SAFETY: `out_rect` checked non-null above; optional out pointers checked before writing.
    unsafe {
        out_rect.write(NveWmRect::from(placed.rect));
        if !out_resolved_edge.is_null() {
            *out_resolved_edge = placed.resolved_edge as u8;
        }
        if !out_flipped.is_null() {
            *out_flipped = u8::from(placed.flipped);
        }
    }
    1
}

fn debounce_from_abi(d: &NveWmToggleDebounce) -> ToggleDebounce {
    let mut td = ToggleDebounce::new(d.window_ns / 1_000_000);
    if d.has_dismissal != 0 {
        td.record_dismissal(
            d.last_dismissed_ns,
            (d.has_anchor_rect != 0).then(|| WindowRect::from(d.anchor_rect)),
        );
    }
    td
}

/// Initializes a [`NveWmToggleDebounce`]; `window_ms == 0` selects [`DEFAULT_TRAY_TOGGLE_DEBOUNCE_MS`].
///
/// # Safety
/// `debounce` must be null or writable.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn nve_wm_toggle_debounce_init(
    debounce: *mut NveWmToggleDebounce,
    window_ms: u64,
) {
    if debounce.is_null() {
        return;
    }
    let effective_ms = if window_ms == 0 {
        DEFAULT_TRAY_TOGGLE_DEBOUNCE_MS
    } else {
        window_ms
    };
    let td = ToggleDebounce::new(effective_ms);
    // SAFETY: `debounce` checked non-null above.
    unsafe {
        debounce.write(NveWmToggleDebounce {
            last_dismissed_ns: 0,
            window_ns: td.window_ns(),
            anchor_rect: NveWmRect::default(),
            has_dismissal: 0,
            has_anchor_rect: 0,
            _reserved: [0; 6],
        });
    }
}

/// # Safety
/// `debounce` must be null or writable.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn nve_wm_toggle_debounce_record(
    debounce: *mut NveWmToggleDebounce,
    now_ns: u64,
    has_anchor: u8,
    anchor: NveWmRect,
) {
    if debounce.is_null() {
        return;
    }
    // SAFETY: `debounce` checked non-null above.
    let d = unsafe { &mut *debounce };
    d.last_dismissed_ns = now_ns;
    d.has_dismissal = 1;
    d.has_anchor_rect = u8::from(has_anchor != 0);
    d.anchor_rect = if has_anchor != 0 {
        anchor
    } else {
        NveWmRect::default()
    };
}

/// # Safety
/// `debounce` must be null or valid for read/write.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn nve_wm_toggle_debounce_should_suppress(
    debounce: *mut NveWmToggleDebounce,
    now_ns: u64,
    has_point: u8,
    px: f32,
    py: f32,
    consume: u8,
) -> u8 {
    if debounce.is_null() {
        return 0;
    }
    // SAFETY: `debounce` checked non-null above.
    let d = unsafe { &mut *debounce };
    let td = debounce_from_abi(d);
    let pt = (has_point != 0).then_some((px, py));
    let suppressed = td.should_suppress_reopen(now_ns, pt);
    if suppressed && consume != 0 {
        d.has_dismissal = 0;
        d.has_anchor_rect = 0;
        d.last_dismissed_ns = 0;
    }
    u8::from(suppressed)
}

/// # Safety
/// `debounce` must be null or writable.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn nve_wm_toggle_debounce_clear(debounce: *mut NveWmToggleDebounce) {
    if debounce.is_null() {
        return;
    }
    // SAFETY: `debounce` checked non-null above.
    let d = unsafe { &mut *debounce };
    d.has_dismissal = 0;
    d.has_anchor_rect = 0;
    d.last_dismissed_ns = 0;
}
