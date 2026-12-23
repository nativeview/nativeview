//! Pure geometry solver for Custom-mode `context_menu` overlay stacks (`Preview`, `Content`,
//! and one or more [`MenuAccessory`] overlays).
//!
//! Guarantees:
//! - Programmatic opens (`anchor_point == None`) never collapse to `(0, 0)`: they anchor to the
//!   trigger's laid-out rect, else viewport center, else a non-zero inset.
//! - When `Preview` is present, `Preview` is positioned strictly above `Content` with a clean gap
//!   (expanded automatically when `(Preview, Bottom)` or `(Menu, Top)` accessories sit between them).
//! - Each `Accessory` is placed relative to its `location` (`Preview` or `Menu`), `edge`,
//!   `alignment`, and `(offset_x, offset_y)` without overlapping `Preview`, `Content`, or sibling
//!   accessories sharing the same `(location, edge)`.
//! - The entire stack bounding box is rigidly clamped inside the viewport (or non-negative margin
//!   when no viewport is known).

use nativeview_context_menu::{AccessoryAlignment, AccessoryEdge, AccessoryLocation};
use nativeview_engine::LayoutRect;

/// Default logical gap between `Preview` and `Content` in Custom mode.
pub(super) const STACK_GAP: f32 = 10.0;
/// Default gap separating multiple accessories stacked on the same `(location, edge)`.
pub(super) const ACCESSORY_STACK_GAP: f32 = 8.0;
/// Minimum distance from viewport edges when clamping the custom stack.
pub(super) const VIEWPORT_MARGIN: f32 = 12.0;
/// Fallback menu size before `LayoutEvent::Layout` reports measured dimensions.
pub(super) const DEFAULT_MENU_SIZE: (f32, f32) = (220.0, 200.0);
/// Fallback preview size before `LayoutEvent::Layout` reports measured dimensions.
pub(super) const DEFAULT_PREVIEW_SIZE: (f32, f32) = (280.0, 116.0);
/// Fallback accessory size before `LayoutEvent::Layout` reports measured dimensions.
pub(super) const DEFAULT_ACCESSORY_SIZE: (f32, f32) = (120.0, 36.0);

#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct BoxRect {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

impl BoxRect {
    #[inline]
    pub const fn new(x: f32, y: f32, w: f32, h: f32) -> Self {
        Self { x, y, w, h }
    }

    #[inline]
    pub const fn right(self) -> f32 {
        self.x + self.w
    }

    #[inline]
    pub const fn bottom(self) -> f32 {
        self.y + self.h
    }
}

#[derive(Debug, Clone, Copy)]
pub(super) struct AccessoryLayoutInput {
    pub key: usize,
    pub location: AccessoryLocation,
    pub edge: AccessoryEdge,
    pub alignment: AccessoryAlignment,
    pub offset_x: f32,
    pub offset_y: f32,
    pub size: (f32, f32),
}

#[derive(Debug, Clone)]
pub(super) struct CustomStackInput<'a> {
    pub anchor_point: Option<(f32, f32)>,
    pub trigger_rect: Option<LayoutRect>,
    pub viewport: Option<(f32, f32)>,
    pub menu_size: (f32, f32),
    pub preview_size: Option<(f32, f32)>,
    pub accessories: &'a [AccessoryLayoutInput],
}

#[derive(Debug, Clone, PartialEq)]
pub(super) struct CustomStackLayout {
    pub menu: BoxRect,
    pub preview: Option<BoxRect>,
    pub accessories: Vec<(usize, BoxRect)>,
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

#[inline]
fn finite_or_zero(v: f32) -> f32 {
    if v.is_finite() { v } else { 0.0 }
}

#[inline]
fn align_axis(target_start: f32, target_len: f32, item_len: f32, align: AccessoryAlignment) -> f32 {
    match align {
        AccessoryAlignment::Start => target_start,
        AccessoryAlignment::Center => target_start + (target_len - item_len) * 0.5,
        AccessoryAlignment::End => target_start + target_len - item_len,
    }
}

#[inline]
fn slot_index(loc: AccessoryLocation, edge: AccessoryEdge) -> usize {
    let l = match loc {
        AccessoryLocation::Preview => 0,
        AccessoryLocation::Menu => 1,
    };
    let e = match edge {
        AccessoryEdge::Top => 0,
        AccessoryEdge::Bottom => 1,
        AccessoryEdge::Leading => 2,
        AccessoryEdge::Trailing => 3,
    };
    l * 4 + e
}

pub(super) fn compute_custom_stack(input: &CustomStackInput<'_>) -> CustomStackLayout {
    let (menu_w, menu_h) = valid_size(input.menu_size, DEFAULT_MENU_SIZE);
    let preview_sz = input
        .preview_size
        .map(|s| valid_size(s, DEFAULT_PREVIEW_SIZE));
    let has_preview = preview_sz.is_some();

    let viewport = input.viewport.and_then(|(vw, vh)| {
        (vw.is_finite() && vh.is_finite() && vw > 0.0 && vh > 0.0).then_some((vw, vh))
    });
    let trigger = input.trigger_rect.filter(|r| {
        r.x.is_finite()
            && r.y.is_finite()
            && r.width.is_finite()
            && r.height.is_finite()
            && (r.width > 0.0 || r.height > 0.0)
    });

    // Reserve extra gap between Preview and Menu when accessories attach between them so they
    // never collide with either surface.
    let mut between_gap = STACK_GAP;
    if has_preview {
        let mut preview_bottom_span = 0.0f32;
        let mut menu_top_span = 0.0f32;
        for acc in input.accessories {
            let (_, ah) = valid_size(acc.size, DEFAULT_ACCESSORY_SIZE);
            let oy = finite_or_zero(acc.offset_y);
            match (acc.location, acc.edge) {
                (AccessoryLocation::Preview, AccessoryEdge::Bottom) => {
                    let extra = if preview_bottom_span > 0.0 {
                        ACCESSORY_STACK_GAP
                    } else {
                        oy.max(0.0)
                    };
                    preview_bottom_span += extra + ah;
                }
                (AccessoryLocation::Menu, AccessoryEdge::Top) => {
                    let extra = if menu_top_span > 0.0 {
                        ACCESSORY_STACK_GAP
                    } else {
                        (-oy).max(0.0)
                    };
                    menu_top_span += extra + ah;
                }
                _ => {}
            }
        }
        if preview_bottom_span > 0.0 {
            between_gap += preview_bottom_span + STACK_GAP;
        }
        if menu_top_span > 0.0 {
            between_gap += menu_top_span + STACK_GAP;
        }
    }

    // 1. Place Menu and optional Preview relative to the anchor / trigger / viewport.
    let (mut menu, mut preview) = if let Some((ax, ay)) = input
        .anchor_point
        .filter(|(x, y)| x.is_finite() && y.is_finite())
    {
        if let Some((pw, ph)) = preview_sz {
            let menu_r = BoxRect::new(ax, ay, menu_w, menu_h);
            let pv_r = BoxRect::new(ax, ay - ph - between_gap, pw, ph);
            (menu_r, Some(pv_r))
        } else {
            (BoxRect::new(ax, ay, menu_w, menu_h), None)
        }
    } else if let Some(tr) = trigger {
        if let Some((pw, ph)) = preview_sz {
            let x = tr.x + (tr.width - pw) * 0.5;
            let pv_r = BoxRect::new(x, tr.y, pw, ph);
            let menu_r = BoxRect::new(x, pv_r.bottom() + between_gap, menu_w, menu_h);
            (menu_r, Some(pv_r))
        } else {
            let x = tr.x + (tr.width - menu_w) * 0.5;
            let menu_r = BoxRect::new(x, tr.y + tr.height + 6.0, menu_w, menu_h);
            (menu_r, None)
        }
    } else if let Some((vw, vh)) = viewport {
        if let Some((pw, ph)) = preview_sz {
            let x = (vw - pw.max(menu_w)) * 0.5;
            let total_h = ph + between_gap + menu_h;
            let pv_y = (vh - total_h) * 0.5;
            let pv_r = BoxRect::new(x, pv_y, pw, ph);
            let menu_r = BoxRect::new(x, pv_r.bottom() + between_gap, menu_w, menu_h);
            (menu_r, Some(pv_r))
        } else {
            let menu_r = BoxRect::new((vw - menu_w) * 0.5, (vh - menu_h) * 0.5, menu_w, menu_h);
            (menu_r, None)
        }
    } else if let Some((pw, ph)) = preview_sz {
        let pv_r = BoxRect::new(48.0, 64.0, pw, ph);
        let menu_r = BoxRect::new(48.0, pv_r.bottom() + between_gap, menu_w, menu_h);
        (menu_r, Some(pv_r))
    } else {
        (BoxRect::new(48.0, 48.0, menu_w, menu_h), None)
    };

    // 2. Place each Accessory relative to its anchor surface, stacking siblings on the same edge.
    let mut edge_stacks = [0.0f32; 8];
    let mut accessories = Vec::with_capacity(input.accessories.len());
    for acc in input.accessories {
        let (aw, ah) = valid_size(acc.size, DEFAULT_ACCESSORY_SIZE);
        let ox = finite_or_zero(acc.offset_x);
        let oy = finite_or_zero(acc.offset_y);
        let (eff_loc, target) = match (acc.location, preview) {
            (AccessoryLocation::Preview, Some(pv)) => (AccessoryLocation::Preview, pv),
            _ => (AccessoryLocation::Menu, menu),
        };
        let slot = slot_index(eff_loc, acc.edge);
        let stack_off = edge_stacks[slot];
        let rect = match acc.edge {
            AccessoryEdge::Top => {
                let x = align_axis(target.x, target.w, aw, acc.alignment) + ox;
                let y = target.y - ah + oy - stack_off;
                edge_stacks[slot] += ah + ACCESSORY_STACK_GAP;
                BoxRect::new(x, y, aw, ah)
            }
            AccessoryEdge::Bottom => {
                let x = align_axis(target.x, target.w, aw, acc.alignment) + ox;
                let y = target.bottom() + oy + stack_off;
                edge_stacks[slot] += ah + ACCESSORY_STACK_GAP;
                BoxRect::new(x, y, aw, ah)
            }
            AccessoryEdge::Leading => {
                let x = target.x - aw + ox - stack_off;
                let y = align_axis(target.y, target.h, ah, acc.alignment) + oy;
                edge_stacks[slot] += aw + ACCESSORY_STACK_GAP;
                BoxRect::new(x, y, aw, ah)
            }
            AccessoryEdge::Trailing => {
                let x = target.right() + ox + stack_off;
                let y = align_axis(target.y, target.h, ah, acc.alignment) + oy;
                edge_stacks[slot] += aw + ACCESSORY_STACK_GAP;
                BoxRect::new(x, y, aw, ah)
            }
        };
        accessories.push((acc.key, rect));
    }

    // 3. Clamp the entire stack bounding box rigidly inside the viewport (or >= VIEWPORT_MARGIN).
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
    for (_, r) in &accessories {
        min_x = min_x.min(r.x);
        min_y = min_y.min(r.y);
        max_x = max_x.max(r.right());
        max_y = max_y.max(r.bottom());
    }

    let mut dx = 0.0f32;
    let mut dy = 0.0f32;
    if let Some((vw, vh)) = viewport {
        if max_x > vw - VIEWPORT_MARGIN {
            dx -= max_x - (vw - VIEWPORT_MARGIN);
        }
        if min_x + dx < VIEWPORT_MARGIN {
            dx = VIEWPORT_MARGIN - min_x;
        }
        if max_y > vh - VIEWPORT_MARGIN {
            dy -= max_y - (vh - VIEWPORT_MARGIN);
        }
        if min_y + dy < VIEWPORT_MARGIN {
            dy = VIEWPORT_MARGIN - min_y;
        }
    } else {
        if min_x < VIEWPORT_MARGIN {
            dx = VIEWPORT_MARGIN - min_x;
        }
        if min_y < VIEWPORT_MARGIN {
            dy = VIEWPORT_MARGIN - min_y;
        }
    }

    if dx != 0.0 || dy != 0.0 {
        menu.x += dx;
        menu.y += dy;
        if let Some(pv) = preview.as_mut() {
            pv.x += dx;
            pv.y += dy;
        }
        for (_, r) in &mut accessories {
            r.x += dx;
            r.y += dy;
        }
    }

    CustomStackLayout {
        menu,
        preview,
        accessories,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rects_overlap(a: BoxRect, b: BoxRect) -> bool {
        a.x < b.right() && b.x < a.right() && a.y < b.bottom() && b.y < a.bottom()
    }

    #[test]
    fn programmatic_open_anchors_to_trigger_never_zero_and_stacks_preview_above_menu() {
        let acc = [AccessoryLayoutInput {
            key: 1,
            location: AccessoryLocation::Preview,
            edge: AccessoryEdge::Top,
            alignment: AccessoryAlignment::Center,
            offset_x: 0.0,
            offset_y: -12.0,
            size: (120.0, 36.0),
        }];
        let out = compute_custom_stack(&CustomStackInput {
            anchor_point: None,
            trigger_rect: Some(LayoutRect {
                x: 340.0,
                y: 260.0,
                width: 720.0,
                height: 76.0,
            }),
            viewport: Some((1440.0, 900.0)),
            menu_size: (220.0, 240.0),
            preview_size: Some((280.0, 116.0)),
            accessories: &acc,
        });

        let pv = out.preview.expect("preview rect");
        let a0 = out.accessories[0].1;
        assert!(pv.x > 0.0 && pv.y > 0.0, "preview must not be at (0,0): {pv:?}");
        assert!(out.menu.x > 0.0 && out.menu.y > 0.0, "menu must not be at (0,0)");
        assert!(pv.bottom() + STACK_GAP <= out.menu.y + 0.01, "preview must sit above menu");
        assert!(a0.bottom() <= pv.y - 11.9, "top accessory must sit 12px above preview");
        assert!(!rects_overlap(pv, out.menu));
        assert!(!rects_overlap(a0, pv));
        assert!(!rects_overlap(a0, out.menu));
    }

    #[test]
    fn programmatic_open_without_trigger_or_viewport_never_positions_at_origin() {
        let acc = [AccessoryLayoutInput {
            key: 1,
            location: AccessoryLocation::Preview,
            edge: AccessoryEdge::Top,
            alignment: AccessoryAlignment::Center,
            offset_x: 0.0,
            offset_y: -12.0,
            size: (120.0, 36.0),
        }];
        let out = compute_custom_stack(&CustomStackInput {
            anchor_point: None,
            trigger_rect: None,
            viewport: None,
            menu_size: (220.0, 200.0),
            preview_size: Some((280.0, 116.0)),
            accessories: &acc,
        });

        let pv = out.preview.expect("preview");
        let a0 = out.accessories[0].1;
        assert!(a0.y >= VIEWPORT_MARGIN);
        assert!(pv.x >= VIEWPORT_MARGIN && pv.y >= a0.bottom());
        assert!(out.menu.y >= pv.bottom() + STACK_GAP - 0.01);
        assert!(!rects_overlap(pv, out.menu));
        assert!(!rects_overlap(a0, pv));
    }

    #[test]
    fn multi_accessories_between_preview_and_menu_and_viewport_clamping_never_overlap() {
        let acc = [
            AccessoryLayoutInput {
                key: 1,
                location: AccessoryLocation::Preview,
                edge: AccessoryEdge::Top,
                alignment: AccessoryAlignment::Center,
                offset_x: 0.0,
                offset_y: -12.0,
                size: (140.0, 36.0),
            },
            AccessoryLayoutInput {
                key: 2,
                location: AccessoryLocation::Preview,
                edge: AccessoryEdge::Bottom,
                alignment: AccessoryAlignment::Start,
                offset_x: 0.0,
                offset_y: 8.0,
                size: (160.0, 32.0),
            },
            AccessoryLayoutInput {
                key: 3,
                location: AccessoryLocation::Menu,
                edge: AccessoryEdge::Bottom,
                alignment: AccessoryAlignment::End,
                offset_x: 0.0,
                offset_y: 8.0,
                size: (140.0, 30.0),
            },
            AccessoryLayoutInput {
                key: 4,
                location: AccessoryLocation::Menu,
                edge: AccessoryEdge::Trailing,
                alignment: AccessoryAlignment::Start,
                offset_x: 10.0,
                offset_y: 0.0,
                size: (80.0, 40.0),
            },
        ];

        // Open right at the bottom-right corner to verify rigid viewport clamping!
        let out = compute_custom_stack(&CustomStackInput {
            anchor_point: Some((1430.0, 890.0)),
            trigger_rect: None,
            viewport: Some((1440.0, 900.0)),
            menu_size: (220.0, 220.0),
            preview_size: Some((260.0, 120.0)),
            accessories: &acc,
        });

        let pv = out.preview.expect("preview");
        let mut all = vec![pv, out.menu];
        for (_, r) in &out.accessories {
            all.push(*r);
        }
        for (i, a) in all.iter().enumerate() {
            assert!(a.x >= VIEWPORT_MARGIN - 0.01 && a.right() <= 1440.0 - VIEWPORT_MARGIN + 0.01, "x out of viewport: {a:?}");
            assert!(a.y >= VIEWPORT_MARGIN - 0.01 && a.bottom() <= 900.0 - VIEWPORT_MARGIN + 0.01, "y out of viewport: {a:?}");
            for b in &all[i + 1..] {
                assert!(!rects_overlap(*a, *b), "rects overlap: {a:?} vs {b:?}");
            }
        }
    }

    #[test]
    fn dismiss_hook_bumps_native_revision_and_closes_custom_overlay() {
        use std::cell::RefCell;
        use std::rc::Rc;

        use nativeview_abi::{FrameId, SurfaceId};
        use nativeview_backend_headless::HeadlessBackend;
        use nativeview_context_menu::{
            ContextMenu as ContextMenuTable, ContextMenuSpec, MenuAction,
        };
        use nativeview_interop::traits::{RealizedTables, TraitOverrides};
        use nativeview_store::NvTable;
        use nativeview_tables::tables::{Layout, Position};
        use nativeview_tables::TestIdExt;
        use nativeview_view::{AnyView, ChildrenFn, ReactiveSurface, Text, TraitScope};

        use crate::presentation::PresentationPolicy;
        use crate::widgets::overlays::context_menu::{
            use_context_menu_dismiss, Accessory, Content, Preview, Root, Trigger,
        };

        let dismiss_cell: Rc<RefCell<Option<nativeview_reactive::Callback<()>>>> =
            Rc::new(RefCell::new(None));
        let dismiss_native = Rc::clone(&dismiss_cell);
        let mut native_surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
            let dismiss_native = Rc::clone(&dismiss_native);
            let spec = ContextMenuSpec::new(vec![MenuAction::new(1, "Pin").into()]);
            let menu = Root::builder()
                .presentation(PresentationPolicy::NATIVE)
                .spec(spec)
                .children(AnyView::new((
                    Trigger::builder()
                        .test_id("nat-trig")
                        .children(AnyView::new(Text("Card")))
                        .build(),
                    Accessory::builder()
                        .children(ChildrenFn::new(move || {
                            *dismiss_native.borrow_mut() = Some(use_context_menu_dismiss());
                            AnyView::new(Text("React"))
                        }))
                        .build(),
                )))
                .build();
            let host = RealizedTables::from_keys([ContextMenuTable::DESC.key.0]);
            TraitScope::new(TraitOverrides::new().with::<RealizedTables>(host), menu)
        });
        let mut headless = HeadlessBackend::new();
        native_surface.commit_to(FrameId(1), &mut headless).unwrap();
        let trig = native_surface.store().find_by_test_id("nat-trig").unwrap();
        assert_eq!(
            native_surface.store().try_row::<ContextMenuTable>(trig).unwrap().dismiss_revision(),
            0
        );
        native_surface.run_in_runtime(|| {
            dismiss_cell.borrow().unwrap().call(());
        });
        native_surface.commit_to(FrameId(2), &mut headless).unwrap();
        assert_eq!(
            native_surface.store().try_row::<ContextMenuTable>(trig).unwrap().dismiss_revision(),
            1
        );

        let custom_dismiss: Rc<RefCell<Option<nativeview_reactive::Callback<()>>>> =
            Rc::new(RefCell::new(None));
        let custom_dismiss_cb = Rc::clone(&custom_dismiss);
        let mut custom_surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
            let custom_dismiss_cb = Rc::clone(&custom_dismiss_cb);
            Root::builder()
                .presentation(PresentationPolicy::CUSTOM)
                .default_open(true)
                .children(AnyView::new((
                    Trigger::builder()
                        .test_id("cust-trig")
                        .children(AnyView::new(Text("Target")))
                        .build(),
                    Preview::builder()
                        .children(ChildrenFn::new(|| AnyView::new(Text("Preview"))))
                        .build(),
                    Accessory::builder()
                        .children(ChildrenFn::new(move || {
                            *custom_dismiss_cb.borrow_mut() = Some(use_context_menu_dismiss());
                            AnyView::new(Text("React"))
                        }))
                        .build(),
                    Content::builder()
                        .test_id("cust-content")
                        .children(ChildrenFn::new(|| AnyView::new(Text("Menu"))))
                        .build(),
                )))
                .build()
        });
        custom_surface.commit_to(FrameId(1), &mut headless).unwrap();
        let content = custom_surface.store().find_by_test_id("cust-content").unwrap();
        let content_lay = custom_surface.store().try_row::<Layout>(content).unwrap();
        assert_eq!(content_lay.position(), Position::Fixed);
        assert!(content_lay.inset_left().value() > 0.0);
        assert!(content_lay.inset_top().value() > 0.0);

        custom_surface.run_in_runtime(|| {
            custom_dismiss.borrow().unwrap().call(());
        });
        custom_surface.commit_to(FrameId(2), &mut headless).unwrap();
        assert!(custom_surface.store().find_by_test_id("cust-content").is_none());
    }
}
