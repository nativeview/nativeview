//! Pure geometry solver for Custom-mode `context_menu` overlay stacks (`Preview`, `Content`,
//! and one or more [`MenuAccessory`] overlays), delegating to the shared
//! [`nativeview_context_menu::compute_menu_stack`] solver.

use nativeview_context_menu::{
    compute_menu_stack, AccessoryPlacementInput, MenuStackInput, MenuStackLayout, StackRect,
    DEFAULT_ACCESSORY_STACK_GAP, DEFAULT_STACK_GAP,
};
pub(super) use nativeview_context_menu::{
    DEFAULT_ACCESSORY_SIZE, DEFAULT_MENU_SIZE, DEFAULT_PREVIEW_SIZE,
};
use nativeview_engine::LayoutRect;

/// Default logical gap between `Preview` and `Content` in Custom mode.
pub(super) const STACK_GAP: f32 = DEFAULT_STACK_GAP;
/// Default gap separating multiple accessories stacked on the same `(location, edge)`.
pub(super) const ACCESSORY_STACK_GAP: f32 = DEFAULT_ACCESSORY_STACK_GAP;
/// Minimum distance from viewport edges when clamping the custom stack.
pub(super) const VIEWPORT_MARGIN: f32 = 12.0;

#[cfg(test)]
pub(super) type BoxRect = StackRect;
pub(super) type AccessoryLayoutInput = AccessoryPlacementInput;
pub(super) type CustomStackLayout = MenuStackLayout;

#[derive(Debug, Clone)]
pub(super) struct CustomStackInput<'a> {
    pub anchor_point: Option<(f32, f32)>,
    pub trigger_rect: Option<LayoutRect>,
    pub viewport: Option<(f32, f32)>,
    pub menu_size: (f32, f32),
    pub preview_size: Option<(f32, f32)>,
    pub accessories: &'a [AccessoryLayoutInput],
    pub is_rtl: bool,
}

pub(super) fn compute_custom_stack(input: &CustomStackInput<'_>) -> CustomStackLayout {
    compute_menu_stack(&MenuStackInput {
        anchor_point: input.anchor_point,
        trigger_rect: input
            .trigger_rect
            .map(|r| StackRect::new(r.x, r.y, r.width, r.height)),
        viewport: input.viewport,
        viewport_margin: VIEWPORT_MARGIN,
        stack_gap: STACK_GAP,
        accessory_stack_gap: ACCESSORY_STACK_GAP,
        menu_size: input.menu_size,
        preview_size: input.preview_size,
        accessories: input.accessories,
        is_rtl: input.is_rtl,
    })
}

#[cfg(test)]
mod tests {
    use nativeview_context_menu::{AccessoryAlignment, AccessoryEdge, AccessoryLocation};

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
            is_rtl: false,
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
            is_rtl: false,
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
            is_rtl: false,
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
        use nativeview_interop::traits::{PointerKind, RealizedTables, TraitOverrides};
        use nativeview_store::NvTable;
        use nativeview_tables::tables::{DebugId, Layout, Overlay, OverlayFlags, OverlayLayer, Position};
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
            let menu = Root::builder()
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
                .build();
            // A touch device, so the stack includes the lifted preview.
            TraitScope::new(TraitOverrides::new().with::<PointerKind>(PointerKind::Coarse), menu)
        });
        custom_surface.commit_to(FrameId(1), &mut headless).unwrap();
        let content = custom_surface.store().find_by_test_id("cust-content").unwrap();
        let content_lay = custom_surface.store().try_row::<Layout>(content).unwrap();
        assert_eq!(content_lay.position(), Position::Fixed);
        assert!(content_lay.inset_left().value() > 0.0);
        assert!(content_lay.inset_top().value() > 0.0);

        // Preview, Accessory, and Content must share one unified `context-menu-stack` Overlay
        // root so clicking interactive accessories stays inside the overlay and never light-dismisses.
        let find_slot = |slot: &str| {
            custom_surface.store().live_nodes().find(|&n| {
                custom_surface
                    .store()
                    .try_row::<DebugId>(n)
                    .is_some_and(|d| d.slot() == slot)
            })
        };
        let stack = find_slot("context-menu-stack").expect("unified stack root");
        let pv = find_slot("context-menu-preview").expect("custom preview");
        let acc = find_slot("context-menu-accessory").expect("custom accessory");
        let stack_ov = custom_surface.store().try_row::<Overlay>(stack).expect("stack overlay");
        assert_eq!(stack_ov.layer(), OverlayLayer::Menu);
        assert!(stack_ov.options().contains(OverlayFlags::LIGHT_DISMISS | OverlayFlags::CLOSE_ON_ESCAPE));
        assert_eq!(custom_surface.store().parent(content), Some(stack));
        assert_eq!(custom_surface.store().parent(pv), Some(stack));
        assert_eq!(custom_surface.store().parent(acc), Some(stack));

        custom_surface.run_in_runtime(|| {
            custom_dismiss.borrow().unwrap().call(());
        });
        custom_surface.commit_to(FrameId(2), &mut headless).unwrap();
        assert!(custom_surface.store().find_by_test_id("cust-content").is_none());
    }

    #[test]
    fn custom_stack_reads_rtl_direction_from_locale_trait() {
        use nativeview_abi::{FrameId, SurfaceId};
        use nativeview_backend_headless::HeadlessBackend;
        use nativeview_context_menu::{AccessoryEdge, AccessoryLocation};
        use nativeview_interop::traits::{ContainerSize, Locale, TraitOverrides};
        use nativeview_tables::tables::{DebugId, Layout};
        use nativeview_tables::TestIdExt;
        use nativeview_view::{AnyView, ChildrenFn, ReactiveSurface, Text, TraitScope};

        use crate::presentation::PresentationPolicy;
        use crate::widgets::overlays::context_menu::{Accessory, Content, Root, Trigger};

        let make_surface = |lang: &'static str| {
            let mut surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
                let menu = Root::builder()
                    .presentation(PresentationPolicy::CUSTOM)
                    .default_open(true)
                    .children(AnyView::new((
                        Trigger::builder()
                            .children(AnyView::new(Text("Target")))
                            .build(),
                        Accessory::builder()
                            .location(AccessoryLocation::Menu)
                            .edge(AccessoryEdge::Trailing)
                            .offset_x(10.0)
                            .offset_y(0.0)
                            .children(ChildrenFn::new(|| AnyView::new(Text("Side"))))
                            .build(),
                        Content::builder()
                            .test_id("rtl-content")
                            .children(ChildrenFn::new(|| AnyView::new(Text("Menu"))))
                            .build(),
                    )))
                    .build();
                TraitScope::new(
                    TraitOverrides::new()
                        .with::<Locale>(Locale::new(lang))
                        .with::<ContainerSize>(ContainerSize::new(1000.0, 800.0)),
                    menu,
                )
            });
            let mut headless = HeadlessBackend::new();
            surface.commit_to(FrameId(1), &mut headless).unwrap();
            let content = surface.store().find_by_test_id("rtl-content").unwrap();
            let acc = surface
                .store()
                .live_nodes()
                .find(|&n| {
                    surface
                        .store()
                        .try_row::<DebugId>(n)
                        .is_some_and(|d| d.slot() == "context-menu-accessory")
                })
                .expect("custom accessory");
            let content_x = surface
                .store()
                .try_row::<Layout>(content)
                .unwrap()
                .inset_left()
                .value();
            let acc_x = surface
                .store()
                .try_row::<Layout>(acc)
                .unwrap()
                .inset_left()
                .value();
            (content_x, acc_x)
        };

        let (ltr_menu_x, ltr_acc_x) = make_surface("en-US");
        let (rtl_menu_x, rtl_acc_x) = make_surface("ar");
        assert!(
            ltr_acc_x > ltr_menu_x,
            "LTR Trailing accessory should sit to the right of menu: acc={ltr_acc_x} menu={ltr_menu_x}"
        );
        assert!(
            rtl_acc_x < rtl_menu_x,
            "RTL Trailing accessory should sit to the left of menu: acc={rtl_acc_x} menu={rtl_menu_x}"
        );
    }
}
