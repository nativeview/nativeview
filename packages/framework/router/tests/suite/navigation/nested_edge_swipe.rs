//! `NestedOutlet` interactive edge-swipe reveal, cancellation, velocity commit, outer
//! arbitration, `can_pop_sync` guard blocking, and reactive RTL/ReducedMotion + viewport bounds.

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

use nativeview_abi::{
    EventBatchBuf, EventFlags, FrameId, InteractionEvent, LayoutEventInput, PointerEventInput,
    SurfaceId, TimestampUs,
};
use nativeview_interop::traits::{Locale, ReducedMotion, TraitOverrides};
use nativeview_router::{
    define_routes, use_back_gesture_state, use_router, EdgeSwipeConfig, GuardDecision,
    NavigationAction, Outlet, RetentionPolicy, RouterProvider, Segment,
};
use nativeview_store::{NodeId, NodeStore};
use nativeview_style::TypedStyle;
use nativeview_tables::tables::Interaction;
use nativeview_test_support::text::live_texts;
use nativeview_view::{IntoAnyView, LazyChildren, Node, ReactiveSurface, Text, TraitScope};

define_routes! {
    enum OuterAppRoute {
        #[route("/")]
        Home,
        #[route("/projects/:id/*page")]
        Project {
            id: u64,
            #[nest]
            page: ProjectSubRoute,
        },
    }
}

define_routes! {
    enum ProjectSubRoute {
        #[route("/")]
        Overview,
        #[route("/docs/:name")]
        Doc { name: Segment },
    }
}

fn pointer_down_nodes(store: &NodeStore) -> Vec<NodeId> {
    (1..store.node_rows().len())
        .filter_map(|idx| {
            let row = &store.node_rows()[idx];
            if !row.is_live() {
                return None;
            }
            let id = NodeId::new(idx as u32, row.generation);
            store
                .try_row::<Interaction>(id)
                .filter(|i| i.listeners().contains(InteractionEvent::PointerDown))
                .map(|_| id)
        })
        .collect()
}

#[test]
fn nested_outlet_edge_swipe_reveals_sibling_cancels_commits_and_yields_at_root() {
    let nav_slot = Rc::new(RefCell::new(None));
    let capture = Rc::clone(&nav_slot);
    let sid = SurfaceId::new(1, 0);

    let mut surface = ReactiveSurface::new(sid, move || {
        let capture = Rc::clone(&capture);
        RouterProvider::new(OuterAppRoute::Home, move |route| {
            if capture.borrow().is_none() {
                *capture.borrow_mut() = Some(use_router::<OuterAppRoute>());
            }
            match route {
                OuterAppRoute::Home => Node::new()
                    .style(TypedStyle::new().width_pct(100.0).height_pct(100.0))
                    .child(Text("OUTER:Home")),
                OuterAppRoute::Project { id, .. } => Node::new()
                    .style(TypedStyle::new().width_pct(100.0).height_pct(100.0))
                    .child(Text(format!("FRAME:Project:{id}")))
                    .child(
                        Outlet::nested(
                            |r: &mut OuterAppRoute| match r {
                                OuterAppRoute::Project { page, .. } => Some(page),
                                _ => None,
                            },
                            |sub: &ProjectSubRoute| {
                                let nested_g = use_back_gesture_state();
                                let label = match sub {
                                    ProjectSubRoute::Overview => "NESTED:Overview".to_owned(),
                                    ProjectSubRoute::Doc { name } => format!("NESTED:Doc:{name}"),
                                };
                                Node::new()
                                    .style(TypedStyle::new().width_pct(100.0).height_pct(100.0))
                                    .child(Text(label))
                                    .child(Text(move || {
                                        format!(
                                            "NESTED_G:{}|{:.2}",
                                            nested_g.is_active(),
                                            nested_g.progress()
                                        )
                                    }))
                            },
                        )
                        .retention(RetentionPolicy::Unmount),
                    ),
            }
        })
        .retention(RetentionPolicy::Unmount)
        .with_edge_swipe_back(EdgeSwipeConfig::default())
        .child(LazyChildren::new(|| {
            let outer_g = use_back_gesture_state();
            Node::new()
                .style(TypedStyle::new().width_pct(100.0).height_pct(100.0))
                .child(Text(move || {
                    format!("OUTER_G:{}|{:.2}", outer_g.is_active(), outer_g.progress())
                }))
                .child(Outlet::new())
        }))
    });

    let _ = surface.reconcile(FrameId(1));
    let nav = nav_slot.borrow().expect("nav");

    let spec = Segment::new("spec").unwrap();
    surface.run_in_runtime(|| {
        nav.push(OuterAppRoute::Project { id: 7, page: ProjectSubRoute::Overview }).unwrap();
        nav.push(OuterAppRoute::Project {
            id: 7,
            page: ProjectSubRoute::Doc { name: spec.clone() },
        })
        .unwrap();
    });
    let _ = surface.reconcile(FrameId(2));

    let pd_nodes = pointer_down_nodes(surface.store());
    assert_eq!(pd_nodes.len(), 2, "expected outer + nested swipe containers");
    let (outer_node, nested_node) = (pd_nodes[0], pd_nodes[1]);

    let mut layout = EventBatchBuf::new();
    for node in [outer_node, nested_node] {
        layout.push_layout(LayoutEventInput {
            surface: sid,
            node,
            timestamp: TimestampUs(1),
            x: 0.0,
            y: 0.0,
            width: 400.0,
            height: 800.0,
        });
    }
    surface.dispatch_events(layout.as_validated());

    // 1. Drag nested_node: reveals NESTED:Overview underneath while OUTER_G stays idle.
    let mut drag = EventBatchBuf::new();
    drag.push_pointer(PointerEventInput {
        pointer_id: 1,
        flags: EventFlags::EMPTY,
        ..PointerEventInput::at(sid, nested_node, TimestampUs(10_000), InteractionEvent::PointerDown, 10.0, 200.0)
    });
    drag.push_pointer(PointerEventInput {
        pointer_id: 1,
        flags: EventFlags::EMPTY,
        ..PointerEventInput::at(sid, nested_node, TimestampUs(400_000), InteractionEvent::PointerMove, 110.0, 202.0)
    });
    surface.dispatch_events(drag.as_validated());
    let _ = surface.reconcile(FrameId(3));

    let texts = live_texts(surface.store());
    assert!(texts.contains(&"NESTED:Overview".to_owned()) && texts.contains(&"NESTED:Doc:spec".to_owned()));
    assert!(texts.contains(&"NESTED_G:true|0.25".to_owned()));
    assert!(texts.contains(&"OUTER_G:false|0.00".to_owned()));
    assert!(!texts.contains(&"OUTER:Home".to_owned()));

    // 2. Release below commit threshold -> cancels reversal, stays on Doc:spec.
    let mut cancel_up = EventBatchBuf::new();
    cancel_up.push_pointer(PointerEventInput {
        pointer_id: 1,
        flags: EventFlags::EMPTY,
        ..PointerEventInput::at(sid, nested_node, TimestampUs(500_000), InteractionEvent::PointerUp, 110.0, 202.0)
    });
    surface.dispatch_events(cancel_up.as_validated());
    let _ = surface.reconcile(FrameId(4));
    for frame in 5..60 {
        surface.tick(frame * 16);
        let _ = surface.reconcile(FrameId(frame));
    }
    assert_eq!(
        surface.run_in_runtime(|| nav.current_route()),
        OuterAppRoute::Project { id: 7, page: ProjectSubRoute::Doc { name: spec } }
    );

    // 3. Fast flick commit on nested_node -> pops Doc:spec back to Project/7/Overview.
    let mut commit = EventBatchBuf::new();
    commit.push_pointer(PointerEventInput {
        pointer_id: 2,
        flags: EventFlags::EMPTY,
        ..PointerEventInput::at(sid, nested_node, TimestampUs(1_000_000), InteractionEvent::PointerDown, 8.0, 200.0)
    });
    commit.push_pointer(PointerEventInput {
        pointer_id: 2,
        flags: EventFlags::EMPTY,
        ..PointerEventInput::at(sid, nested_node, TimestampUs(1_040_000), InteractionEvent::PointerMove, 180.0, 200.0)
    });
    commit.push_pointer(PointerEventInput {
        pointer_id: 2,
        flags: EventFlags::EMPTY,
        ..PointerEventInput::at(sid, nested_node, TimestampUs(1_060_000), InteractionEvent::PointerUp, 200.0, 200.0)
    });
    surface.dispatch_events(commit.as_validated());
    let _ = surface.reconcile(FrameId(61));
    for frame in 62..120 {
        surface.tick(frame * 16);
        let _ = surface.reconcile(FrameId(frame));
    }
    assert_eq!(
        surface.run_in_runtime(|| nav.current_route()),
        OuterAppRoute::Project { id: 7, page: ProjectSubRoute::Overview }
    );

    // 4. At root of NestedOutlet -> swipe bubbles to outer_node and reveals OUTER:Home.
    let mut outer_swipe = EventBatchBuf::new();
    outer_swipe.push_pointer(PointerEventInput {
        pointer_id: 3,
        flags: EventFlags::EMPTY,
        ..PointerEventInput::at(sid, nested_node, TimestampUs(2_000_000), InteractionEvent::PointerDown, 8.0, 200.0)
    });
    outer_swipe.push_pointer(PointerEventInput {
        pointer_id: 3,
        flags: EventFlags::EMPTY,
        ..PointerEventInput::at(sid, nested_node, TimestampUs(2_040_000), InteractionEvent::PointerMove, 188.0, 200.0)
    });
    surface.dispatch_events(outer_swipe.as_validated());
    let _ = surface.reconcile(FrameId(121));

    let arb_texts = live_texts(surface.store());
    assert!(arb_texts.contains(&"OUTER_G:true|0.45".to_owned()) && arb_texts.contains(&"OUTER:Home".to_owned()));
    assert!(arb_texts.contains(&"NESTED_G:false|0.00".to_owned()));

    let mut outer_up = EventBatchBuf::new();
    outer_up.push_pointer(PointerEventInput {
        pointer_id: 3,
        flags: EventFlags::EMPTY,
        ..PointerEventInput::at(sid, nested_node, TimestampUs(2_060_000), InteractionEvent::PointerUp, 208.0, 200.0)
    });
    surface.dispatch_events(outer_up.as_validated());
    let _ = surface.reconcile(FrameId(122));
    assert_eq!(surface.run_in_runtime(|| nav.current_route()), OuterAppRoute::Home);
}

#[test]
fn nested_outlet_edge_swipe_respects_can_pop_sync_guard_and_live_rtl_reduced_motion() {
    let nav_slot = Rc::new(RefCell::new(None));
    let capture = Rc::clone(&nav_slot);
    let block_pop = Arc::new(AtomicBool::new(false));
    let block_pop_ref = Arc::clone(&block_pop);
    let sid = SurfaceId::new(4, 0);

    let mut surface = ReactiveSurface::new(sid, move || {
        let capture = Rc::clone(&capture);
        let block_pop = Arc::clone(&block_pop_ref);
        TraitScope::new(
            TraitOverrides::new()
                .with::<Locale>(Locale::new("ar-SA"))
                .with::<ReducedMotion>(true),
            RouterProvider::new(OuterAppRoute::Home, move |route| {
                if capture.borrow().is_none() {
                    *capture.borrow_mut() = Some(use_router::<OuterAppRoute>());
                }
                match route {
                    OuterAppRoute::Home => Text("HOME").into_any_view(),
                    OuterAppRoute::Project { .. } => Node::new()
                        .style(TypedStyle::new().width_pct(100.0).height_pct(100.0))
                        .child(
                            Outlet::nested(
                                |r: &mut OuterAppRoute| match r {
                                    OuterAppRoute::Project { page, .. } => Some(page),
                                    _ => None,
                                },
                                |_: &ProjectSubRoute| {
                                    let g = use_back_gesture_state();
                                    Text(move || {
                                        let vis = g.visual();
                                        format!(
                                            "ACTIVE:{}|PROG:{:.2}|OUT_X:{:.1}",
                                            g.is_active(),
                                            g.progress(),
                                            vis.active_translate_x
                                        )
                                    })
                                },
                            )
                            // Explicit config with rtl=false & reduced_motion=false must
                            // still adopt live Locale::is_rtl() and ReducedMotion traits!
                            .with_edge_swipe_back(EdgeSwipeConfig::default()),
                        )
                        .into_any_view(),
                }
            })
            .with_guard_fn(move |ctx| {
                if ctx.action == NavigationAction::Pop && block_pop.load(Ordering::SeqCst) {
                    GuardDecision::Forbidden
                } else {
                    GuardDecision::Allow
                }
            }),
        )
    });
    let _ = surface.reconcile(FrameId(1));
    let nav = nav_slot.borrow().expect("nav");

    surface.run_in_runtime(|| {
        nav.push(OuterAppRoute::Project { id: 1, page: ProjectSubRoute::Overview }).unwrap();
        nav.push(OuterAppRoute::Project {
            id: 1,
            page: ProjectSubRoute::Doc { name: Segment::new("locked").unwrap() },
        })
        .unwrap();
    });
    let _ = surface.reconcile(FrameId(2));

    let pd_nodes = pointer_down_nodes(surface.store());
    let nested_node = *pd_nodes.last().expect("nested swipe node");
    let mut layout = EventBatchBuf::new();
    layout.push_layout(LayoutEventInput {
        surface: sid,
        node: nested_node,
        timestamp: TimestampUs(1),
        x: 0.0,
        y: 0.0,
        width: 400.0,
        height: 800.0,
    });
    surface.dispatch_events(layout.as_validated());

    // 1. With Pop allowed under RTL + ReducedMotion: swiping from the RIGHT edge (x=392 -> 250)
    //    activates the gesture with progress > 0 and ReducedMotion keeps outgoing_offset_x == 0.0!
    let mut rtl_drag = EventBatchBuf::new();
    rtl_drag.push_pointer(PointerEventInput {
        pointer_id: 8,
        flags: EventFlags::EMPTY,
        ..PointerEventInput::at(sid, nested_node, TimestampUs(10_000), InteractionEvent::PointerDown, 392.0, 200.0)
    });
    rtl_drag.push_pointer(PointerEventInput {
        pointer_id: 8,
        flags: EventFlags::EMPTY,
        ..PointerEventInput::at(sid, nested_node, TimestampUs(100_000), InteractionEvent::PointerMove, 250.0, 200.0)
    });
    surface.dispatch_events(rtl_drag.as_validated());
    let _ = surface.reconcile(FrameId(3));
    let texts = live_texts(surface.store());
    assert!(
        texts.iter().any(|t| t.starts_with("ACTIVE:true|") && t.ends_with("|OUT_X:0.0")),
        "explicit NestedOutlet edge_swipe must react to live RTL right-edge + ReducedMotion, got {texts:?}"
    );
    // Cancel the drag (pointer up at low progress).
    let mut cancel = EventBatchBuf::new();
    cancel.push_pointer(PointerEventInput {
        pointer_id: 8,
        flags: EventFlags::EMPTY,
        ..PointerEventInput::at(sid, nested_node, TimestampUs(200_000), InteractionEvent::PointerUp, 370.0, 200.0)
    });
    surface.dispatch_events(cancel.as_validated());
    let _ = surface.reconcile(FrameId(4));
    for f in 5..20 {
        surface.tick(f * 16);
        let _ = surface.reconcile(FrameId(f));
    }

    // 2. Now enable the Forbidden guard on Pop -> swiping from the RTL edge must NOT activate!
    block_pop.store(true, Ordering::SeqCst);
    let mut blocked_drag = EventBatchBuf::new();
    blocked_drag.push_pointer(PointerEventInput {
        pointer_id: 9,
        flags: EventFlags::EMPTY,
        ..PointerEventInput::at(sid, nested_node, TimestampUs(500_000), InteractionEvent::PointerDown, 392.0, 200.0)
    });
    blocked_drag.push_pointer(PointerEventInput {
        pointer_id: 9,
        flags: EventFlags::EMPTY,
        ..PointerEventInput::at(sid, nested_node, TimestampUs(600_000), InteractionEvent::PointerMove, 250.0, 200.0)
    });
    surface.dispatch_events(blocked_drag.as_validated());
    let _ = surface.reconcile(FrameId(21));

    let after = live_texts(surface.store());
    assert!(
        after.contains(&"ACTIVE:false|PROG:0.00|OUT_X:0.0".to_owned()),
        "guard-blocked pop must prevent NestedOutlet edge-swipe from activating, got {after:?}"
    );
}
