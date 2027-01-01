//! O(affected subtree) Live Templates Runtime, Per-Component Literal Prop Remount, and Portable
//! Zero-Linker Dev Component Constructor Registry (`origins` feature, dev builds only).

mod apply;
mod component_remount;
mod instance;
mod live_prop;
mod live_slot;
mod registry;
mod validate;

use core::cell::{Cell, RefCell};
use std::rc::Rc;
use std::sync::{LazyLock, PoisonError, RwLock};

use nativeview_abi::hot_patch::is_same_file;
use nativeview_reactive::{current_scope_id, is_scope_alive, on_node_cleanup_in_scope};
use nativeview_store::NodeId;
use nativeview_store::origins::Edited;
use nativeview_style::StyleSpec;
use nativeview_style_live::LiveTemplate;
use rustc_hash::FxHashMap;

use apply::{apply_live_template, restore_built_template};
use instance::{LiveTemplateInstance, MountOutcome};
use validate::{built_open_slot_mask, validate_template_for_meta, validate_template_global};

pub use component_remount::{
    RemountableMountSpec, mount_remountable_component, register_non_repeatable_inputs,
};
pub(crate) use component_remount::{
    SurfaceRemountableComponents, follow_component_prop_edits, validate_component_input_edit,
};
pub use live_prop::{
    LiveProp, LivePropL1Fallback, LivePropL2Scalar, LivePropL3OptScalar, LivePropL4PropScalar,
    LivePropL5Children, LivePropL6Style, LivePropL7TextProp, LivePropL8OptVariant,
    LivePropL9PropVariant, LivePropL10Variant, LiveScalar,
};
pub use live_slot::{
    LiveSlotL1Fallback, LiveSlotL2View, LiveSlotWrap, LiveViewSlot, slot_call_place,
};
pub use registry::{
    DevComponentBuildFn, DevComponentCheckFn, DevComponentEntry, DevPropSpec, expr_to_style_spec,
    expr_to_typed_style, list_dev_components, lookup_dev_component, parse_variant_case,
    register_dev_component, validate_style_expr, wrap_dev_view,
};

use crate::context::{ChildTarget, MountCx, with_mount_cx};
use crate::origins::{Place, template_at, template_revision};

/// One instruction in a compiled dev-mode [`BuiltTemplate`] matching
/// `nativeview_view_syntax::walk_template_block` 1:1.
#[doc(hidden)]
#[derive(Clone, Copy)]
pub enum BuiltOp {
    /// Static container `Node` opening a child frame; matched by [`Self::CloseNode`].
    OpenNode {
        /// Deterministic 0-based static-node ordinal in pre-order.
        static_idx: u16,
        /// Index into [`BuiltTemplate::styles`], or [`crate::node::template::NO_STYLE`].
        style_idx: u16,
        /// Index into [`BuiltTemplate::places`].
        place_idx: u16,
    },
    /// Configured `Node(props...) { children... }` shell backed by compiled slot `slot_idx`;
    /// matched by [`Self::CloseNode`].
    OpenSlotNode {
        /// Canonical 0-based compiled slot ordinal (shared with [`Self::Slot`]).
        slot_idx: u16,
        /// Dense index into the `open_slots` closure slice.
        open_fn_idx: u16,
    },
    /// Closes the innermost [`Self::OpenNode`] or [`Self::OpenSlotNode`].
    CloseNode,
    /// Static childless `Node` or `LeafNode`.
    Leaf {
        /// Deterministic 0-based static-node ordinal in pre-order.
        static_idx: u16,
        /// Index into [`BuiltTemplate::styles`], or [`crate::node::template::NO_STYLE`].
        style_idx: u16,
        /// Index into [`BuiltTemplate::places`].
        place_idx: u16,
    },
    /// Static `Text` or bare string literal.
    Text {
        /// Deterministic 0-based static-node ordinal in pre-order.
        static_idx: u16,
        /// Index into [`BuiltTemplate::texts`].
        text_idx: u16,
        /// Index into [`BuiltTemplate::styles`], or [`crate::node::template::NO_STYLE`].
        style_idx: u16,
        /// Index into [`BuiltTemplate::places`].
        place_idx: u16,
    },
    /// Dynamic slot (component, control flow, `{expr}`, interpolated text, `#[cfg]` node).
    Slot {
        /// Canonical 0-based compiled slot ordinal (shared with [`Self::OpenSlotNode`]).
        slot_idx: u16,
        /// Dense index into the `slots` closure slice.
        slot_fn_idx: u16,
    },
}

/// Compile-time template table emitted by `view_with_origins!` (`origins` feature only).
#[doc(hidden)]
pub struct BuiltTemplate {
    /// Canonical XXH64 structural fingerprint from `nativeview_view_syntax::walk_template_block`.
    pub built_hash: u64,
    /// Total count of compiled static nodes (`OpenNode`, `Leaf`, `Text`).
    pub static_count: u16,
    /// Total count of compiled dynamic slots (`Slot` + `OpenSlotNode`).
    pub slot_count: u16,
    /// Pre-order template operations matching `TemplatePlan::ops`.
    pub ops: &'static [BuiltOp],
    /// Static text literal table indexed by [`BuiltOp::Text`].
    pub texts: &'static [&'static str],
    /// Compile-time `tw!(...)` style factory table indexed by `style_idx`.
    pub styles: &'static [fn() -> StyleSpec],
    /// Static-node source places indexed by `place_idx`.
    pub places: &'static [Place],
    /// Per-slot source places indexed by `slot_idx` (`len == slot_count`).
    pub slot_places: &'static [Place],
}

/// Process-wide live site metadata so `receive_edits` validates incoming [`LiveTemplate`]s
/// synchronously against EVERY mounted `view!` site (`built_hash`, `slot_count`, `static_count`,
/// `OpenSlotNode` kinds) before accepting an edit batch.
struct BuiltSiteMeta {
    place: Place,
    built_hash: u64,
    slot_count: u16,
    static_count: u16,
    open_slot_mask: Vec<bool>,
    live_count: usize,
}

static BUILT_SITES: LazyLock<RwLock<Vec<BuiltSiteMeta>>> =
    LazyLock::new(|| RwLock::new(Vec::new()));

/// Delayed refusal recorded when a newly mounted branch/row rejects a standing [`LiveTemplate`]
/// (or a runtime reconcile rejects an apply), allowing hosts/DevTools to trigger a Tier-2 rebuild.
static STANDING_TEMPLATE_REFUSAL: LazyLock<RwLock<Option<String>>> =
    LazyLock::new(|| RwLock::new(None));

pub(super) fn record_standing_template_refusal(msg: String) {
    *STANDING_TEMPLATE_REFUSAL
        .write()
        .unwrap_or_else(PoisonError::into_inner) = Some(msg);
}

pub(crate) fn clear_standing_template_refusal() {
    *STANDING_TEMPLATE_REFUSAL
        .write()
        .unwrap_or_else(PoisonError::into_inner) = None;
}

/// Takes and clears any delayed live-template refusal recorded on mount or reconcile.
pub fn take_standing_template_refusal() -> Option<String> {
    STANDING_TEMPLATE_REFUSAL
        .write()
        .unwrap_or_else(PoisonError::into_inner)
        .take()
}

fn unregister_built_site_once(flag: &Cell<bool>, place: Place, built_hash: u64) {
    if flag.replace(false) {
        unregister_built_site(place, built_hash);
    }
}

fn register_built_site(place: Place, built: &'static BuiltTemplate) {
    let mut sites = BUILT_SITES.write().unwrap_or_else(PoisonError::into_inner);
    if let Some(existing) = sites.iter_mut().find(|s| {
        s.place.line() == place.line()
            && s.place.column() == place.column()
            && is_same_file(s.place.file(), place.file())
            && s.built_hash == built.built_hash
    }) {
        existing.live_count += 1;
        return;
    }
    sites.push(BuiltSiteMeta {
        place,
        built_hash: built.built_hash,
        slot_count: built.slot_count,
        static_count: built.static_count,
        open_slot_mask: built_open_slot_mask(built),
        live_count: 1,
    });
}

fn unregister_built_site(place: Place, built_hash: u64) {
    let mut sites = BUILT_SITES.write().unwrap_or_else(PoisonError::into_inner);
    if let Some(pos) = sites.iter().position(|s| {
        s.place.line() == place.line()
            && s.place.column() == place.column()
            && is_same_file(s.place.file(), place.file())
            && s.built_hash == built_hash
    }) {
        sites[pos].live_count = sites[pos].live_count.saturating_sub(1);
        if sites[pos].live_count == 0 {
            sites.swap_remove(pos);
        }
    }
}

/// Returns `(built_hash, slot_count, static_count)` for a currently mounted `view!` template site
/// matching `(file, line, column)`, if any.
pub fn built_site_at(file: &str, line: u32, column: u32) -> Option<(u64, u16, u16)> {
    let sites = BUILT_SITES.read().unwrap_or_else(PoisonError::into_inner);
    sites
        .iter()
        .find(|s| {
            s.live_count > 0
                && s.place.line() == line
                && s.place.column() == column
                && is_same_file(file, s.place.file())
        })
        .map(|s| (s.built_hash, s.slot_count, s.static_count))
}

/// Validates every incoming [`LiveTemplate`] in a `SourceEdits` batch globally AND against all
/// currently mounted [`LiveTemplateInstance`] sites at that `(file, line, column)`.
pub(crate) fn validate_incoming_templates(
    templates: &[Edited<LiveTemplate>],
) -> Result<(), String> {
    let sites = BUILT_SITES.read().unwrap_or_else(PoisonError::into_inner);
    for edit in templates {
        validate_template_global(&edit.code)
            .map_err(|why| format!("{}:{}:{}: {why}", edit.file, edit.line, edit.column))?;
        for site in sites.iter() {
            if site.live_count > 0
                && site.place.line() == edit.line
                && site.place.column() == edit.column
                && is_same_file(&edit.file, site.place.file())
            {
                validate_template_for_meta(
                    &edit.code,
                    site.built_hash,
                    site.slot_count,
                    site.static_count,
                    &site.open_slot_mask,
                )
                .map_err(|why| format!("{}:{}:{}: {why}", edit.file, edit.line, edit.column))?;
            }
        }
    }
    Ok(())
}

/// Mounts what one slot of a compiled `view!` holds.
pub type SlotMount<'a> = &'a mut dyn FnMut(&mut MountCx<'_>, &mut ChildTarget<'_>);

/// Mounts the element of a slot that has children of its own, and returns it.
pub type OpenSlotMount<'a> = &'a mut dyn FnMut(&mut MountCx<'_>, &mut ChildTarget<'_>) -> NodeId;

/// File, line and column of a [`Place`].
type PlaceKey = (&'static str, u32, u32);

/// Per-surface registry of live mounted `view!` template instances keyed by anchor `Place`.
#[derive(Default)]
pub(crate) struct SurfaceTemplates {
    /// Mounted live instances grouped by their anchor `Place` (`(file, line, col)` key).
    by_place: FxHashMap<PlaceKey, Vec<Rc<RefCell<LiveTemplateInstance>>>>,
    /// O(1) secondary index by `(line, col)` so matching incoming template places never scans all
    /// distinct `view!` sites on a 10,000-node surface.
    by_line_col: FxHashMap<(u32, u32), Vec<PlaceKey>>,
    /// Active places that currently have a non-zero `applied_revision` (so reverts find them in
    /// O(active edited places) instead of scanning all mounted sites on a 10k-node surface!).
    edited_places: Vec<PlaceKey>,
    /// Last delayed refusal observed on this surface when mounting or applying a live template.
    last_refusal: Option<String>,
}

impl core::fmt::Debug for SurfaceTemplates {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_struct("SurfaceTemplates")
            .field("sites", &self.by_place.len())
            .finish()
    }
}

#[inline]
fn place_key(place: Place) -> PlaceKey {
    (place.file(), place.line(), place.column())
}

impl SurfaceTemplates {
    pub(crate) fn record_refusal(&mut self, msg: String) {
        self.last_refusal = Some(msg);
    }

    pub(crate) fn take_refusal(&mut self) -> Option<String> {
        self.last_refusal.take()
    }

    pub(crate) fn clear(&mut self) {
        for instances in self.by_place.values() {
            for inst in instances {
                let b = inst.borrow();
                unregister_built_site_once(&b.site_registered, b.site_place, b.built.built_hash);
            }
        }
        self.by_place.clear();
        self.by_line_col.clear();
        self.edited_places.clear();
        self.last_refusal = None;
    }

    fn insert(&mut self, place: Place, inst: Rc<RefCell<LiveTemplateInstance>>) {
        let key = place_key(place);
        let applied_rev = inst.borrow().applied_revision();
        let entry = self.by_place.entry(key).or_default();
        if entry.is_empty() {
            let bucket = self.by_line_col.entry((key.1, key.2)).or_default();
            if !bucket.contains(&key) {
                bucket.push(key);
            }
        }
        entry.push(inst);
        if applied_rev != 0 && !self.edited_places.contains(&key) {
            self.edited_places.push(key);
        }
    }

    fn remove(&mut self, place: Place, ptr: *const RefCell<LiveTemplateInstance>) {
        let key = place_key(place);
        if let Some(list) = self.by_place.get_mut(&key) {
            list.retain(|entry| !core::ptr::eq(Rc::as_ptr(entry), ptr));
            if list.is_empty() {
                self.by_place.remove(&key);
                if let Some(bucket) = self.by_line_col.get_mut(&(key.1, key.2)) {
                    bucket.retain(|k| k != &key);
                    if bucket.is_empty() {
                        self.by_line_col.remove(&(key.1, key.2));
                    }
                }
                self.edited_places.retain(|k| k != &key);
            }
        }
    }
}

/// Mounts a dev-mode `view_with_origins!` block as a live-restructurable template instance.
#[doc(hidden)]
#[cfg_attr(target_arch = "wasm32", inline(never))]
pub fn mount_live_template(
    cx: &mut MountCx<'_>,
    target: &mut ChildTarget<'_>,
    site_place: Place,
    built: &'static BuiltTemplate,
    slots: &mut [SlotMount<'_>],
    open_slots: &mut [OpenSlotMount<'_>],
) {
    let owner_scope = current_scope_id();
    let MountOutcome::Mounted {
        inst,
        standing_refusal,
    } = LiveTemplateInstance::mount(
        cx,
        target,
        site_place,
        owner_scope,
        built,
        slots,
        open_slots,
    )
    else {
        return;
    };

    if crate::origins::capture::in_component_page_mount() {
        return;
    }

    if let Some(err) = standing_refusal {
        record_standing_template_refusal(err.clone());
        if let Some(trace) = cx.component_trace.as_deref_mut() {
            trace.live_templates.record_refusal(err);
        }
    }

    let built_hash = built.built_hash;
    let site_registered = Rc::clone(&inst.borrow().site_registered);
    site_registered.set(true);
    register_built_site(site_place, built);

    if let Some(trace) = cx.component_trace.as_deref_mut() {
        trace.live_templates.insert(site_place, Rc::clone(&inst));
    }

    let inst_ptr = Rc::as_ptr(&inst);
    on_node_cleanup_in_scope(owner_scope, owner_scope, move |payload, _| {
        unregister_built_site_once(&site_registered, site_place, built_hash);
        let _ = with_mount_cx(payload, |cx| {
            if let Some(trace) = cx.component_trace.as_deref_mut() {
                trace.live_templates.remove(site_place, inst_ptr);
            }
        });
    });
}

/// Reconciles ONLY live template instances at sites whose [`LiveTemplate`] revision changed
/// (or reverted back to built) — strictly O(affected instances × local template size).
pub(crate) fn follow_template_edits(cx: &mut MountCx<'_>) {
    // 1. Collect candidate keys: currently edited sites in `TEMPLATE_SNAPSHOT` + sites on this
    //    surface that previously had an edited template (to detect reverts in O(1)!).
    let active_snapshot_places = crate::origins::edits::current_template_places();

    let affected_keys: Vec<PlaceKey> = {
        let Some(trace) = cx.component_trace.as_deref() else {
            return;
        };
        if trace.live_templates.by_place.is_empty() {
            return;
        }
        let mut keys: Vec<PlaceKey> = Vec::new();
        // Check all previously edited sites on this surface (handles reverts & updates).
        for &k in &trace.live_templates.edited_places {
            if trace.live_templates.by_place.contains_key(&k) && !keys.contains(&k) {
                keys.push(k);
            }
        }
        // O(1) lookup by `(line, col)` against this surface's registered `by_line_col` buckets.
        for (file, line, col) in &active_snapshot_places {
            if let Some(bucket) = trace.live_templates.by_line_col.get(&(*line, *col)) {
                for &k in bucket {
                    if is_same_file(file, k.0) && !keys.contains(&k) {
                        keys.push(k);
                    }
                }
            }
        }
        keys
    };

    if affected_keys.is_empty() {
        return;
    }

    for key in affected_keys {
        let instances: Vec<Rc<RefCell<LiveTemplateInstance>>> = match cx.component_trace.as_deref()
        {
            Some(trace) => trace
                .live_templates
                .by_place
                .get(&key)
                .cloned()
                .unwrap_or_default(),
            None => return,
        };
        let Some(first) = instances.first() else {
            continue;
        };
        let site_place = first.borrow().site_place;
        let target_rev = template_revision(site_place);
        let target_tpl = if target_rev != 0 {
            template_at(site_place)
        } else {
            None
        };

        let mut any_still_edited = false;
        for inst_rc in instances {
            let (cur_rev, alive) = {
                let inst = inst_rc.borrow();
                (inst.applied_revision(), is_scope_alive(inst.owner_scope))
            };
            if !alive {
                continue;
            }
            if cur_rev == target_rev {
                if cur_rev != 0 {
                    any_still_edited = true;
                }
                continue;
            }
            match target_tpl.as_ref() {
                Some(tpl) => match apply_live_template(&inst_rc, cx, tpl, target_rev) {
                    Ok(()) => any_still_edited = true,
                    Err(err) => {
                        record_standing_template_refusal(err.clone());
                        if let Some(trace) = cx.component_trace.as_deref_mut() {
                            trace.live_templates.record_refusal(err);
                        }
                        if inst_rc.borrow().applied_revision() != 0 {
                            any_still_edited = true;
                        }
                    }
                },
                None => {
                    restore_built_template(&inst_rc, cx);
                }
            }
        }

        if let Some(trace) = cx.component_trace.as_deref_mut() {
            if any_still_edited {
                if !trace.live_templates.edited_places.contains(&key) {
                    trace.live_templates.edited_places.push(key);
                }
            } else {
                trace.live_templates.edited_places.retain(|k| k != &key);
            }
        }
    }
}
