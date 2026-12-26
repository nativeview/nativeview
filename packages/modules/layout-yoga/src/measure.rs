//! Zero-copy scoped FFI measure hook (`YogaMeasureHook` + `ActiveYogaMeasureScope`), panic-safe
//! `rust_measure_callback`, and CSS Flexbox §4.5 scroll-container intrinsic-size helper for
//! [`crate::YogaLayoutEngine`].

use std::cell::Cell;
use std::ffi::c_void;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::ptr::NonNull;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use nativeview_engine::ext::slot_registry::SlotRegistry;
use nativeview_layout::{
    AvailableSpace, LeafMeasureContext, LeafMeasureHook, MAX_TREE_DEPTH, ParagraphStore,
    ResolvedTextStyle, Size, TextMeasurer,
};
use nativeview_store::{NodeId, NodeStore};
use nativeview_tables::tables::{
    Display, FlexDirection, Layout, Overflow, Scroll, ScrollAxes, TextContent, Visual,
};

use crate::ffi::{
    NvYogaMeasureHook, YGNodeRef, nv_yg_node_detach_and_clear, nv_yg_node_free,
    nv_yg_node_set_measure_hook,
};

pub(crate) struct YogaNodeEntry {
    pub(crate) yg_node: YGNodeRef,
    pub(crate) yoga_parent: Option<NodeId>,
    pub(crate) is_hoisted_overlay: bool,
    pub(crate) is_display_contents: bool,
    pub(crate) is_paragraph: bool,
    pub(crate) measure_attached: bool,
    pub(crate) shrink_preserved: bool,
    /// Whether this box establishes a containing block for `position: absolute` descendants via
    /// non-position CSS properties (`AriaRole::ListItem` or non-identity `Transform`).
    pub(crate) forms_cb: bool,
    /// Effective `display` under live pseudo-state, for nodes whose `StateRules` patch it.
    pub(crate) state_display: Option<nativeview_tables::tables::Display>,
    pub(crate) synced_epoch: u32,
    pub(crate) children_synced_epoch: u32,
    pub(crate) measure_hook: Option<YogaMeasureHook>,
}

impl YogaNodeEntry {
    pub(crate) fn new(yg_node: YGNodeRef) -> Self {
        Self {
            yg_node,
            yoga_parent: None,
            is_hoisted_overlay: false,
            is_display_contents: false,
            is_paragraph: false,
            measure_attached: false,
            shrink_preserved: false,
            forms_cb: false,
            state_display: None,
            synced_epoch: 0,
            children_synced_epoch: 0,
            measure_hook: None,
        }
    }

    pub(crate) fn attach_measure_hook(&mut self, id: NodeId) {
        let hook = self
            .measure_hook
            .get_or_insert_with(|| YogaMeasureHook::new(id));
        let hook_ptr = hook.hook_ptr();
        // SAFETY: `self.yg_node` is a live owned Yoga node and `hook_ptr` points to a stable
        // `NvYogaMeasureHook` owned by `self` (detached before free).
        self.measure_attached = unsafe { nv_yg_node_set_measure_hook(self.yg_node, hook_ptr) };
    }

    pub(crate) fn detach_and_free_measure_state(&mut self) {
        // SAFETY: `self.yg_node` is a live owned Yoga node; clearing hook before freeing
        // `measure_hook` ensures Yoga never dereferences freed memory.
        unsafe {
            let _ = nv_yg_node_set_measure_hook(self.yg_node, std::ptr::null_mut());
        }
        self.measure_attached = false;
        if let Some(hook) = self.measure_hook.take() {
            // SAFETY: Hook and context were cleared above.
            unsafe { hook.free_after_detach() };
        }
    }

    pub(crate) fn detach_and_free_node(mut self) {
        // SAFETY: `self.yg_node` is exclusively owned, detached before free, and freed before
        // `self.measure_hook` is reclaimed.
        unsafe {
            nv_yg_node_detach_and_clear(self.yg_node);
            nv_yg_node_free(self.yg_node);
        }
        if let Some(hook) = self.measure_hook.take() {
            // SAFETY: `yg_node` was detached and freed above.
            unsafe { hook.free_after_detach() };
        }
    }
}

/// Computes `id`'s depth from the root (`None` if depth exceeds [`MAX_TREE_DEPTH`]).
#[inline]
pub(crate) fn node_depth_within_limit(store: &NodeStore, id: NodeId) -> Option<usize> {
    let mut depth = 0usize;
    let mut cur = store.parent(id);
    while let Some(p) = cur {
        depth += 1;
        if depth > MAX_TREE_DEPTH {
            return None;
        }
        cur = store.parent(p);
    }
    Some(depth)
}

const MEASURE_MODE_EXACTLY: u8 = 1;
const MEASURE_MODE_AT_MOST: u8 = 2;

/// Heap-pinned 16-byte Yoga measure hook carrying only the paragraph root's raw `NodeId` in
/// `user_data` (zero per-node `String`, `TextStyle`, or `Arc` allocations).
pub(crate) struct YogaMeasureHook(NonNull<NvYogaMeasureHook>);

impl YogaMeasureHook {
    pub(crate) fn new(id: NodeId) -> Self {
        let raw = Box::into_raw(Box::new(NvYogaMeasureHook {
            callback: rust_measure_callback,
            user_data: (id.raw() as usize) as *mut c_void,
        }));
        // SAFETY: `Box::into_raw` always returns a non-null aligned pointer.
        Self(unsafe { NonNull::new_unchecked(raw) })
    }

    #[inline]
    pub(crate) fn hook_ptr(&self) -> *mut NvYogaMeasureHook {
        self.0.as_ptr()
    }

    /// Reclaims the allocation ONLY after Yoga's measure hook/context has been detached.
    pub(crate) unsafe fn free_after_detach(self) {
        // SAFETY: Caller guarantees Yoga no longer references `self.0`.
        unsafe { drop(Box::from_raw(self.0.as_ptr())) };
    }
}

#[derive(Clone, Copy)]
struct ActiveMeasureCtx {
    store: *const NodeStore,
    paragraphs: *const ParagraphStore,
    measurer: *const dyn TextMeasurer,
    measure_hooks: *const SlotRegistry<Arc<dyn LeafMeasureHook>>,
    resolved_text_ptr: *const ResolvedTextStyle,
    resolved_text_len: usize,
    panicked: *const AtomicBool,
}

thread_local! {
    static ACTIVE_MEASURE_CTX: Cell<Option<ActiveMeasureCtx>> = const { Cell::new(None) };
}

/// Scoped RAII guard installing zero-copy `&NodeStore` + `&ParagraphStore` + `&dyn TextMeasurer`
/// for the synchronous duration of `nv_yg_node_calculate_layout` / `nv_yg_node_measure_layout`.
pub(crate) struct ActiveYogaMeasureScope<'a> {
    prev: Option<ActiveMeasureCtx>,
    _lifetime: core::marker::PhantomData<&'a ()>,
}

impl<'a> ActiveYogaMeasureScope<'a> {
    #[inline]
    pub(crate) fn enter(
        store: &'a NodeStore,
        paragraphs: &'a ParagraphStore,
        measurer: &'a dyn TextMeasurer,
        measure_hooks: &'a SlotRegistry<Arc<dyn LeafMeasureHook>>,
        resolved_text: &'a [ResolvedTextStyle],
        panicked: &'a AtomicBool,
    ) -> Self {
        // Transmute trait object lifetime to `'static` strictly for the duration of this guard;
        // `Drop` unconditionally restores `prev` before `'a` ends.
        // SAFETY: `ActiveMeasureCtx` is never observed after `Drop` of `ActiveYogaMeasureScope<'a>`,
        // which is bound to `'a`.
        let measurer_ptr: *const (dyn TextMeasurer + 'static) =
            unsafe { core::mem::transmute::<*const (dyn TextMeasurer + 'a), _>(measurer) };
        let ctx = ActiveMeasureCtx {
            store: store as *const NodeStore,
            paragraphs: paragraphs as *const ParagraphStore,
            measurer: measurer_ptr,
            measure_hooks: measure_hooks as *const SlotRegistry<Arc<dyn LeafMeasureHook>>,
            resolved_text_ptr: resolved_text.as_ptr(),
            resolved_text_len: resolved_text.len(),
            panicked: panicked as *const AtomicBool,
        };
        let prev = ACTIVE_MEASURE_CTX.with(|cell| cell.replace(Some(ctx)));
        Self {
            prev,
            _lifetime: core::marker::PhantomData,
        }
    }
}

impl Drop for ActiveYogaMeasureScope<'_> {
    fn drop(&mut self) {
        ACTIVE_MEASURE_CTX.with(|cell| cell.set(self.prev));
    }
}

extern "C" fn rust_measure_callback(
    user_data: *mut c_void,
    width: f32,
    width_mode: u8,
    height: f32,
    height_mode: u8,
    out_width: *mut f32,
    out_height: *mut f32,
) {
    if out_width.is_null() || out_height.is_null() {
        return;
    }
    let Some(ctx) = ACTIVE_MEASURE_CTX.with(Cell::get) else {
        // SAFETY: `out_width` and `out_height` are non-null pointers checked above.
        unsafe {
            *out_width = 0.0;
            *out_height = 0.0;
        }
        return;
    };
    let id = NodeId::from_raw_or_null(user_data as usize as u32);
    // SAFETY: `ActiveYogaMeasureScope` holds shared borrows of `store`, `paragraphs`, `measurer`,
    // `measure_hooks`, `resolved_text`, and `panicked` for the entire synchronous Yoga layout call
    // on this thread.
    let (store, paragraphs, measurer, measure_hooks, resolved_text, panicked) = unsafe {
        (
            &*ctx.store,
            &*ctx.paragraphs,
            &*ctx.measurer,
            &*ctx.measure_hooks,
            core::slice::from_raw_parts(ctx.resolved_text_ptr, ctx.resolved_text_len),
            &*ctx.panicked,
        )
    };

    let result = catch_unwind(AssertUnwindSafe(|| {
        if let Some(para_view) = paragraphs.layout_paragraph_view(store, id)
            && para_view.text.len > 0
            && para_view.run_count > 0
        {
            let max_width = match width_mode {
                MEASURE_MODE_EXACTLY | MEASURE_MODE_AT_MOST if width.is_finite() => {
                    Some(width.max(0.0))
                }
                _ => None,
            };
            let (measured_w, measured_h) = measurer.measure_paragraph(&para_view, max_width);
            let safe_w = if measured_w.is_finite() && measured_w >= 0.0 {
                measured_w
            } else {
                0.0
            };
            let safe_h = if measured_h.is_finite() && measured_h >= 0.0 {
                measured_h
            } else {
                0.0
            };
            let final_w = match width_mode {
                MEASURE_MODE_EXACTLY if width.is_finite() => width.max(0.0),
                _ => safe_w,
            };
            let final_h = match height_mode {
                MEASURE_MODE_EXACTLY if height.is_finite() => height.max(0.0),
                _ => safe_h,
            };
            return (final_w, final_h);
        }

        if !measure_hooks.is_empty() {
            let mask = store.node_tables(id).raw();
            if (mask & measure_hooks.registered_mask()) != 0 {
                let known = Size {
                    width: (width_mode == MEASURE_MODE_EXACTLY && width.is_finite())
                        .then(|| width.max(0.0)),
                    height: (height_mode == MEASURE_MODE_EXACTLY && height.is_finite())
                        .then(|| height.max(0.0)),
                };
                let available = Size {
                    width: match width_mode {
                        MEASURE_MODE_EXACTLY | MEASURE_MODE_AT_MOST if width.is_finite() => {
                            AvailableSpace::Definite(width.max(0.0))
                        }
                        _ => AvailableSpace::MaxContent,
                    },
                    height: match height_mode {
                        MEASURE_MODE_EXACTLY | MEASURE_MODE_AT_MOST if height.is_finite() => {
                            AvailableSpace::Definite(height.max(0.0))
                        }
                        _ => AvailableSpace::MaxContent,
                    },
                };
                let aspect_ratio = store
                    .try_row::<Layout>(id)
                    .and_then(|l| l.aspect_ratio())
                    .filter(|r| r.is_finite() && *r > 0.0);
                let default_text = ResolvedTextStyle::default();
                let resolved = resolved_text.get(id.index()).unwrap_or(&default_text);
                let ctx = LeafMeasureContext {
                    store,
                    node: id,
                    known_dimensions: known,
                    available_space: available,
                    text_measurer: measurer,
                    resolved_text: resolved,
                    aspect_ratio,
                };
                if let Some(size) = measure_hooks.find_map_in_mask(mask, |hook| hook.measure(&ctx))
                {
                    let mut w = if size.width.is_finite() && size.width >= 0.0 {
                        size.width
                    } else {
                        0.0
                    };
                    let mut h = if size.height.is_finite() && size.height >= 0.0 {
                        size.height
                    } else {
                        0.0
                    };
                    if let Some(ratio) = aspect_ratio
                        && known.width.is_none()
                        && known.height.is_none()
                    {
                        if w > 0.0 && h == 0.0 {
                            let derived = w / ratio;
                            if derived.is_finite() {
                                h = derived;
                            }
                        } else if h > 0.0 && w == 0.0 {
                            let derived = h * ratio;
                            if derived.is_finite() {
                                w = derived;
                            }
                        }
                    }
                    let final_w = known.width.unwrap_or(w);
                    let final_h = known.height.unwrap_or(h);
                    return (final_w, final_h);
                }
            }
        }
        (0.0f32, 0.0f32)
    }));
    let (w, h) = match result {
        Ok(dims) => dims,
        Err(_) => {
            panicked.store(true, Ordering::Release);
            (0.0, 0.0)
        }
    };
    // SAFETY: `out_width` and `out_height` are non-null stack pointers passed by
    // `nv_yoga_measure_trampoline` in `shim.cpp`.
    unsafe {
        *out_width = w;
        *out_height = h;
    }
}

/// Returns `true` when `id` is an auto-sized, visible-overflow child along a scroll container's
/// scrolling main axis.
pub(crate) fn preserve_scroll_child_intrinsic_size(
    store: &NodeStore,
    top_layer: &nativeview_layout::TopLayerIndex,
    id: NodeId,
) -> bool {
    let is_contents = |nid: NodeId| {
        store.try_row::<Layout>(nid).is_some_and(|l| l.display() == Display::Contents)
    };
    if top_layer.is_hoisted(id) || is_contents(id) {
        return false;
    }
    let Some(mut parent) = store.parent(id) else {
        return false;
    };
    let mut hops = 0usize;
    while is_contents(parent) && hops < MAX_TREE_DEPTH {
        let Some(next) = store.parent(parent) else {
            return false;
        };
        parent = next;
        hops += 1;
    }
    let p_dir = store
        .try_row::<Layout>(parent)
        .map_or(FlexDirection::Column, |l| l.flex_direction());
    let is_col = matches!(p_dir, FlexDirection::Column | FlexDirection::ColumnReverse);
    // Avoid disabling shrink on wrapping text children inside horizontal `Row` containers.
    if !is_col && (store.is_inline_context_root(id) || store.has::<TextContent>(id)) {
        return false;
    }
    let has_scroll_table = store.try_row::<Scroll>(parent).is_some_and(|s| match s.axes() {
        ScrollAxes::Vertical => is_col,
        ScrollAxes::Horizontal => !is_col,
        ScrollAxes::Both => true,
        ScrollAxes::None => false,
    });
    let scroll_main = has_scroll_table
        || store.try_row::<Visual>(parent).is_some_and(|p_vis| {
            if is_col {
                matches!(p_vis.overflow_y(), Overflow::Scroll | Overflow::Auto)
            } else {
                matches!(p_vis.overflow_x(), Overflow::Scroll | Overflow::Auto)
            }
        });
    if !scroll_main {
        return false;
    }
    let child_overflow_visible = store.try_row::<Scroll>(id).is_none()
        && store.try_row::<Visual>(id).is_none_or(|v| {
            if is_col {
                v.overflow_y() == Overflow::Visible
            } else {
                v.overflow_x() == Overflow::Visible
            }
        });
    if !child_overflow_visible {
        return false;
    }
    let Some(l) = store.try_row::<Layout>(id) else {
        return true;
    };
    if l.aspect_ratio().is_some_and(|ar| ar.is_finite() && ar > 0.0) {
        return false;
    }
    let (main_size, min_main) = if is_col {
        (l.height(), l.min_height())
    } else {
        (l.width(), l.min_width())
    };
    main_size.is_auto() && l.flex_basis().is_auto() && min_main.is_auto()
}
