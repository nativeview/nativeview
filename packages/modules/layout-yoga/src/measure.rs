//! Zero-copy scoped FFI measure hook (`YogaMeasureHook` + `ActiveYogaMeasureScope`) and
//! panic-safe `rust_measure_callback` for [`crate::YogaLayoutEngine`].

use std::cell::Cell;
use std::ffi::c_void;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::ptr::NonNull;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use nativeview_engine::InteractionTracker;
use nativeview_engine::ext::slot_registry::SlotRegistry;
use nativeview_layout::responsive::scope::committed_container_scope;
use nativeview_layout::responsive::style::resolve_responsive_style;
use nativeview_layout::{
    AvailableSpace, LeafMeasureContext, LeafMeasureHook, MAX_TREE_DEPTH, ParagraphStore,
    ResolvedTextStyle, Size, TextMeasurer,
};
use nativeview_store::{NodeId, NodeStore};
use nativeview_tables::tables::{Layout, Responsive};

use crate::ffi::{
    NvYogaMeasureHook, YGNodeRef, nv_yg_node_detach_and_clear, nv_yg_node_free,
    nv_yg_node_mark_dirty, nv_yg_node_set_measure_hook,
};
use crate::real::YogaLayoutEngine;
use crate::responsive::YogaResponsiveState;

/// Retained scratch buffers for inline embedded widget (`PLACEHOLDER`) prelayout, rect
/// collection, deferred width/height passes, and ellipsis reconciliation (zero steady-state
/// Rust heap allocations).
#[derive(Default)]
pub(crate) struct PlaceholderYogaScratch {
    pub(crate) prelayout_roots: Vec<(usize, NodeId)>,
    pub(crate) avail_chain: Vec<NodeId>,
    pub(crate) wids: Vec<NodeId>,
    pub(crate) sizes: Vec<(NodeId, f32, f32)>,
    pub(crate) places: Vec<nativeview_layout::PlaceholderLayout>,
    pub(crate) nested_places: Vec<nativeview_layout::PlaceholderLayout>,
    pub(crate) ordered_spans: Vec<(u16, usize)>,
    pub(crate) vis_ids: Vec<NodeId>,
    pub(crate) trans_stack: Vec<NodeId>,
    pub(crate) contents_wrappers: Vec<NodeId>,
    pub(crate) contents_stack: Vec<NodeId>,
    pub(crate) flattened_ids: Vec<NodeId>,
    pub(crate) sort_scratch: Vec<(i32, u32, NodeId)>,
    pub(crate) contents_restore: Vec<NodeId>,
    pub(crate) dw_pending: Vec<(usize, NodeId, NodeId)>,
    pub(crate) dw_hosts: Vec<(NodeId, f32)>,
    pub(crate) dw_touched_hosts: Vec<NodeId>,
    pub(crate) dw_direct_children: Vec<NodeId>,
    pub(crate) dw_calc_deferred: Vec<(usize, NodeId)>,
    pub(crate) dw_post_resync: Vec<(usize, NodeId)>,
    pub(crate) dw_subtree_stack: Vec<NodeId>,
    pub(crate) dw_wrap_items: Vec<(i32, usize, f32, f32)>,
    pub(crate) ds_pending: Vec<(usize, NodeId, NodeId)>,
}

pub(crate) struct YogaNodeEntry {
    pub(crate) yg_node: YGNodeRef,
    pub(crate) yoga_parent: Option<NodeId>,
    pub(crate) is_hoisted_overlay: bool,
    pub(crate) is_display_contents: bool,
    pub(crate) had_flattened_contents: bool,
    pub(crate) had_state_order: bool,
    pub(crate) is_display_none: bool,
    pub(crate) committed_hidden: bool,
    pub(crate) pct_height_indefinite: bool,
    pub(crate) deferred_stretch_host: Option<NodeId>,
    pub(crate) pct_width_deferred: bool,
    pub(crate) has_pct_calc_width: bool,
    pub(crate) has_pct_ar_width: bool,
    pub(crate) definite_pct_calc: bool,
    pub(crate) ar_pct_cb_dep: bool,
    pub(crate) ar_flex_resync: bool,
    /// See [`crate::sizing_ratio::stretches_over_ratio`].
    pub(crate) ratio_stretched: bool,
    pub(crate) deferred_width_host: Option<NodeId>,
    pub(crate) active_deferred_h: bool,
    pub(crate) active_deferred_w: bool,
    pub(crate) is_paragraph: bool,
    pub(crate) measure_attached: bool,
    pub(crate) shrink_preserved: bool,
    /// Whether this box establishes a containing block for `position: absolute` descendants via
    /// non-position CSS properties (`AriaRole::ListItem` or non-identity `Transform`).
    pub(crate) forms_cb: bool,
    /// Effective `display` under live pseudo-state, for nodes whose `StateRules` patch it.
    pub(crate) state_display: Option<nativeview_tables::tables::Display>,
    /// Live pseudo-state resolved `(inset_left, inset_top, inset_right, inset_bottom)` (padding +
    /// per-edge border widths) for Yoga props; `None` when no active state rule modifies insets.
    pub(crate) state_insets: Option<(f32, f32, f32, f32)>,
    /// Interaction-aware resolved 4-edge insets for nodes with base percentage padding (`None` when
    /// base padding has no percentage edges).
    pub(crate) resolved_pct_insets: Option<(f32, f32, f32, f32)>,
    /// Live cascade-resolved `(inset_left, inset_top, inset_right, inset_bottom)` recorded during layout.
    pub(crate) content_insets: (f32, f32, f32, f32),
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
            had_flattened_contents: false,
            had_state_order: false,
            is_display_none: false,
            committed_hidden: false,
            pct_height_indefinite: false,
            deferred_stretch_host: None,
            pct_width_deferred: false,
            has_pct_calc_width: false,
            has_pct_ar_width: false,
            definite_pct_calc: false,
            ar_pct_cb_dep: false,
            ar_flex_resync: false,
            ratio_stretched: false,
            deferred_width_host: None,
            active_deferred_h: false,
            active_deferred_w: false,
            is_paragraph: false,
            measure_attached: false,
            shrink_preserved: false,
            forms_cb: false,
            state_display: None,
            state_insets: None,
            resolved_pct_insets: None,
            content_insets: (0.0, 0.0, 0.0, 0.0),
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
    resolved_rtl_ptr: *const bool,
    resolved_rtl_len: usize,
    indef_row_leaves_ptr: *const u8,
    indef_row_leaves_len: usize,
    top_layer: *const nativeview_layout::TopLayerIndex,
    resp: *const YogaResponsiveState,
    interaction: *const InteractionTracker,
    active_root: NodeId,
    root_width_is_fit_content: bool,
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
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn enter(
        store: &'a NodeStore,
        paragraphs: &'a ParagraphStore,
        measurer: &'a dyn TextMeasurer,
        measure_hooks: &'a SlotRegistry<Arc<dyn LeafMeasureHook>>,
        resolved_text: &'a [ResolvedTextStyle],
        resolved_rtl: &'a [bool],
        indef_row_leaves: &'a [u8],
        top_layer: &'a nativeview_layout::TopLayerIndex,
        resp: &'a YogaResponsiveState,
        interaction: Option<&'a InteractionTracker>,
        active_root: NodeId,
        root_width_is_fit_content: bool,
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
            resolved_rtl_ptr: resolved_rtl.as_ptr(),
            resolved_rtl_len: resolved_rtl.len(),
            indef_row_leaves_ptr: indef_row_leaves.as_ptr(),
            indef_row_leaves_len: indef_row_leaves.len(),
            top_layer: top_layer as *const nativeview_layout::TopLayerIndex,
            resp: resp as *const YogaResponsiveState,
            interaction: interaction.map_or(std::ptr::null(), |i| i as *const InteractionTracker),
            active_root,
            root_width_is_fit_content,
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
    // `measure_hooks`, `resolved_text`, `resolved_rtl`, `indef_row_leaves`, `resp`, `interaction`,
    // and `panicked` for the entire synchronous Yoga layout call on this thread.
    let (
        store,
        paragraphs,
        measurer,
        measure_hooks,
        resolved_text,
        resolved_rtl,
        indef_row_leaves,
        top_layer,
        resp,
        interaction,
        panicked,
    ) = unsafe {
        (
            &*ctx.store,
            &*ctx.paragraphs,
            &*ctx.measurer,
            &*ctx.measure_hooks,
            core::slice::from_raw_parts(ctx.resolved_text_ptr, ctx.resolved_text_len),
            core::slice::from_raw_parts(ctx.resolved_rtl_ptr, ctx.resolved_rtl_len),
            core::slice::from_raw_parts(ctx.indef_row_leaves_ptr, ctx.indef_row_leaves_len),
            &*ctx.top_layer,
            &*ctx.resp,
            (!ctx.interaction.is_null()).then(|| &*ctx.interaction),
            &*ctx.panicked,
        )
    };
    let active_root = ctx.active_root;
    let root_width_is_fit_content = ctx.root_width_is_fit_content;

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
                let strip_h = indef_row_leaves.get(id.index()).copied().unwrap_or(0) != 0;
                let exact_h = (height_mode == MEASURE_MODE_EXACTLY && height.is_finite())
                    .then(|| height.max(0.0));
                let known = Size {
                    width: (width_mode == MEASURE_MODE_EXACTLY && width.is_finite())
                        .then(|| width.max(0.0)),
                    height: if strip_h { None } else { exact_h },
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
                let aspect_ratio = if resp.active() || store.has::<Responsive>(id) {
                    resolve_responsive_style(
                        store,
                        id,
                        &resp.media_env,
                        committed_container_scope(&resp.container_scopes, id),
                        Some(&resp.container_records),
                        interaction,
                    )
                    .map(|r| store.row_from_words::<Layout>(&r.layout_words).aspect_ratio())
                    .unwrap_or_else(|| store.try_row::<Layout>(id).and_then(|l| l.aspect_ratio()))
                } else {
                    store.try_row::<Layout>(id).and_then(|l| l.aspect_ratio())
                }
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
                    let layout_ctx = crate::sizing::YogaLayoutCtx {
                        store, top_layer, resp, interaction, active_root, root_width_is_fit_content,
                    };
                    let (w, h) = crate::replaced_ratio::apply_min_ratio_to_replaced(
                        &layout_ctx, resolved_rtl, id, w, h, known, available, strip_h, aspect_ratio,
                    );
                    let final_w = known.width.unwrap_or(w);
                    let final_h = exact_h.unwrap_or(h);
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

impl YogaLayoutEngine {
    /// Re-attaches, dirties, or detaches Yoga measure hooks on existing childless leaf nodes after
    /// `register_measure_hook` or `unregister_measure_hook` mutates `self.measure_hooks`.
    pub(crate) fn reconcile_leaf_measure_hooks(
        &mut self,
        store: &NodeStore,
        interaction: Option<&InteractionTracker>,
    ) {
        let mask = self.measure_hooks.registered_mask();
        let mut to_resync: Vec<NodeId> = Vec::new();
        for (&id, entry) in &mut self.nodes {
            if entry.is_paragraph || !store.is_live(id) || store.is_inline(id) {
                continue;
            }
            if crate::overlay_sync::has_yoga_box_children(
                store,
                &self.top_layer,
                self.dry_run,
                self.active_root,
                &self.hoisted_overlays,
                id,
            ) {
                continue;
            }
            if mask != 0 && (store.node_tables(id).raw() & mask) != 0 {
                if !entry.measure_attached {
                    entry.attach_measure_hook(id);
                }
                to_resync.push(id);
                // SAFETY: `entry.yg_node` is a live owned Yoga node.
                unsafe { nv_yg_node_mark_dirty(entry.yg_node) };
            } else if entry.measure_attached || entry.measure_hook.is_some() {
                entry.detach_and_free_measure_state();
                to_resync.push(id);
            }
        }
        for id in to_resync {
            self.sync_node_props_with_interaction(store, id, 0, interaction);
        }
    }
}
