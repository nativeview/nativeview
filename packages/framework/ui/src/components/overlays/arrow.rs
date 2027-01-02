//! Composable overlay anchor ([`PopoverAnchor`]) and directional arrows ([`PopoverArrow`],
//! [`TooltipArrow`]) factorized over one theme-token, RTL-aware arrow builder, plus a
//! surface-isolated, reactive anchor-rect registry so `Popover(anchor_id: ...)` resolves
//! collision-flipped placements and arrow offsets automatically without manual `anchor_rect`.

use std::borrow::Cow;
use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

use nativeview_abi::Dimension;
use nativeview_engine::LayoutRect;
use nativeview_reactive::{
    ReactiveError, ReadSignal, ScopeId, Signal, in_scope, on_cleanup, try_use_context, untrack,
};
use nativeview_style::{StyleSpec, TypedStyle};
use nativeview_tables::PositionMode;
use nativeview_tables::tables::{Display, PointerEvents, Side};
use nativeview_view::{
    AnyView, AriaProps, ModifierList, Node, OptProp, OptTextProp, Prop, TextProp, View, component,
    use_node_rect, use_node_ref,
};

use crate::parts::{resolve_physical_placement, use_is_rtl, use_overlay_placement};
use crate::positioning::{Placement, Rect};
use crate::theme::use_theme;

/// Scoped reactive registry mapping `PopoverAnchor` IDs to their live measured layout rects.
#[derive(Clone)]
pub struct PopoverAnchorRegistry {
    entries: Rc<RefCell<HashMap<String, ReadSignal<Option<LayoutRect>>>>>,
    version: Signal<u64>,
}

impl PopoverAnchorRegistry {
    /// Creates a new isolated anchor registry for one reactive surface/subtree.
    pub fn new() -> Self {
        Self {
            entries: Rc::new(RefCell::new(HashMap::new())),
            version: Signal::new(0),
        }
    }

    fn register(&self, id: String, sig: ReadSignal<Option<LayoutRect>>) {
        self.entries.borrow_mut().insert(id, sig);
        self.version.bump();
    }

    fn unregister(&self, id: &str, sig: ReadSignal<Option<LayoutRect>>) {
        let removed = {
            let mut m = self.entries.borrow_mut();
            if m.get(id).is_some_and(|s| *s == sig) {
                m.remove(id);
                true
            } else {
                false
            }
        };
        if removed {
            self.version.bump();
        }
    }

    fn lookup(&self, id: &str) -> Option<Rect> {
        let _ = self.version.try_read();
        let sig = self.entries.borrow().get(id).copied()?;
        let r = sig.try_with(|v| *v).ok().flatten()?;
        (r.width > 0.0 || r.height > 0.0).then_some(Rect::new(r.x, r.y, r.width, r.height))
    }
}

impl Default for PopoverAnchorRegistry {
    fn default() -> Self {
        Self::new()
    }
}

// Per-runtime `ScopeId::ROOT`-owned registries when no explicit `PopoverAnchorRegistry` context
// is installed. `try_peek()` returns `Err(ReactiveError::WrongRuntime)` for foreign runtimes so
// concurrent surfaces on the same thread NEVER collide, panic, or evict each other's anchors, and
// lookup before `PopoverAnchor` mounts still subscribes reactively to `reg.version`.
thread_local! {
    static RUNTIME_REGISTRIES: RefCell<Vec<PopoverAnchorRegistry>> = const { RefCell::new(Vec::new()) };
}

fn current_anchor_registry() -> PopoverAnchorRegistry {
    if let Some(reg) = try_use_context::<PopoverAnchorRegistry>() {
        return reg;
    }
    let existing = RUNTIME_REGISTRIES.with(|list| {
        let mut regs = list.borrow_mut();
        let mut found = None;
        regs.retain(|reg| match reg.version.try_peek() {
            Ok(_) => {
                if found.is_none() {
                    found = Some(reg.clone());
                }
                true
            }
            Err(ReactiveError::WrongRuntime) => true,
            Err(_) => false,
        });
        found
    });
    if let Some(reg) = existing {
        return reg;
    }
    in_scope(ScopeId::ROOT, || {
        let reg = PopoverAnchorRegistry::new();
        let reg_clean = reg.clone();
        RUNTIME_REGISTRIES.with(|list| list.borrow_mut().push(reg.clone()));
        on_cleanup(move || {
            RUNTIME_REGISTRIES.with(|list| {
                list.borrow_mut().retain(|r| r.version != reg_clean.version);
            });
        });
        reg
    })
}

/// Looks up the live measured [`Rect`] of a mounted [`PopoverAnchor`] by `anchor_id` within the
/// active surface/runtime (reactively subscribing to late registration and layout updates).
pub fn lookup_popover_anchor_rect(anchor_id: &str) -> Option<Rect> {
    if anchor_id.is_empty() {
        return None;
    }
    current_anchor_registry().lookup(anchor_id)
}

/// Visual surface palette for a directional overlay arrow.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum OverlayArrowSurface {
    /// Floating card surface (`theme.surface.overlay` + `theme.border.default`), used by `Popover`.
    #[default]
    Popover,
    /// High-contrast inverted tooltip surface (`theme.text.primary`), used by `Tooltip`.
    Tooltip,
}

/// Composable external anchor wrapper for [`crate::Popover`] and [`crate::DropdownMenu`].
///
/// Registers `id` as `debug_id` and publishes its live measured rect so a sibling or child
/// overlay with `anchor_id: id` anchors directly to this element's bounding box (e.g. an input,
/// avatar, chip, or split-button group) with automatic collision-flipped [`PopoverArrow`] placement.
#[component]
pub fn PopoverAnchor(
    id: TextProp,
    #[prop(default)] test_id: OptTextProp,
    #[prop(default)] class: Prop<StyleSpec>,
    #[prop(default)] nv_style: OptProp<TypedStyle>,
    #[prop(default)] with: ModifierList,
    children: AnyView,
) -> impl View {
    let anchor_id = untrack(|| id.get()).into_owned();
    let tid = untrack(|| test_id.get())
        .map(Cow::into_owned)
        .unwrap_or_else(|| anchor_id.clone());
    let nv_copy = nv_style.into_copy();
    let anchor_ref = use_node_ref();
    let anchor_rect = use_node_rect(anchor_ref);
    if !anchor_id.is_empty() {
        let reg_id = anchor_id.clone();
        let reg = current_anchor_registry();
        reg.register(reg_id.clone(), anchor_rect);
        on_cleanup(move || reg.unregister(&reg_id, anchor_rect));
    }
    Node::new()
        .node_ref(anchor_ref)
        .debug_id(anchor_id)
        .test_id(tid)
        .data_slot("popover-anchor")
        .class(class)
        .style(move || TypedStyle::new().merge_opt(nv_copy.get().as_ref()))
        .with(with)
        .child(children)
}

#[allow(clippy::too_many_arguments)]
fn build_overlay_arrow(
    surface: OverlayArrowSurface,
    slot_name: &'static str,
    placement: OptProp<Placement>,
    arrow_offset_px: OptProp<f32>,
    test_id: OptTextProp,
    class: Prop<StyleSpec>,
    nv_style: OptProp<TypedStyle>,
    with: ModifierList,
) -> impl View {
    let placement_copy = placement.into_copy();
    let offset_copy = arrow_offset_px.into_copy();
    let nv_copy = nv_style.into_copy();
    let ctx = use_overlay_placement();

    let resolved_side = move || {
        let pl = placement_copy
            .get()
            .or_else(|| ctx.and_then(|c| c.placement.get()))
            .unwrap_or(Placement::Bottom);
        let rtl = use_is_rtl(None);
        resolve_physical_placement(pl, rtl).0
    };

    let is_hidden = move || {
        placement_copy.get().is_none() && ctx.is_some_and(|c| c.placement.get().is_none())
    };

    let side_data = crate::parts::html_data_attrs_mod(move || {
        let side = resolved_side();
        vec![("arrow-side".to_owned(), side.as_str().to_owned())]
    });

    Node::new()
        .test_id(test_id)
        .data_slot(slot_name)
        .aria(AriaProps::new().hidden(true))
        .with(side_data)
        .with(with)
        .class(class)
        .style(move || {
            if is_hidden() {
                return TypedStyle::new().display(Display::None);
            }
            let theme = use_theme();
            let side = resolved_side();
            let half = 4.0f32;
            let ctx_off = ctx.and_then(|c| c.arrow_offset.get());
            let (bg, border_color) = match surface {
                OverlayArrowSurface::Popover => (theme.surface.overlay, theme.border.default),
                OverlayArrowSurface::Tooltip => (theme.text.primary, theme.text.primary),
            };
            let mut s = TypedStyle::new()
                .position(PositionMode::Absolute)
                .min_width_px(8.0)
                .min_height_px(8.0)
                .bg(bg)
                .rotate(45.0)
                .pointer_events(PointerEvents::None);
            if matches!(surface, OverlayArrowSurface::Popover) {
                s = s.border_color(border_color);
                // Stroke only the two outward-facing edges of the +45°-rotated diamond so no
                // inner "V" border seam paints inside the popover body.
                s = match side {
                    Side::Top => s.border_right_width(1.0).border_bottom_width(1.0),
                    Side::Bottom => s.border_top_width(1.0).border_left_width(1.0),
                    Side::Left => s.border_top_width(1.0).border_right_width(1.0),
                    Side::Right => s.border_bottom_width(1.0).border_left_width(1.0),
                };
            }
            s = match side {
                Side::Top => {
                    let x = offset_copy.get().or_else(|| ctx_off.and_then(|(ax, _)| ax));
                    let s = s.inset_bottom_px(-half);
                    if let Some(px) = x {
                        s.inset_left_px((px - half).max(4.0))
                    } else {
                        s.inset_left(Dimension::Percent(50.0)).translate_x(-half)
                    }
                }
                Side::Bottom => {
                    let x = offset_copy.get().or_else(|| ctx_off.and_then(|(ax, _)| ax));
                    let s = s.inset_top_px(-half);
                    if let Some(px) = x {
                        s.inset_left_px((px - half).max(4.0))
                    } else {
                        s.inset_left(Dimension::Percent(50.0)).translate_x(-half)
                    }
                }
                Side::Left => {
                    let y = offset_copy.get().or_else(|| ctx_off.and_then(|(_, ay)| ay));
                    let s = s.inset_right_px(-half);
                    if let Some(py) = y {
                        s.inset_top_px((py - half).max(4.0))
                    } else {
                        s.inset_top(Dimension::Percent(50.0)).translate_y(-half)
                    }
                }
                Side::Right => {
                    let y = offset_copy.get().or_else(|| ctx_off.and_then(|(_, ay)| ay));
                    let s = s.inset_left_px(-half);
                    if let Some(py) = y {
                        s.inset_top_px((py - half).max(4.0))
                    } else {
                        s.inset_top(Dimension::Percent(50.0)).translate_y(-half)
                    }
                }
            };
            s.merge_opt(nv_copy.get().as_ref())
        })
}

/// Directional arrow for [`crate::Popover`] and [`crate::HoverCard`].
///
/// Automatically inherits resolved placement and collision-flipped side from the enclosing overlay
/// via [`crate::parts::OverlayPlacementContext`], and flips horizontally in RTL.
#[component]
pub fn PopoverArrow(
    #[prop(default)] placement: OptProp<Placement>,
    #[prop(default)] arrow_offset_px: OptProp<f32>,
    #[prop(default)] test_id: OptTextProp,
    #[prop(default)] class: Prop<StyleSpec>,
    #[prop(default)] nv_style: OptProp<TypedStyle>,
    #[prop(default)] with: ModifierList,
) -> impl View {
    build_overlay_arrow(
        OverlayArrowSurface::Popover,
        "popover-arrow",
        placement,
        arrow_offset_px,
        test_id,
        class,
        nv_style,
        with,
    )
}

/// Directional arrow for [`crate::Tooltip`].
///
/// Automatically inherits resolved placement and collision-flipped side from the enclosing tooltip
/// via [`crate::parts::OverlayPlacementContext`], and flips horizontally in RTL.
#[component]
pub fn TooltipArrow(
    #[prop(default)] placement: OptProp<Placement>,
    #[prop(default)] arrow_offset_px: OptProp<f32>,
    #[prop(default)] test_id: OptTextProp,
    #[prop(default)] class: Prop<StyleSpec>,
    #[prop(default)] nv_style: OptProp<TypedStyle>,
    #[prop(default)] with: ModifierList,
) -> impl View {
    build_overlay_arrow(
        OverlayArrowSurface::Tooltip,
        "tooltip-arrow",
        placement,
        arrow_offset_px,
        test_id,
        class,
        nv_style,
        with,
    )
}
