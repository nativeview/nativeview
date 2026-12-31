//! Anchored reading margin ([`AnchoredMargin`], [`AnchoredMarginHandle`],
//! [`use_anchored_margin`], [`resolve_margin_positions`]) built on
//! [`crate::components::passage_links`] that aligns margin entries to their target block's
//! `y`-offset with downward collision resolution, keeps unanchored entries stacked cleanly, and
//! scrolls only the passive neighbor surface on selection change.

use std::borrow::Cow;
use std::collections::HashMap;
use std::rc::Rc;

use nativeview_interop::traits::{ReducedMotion, use_trait};
use nativeview_reactive::{LocalSignal, Memo, ReadSignal, on_cleanup, untrack};
use nativeview_style::{StyleSpec, TypedStyle};
use nativeview_tables::tables::{AriaRole, Display, Overflow};
use nativeview_view::{
    AnyView, AriaProps, For, KeyedRemount, ModifierList, Node, OptProp, OptTextProp, Prop, Show,
    View, component,
};

use crate::components::interactive::use_instance_id;
use crate::components::passage_links::{LinkSide, PassageBox, PassageLinks, use_passage_links};
use crate::theme::use_theme;

/// Default minimum vertical spacing between adjacent margin entries in logical pixels (dp).
pub const DEFAULT_MARGIN_GAP_PX: f32 = 8.0;
/// Default estimated height (dp) for a margin entry before its first layout measurement arrives.
pub const DEFAULT_MARGIN_ESTIMATED_HEIGHT_PX: f32 = 32.0;

/// Pure layout input for one entry inside [`resolve_margin_positions`].
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct MarginAnchorItem {
    /// Target block's top offset in content coordinates (dp). Use `f32::NAN` (or any non-finite
    /// value) for unanchored entries that should flow sequentially below preceding entries.
    pub anchor_y: f32,
    /// Measured (or estimated) height of this margin entry in dp.
    pub height: f32,
    /// Whether this entry belongs to the currently active/selected block.
    pub active: bool,
}

/// Resolved vertical placement computed by [`resolve_margin_positions`].
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ResolvedMarginItem {
    /// Resolved top offset in dp inside the margin content container (`>= 0.0`).
    pub top: f32,
    /// Sanitized height in dp (`>= 0.0`).
    pub height: f32,
}

#[inline]
fn sanitize_non_neg(v: f32) -> f32 {
    if v.is_finite() && v > 0.0 { v } else { 0.0 }
}

/// Resolves non-overlapping vertical positions for `items` into `out` and returns the total
/// required margin content height in dp.
///
/// - Unanchored entries (`!anchor_y.is_finite()`) are never dropped: they flow sequentially
///   immediately below the previous entry (`prev_bottom + min_gap_px`, or `0.0` when first).
/// - When an anchored entry is marked `active`, it pins at its `anchor_y.max(0.0)`, packing
///   earlier entries upward above it when room exists and pushing later entries downward with
///   `min_gap_px`. If upward packing would cross `0.0`, entries clamp to `0.0` and cascade
///   downward so nothing ever clips or overlaps.
pub fn resolve_margin_positions(
    items: &[MarginAnchorItem],
    min_gap_px: f32,
    out: &mut Vec<ResolvedMarginItem>,
) -> f32 {
    out.clear();
    if items.is_empty() {
        return 0.0;
    }
    let gap = sanitize_non_neg(min_gap_px);
    out.reserve(items.len());

    let active_idx = items
        .iter()
        .position(|it| it.active && it.anchor_y.is_finite());

    if let Some(k) = active_idx {
        for it in items {
            out.push(ResolvedMarginItem {
                top: 0.0,
                height: sanitize_non_neg(it.height),
            });
        }
        out[k].top = sanitize_non_neg(items[k].anchor_y);

        // Pack entries above the active item upward so the active item stays aligned to its block.
        for i in (0..k).rev() {
            let max_top = out[i + 1].top - gap - out[i].height;
            let desired = if items[i].anchor_y.is_finite() {
                sanitize_non_neg(items[i].anchor_y)
            } else {
                max_top
            };
            out[i].top = desired.min(max_top);
        }

        // If packing pushed the leading entry above 0.0, clamp at 0.0 and cascade downward.
        if out[0].top < 0.0 {
            out[0].top = 0.0;
            for i in 1..items.len() {
                let min_top = out[i - 1].top + out[i - 1].height + gap;
                let desired = if items[i].anchor_y.is_finite() {
                    sanitize_non_neg(items[i].anchor_y)
                } else {
                    min_top
                };
                out[i].top = desired.max(min_top);
            }
        } else {
            // Ensure earlier items don't overlap each other if an intermediate desired was small,
            // and cascade entries after the active item downward.
            for i in 1..k {
                let min_top = out[i - 1].top + out[i - 1].height + gap;
                if out[i].top < min_top {
                    out[i].top = min_top;
                }
            }
            if k > 0 {
                let min_active = out[k - 1].top + out[k - 1].height + gap;
                if out[k].top < min_active {
                    out[k].top = min_active;
                }
            }
            for i in (k + 1)..items.len() {
                let min_top = out[i - 1].top + out[i - 1].height + gap;
                let desired = if items[i].anchor_y.is_finite() {
                    sanitize_non_neg(items[i].anchor_y)
                } else {
                    min_top
                };
                out[i].top = desired.max(min_top);
            }
        }
    } else {
        let mut cursor = 0.0f32;
        for (i, it) in items.iter().enumerate() {
            let h = sanitize_non_neg(it.height);
            let min_top = if i == 0 { 0.0 } else { cursor + gap };
            let top = if it.anchor_y.is_finite() {
                sanitize_non_neg(it.anchor_y).max(min_top)
            } else {
                min_top
            };
            out.push(ResolvedMarginItem { top, height: h });
            cursor = top + h;
        }
    }

    out.last().map_or(0.0, |last| last.top + last.height)
}

/// Which surface initiated a block selection, determining which passive neighbor may scroll.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MarginSelectSource {
    /// User picked a block in the primary reading surface (scrolls only the margin pane if needed).
    Primary,
    /// User picked an item in the margin pane (scrolls only the primary reading surface if needed).
    Margin,
    /// Programmatic or initial reveal (leaves both surfaces still if both are already in sight).
    External,
}

#[derive(Debug, Clone, Default, PartialEq)]
struct PrimaryGeometry {
    surface_top: f32,
    blocks: HashMap<Rc<str>, PassageBox>,
}

/// Copyable reactive handle created by [`use_anchored_margin`] connecting a primary scrolling
/// reading surface to an [`AnchoredMargin`] companion column.
#[derive(Clone, Copy)]
pub struct AnchoredMarginHandle {
    links: PassageLinks,
    active: LocalSignal<Option<Rc<str>>>,
    primary: LocalSignal<PrimaryGeometry>,
}

/// Creates an [`AnchoredMarginHandle`] coordinating a primary reading surface and its margin.
#[must_use]
pub fn use_anchored_margin() -> AnchoredMarginHandle {
    AnchoredMarginHandle {
        links: use_passage_links(),
        active: LocalSignal::new(None),
        primary: LocalSignal::new(PrimaryGeometry::default()),
    }
}

impl AnchoredMarginHandle {
    /// Binds `node` as the primary vertically-scrolling reading surface.
    #[must_use]
    pub fn primary_surface(self, node: Node) -> Node {
        let primary = self.primary;
        self.links
            .surface(LinkSide::Start, node)
            .on_layout(move |cx| {
                let top = cx.event().y();
                primary.with_mut(|g| {
                    if (g.surface_top - top).abs() > 0.25 {
                        g.surface_top = top;
                    }
                });
            })
    }

    /// Binds the one content child of [`Self::primary_surface`].
    #[must_use]
    pub fn primary_content(self, node: Node) -> Node {
        self.links.content(LinkSide::Start, node)
    }

    /// Binds `node` as the target block `key` inside the primary reading surface, publishing its
    /// live content-relative `y`-offset and height to [`AnchoredMargin`].
    #[must_use]
    pub fn target_block(self, key: impl Into<Rc<str>>, node: Node) -> Node {
        let key_rc: Rc<str> = key.into();
        let key_layout = Rc::clone(&key_rc);
        let key_cleanup = Rc::clone(&key_rc);
        let primary = self.primary;
        on_cleanup(move || {
            if primary.is_alive() {
                primary.with_mut(|g| {
                    g.blocks.remove(&key_cleanup);
                });
            }
        });
        self.links
            .passage(LinkSide::Start, Rc::clone(&key_rc), node)
            .on_layout(move |cx| {
                let ev = cx.event();
                let (raw_y, h) = (ev.y(), ev.height());
                primary.with_mut(|g| {
                    let next = PassageBox {
                        top: (raw_y - g.surface_top).max(0.0),
                        height: sanitize_non_neg(h),
                    };
                    if g.blocks.get(&key_layout) != Some(&next) {
                        g.blocks.insert(Rc::clone(&key_layout), next);
                    }
                });
            })
    }

    /// Updates the active block selection and aligns only the passive neighbor surface.
    pub fn select(self, key: Option<&str>, source: MarginSelectSource) {
        let next = key.filter(|k| !k.is_empty()).map(Rc::<str>::from);
        let changed = untrack(|| self.active.with(|cur| cur != &next));
        if changed {
            self.active.set(next.clone());
        }
        if let Some(k) = next {
            match source {
                MarginSelectSource::Primary => self.links.align(LinkSide::Start, &k),
                MarginSelectSource::Margin => self.links.align(LinkSide::End, &k),
                MarginSelectSource::External => self.links.reveal(LinkSide::Start, &k),
            }
        }
    }

    /// Currently active block key (reactive).
    #[inline]
    pub fn active_key(self) -> Option<Rc<str>> {
        self.active.get()
    }

    /// Measured content-relative [`PassageBox`] of target block `key`, if laid out.
    #[inline]
    pub fn block_box(self, key: &str) -> Option<PassageBox> {
        self.primary.with(|g| g.blocks.get(key).copied())
    }

    /// Returns the underlying [`PassageLinks`] handle for optional cross-pane synchronization or
    /// [`crate::components::passage_links::PassageGutter`] connectors.
    #[inline]
    pub const fn links(self) -> PassageLinks {
        self.links
    }
}

/// One entry rendered inside [`AnchoredMargin`].
#[derive(Clone)]
pub struct AnchoredMarginEntry {
    /// Stable unique entry identifier.
    pub id: Cow<'static, str>,
    /// Target block key in the primary reading surface. Empty or unmounted target keys never drop
    /// the entry; instead the entry flows sequentially below preceding items with `min_gap_px`.
    pub anchor_key: Cow<'static, str>,
    /// Fallback height in dp used prior to first layout measurement (defaults to `32.0`).
    pub estimated_height_px: f32,
    /// Entry content builder receiving `is_active: bool` (so inactive items can stay compact).
    pub render: Rc<dyn Fn(bool) -> AnyView>,
}

impl AnchoredMarginEntry {
    /// Creates a new [`AnchoredMarginEntry`] anchored to `anchor_key` (pass `""` for unanchored
    /// sequential margin entries).
    pub fn new(
        id: impl Into<Cow<'static, str>>,
        anchor_key: impl Into<Cow<'static, str>>,
        render: impl Fn(bool) -> AnyView + 'static,
    ) -> Self {
        Self {
            id: id.into(),
            anchor_key: anchor_key.into(),
            estimated_height_px: DEFAULT_MARGIN_ESTIMATED_HEIGHT_PX,
            render: Rc::new(render),
        }
    }

    /// Overrides the pre-measurement height estimate in dp.
    #[must_use]
    pub fn with_estimated_height_px(mut self, height_px: f32) -> Self {
        self.estimated_height_px = if height_px.is_finite() && height_px > 0.0 {
            height_px
        } else {
            DEFAULT_MARGIN_ESTIMATED_HEIGHT_PX
        };
        self
    }
}

#[derive(Clone)]
struct PositionedEntry {
    entry: AnchoredMarginEntry,
    index: usize,
    is_active: bool,
}

/// Companion reading margin aligning entries vertically to their target blocks' `y`-offsets with
/// downward collision resolution, sequential flow for unanchored entries, empty-state omission,
/// and selective passive-pane scrolling.
#[component]
#[allow(clippy::too_many_arguments)]
pub fn AnchoredMargin(
    handle: AnchoredMarginHandle,
    entries: Prop<Vec<AnchoredMarginEntry>>,
    #[prop(default = DEFAULT_MARGIN_GAP_PX)] min_gap_px: Prop<f32>,
    #[prop(default)] width_px: OptProp<f32>,
    #[prop(default = true)] hide_when_empty: Prop<bool>,
    #[prop(default)] accessibility_label: OptTextProp,
    #[prop(default)] test_id: OptTextProp,
    #[prop(default)] class: Prop<StyleSpec>,
    #[prop(default)] nv_style: OptProp<TypedStyle>,
    #[prop(default)] with: ModifierList,
) -> impl View {
    let entries_copy = entries.into_copy();
    let gap_copy = min_gap_px.into_copy();
    let width_copy = width_px.into_copy();
    let hide_empty_copy = hide_when_empty.into_copy();
    let a11y_copy = accessibility_label.into_copy();
    let class_copy = class.into_copy();
    let nv_style_copy = nv_style.into_copy();

    let tid_init = untrack(|| test_id.get()).map(Cow::into_owned);
    let base_id = use_instance_id("nv-anchored-margin", tid_init.as_deref());

    let measured_heights = LocalSignal::new(HashMap::<Cow<'static, str>, f32>::new());

    let resolved_layout = Memo::new(move || {
        let active_key = handle.active_key();
        let gap = gap_copy.get();
        let mut inputs = Vec::new();
        entries_copy.with(|list| {
            inputs.reserve(list.len());
            measured_heights.with(|heights| {
                handle.primary.with(|geom| {
                    for entry in list {
                        let anchor_y = if entry.anchor_key.is_empty() {
                            f32::NAN
                        } else {
                            geom.blocks
                                .get(entry.anchor_key.as_ref())
                                .map_or(f32::NAN, |b| b.top)
                        };
                        let height = heights
                            .get(&entry.id)
                            .copied()
                            .unwrap_or(entry.estimated_height_px);
                        let is_active = !entry.anchor_key.is_empty()
                            && active_key.as_deref() == Some(entry.anchor_key.as_ref());
                        inputs.push(MarginAnchorItem {
                            anchor_y,
                            height,
                            active: is_active,
                        });
                    }
                });
            });
        });
        let mut positions = Vec::with_capacity(inputs.len());
        let total_height = resolve_margin_positions(&inputs, gap, &mut positions);
        (positions, total_height)
    });

    let visible = Prop::Derived(Box::new(move || {
        !hide_empty_copy.get() || entries_copy.with(|list| !list.is_empty())
    }));

    let margin_view = Show::new(visible, move || {
        let root_tid = base_id.clone();
        let item_base = base_id.clone();
        let label = OptTextProp::Derived(Box::new(move || {
            Some(a11y_copy.get().unwrap_or(Cow::Borrowed("Margin notes")))
        }));

        let positioned_each = Prop::Derived(Box::new(move || {
            let active_key = handle.active_key();
            entries_copy.with(|list| {
                list.iter()
                    .enumerate()
                    .map(|(index, entry)| {
                        let is_active = !entry.anchor_key.is_empty()
                            && active_key.as_deref() == Some(entry.anchor_key.as_ref());
                        PositionedEntry {
                            entry: entry.clone(),
                            index,
                            is_active,
                        }
                    })
                    .collect::<Vec<_>>()
            })
        }));

        let items_view = For::new_uncompared(
            positioned_each,
            |row: &PositionedEntry| row.entry.id.clone(),
            move |sig: ReadSignal<PositionedEntry>| {
                let item_id = untrack(|| sig.with(|r| r.entry.id.clone()));
                let anchor_key = untrack(|| sig.with(|r| r.entry.anchor_key.clone()));
                let tid = format!("{item_base}-item-{item_id}");
                let is_active_memo = Memo::new(move || sig.with(|r| r.is_active));
                let body = KeyedRemount::new(
                    move || is_active_memo.get(),
                    move |&active| {
                        let render = untrack(|| sig.with(|r| Rc::clone(&r.entry.render)));
                        (render)(active)
                    },
                );
                let measure_id = item_id.clone();
                let mut item_node = Node::new()
                    .test_id(tid)
                    .data_slot("anchored-margin-item")
                    .style(move || {
                        let reduced = use_trait::<ReducedMotion>();
                        let idx = sig.with(|r| r.index);
                        let top = resolved_layout.with(|(pos, _)| {
                            pos.get(idx).map_or(0.0, |p| p.top)
                        });
                        let mut s = TypedStyle::col()
                            .position_absolute()
                            .inset_top_px(top)
                            .inset_left_px(0.0)
                            .inset_right_px(0.0)
                            .width_pct(100.0);
                        if !reduced {
                            s = s.transition_layout();
                        }
                        s
                    })
                    .on_layout(move |cx| {
                        let h = sanitize_non_neg(cx.event().height());
                        if h > 0.0 {
                            let needs_update = untrack(|| {
                                measured_heights.with(|map| {
                                    map.get(&measure_id).is_none_or(|&old| (old - h).abs() > 0.5)
                                })
                            });
                            if needs_update {
                                measured_heights.with_mut(|map| {
                                    map.insert(measure_id.clone(), h);
                                });
                            }
                        }
                    })
                    .child(body);
                if !anchor_key.is_empty() {
                    item_node =
                        handle
                            .links()
                            .passage(LinkSide::End, Rc::<str>::from(anchor_key.as_ref()), item_node);
                }
                item_node
            },
        );

        let content = handle.links().content(
            LinkSide::End,
            Node::new()
                .data_slot("anchored-margin-content")
                .style(move || {
                    let total_h = resolved_layout.with(|(_, total)| *total);
                    TypedStyle::new()
                        .position_relative()
                        .width_pct(100.0)
                        .min_height_px(total_h)
                })
                .child(items_view),
        );

        let surface_node = Node::new()
            .test_id(root_tid)
            .data_slot("anchored-margin")
            .aria(AriaProps::new().role(AriaRole::Complementary).label(label))
            .class(class_copy)
            .style(move || {
                let theme = use_theme();
                let mut s = TypedStyle::col()
                    .height_pct(100.0)
                    .min_height_px(0.0)
                    .overflow(Overflow::Auto)
                    .bg(theme.surface.sunken);
                if let Some(w) = width_copy.get().filter(|v| v.is_finite() && *v > 0.0) {
                    s = s.width_px(w).min_width_px(w).flex_shrink(0.0);
                }
                s.merge_opt(nv_style_copy.get().as_ref())
            })
            .child(content);

        handle.links().surface(LinkSide::End, surface_node)
    });

    if with.is_empty() {
        AnyView::new(margin_view)
    } else {
        AnyView::new(
            Node::new()
                .style(TypedStyle::new().display(Display::Contents))
                .with(with)
                .child(margin_view),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resolves_downward_collisions_with_min_gap() {
        let items = [
            MarginAnchorItem { anchor_y: 100.0, height: 80.0, active: false },
            MarginAnchorItem { anchor_y: 130.0, height: 60.0, active: false },
            MarginAnchorItem { anchor_y: 400.0, height: 50.0, active: false },
        ];
        let mut out = Vec::new();
        let total = resolve_margin_positions(&items, 8.0, &mut out);
        assert_eq!(out[0].top, 100.0);
        assert_eq!(out[1].top, 188.0);
        assert_eq!(out[2].top, 400.0);
        assert_eq!(total, 450.0);
    }

    #[test]
    fn active_entry_pins_at_anchor_and_packs_earlier_upward_without_overlap() {
        let items = [
            MarginAnchorItem { anchor_y: 100.0, height: 120.0, active: false },
            MarginAnchorItem { anchor_y: 150.0, height: 80.0, active: true },
            MarginAnchorItem { anchor_y: 180.0, height: 40.0, active: false },
        ];
        let mut out = Vec::new();
        let total = resolve_margin_positions(&items, 8.0, &mut out);
        assert_eq!(out[0].top, 22.0);
        assert_eq!(out[1].top, 150.0);
        assert_eq!(out[2].top, 238.0);
        assert_eq!(total, 278.0);
    }

    #[test]
    fn upward_packing_clamps_to_zero_and_cascades_downward() {
        let items = [
            MarginAnchorItem { anchor_y: 10.0, height: 120.0, active: false },
            MarginAnchorItem { anchor_y: 80.0, height: 60.0, active: true },
        ];
        let mut out = Vec::new();
        let total = resolve_margin_positions(&items, 8.0, &mut out);
        assert_eq!(out[0].top, 0.0);
        assert_eq!(out[1].top, 128.0);
        assert_eq!(total, 188.0);
    }

    #[test]
    fn unanchored_entries_stack_sequentially_without_gaps_or_overlap() {
        let items = [
            MarginAnchorItem { anchor_y: f32::NAN, height: 40.0, active: false },
            MarginAnchorItem { anchor_y: f32::NAN, height: 60.0, active: false },
            MarginAnchorItem { anchor_y: f32::NAN, height: 50.0, active: false },
        ];
        let mut out = Vec::new();
        let total = resolve_margin_positions(&items, 8.0, &mut out);
        assert_eq!(out[0].top, 0.0);
        assert_eq!(out[1].top, 48.0);
        assert_eq!(out[2].top, 116.0);
        assert_eq!(total, 166.0);
    }

    #[test]
    fn mixed_anchored_and_unanchored_entries_keep_all_items_non_overlapping() {
        let items = [
            MarginAnchorItem { anchor_y: 100.0, height: 40.0, active: false },
            MarginAnchorItem { anchor_y: f32::NAN, height: 30.0, active: false },
            MarginAnchorItem { anchor_y: 300.0, height: 50.0, active: false },
        ];
        let mut out = Vec::new();
        let total = resolve_margin_positions(&items, 8.0, &mut out);
        assert_eq!(out[0].top, 100.0);
        assert_eq!(out[1].top, 148.0);
        assert_eq!(out[2].top, 300.0);
        assert_eq!(total, 350.0);
    }
}
