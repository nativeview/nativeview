//! Shared focus-trap cleanup and anchored-overlay positioning helpers used by overlay components.

use std::cell::RefCell;
use std::rc::Rc;

use nativeview_primitives::validate_return_focus;
use nativeview_reactive::{Callback, LocalSignal, current_scope_id, on_node_cleanup_in_scope};
use nativeview_store::NodeId;
use nativeview_style::TypedStyle;
use nativeview_view::with_mount_cx;

use crate::focus::{FocusScope, FocusTrap, notify_focus_scope_restored};
use crate::positioning::{
    ComputedPosition, Placement, PositionOptions, Rect, Size, Viewport, compute_overlay_position,
};

/// Cleanup state restoring focus to the pre-modal trigger if a modal unmounts while open.
#[derive(Default)]
pub struct TrapCleanupState {
    /// Whether the modal focus trap is currently active.
    pub active: bool,
    /// Modal root node owned by this trap (excluded when validating return focus during teardown).
    pub trap_root: Option<NodeId>,
    /// Element label that held focus prior to opening the modal.
    pub previous_focus: Option<String>,
    /// Resolved `NodeId` of `previous_focus` at open time (validated live before restoring).
    pub previous_focus_node: Option<NodeId>,
    /// Element label focused inside the modal trap.
    pub active_focus: Option<String>,
    /// Optional `on_focus_change` callback invoked with the validated restored target on unmount.
    pub on_focus_change: Option<Callback<Option<String>>>,
}

/// Restores focus to a validated live `previous_focus` (or blurs active trap focus) if a modal
/// closes or unmounts while open, never resurrecting disabled/detached nodes or hijacking a higher
/// modal. Register inside the modal panel's own scope so `Show` unmounts trigger cleanup too.
pub fn register_trap_cleanup(
    trap: LocalSignal<FocusTrap>,
    cleanup: Rc<RefCell<TrapCleanupState>>,
    focus_scope: Option<LocalSignal<FocusScope>>,
) {
    let scope = current_scope_id();
    on_node_cleanup_in_scope(scope, scope, move |payload, _| {
        let mut c = cleanup.borrow_mut();
        if !c.active {
            return;
        }
        c.active = false;
        let closing_root = c.trap_root.take();
        let prev = c.previous_focus.take();
        let prev_node = c.previous_focus_node.take();
        let active_id = c.active_focus.take();
        let on_focus_change = c.on_focus_change;
        drop(c);
        let validated_prev = with_mount_cx(payload, |cx| {
            let store = cx.tx.store();
            let trap_restored = trap
                .try_write(|t| t.deactivate_in_store(store))
                .ok()
                .flatten();
            trap_restored
                .or_else(|| validate_return_focus(store, closing_root, prev_node, prev.as_deref()))
        })
        .unwrap_or_else(|| {
            let _ = trap.try_write(|t| t.deactivate());
            prev
        });
        if let Some(scope_sig) = focus_scope {
            let _ = scope_sig.try_write(|scope| {
                if let Some(ref prev_id) = validated_prev {
                    scope.register(prev_id);
                    scope.focus(prev_id);
                } else if let Some(aid) = active_id
                    && scope.active() == Some(aid.as_str())
                {
                    scope.blur();
                }
            });
        }
        if let Some(ref prev_id) = validated_prev {
            notify_focus_scope_restored(prev_id);
        }
        if let Some(handler) = on_focus_change {
            let _ = handler.try_call(validated_prev);
        }
    });
}

/// Resolves anchored overlay coordinates when `anchor_rect` and `viewport` are provided.
#[inline]
pub fn resolve_anchored_position(
    anchor_rect: Option<Rect>,
    overlay_size: Option<Size>,
    viewport: Option<Viewport>,
    position_options: Option<PositionOptions>,
    default_size: Size,
) -> Option<ComputedPosition> {
    let (anchor, vp) = (anchor_rect?, viewport?);
    let size = overlay_size.unwrap_or(default_size);
    let opts = position_options.unwrap_or_default();
    Some(compute_overlay_position(anchor, size, vp, &opts))
}

/// Builds canonical `data-placement`, `data-x`, `data-y`, `data-flipped`, `data-shifted`,
/// `data-arrow-x`, `data-arrow-y` pairs for anchored popovers/menus/selects/tooltips.
pub fn anchored_position_data(
    fallback_placement: Placement,
    computed: Option<ComputedPosition>,
) -> Vec<(String, String)> {
    let placement = computed
        .map(|p| p.placement.to_string())
        .unwrap_or_else(|| fallback_placement.to_string());
    let mut data = vec![("placement".to_owned(), placement)];
    if let Some(pos) = computed {
        data.push(("x".to_owned(), format!("{:.2}", pos.x)));
        data.push(("y".to_owned(), format!("{:.2}", pos.y)));
        data.push((
            "flipped".to_owned(),
            if pos.flipped { "true" } else { "false" }.to_owned(),
        ));
        data.push((
            "shifted".to_owned(),
            if pos.shifted { "true" } else { "false" }.to_owned(),
        ));
        if let Some(ax) = pos.arrow_x {
            data.push(("arrow-x".to_owned(), format!("{ax:.2}")));
        }
        if let Some(ay) = pos.arrow_y {
            data.push(("arrow-y".to_owned(), format!("{ay:.2}")));
        }
    }
    data
}

/// Clamps an anchored overlay's `max_width` / `max_height` to the viewport-computed bounds of
/// `computed` (`[INV:dynamic-type-no-fixed-text-height]`: viewport-fitted, paired with scroll).
#[inline]
pub fn apply_anchored_viewport_bounds(
    mut style: TypedStyle,
    computed: Option<ComputedPosition>,
) -> TypedStyle {
    if let Some(pos) = computed {
        if let Some(mw) = pos.max_width {
            style = style.max_width_px(mw);
        }
        if let Some(mh) = pos.max_height {
            style = style.max_height_px(mh);
        }
    }
    style
}
