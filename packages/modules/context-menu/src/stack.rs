//! Pure, backend-independent geometry solver for context-menu overlay stacks (`Menu`, optional
//! `Preview`, and one or more [`MenuAccessory`] overlays).
//!
//! Shared across Custom mode (`nativeview-primitives`), Web (`nativeview-context-menu-web`), and
//! Skia (`nativeview-context-menu-skia`) so every host places previews and accessories without
//! overlap and clamps the full stack rigidly inside the viewport.

use nativeview_abi::num::finite_or_zero;

use crate::policy::menu_viewport_margin;
use crate::types::{AccessoryAlignment, AccessoryEdge, AccessoryLocation};

/// Default logical gap between `Preview` and `Menu`.
pub const DEFAULT_STACK_GAP: f32 = 10.0;
/// Default gap separating multiple accessories stacked on the same `(location, edge)`.
pub const DEFAULT_ACCESSORY_STACK_GAP: f32 = 8.0;
/// Fallback menu size when measured dimensions are unavailable.
pub const DEFAULT_MENU_SIZE: (f32, f32) = (220.0, 200.0);
/// Fallback preview size when measured dimensions are unavailable.
pub const DEFAULT_PREVIEW_SIZE: (f32, f32) = (280.0, 116.0);
/// Fallback accessory size when measured dimensions are unavailable.
pub const DEFAULT_ACCESSORY_SIZE: (f32, f32) = (120.0, 36.0);

/// Axis-aligned rectangle in surface logical coordinates.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct StackRect {
    /// Left coordinate in logical px.
    pub x: f32,
    /// Top coordinate in logical px.
    pub y: f32,
    /// Width in logical px.
    pub w: f32,
    /// Height in logical px.
    pub h: f32,
}

impl StackRect {
    /// Creates a new [`StackRect`].
    #[inline]
    #[must_use]
    pub const fn new(x: f32, y: f32, w: f32, h: f32) -> Self {
        Self { x, y, w, h }
    }

    /// Right edge (`x + w`).
    #[inline]
    #[must_use]
    pub const fn right(self) -> f32 {
        self.x + self.w
    }

    /// Bottom edge (`y + h`).
    #[inline]
    #[must_use]
    pub const fn bottom(self) -> f32 {
        self.y + self.h
    }

    /// Returns `true` when `(px, py)` lies inside `[x, right] x [y, bottom]`.
    #[inline]
    #[must_use]
    pub fn contains(self, px: f32, py: f32) -> bool {
        px >= self.x && px <= self.right() && py >= self.y && py <= self.bottom()
    }
}

/// Placement input for one [`crate::MenuAccessory`] in [`MenuStackInput`].
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct AccessoryPlacementInput {
    /// Opaque caller key echoed back in [`MenuStackLayout::accessories`].
    pub key: usize,
    /// Anchor target surface (`Preview` or `Menu`).
    pub location: AccessoryLocation,
    /// Attachment edge on the anchor surface.
    pub edge: AccessoryEdge,
    /// Cross-axis alignment along `edge`.
    pub alignment: AccessoryAlignment,
    /// Additional horizontal offset in logical px.
    pub offset_x: f32,
    /// Additional vertical offset in logical px.
    pub offset_y: f32,
    /// Measured or estimated `(width, height)` in logical px.
    pub size: (f32, f32),
}

/// Inputs to [`compute_menu_stack`].
#[derive(Debug, Clone)]
pub struct MenuStackInput<'a> {
    /// Pointer anchor point `(x, y)` in viewport coordinates, if opened by pointer.
    pub anchor_point: Option<(f32, f32)>,
    /// Trigger bounding box in viewport coordinates, used when `anchor_point` is `None`.
    pub trigger_rect: Option<StackRect>,
    /// Viewport `(width, height)` in logical px for rigid clamping (`None` clamps to `>= margin`).
    pub viewport: Option<(f32, f32)>,
    /// Minimum inset from viewport edges in logical px.
    pub viewport_margin: f32,
    /// Gap between `Preview` and `Menu` in logical px.
    pub stack_gap: f32,
    /// Gap between sibling accessories stacked on the same `(location, edge)`.
    pub accessory_stack_gap: f32,
    /// Menu panel `(width, height)` in logical px.
    pub menu_size: (f32, f32),
    /// Optional lifted preview `(width, height)` in logical px.
    pub preview_size: Option<(f32, f32)>,
    /// Accessories to place around `Preview` / `Menu`.
    pub accessories: &'a [AccessoryPlacementInput],
    /// Whether the layout direction is right-to-left (mirrors `Leading`/`Trailing` and horizontal
    /// `Start`/`End` alignment).
    pub is_rtl: bool,
}

impl<'a> Default for MenuStackInput<'a> {
    fn default() -> Self {
        Self {
            anchor_point: None,
            trigger_rect: None,
            viewport: None,
            viewport_margin: menu_viewport_margin(),
            stack_gap: DEFAULT_STACK_GAP,
            accessory_stack_gap: DEFAULT_ACCESSORY_STACK_GAP,
            menu_size: DEFAULT_MENU_SIZE,
            preview_size: None,
            accessories: &[],
            is_rtl: false,
        }
    }
}

/// Non-overlapping, viewport-clamped rects produced by [`compute_menu_stack`].
#[derive(Debug, Clone, PartialEq)]
pub struct MenuStackLayout {
    /// Menu panel rectangle.
    pub menu: StackRect,
    /// Lifted preview rectangle, when `preview_size` was `Some`.
    pub preview: Option<StackRect>,
    /// Placed `(key, rect)` pairs matching [`MenuStackInput::accessories`] order.
    pub accessories: Vec<(usize, StackRect)>,
}

#[inline]
fn valid_size(sz: (f32, f32), fallback: (f32, f32)) -> (f32, f32) {
    let w = if sz.0.is_finite() && sz.0 > 0.0 {
        sz.0
    } else {
        fallback.0
    };
    let h = if sz.1.is_finite() && sz.1 > 0.0 {
        sz.1
    } else {
        fallback.1
    };
    (w, h)
}

/// Resolves [`AccessoryEdge::Auto`] into `Top` or `Bottom` based on available viewport space above
/// vs below `target`. Defaults to `Top` when viewport is absent or space is equal.
#[inline]
fn resolve_auto_edge(
    edge: AccessoryEdge,
    target: StackRect,
    viewport: Option<(f32, f32)>,
    margin: f32,
) -> AccessoryEdge {
    if edge != AccessoryEdge::Auto {
        return edge;
    }
    if let Some((_, vh)) = viewport {
        let space_above = target.y - margin;
        let space_below = (vh - margin) - target.bottom();
        if space_below > space_above {
            AccessoryEdge::Bottom
        } else {
            AccessoryEdge::Top
        }
    } else {
        AccessoryEdge::Top
    }
}

/// Resolves cross-axis `(position, length, pinned_to_viewport)` for an accessory alignment.
#[inline]
fn align_cross_axis(
    target_start: f32,
    target_len: f32,
    item_len: f32,
    offset: f32,
    align: AccessoryAlignment,
    flip: bool,
    viewport_len: Option<f32>,
    margin: f32,
) -> (f32, f32, bool) {
    match align {
        AccessoryAlignment::StretchTarget => {
            let len = if target_len > 0.0 { target_len } else { item_len };
            (target_start + offset, len, false)
        }
        AccessoryAlignment::StretchScreen => {
            if let Some(vlen) = viewport_len {
                let avail = (vlen - 2.0 * margin).max(0.0);
                let len = if avail > 0.0 { avail } else { item_len };
                let max_pos = (vlen - margin - len).max(margin);
                let pos = (margin + offset).clamp(margin, max_pos);
                (pos, len, true)
            } else {
                let len = if target_len > 0.0 { target_len } else { item_len };
                (target_start + offset, len, false)
            }
        }
        AccessoryAlignment::Start | AccessoryAlignment::Center | AccessoryAlignment::End => {
            let effective = if flip {
                match align {
                    AccessoryAlignment::Start => AccessoryAlignment::End,
                    AccessoryAlignment::End => AccessoryAlignment::Start,
                    other => other,
                }
            } else {
                align
            };
            let pos = match effective {
                AccessoryAlignment::Start => target_start,
                AccessoryAlignment::Center => target_start + (target_len - item_len) * 0.5,
                AccessoryAlignment::End => target_start + target_len - item_len,
                AccessoryAlignment::StretchTarget | AccessoryAlignment::StretchScreen => {
                    target_start
                }
            };
            (pos + offset, item_len, false)
        }
    }
}

#[inline]
fn slot_index(loc: AccessoryLocation, edge: AccessoryEdge) -> usize {
    let l = match loc {
        AccessoryLocation::Preview => 0,
        AccessoryLocation::Menu => 1,
    };
    let e = match edge {
        AccessoryEdge::Top | AccessoryEdge::Auto => 0,
        AccessoryEdge::Bottom => 1,
        AccessoryEdge::Leading => 2,
        AccessoryEdge::Trailing => 3,
    };
    l * 4 + e
}

fn place_menu_and_preview(
    anchor_point: Option<(f32, f32)>,
    trigger: Option<StackRect>,
    viewport: Option<(f32, f32)>,
    menu_size: (f32, f32),
    preview_sz: Option<(f32, f32)>,
    between_gap: f32,
    is_rtl: bool,
) -> (StackRect, Option<StackRect>) {
    let (menu_w, menu_h) = menu_size;
    // Menus share the leading edge of what they belong to.
    let leading = |start: f32, len: f32, item: f32| if is_rtl { start + len - item } else { start };
    if let Some((ax, ay)) = anchor_point {
        // Open away from the pointer: towards the reading direction, or the other way when that
        // side has no room.
        let fits_after = viewport.is_none_or(|(vw, _)| ax + menu_w <= vw);
        let ax = if (is_rtl && ax >= menu_w) || !fits_after { ax - menu_w } else { ax };
        if let Some((pw, ph)) = preview_sz {
            let menu_r = StackRect::new(ax, ay, menu_w, menu_h);
            let pv_r = StackRect::new(leading(ax, menu_w, pw), ay - ph - between_gap, pw, ph);
            (menu_r, Some(pv_r))
        } else {
            (StackRect::new(ax, ay, menu_w, menu_h), None)
        }
    } else if let Some(tr) = trigger {
        if let Some((pw, ph)) = preview_sz {
            let x = tr.x + (tr.w - pw) * 0.5;
            let pv_r = StackRect::new(x, tr.y, pw, ph);
            let menu_r = StackRect::new(leading(x, pw, menu_w), pv_r.bottom() + between_gap, menu_w, menu_h);
            (menu_r, Some(pv_r))
        } else {
            let x = leading(tr.x, tr.w, menu_w);
            let menu_r = StackRect::new(x, tr.y + tr.h + 6.0, menu_w, menu_h);
            (menu_r, None)
        }
    } else if let Some((vw, vh)) = viewport {
        if let Some((pw, ph)) = preview_sz {
            let x = (vw - pw.max(menu_w)) * 0.5;
            let total_h = ph + between_gap + menu_h;
            let pv_y = (vh - total_h) * 0.5;
            let pv_r = StackRect::new(x, pv_y, pw, ph);
            let menu_r = StackRect::new(x, pv_r.bottom() + between_gap, menu_w, menu_h);
            (menu_r, Some(pv_r))
        } else {
            let menu_r = StackRect::new((vw - menu_w) * 0.5, (vh - menu_h) * 0.5, menu_w, menu_h);
            (menu_r, None)
        }
    } else if let Some((pw, ph)) = preview_sz {
        let pv_r = StackRect::new(48.0, 64.0, pw, ph);
        let menu_r = StackRect::new(48.0, pv_r.bottom() + between_gap, menu_w, menu_h);
        (menu_r, Some(pv_r))
    } else {
        (StackRect::new(48.0, 48.0, menu_w, menu_h), None)
    }
}

/// Computes non-overlapping, rigidly viewport-clamped rects for a context menu panel, optional
/// lifted preview, and any attached [`crate::MenuAccessory`] overlays.
#[must_use]
pub fn compute_menu_stack(input: &MenuStackInput<'_>) -> MenuStackLayout {
    let menu_sz = valid_size(input.menu_size, DEFAULT_MENU_SIZE);
    let preview_sz = input
        .preview_size
        .map(|s| valid_size(s, DEFAULT_PREVIEW_SIZE));
    let has_preview = preview_sz.is_some();
    let stack_gap = if input.stack_gap.is_finite() && input.stack_gap >= 0.0 {
        input.stack_gap
    } else {
        DEFAULT_STACK_GAP
    };
    let acc_gap = if input.accessory_stack_gap.is_finite() && input.accessory_stack_gap >= 0.0 {
        input.accessory_stack_gap
    } else {
        DEFAULT_ACCESSORY_STACK_GAP
    };
    let margin = if input.viewport_margin.is_finite() && input.viewport_margin >= 0.0 {
        input.viewport_margin
    } else {
        menu_viewport_margin()
    };

    let viewport = input.viewport.and_then(|(vw, vh)| {
        (vw.is_finite() && vh.is_finite() && vw > 0.0 && vh > 0.0).then_some((vw, vh))
    });
    let anchor_point = input
        .anchor_point
        .filter(|(x, y)| x.is_finite() && y.is_finite());
    let trigger = input.trigger_rect.filter(|r| {
        r.x.is_finite()
            && r.y.is_finite()
            && r.w.is_finite()
            && r.h.is_finite()
            && (r.w > 0.0 || r.h > 0.0)
    });

    // Resolve `AccessoryEdge::Auto` against the initial anchor positions so flipped accessories
    // sitting between Preview and Menu are also reserved in `between_gap`.
    let (init_menu, init_preview) =
        place_menu_and_preview(anchor_point, trigger, viewport, menu_sz, preview_sz, stack_gap, input.is_rtl);
    let resolved_edges: Vec<AccessoryEdge> = input
        .accessories
        .iter()
        .map(|acc| {
            let target = match (acc.location, init_preview) {
                (AccessoryLocation::Preview, Some(pv)) => pv,
                _ => init_menu,
            };
            resolve_auto_edge(acc.edge, target, viewport, margin)
        })
        .collect();

    // Reserve extra vertical gap between Preview and Menu when accessories sit between them.
    let mut between_gap = stack_gap;
    if has_preview {
        let mut pb_stack = 0.0f32;
        let mut preview_bottom_span = 0.0f32;
        let mut mt_stack = 0.0f32;
        let mut menu_top_span = 0.0f32;
        for (acc, &edge) in input.accessories.iter().zip(&resolved_edges) {
            let (_, ah) = valid_size(acc.size, DEFAULT_ACCESSORY_SIZE);
            let oy = finite_or_zero(acc.offset_y);
            match (acc.location, edge) {
                (AccessoryLocation::Preview, AccessoryEdge::Bottom) => {
                    let reach = (pb_stack + oy + ah).max(0.0);
                    preview_bottom_span = preview_bottom_span.max(reach);
                    pb_stack += ah + acc_gap;
                }
                (AccessoryLocation::Menu, AccessoryEdge::Top) => {
                    let reach = (mt_stack - oy + ah).max(0.0);
                    menu_top_span = menu_top_span.max(reach);
                    mt_stack += ah + acc_gap;
                }
                _ => {}
            }
        }
        if preview_bottom_span > 0.0 {
            between_gap += preview_bottom_span + stack_gap;
        }
        if menu_top_span > 0.0 {
            between_gap += menu_top_span + stack_gap;
        }
    }

    // 1. Place Menu and optional Preview relative to the anchor / trigger / viewport.
    let (mut menu, mut preview) =
        place_menu_and_preview(anchor_point, trigger, viewport, menu_sz, preview_sz, between_gap, input.is_rtl);

    // 2. Place each Accessory relative to its anchor surface, stacking siblings on the same edge.
    let mut edge_stacks = [0.0f32; 8];
    let mut accessories = Vec::with_capacity(input.accessories.len());
    let mut screen_pins = Vec::with_capacity(input.accessories.len());
    for (acc, &edge) in input.accessories.iter().zip(&resolved_edges) {
        let (aw, ah) = valid_size(acc.size, DEFAULT_ACCESSORY_SIZE);
        let ox = finite_or_zero(acc.offset_x);
        let oy = finite_or_zero(acc.offset_y);
        let (eff_loc, target) = match (acc.location, preview) {
            (AccessoryLocation::Preview, Some(pv)) => (AccessoryLocation::Preview, pv),
            _ => (AccessoryLocation::Menu, menu),
        };
        let slot = slot_index(eff_loc, edge);
        let stack_off = edge_stacks[slot];
        let place_left = (edge == AccessoryEdge::Leading && !input.is_rtl)
            || (edge == AccessoryEdge::Trailing && input.is_rtl);
        let (rect, pin_x, pin_y) = match edge {
            AccessoryEdge::Top | AccessoryEdge::Auto => {
                let (x, w, px) = align_cross_axis(
                    target.x,
                    target.w,
                    aw,
                    ox,
                    acc.alignment,
                    input.is_rtl,
                    viewport.map(|(vw, _)| vw),
                    margin,
                );
                let y = target.y - ah + oy - stack_off;
                edge_stacks[slot] += ah + acc_gap;
                (StackRect::new(x, y, w, ah), px, false)
            }
            AccessoryEdge::Bottom => {
                let (x, w, px) = align_cross_axis(
                    target.x,
                    target.w,
                    aw,
                    ox,
                    acc.alignment,
                    input.is_rtl,
                    viewport.map(|(vw, _)| vw),
                    margin,
                );
                let y = target.bottom() + oy + stack_off;
                edge_stacks[slot] += ah + acc_gap;
                (StackRect::new(x, y, w, ah), px, false)
            }
            AccessoryEdge::Leading | AccessoryEdge::Trailing if place_left => {
                let eff_ox = if input.is_rtl { -ox } else { ox };
                let x = target.x - aw + eff_ox - stack_off;
                let (y, h, py) = align_cross_axis(
                    target.y,
                    target.h,
                    ah,
                    oy,
                    acc.alignment,
                    false,
                    viewport.map(|(_, vh)| vh),
                    margin,
                );
                edge_stacks[slot] += aw + acc_gap;
                (StackRect::new(x, y, aw, h), false, py)
            }
            AccessoryEdge::Leading | AccessoryEdge::Trailing => {
                let eff_ox = if input.is_rtl { -ox } else { ox };
                let x = target.right() + eff_ox + stack_off;
                let (y, h, py) = align_cross_axis(
                    target.y,
                    target.h,
                    ah,
                    oy,
                    acc.alignment,
                    false,
                    viewport.map(|(_, vh)| vh),
                    margin,
                );
                edge_stacks[slot] += aw + acc_gap;
                (StackRect::new(x, y, aw, h), false, py)
            }
        };
        accessories.push((acc.key, rect));
        screen_pins.push((pin_x, pin_y));
    }

    // 3. Rigidly clamp the union bounding box inside the viewport (or >= margin), keeping
    //    `StretchScreen` axes pinned to the viewport safe area.
    let mut min_x = menu.x;
    let mut min_y = menu.y;
    let mut max_x = menu.right();
    let mut max_y = menu.bottom();
    if let Some(pv) = preview {
        min_x = min_x.min(pv.x);
        min_y = min_y.min(pv.y);
        max_x = max_x.max(pv.right());
        max_y = max_y.max(pv.bottom());
    }
    for ((_, r), &(pin_x, pin_y)) in accessories.iter().zip(&screen_pins) {
        if !pin_x {
            min_x = min_x.min(r.x);
            max_x = max_x.max(r.right());
        }
        if !pin_y {
            min_y = min_y.min(r.y);
            max_y = max_y.max(r.bottom());
        }
    }

    let mut dx = 0.0f32;
    let mut dy = 0.0f32;
    if let Some((vw, vh)) = viewport {
        if max_x > vw - margin {
            dx -= max_x - (vw - margin);
        }
        if min_x + dx < margin {
            dx = margin - min_x;
        }
        if max_y > vh - margin {
            dy -= max_y - (vh - margin);
        }
        if min_y + dy < margin {
            dy = margin - min_y;
        }
    } else {
        if min_x < margin {
            dx = margin - min_x;
        }
        if min_y < margin {
            dy = margin - min_y;
        }
    }

    if dx != 0.0 || dy != 0.0 {
        menu.x += dx;
        menu.y += dy;
        if let Some(pv) = preview.as_mut() {
            pv.x += dx;
            pv.y += dy;
        }
        for ((_, r), &(pin_x, pin_y)) in accessories.iter_mut().zip(&screen_pins) {
            if !pin_x {
                r.x += dx;
            }
            if !pin_y {
                r.y += dy;
            }
        }
    }

    MenuStackLayout {
        menu,
        preview,
        accessories,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn place(anchor: (f32, f32), is_rtl: bool) -> StackRect {
        compute_menu_stack(&MenuStackInput {
            anchor_point: Some(anchor),
            viewport: Some((1000.0, 800.0)),
            menu_size: (220.0, 300.0),
            is_rtl,
            ..MenuStackInput::default()
        })
        .menu
    }

    #[test]
    fn pointer_menu_opens_in_reading_direction_and_flips_without_room() {
        assert_eq!(place((400.0, 100.0), false).x, 400.0);
        assert_eq!(place((900.0, 100.0), false).right(), 900.0);
        assert_eq!(place((400.0, 100.0), true).right(), 400.0);
        assert_eq!(place((100.0, 100.0), true).x, 100.0);
        assert_eq!(place((400.0, 780.0), false).bottom(), 800.0 - menu_viewport_margin());
    }

    #[test]
    fn preview_covers_its_trigger_and_menu_shares_its_leading_edge() {
        let trigger = StackRect::new(40.0, 200.0, 320.0, 60.0);
        let place = |is_rtl| {
            compute_menu_stack(&MenuStackInput {
                trigger_rect: Some(trigger),
                viewport: Some((1000.0, 800.0)),
                menu_size: (220.0, 300.0),
                preview_size: Some((trigger.w, trigger.h)),
                is_rtl,
                ..MenuStackInput::default()
            })
        };
        let (ltr, rtl) = (place(false), place(true));
        assert_eq!((ltr.preview, rtl.preview), (Some(trigger), Some(trigger)));
        assert_eq!(ltr.menu.x, trigger.x);
        assert_eq!(rtl.menu.right(), trigger.right());
        assert_eq!(ltr.menu.y, trigger.bottom() + DEFAULT_STACK_GAP);
    }
}
