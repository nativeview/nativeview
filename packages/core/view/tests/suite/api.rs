use std::any::Any;
use std::borrow::Cow;
use std::cell::RefCell;
use std::rc::Rc;
use std::sync::{Arc, Mutex};

use nativeview_abi::{ColorRgba, FrameId, InteractionEvent, SurfaceId};
use nativeview_engine::LayoutRect;
use nativeview_interop::traits::reactive::{use_trait, ReactiveTraitStore};
use nativeview_interop::traits::{HostToolkit, PlatformOs, TraitOverrides, TraitStore};
use nativeview_reactive::{
    use_shared_atom, Callback, FieldSignal, FlatStr, LocalSignal, Memo, SharedAtom, SharedSignal,
    Signal, Trigger,
};
use nativeview_store::{effect, Length, NodeId, Rgba, Transaction};
use nativeview_style::{
    StyleExtension, TypedStyle, STYLE_COLOR_BG, STYLE_COLOR_BORDER, STYLE_COLOR_TEXT,
};
use nativeview_tables::media::MediaQuery;
use nativeview_tables::tables::{
    Accessibility, AriaRole, AriaTriState, DebugId, Display, DragAcceptMask, DragDrop, DropEffect,
    Interaction, Layout, OverflowAnchor, OverscrollBehavior, Responsive, Scroll, ScrollAxes,
    TextContent, Transform, Typography, Visual,
};
use nativeview_tables::transform::Transform2D;
use nativeview_view::prelude::*;

static TEST_ATOM: SharedAtom<u32> = SharedAtom::new(|| 7);

#[derive(Debug, Clone, Default)]
struct MockAdaptiveExt {
    bg_seen: Option<ColorRgba>,
    cleared_channels: Arc<Mutex<Vec<u8>>>,
}

impl StyleExtension for MockAdaptiveExt {
    fn clone_arc(&self) -> Arc<dyn StyleExtension> {
        Arc::new(self.clone())
    }

    #[expect(
        clippy::disallowed_methods,
        reason = "StyleExtension::eq_ext tests concrete extension equality across type-erased trait boundary"
    )]
    fn eq_ext(&self, other: &dyn StyleExtension) -> bool {
        other
            .as_any()
            .downcast_ref::<Self>()
            .is_some_and(|o| self.bg_seen == o.bg_seen)
    }

    fn as_any(&self) -> &dyn Any {
        self
    }

    fn as_any_mut(&mut self) -> &mut dyn Any {
        self
    }

    #[expect(
        clippy::disallowed_methods,
        reason = "StyleExtension::merge_from unpacks concrete extension in test"
    )]
    fn merge_from(&mut self, other: Option<&dyn StyleExtension>, overridden: u8) -> bool {
        if (overridden & STYLE_COLOR_BG) != 0 {
            self.bg_seen = None;
        }
        if let Some(o) = other.and_then(|x| x.as_any().downcast_ref::<Self>())
            && o.bg_seen.is_some()
        {
            self.bg_seen = o.bg_seen;
        }
        self.bg_seen.is_some()
    }

    fn clear_color_channels(&mut self, channels: u8) -> bool {
        if (channels & STYLE_COLOR_BG) != 0 {
            self.bg_seen = None;
        }
        self.bg_seen.is_some()
    }

    fn apply_to_tx(
        &self,
        _prev: Option<&dyn StyleExtension>,
        tx: &mut Transaction<'_>,
        node: NodeId,
        override_color_channels: u8,
    ) {
        if (override_color_channels & STYLE_COLOR_BG) == 0
            && let Some(c) = self.bg_seen
        {
            tx.edit::<Visual>(node)
                .background(Rgba::new(c.r, c.g, c.b, c.a));
        }
    }

    fn clear_from(&self, _tx: &mut Transaction<'_>, _node: NodeId, override_color_channels: u8) {
        self.cleared_channels
            .lock()
            .expect("lock")
            .push(override_color_channels);
    }
}

#[test]
fn static_container_and_single_node_text_have_zero_child_group_overhead() {
    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, || {
        Node::new()
            .test_id("container")
            .child(Text("hello"))
            .child("literal")
            .child(String::from("owned"))
            .child(Cow::Borrowed("cow"))
            .child(LeafNode::new().test_id("leaf"))
    });
    surface.reconcile(FrameId(1));

    // Purely static tree creates zero dynamic ChildGroups.
    assert_eq!(surface.dynamic_parent_count(), 0);

    let root_children = surface.store().children(NodeId::ROOT);
    assert_eq!(root_children.len(), 1);
    let container = root_children[0];
    assert_eq!(surface.store().row::<DebugId>(container).test_id(), "container");

    let kids = surface.store().children(container);
    assert_eq!(kids.len(), 5);
    // Each Text mounts strictly 1 leaf node (zero wrapper).
    assert_eq!(surface.store().row::<TextContent>(kids[0]).text(), "hello");
    assert!(surface.store().children(kids[0]).is_empty());
    assert_eq!(surface.store().row::<TextContent>(kids[1]).text(), "literal");
    assert_eq!(surface.store().row::<TextContent>(kids[2]).text(), "owned");
    assert_eq!(surface.store().row::<TextContent>(kids[3]).text(), "cow");
    assert_eq!(surface.store().row::<DebugId>(kids[4]).test_id(), "leaf");
}

#[test]
fn style_override_mask_protects_fast_lanes_and_module_extensions() {
    let style_sig_holder = Rc::new(RefCell::new(None::<LocalSignal<TypedStyle>>));
    let opacity_sig_holder = Rc::new(RefCell::new(None::<Signal<f32>>));
    let transform_sig_holder = Rc::new(RefCell::new(None::<LocalSignal<Transform2D>>));
    let node_ref_holder = Rc::new(RefCell::new(None::<NodeRef>));
    let cleared_log = Arc::new(Mutex::new(Vec::<u8>::new()));

    let s_clone = Rc::clone(&style_sig_holder);
    let o_clone = Rc::clone(&opacity_sig_holder);
    let t_clone = Rc::clone(&transform_sig_holder);
    let r_clone = Rc::clone(&node_ref_holder);
    let cl_clone = Arc::clone(&cleared_log);

    let red = ColorRgba::rgb(255, 0, 0);
    let green = ColorRgba::rgb(0, 255, 0);
    let blue = ColorRgba::rgb(0, 0, 255);

    struct AdaptiveBgOverride(ColorRgba);
    impl Modifier for AdaptiveBgOverride {
        fn apply(self, cx: &mut MountCx<'_>, node: NodeId) {
            cx.mark_style_override_color_channels(node, STYLE_COLOR_BG);
            cx.tx
                .edit::<Visual>(node)
                .background(Rgba::new(self.0.r, self.0.g, self.0.b, self.0.a));
        }
    }

    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
        let mut s0 = TypedStyle::new()
            .bg(red)
            .color(red)
            .border_color(red)
            .opacity(0.25)
            .width(nativeview_abi::Dimension::Points(100.0))
            .show_on(MediaQuery::min_width(600));
        {
            let ext = s0.extension_mut::<MockAdaptiveExt>();
            ext.bg_seen = Some(red);
            ext.cleared_channels = Arc::clone(&cl_clone);
        }
        let style_sig = LocalSignal::new(s0);
        let opacity_sig = Signal::new(0.8f32);
        let tf_sig = LocalSignal::new(Transform2D {
            translate_x: 10.0,
            ..Transform2D::IDENTITY
        });
        let nref = use_node_ref();

        *s_clone.borrow_mut() = Some(style_sig);
        *o_clone.borrow_mut() = Some(opacity_sig);
        *t_clone.borrow_mut() = Some(tf_sig);
        *r_clone.borrow_mut() = Some(nref);

        // Standalone modifiers BEFORE and AFTER `.style(...)` must both be protected!
        Node::new()
            .opacity(opacity_sig)
            .transform(tf_sig)
            .style(style_sig)
            .with(AdaptiveBgOverride(green))
            .color(blue)
            .border_color(blue)
            .width(Length::points(240.0))
            .display(Display::Grid)
            .show_on(MediaQuery::min_width(900))
            .node_ref(nref)
    });

    surface.reconcile(FrameId(1));
    let node = surface
        .run_in_runtime(|| node_ref_holder.borrow().expect("ref").get())
        .expect("mounted");

    assert_eq!(
        surface.store().row::<Visual>(node).background(),
        Rgba::new(green.r, green.g, green.b, green.a)
    );
    assert!((surface.store().row::<Visual>(node).opacity() - 0.8).abs() < 1e-6);
    assert_eq!(
        surface.store().row::<Typography>(node).color(),
        Rgba::new(blue.r, blue.g, blue.b, blue.a)
    );
    assert_eq!(
        surface.store().row::<Visual>(node).border_color(),
        Rgba::new(blue.r, blue.g, blue.b, blue.a)
    );
    assert_eq!(surface.store().row::<Layout>(node).width(), Length::points(240.0));
    assert_eq!(surface.store().row::<Layout>(node).display(), Display::Grid);
    assert_eq!(
        surface.store().row::<Responsive>(node).show_on(),
        Some(MediaQuery::min_width(900))
    );

    // Mutate reactive `.style(style_sig)` to drop extension & change colors/opacity — standalone
    // overrides must remain intact and extension clear_from must receive overridden channels!
    surface.run_in_runtime(|| {
        style_sig_holder
            .borrow()
            .expect("style_sig")
            .set(
                TypedStyle::new()
                    .bg(red)
                    .opacity(0.1)
                    .width(nativeview_abi::Dimension::Points(50.0)),
            );
    });
    surface.reconcile(FrameId(2));

    assert_eq!(
        surface.store().row::<Visual>(node).background(),
        Rgba::new(green.r, green.g, green.b, green.a)
    );
    assert!((surface.store().row::<Visual>(node).opacity() - 0.8).abs() < 1e-6);
    assert_eq!(surface.store().row::<Layout>(node).width(), Length::points(240.0));
    let cleared = cleared_log.lock().expect("lock");
    assert_eq!(cleared.len(), 1);
    assert_eq!(
        cleared[0] & (STYLE_COLOR_BG | STYLE_COLOR_TEXT | STYLE_COLOR_BORDER),
        STYLE_COLOR_BG | STYLE_COLOR_TEXT | STYLE_COLOR_BORDER
    );

    // Updating `.opacity` preserves `effect::COMPOSITE` strictly (no LAYOUT or PAINT)!
    surface.run_in_runtime(|| {
        opacity_sig_holder.borrow().expect("opacity").set(0.4);
    });
    let eff3 = surface.reconcile(FrameId(3)).effects_union();
    assert!((surface.store().row::<Visual>(node).opacity() - 0.4).abs() < 1e-6);
    assert_eq!(eff3 & effect::COMPOSITE, effect::COMPOSITE);
    assert_eq!(eff3 & (effect::LAYOUT | effect::PAINT), 0);

    // Updating `.transform` also preserves `effect::COMPOSITE` strictly!
    surface.run_in_runtime(|| {
        transform_sig_holder.borrow().expect("tf").set(Transform2D {
            translate_x: 42.0,
            ..Transform2D::IDENTITY
        });
    });
    let eff4 = surface.reconcile(FrameId(4)).effects_union();
    assert!((surface.store().row::<Transform>(node).translate_x() - 42.0).abs() < 1e-6);
    assert_eq!(eff4 & effect::COMPOSITE, effect::COMPOSITE);
    assert_eq!(eff4 & (effect::LAYOUT | effect::PAINT), 0);
}

#[test]
fn when_table_modifier_detaches_and_resyncs_outer_listeners_and_skips_when_disposing() {
    let cond_holder = Rc::new(RefCell::new(None::<Signal<bool>>));
    let show_node_holder = Rc::new(RefCell::new(None::<Signal<bool>>));
    let node_ref_holder = Rc::new(RefCell::new(None::<NodeRef>));
    let cleanup_runs = Rc::new(RefCell::new(0u32));

    let c_clone = Rc::clone(&cond_holder);
    let sn_clone = Rc::clone(&show_node_holder);
    let r_clone = Rc::clone(&node_ref_holder);
    let cr_clone = Rc::clone(&cleanup_runs);

    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
        let cond = Signal::new(true);
        let show_node = Signal::new(true);
        let nref = use_node_ref();
        *c_clone.borrow_mut() = Some(cond);
        *sn_clone.borrow_mut() = Some(show_node);
        *r_clone.borrow_mut() = Some(nref);

        Show::new(show_node, move || {
            let cr = Rc::clone(&cr_clone);
            Node::new()
                .node_ref(nref)
                // Outer listener on Interaction::Press
                .on_press(|_| {})
                .when_table::<Interaction, _, _>(cond, move || {
                    let cr2 = Rc::clone(&cr);
                    (
                        table_fn(|tx, n| {
                            tx.edit::<Interaction>(n).focusable(true);
                        }),
                        // Inner listener on Interaction::KeyDown
                        TypedEventModifier::<Interaction> {
                            event: InteractionEvent::KeyDown,
                            listener: Rc::new(|_| {}),
                        },
                        table_cleanup(move |_tx, _n| {
                            *cr2.borrow_mut() += 1;
                        }),
                    )
                })
        })
    });

    surface.reconcile(FrameId(1));
    let node = surface
        .run_in_runtime(|| node_ref_holder.borrow().expect("ref").get())
        .expect("mounted");

    assert!(surface.store().row::<Interaction>(node).focusable());
    let mask_both = surface.store().row::<Interaction>(node).listeners().raw();
    assert_ne!(mask_both & (1 << InteractionEvent::Press as u32), 0);
    assert_ne!(mask_both & (1 << InteractionEvent::KeyDown as u32), 0);

    // Flip `cond` true -> false:
    // - `when_scope` disposes -> inner KeyDown listener removed
    // - `Interaction` detached (`focusable` reset to default `false`)
    // - `Interaction::LISTENERS` immediately re-attached with outer `Press` listener intact!
    surface.run_in_runtime(|| cond_holder.borrow().expect("cond").set(false));
    surface.reconcile(FrameId(2));

    assert!(surface.store().has::<Interaction>(node));
    assert!(!surface.store().row::<Interaction>(node).focusable());
    let mask_after = surface.store().row::<Interaction>(node).listeners().raw();
    assert_ne!(mask_after & (1 << InteractionEvent::Press as u32), 0);
    assert_eq!(mask_after & (1 << InteractionEvent::KeyDown as u32), 0);
    assert_eq!(*cleanup_runs.borrow(), 1);

    // Re-enable `cond`, then destroy the entire node via `show_node = false`:
    // Node's own scope is disposing, so `WhenTableModifier` skips detach/resync cleanly!
    surface.run_in_runtime(|| cond_holder.borrow().expect("cond").set(true));
    surface.reconcile(FrameId(3));
    assert!(surface.store().row::<Interaction>(node).focusable());

    surface.run_in_runtime(|| show_node_holder.borrow().expect("show").set(false));
    surface.reconcile(FrameId(4));
    assert!(!surface.store().is_live(node));
}

#[test]
fn four_type_prop_system_and_bare_none_inference() {
    fn take_u32<M>(p: impl IntoProp<u32, M>) -> Prop<u32> {
        p.into_prop()
    }
    fn take_i32<M>(p: impl IntoProp<i32, M>) -> Prop<i32> {
        p.into_prop()
    }
    fn take_opt_u32<M>(p: impl IntoOptProp<u32, M>) -> OptProp<u32> {
        p.into_opt_prop()
    }
    fn take_opt<T: 'static, M>(p: impl IntoOptProp<T, M>) -> OptProp<T> {
        p.into_opt_prop()
    }
    fn take_text<M>(p: impl IntoTextProp<M>) -> TextProp {
        p.into_text_prop()
    }
    fn take_opt_text<M>(p: impl IntoOptTextProp<M>) -> OptTextProp {
        p.into_opt_text_prop()
    }

    #[derive(Clone, PartialEq)]
    struct State {
        count: i32,
        title: String,
    }

    let shared_sig = SharedSignal::new(99u32);
    let shared_str = SharedSignal::new(String::from("shared"));

    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
        // Bare `None` infers cleanly for both OptProp<f32> and OptTextProp!
        let opt_none: OptProp<f32> = take_opt(None);
        assert!(matches!(opt_none, OptProp::Static(None)));
        let text_none = take_opt_text(None);
        assert!(matches!(text_none, OptTextProp::Static(None)));

        let flat = Signal::new(10u32);
        let local = LocalSignal::new(20u32);
        let memo = Memo::new(move || flat.get() + local.get());
        let store_sig = LocalSignal::new(State {
            count: 5,
            title: String::from("field"),
        });
        let t_count = Trigger::new();
        let t_title = Trigger::new();
        let field_count = FieldSignal::project_local(store_sig, t_count, |s| &s.count);
        let field_title = FieldSignal::project_local(store_sig, t_title, |s| &s.title);
        let atom_h = use_shared_atom(&TEST_ATOM);
        let copy_u32 = take_u32(flat).into_copy();
        let copy_opt = take_opt_u32(flat).into_copy();

        assert_eq!(take_u32(42u32).get(), 42);
        assert_eq!(take_u32(flat).get(), 10);
        assert_eq!(take_u32(local).get(), 20);
        assert_eq!(take_u32(flat.read_only()).get(), 10);
        assert_eq!(take_u32(memo).get(), 30);
        assert_eq!(take_i32(field_count).get(), 5);
        assert_eq!(take_u32(copy_u32).get(), 10);
        assert_eq!(take_u32(atom_h).get(), 7);
        assert_eq!(take_u32(shared_sig.clone()).get(), 99);
        assert_eq!(take_u32(move || flat.get() * 2).get(), 20);

        // SignalSome / MemoSome give 0 Box and 0 T: Clone bound!
        struct NonClone(u32);
        let nc_sig = LocalSignal::new(NonClone(123));
        let nc_opt: OptProp<NonClone> = take_opt(nc_sig);
        assert!(matches!(nc_opt, OptProp::SignalSome(_)));
        assert_eq!(nc_opt.with(|o| o.map(|x| x.0)), Some(123));
        assert_eq!(copy_opt.get(), Some(10));

        // TextProp & OptTextProp across all handles.
        let flat_str = Signal::new(FlatStr::from("flat"));
        assert_eq!(take_text("static").get().as_ref(), "static");
        assert_eq!(take_text(flat_str).get().as_ref(), "flat");
        assert_eq!(take_text(field_title).get().as_ref(), "field");
        assert_eq!(take_text(shared_str.clone()).get().as_ref(), "shared");
        assert_eq!(take_opt_text("opt-static").get().as_deref(), Some("opt-static"));
        assert_eq!(take_opt_text(flat_str).get().as_deref(), Some("flat"));
        assert_eq!(
            take_opt_text(Some(String::from("opt-owned"))).get().as_deref(),
            Some("opt-owned")
        );

        let copy_text = take_text("copied").into_copy();
        let copy_opt_text = take_opt_text("opt-copied").into_copy();
        assert_eq!(copy_text.get().as_ref(), "copied");
        assert_eq!(copy_opt_text.get().as_deref(), Some("opt-copied"));

        Text(flat_str)
    });

    surface.reconcile(FrameId(1));
    let child = surface.store().children(NodeId::ROOT)[0];
    assert_eq!(surface.store().row::<TextContent>(child).text(), "flat");
}

#[test]
fn aria_drag_scroll_hooks_post_mount_and_traits_work() {
    assert_eq!(
        merge_aria_ids(Some("a b"), Some("b c")),
        Some(String::from("a b c"))
    );
    assert_eq!(merge_aria_ids(Some("  "), None), None);

    let post_mount_order = Rc::new(RefCell::new(Vec::<&'static str>::new()));
    let pm = Rc::clone(&post_mount_order);

    let rect_sig_holder = Rc::new(RefCell::new(None::<nativeview_reactive::ReadSignal<Option<LayoutRect>>>));
    let nref_holder = Rc::new(RefCell::new(None::<NodeRef>));
    let r_clone = Rc::clone(&rect_sig_holder);
    let n_clone = Rc::clone(&nref_holder);

    struct PostMountMod(Rc<RefCell<Vec<&'static str>>>);
    impl Modifier for PostMountMod {
        fn apply(self, cx: &mut MountCx<'_>, node: NodeId) {
            let log1 = Rc::clone(&self.0);
            cx.on_post_mount(move |_| log1.borrow_mut().push("first"));
            let log2 = Rc::clone(&self.0);
            cx.on_node_post_mount(node, move |tx| {
                assert!(tx.store().is_connected(node));
                log2.borrow_mut().push("second");
            });
        }
    }

    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
        let nref = use_node_ref();
        let rect = use_node_rect(nref);
        *n_clone.borrow_mut() = Some(nref);
        *r_clone.borrow_mut() = Some(rect);

        // Controlled & uncontrolled signal tests
        let ext = LocalSignal::new(None::<i32>);
        let observed = Rc::new(RefCell::new(Vec::new()));
        let obs = Rc::clone(&observed);
        let cb = Callback::new(move |v| obs.borrow_mut().push(v));
        let ctrl = use_controlled_signal(ext.into_opt_prop(), 10, Some(cb));
        assert_eq!(ctrl.get(), 10);
        assert!(!ctrl.is_controlled());
        ctrl.set(20);
        assert_eq!(ctrl.get(), 20);
        ext.set(Some(99));
        assert!(ctrl.is_controlled());
        assert_eq!(ctrl.get(), 99);
        ctrl.set(100);
        assert_eq!(ctrl.get(), 99); // controlled value not overwritten internally
        assert_eq!(*observed.borrow(), vec![20, 100]);

        let trait_store = ReactiveTraitStore::new_root(TraitStore::default());
        let mut mods = ModifierList::new();
        mods.push(
            DragProps::new()
                .draggable(true)
                .accept(DragAcceptMask::TEXT | DragAcceptMask::FILES)
                .drop_effect(DropEffect::Copy)
                .drag_mime("text/plain")
                .drag_data("payload"),
        );
        mods.push(
            ScrollProps::new()
                .axes(ScrollAxes::Vertical)
                .overscroll_behavior_y(OverscrollBehavior::Contain)
                .overflow_anchor(OverflowAnchor::None),
        );
        mods.push(PostMountMod(pm));

        TraitProvider::new(
            trait_store,
            TraitValueScope::<PlatformOs, _>::new(
                PlatformOs::MacOs,
                TraitScope::new(
                    TraitOverrides::single::<HostToolkit>(HostToolkit::Skia),
                    Node::new()
                        .node_ref(nref)
                        .test_id("main")
                        .debug_id("dbg-1")
                        .slot("body")
                        .aria(
                            AriaProps::new()
                                .role(AriaRole::Button)
                                .label("Save")
                                .expanded(AriaTriState::True)
                                .controls("panel-1"),
                        )
                        .with(mods)
                        .child(PlatformOnly::new(
                            Some(PlatformOs::MacOs),
                            Some(HostToolkit::Skia),
                            ChildrenFn::new(|| Text("mac-skia")),
                            Some(ChildrenFn::new(|| Text("other"))),
                        ))
                        .child(TraitSwitch::<PlatformOs>::new(
                            vec![(PlatformOs::MacOs, ChildrenFn::new(|| Text("matched-mac")))],
                            Some(ChildrenFn::new(|| Text("fallback"))),
                        ))
                        .child(Text(move || {
                            if use_trait::<PlatformOs>() == PlatformOs::MacOs {
                                "os-ok"
                            } else {
                                "os-no"
                            }
                        })),
                ),
            ),
        )
    });

    surface.reconcile(FrameId(1));
    assert_eq!(*post_mount_order.borrow(), vec!["first", "second"]);

    let node = surface
        .run_in_runtime(|| nref_holder.borrow().expect("ref").get())
        .expect("mounted");

    assert_eq!(surface.store().row::<DebugId>(node).test_id(), "main");
    assert_eq!(surface.store().row::<DebugId>(node).id(), "dbg-1");
    assert_eq!(surface.store().row::<DebugId>(node).slot(), "body");
    assert_eq!(
        surface.store().row::<Accessibility>(node).role(),
        Some(AriaRole::Button)
    );
    assert_eq!(surface.store().row::<Accessibility>(node).label(), "Save");
    assert_eq!(
        surface.store().row::<Accessibility>(node).expanded(),
        Some(AriaTriState::True)
    );
    assert!(surface.store().row::<DragDrop>(node).draggable());
    assert_eq!(surface.store().row::<DragDrop>(node).drag_mime(), "text/plain");
    assert_eq!(
        surface.store().row::<Scroll>(node).overscroll_behavior_y(),
        OverscrollBehavior::Contain
    );

    // Verify TraitSwitch + PlatformOnly + use_trait children mounted correctly.
    let kids = surface.store().children(node);
    assert_eq!(kids.len(), 3);
    assert_eq!(surface.store().row::<TextContent>(kids[0]).text(), "mac-skia");
    assert_eq!(
        surface.store().row::<TextContent>(kids[1]).text(),
        "matched-mac"
    );
    assert_eq!(surface.store().row::<TextContent>(kids[2]).text(), "os-ok");

    // Verify `use_node_rect` updates via `set_node_rect`.
    let expected_rect = LayoutRect {
        x: 10.0,
        y: 20.0,
        width: 300.0,
        height: 40.0,
    };
    assert!(surface.set_node_rect(node, expected_rect));
    let got_rect = surface.run_in_runtime(|| rect_sig_holder.borrow().expect("rect").get());
    assert_eq!(got_rect, Some(expected_rect));
}

#[test]
fn reactive_anchor_fast_lane_builders_toggle_active_tab_cleanly() {
    use nativeview_tables::tables::{AnchorPlacement, AnchorSizeMatch, Responsive};

    let active_holder: Rc<RefCell<Option<LocalSignal<u8>>>> = Rc::new(RefCell::new(None));
    let refs_holder: Rc<RefCell<Option<[NodeRef; 4]>>> = Rc::new(RefCell::new(None));
    let active_out = Rc::clone(&active_holder);
    let refs_out = Rc::clone(&refs_holder);

    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
        let active_tab = LocalSignal::new(0u8);
        let bar_ref = use_node_ref();
        let tab0_ref = use_node_ref();
        let tab1_ref = use_node_ref();
        let pill_ref = use_node_ref();
        *active_out.borrow_mut() = Some(active_tab);
        *refs_out.borrow_mut() = Some([bar_ref, tab0_ref, tab1_ref, pill_ref]);

        Node::new()
            .node_ref(bar_ref)
            .anchor_scope_all()
            .child(
                Node::new()
                    .node_ref(tab0_ref)
                    .anchor_name(move || (active_tab.get() == 0).then_some("active-tab")),
            )
            .child(
                Node::new()
                    .node_ref(tab1_ref)
                    .anchor_name(move || (active_tab.get() == 1).then_some("active-tab")),
            )
            .child(
                Node::new()
                    .node_ref(pill_ref)
                    .anchor_name("pill-self")
                    .anchor_target("active-tab")
                    .anchor_placement(AnchorPlacement::Inset)
                    .anchor_fill(AnchorSizeMatch::Both)
                    .anchor_flip(true)
                    .anchor_shift(true),
            )
    });
    let _ = surface.reconcile(FrameId(1));

    let [bar_ref, tab0_ref, tab1_ref, pill_ref] = refs_holder.borrow().expect("refs");
    let active_tab = active_holder.borrow().expect("signal");
    let (bar, t0, t1, pill) = surface.run_in_runtime(|| {
        (
            bar_ref.get().expect("bar"),
            tab0_ref.get().expect("tab0"),
            tab1_ref.get().expect("tab1"),
            pill_ref.get().expect("pill"),
        )
    });
    assert!(surface.store().row::<Responsive>(bar).is_anchor_scope_all());
    assert_eq!(surface.store().row::<Responsive>(t0).anchor_name(), "active-tab");
    assert_eq!(surface.store().row::<Responsive>(t1).anchor_name(), "");
    let pill_resp = surface.store().row::<Responsive>(pill);
    assert_eq!(pill_resp.anchor_name(), "pill-self");
    assert_eq!(pill_resp.anchor_target(), "active-tab");
    assert_eq!(pill_resp.anchor_size_match(), AnchorSizeMatch::Both);
    assert_eq!(
        pill_resp.anchor_flags(),
        nativeview_tables::tables::AnchorFlags::FLIP
            | nativeview_tables::tables::AnchorFlags::SHIFT
    );

    // Separate test: standalone `.anchor_name(...)` does NOT clobber `TypedStyle` positioning props.
    {
        let mut s2 = ReactiveSurface::new(SurfaceId::ROOT, || {
            Node::new()
                .style(
                    TypedStyle::new()
                        .anchor_target("target-a")
                        .anchor_fill(AnchorSizeMatch::Width),
                )
                .anchor_name("self-a")
        });
        let _ = s2.reconcile(FrameId(1));
        let n = s2.store().children(NodeId::ROOT)[0];
        let r = s2.store().row::<Responsive>(n);
        assert_eq!(r.anchor_name(), "self-a");
        assert_eq!(r.anchor_target(), "target-a");
        assert_eq!(r.anchor_size_match(), AnchorSizeMatch::Width);
    }

    surface.run_in_runtime(|| active_tab.set(1));
    let _ = surface.reconcile(FrameId(2));
    assert_eq!(surface.store().row::<Responsive>(t0).anchor_name(), "");
    assert_eq!(surface.store().row::<Responsive>(t1).anchor_name(), "active-tab");
}

#[test]
fn maintain_visible_content_position_builders_on_scroll_props_and_node() {
    use nativeview_tables::tables::register_core_tables;
    use nativeview_view::MaintainVisibleContentPosition;

    register_core_tables();
    let enabled_sig_holder: Rc<RefCell<Option<Signal<bool>>>> = Rc::new(RefCell::new(None));
    let enabled_sig_mount = Rc::clone(&enabled_sig_holder);
    let ref_props_holder: Rc<RefCell<Option<NodeRef>>> = Rc::new(RefCell::new(None));
    let ref_props_mount = Rc::clone(&ref_props_holder);
    let ref_node_holder: Rc<RefCell<Option<NodeRef>>> = Rc::new(RefCell::new(None));
    let ref_node_mount = Rc::clone(&ref_node_holder);

    let mut surface = ReactiveSurface::new(SurfaceId::from_raw_or_null(21), move || {
        let enabled = Signal::new(true);
        *enabled_sig_mount.borrow_mut() = Some(enabled);
        let rp = use_node_ref();
        *ref_props_mount.borrow_mut() = Some(rp);
        let rn = use_node_ref();
        *ref_node_mount.borrow_mut() = Some(rn);

        Node::new()
            .child(
                Node::new().node_ref(rp).with(
                    ScrollProps::new()
                        .axes(ScrollAxes::Vertical)
                        .maintain_visible_content_position(
                            MaintainVisibleContentPosition::new(2).autoscroll_to_top_threshold(8.0),
                        ),
                ),
            )
            .child(Node::new().node_ref(rn).maintain_visible_content_position(
                move || {
                    enabled.get().then(|| {
                        MaintainVisibleContentPosition::new(1).autoscroll_to_top_threshold(12.0)
                    })
                },
            ))
    });

    surface.reconcile(FrameId(1));
    let n_props = surface
        .run_in_runtime(|| ref_props_holder.borrow().expect("rp").get())
        .expect("mounted props");
    let n_node = surface
        .run_in_runtime(|| ref_node_holder.borrow().expect("rn").get())
        .expect("mounted node");

    assert_eq!(
        surface
            .store()
            .row::<Scroll>(n_props)
            .maintain_visible_content_position_config(),
        Some(MaintainVisibleContentPosition::new(2).autoscroll_to_top_threshold(8.0))
    );
    assert_eq!(
        surface
            .store()
            .row::<Scroll>(n_node)
            .maintain_visible_content_position_config(),
        Some(MaintainVisibleContentPosition::new(1).autoscroll_to_top_threshold(12.0))
    );

    surface.run_in_runtime(|| {
        enabled_sig_holder.borrow().expect("sig").set(false);
    });
    surface.reconcile(FrameId(2));
    assert_eq!(
        surface
            .store()
            .row::<Scroll>(n_node)
            .maintain_visible_content_position_config(),
        None
    );
}

#[test]
fn reactive_text_and_opt_text_prop_into_copy_tracks_signals_and_memos() {
    let str_sig_holder: Rc<RefCell<Option<LocalSignal<String>>>> = Rc::new(RefCell::new(None));
    let flat_sig_holder: Rc<RefCell<Option<Signal<FlatStr>>>> = Rc::new(RefCell::new(None));
    let opt_static_holder: Rc<RefCell<Option<LocalSignal<Option<&'static str>>>>> =
        Rc::new(RefCell::new(None));
    let refs_holder: Rc<RefCell<Option<[NodeRef; 4]>>> = Rc::new(RefCell::new(None));

    let s_out = Rc::clone(&str_sig_holder);
    let f_out = Rc::clone(&flat_sig_holder);
    let o_out = Rc::clone(&opt_static_holder);
    let r_out = Rc::clone(&refs_holder);

    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
        let sig_string = LocalSignal::new(String::from("alpha"));
        let sig_flat = Signal::new(FlatStr::from("flat-0"));
        let sig_opt_static = LocalSignal::new(Some("opt-a"));
        let memo_opt_string = Memo::new(move || {
            sig_string.with(|s| (!s.is_empty()).then(|| format!("memo:{s}")))
        });

        let copy_sig_string = TextProp::SignalString(sig_string.read_only()).into_copy();
        let copy_sig_flat = TextProp::SignalFlat(sig_flat).into_copy();
        let copy_opt_static =
            OptTextProp::SignalOptStaticStr(sig_opt_static.read_only()).into_copy();
        let copy_memo_opt = OptTextProp::MemoOptString(memo_opt_string).into_copy();

        assert_eq!(copy_sig_string.get().as_ref(), "alpha");
        assert_eq!(copy_sig_flat.get().as_ref(), "flat-0");
        assert_eq!(copy_opt_static.get().as_deref(), Some("opt-a"));
        assert_eq!(copy_memo_opt.get().as_deref(), Some("memo:alpha"));

        let n0 = use_node_ref();
        let n1 = use_node_ref();
        let n2 = use_node_ref();
        let n3 = use_node_ref();

        *s_out.borrow_mut() = Some(sig_string);
        *f_out.borrow_mut() = Some(sig_flat);
        *o_out.borrow_mut() = Some(sig_opt_static);
        *r_out.borrow_mut() = Some([n0, n1, n2, n3]);

        Node::new()
            .child(Text(copy_sig_string).node_ref(n0))
            .child(Text(copy_sig_flat).node_ref(n1))
            .child(
                Text(move || {
                    copy_opt_static
                        .get()
                        .unwrap_or(Cow::Borrowed("<none>"))
                })
                .node_ref(n2),
            )
            .child(
                Text(move || {
                    copy_memo_opt
                        .get()
                        .unwrap_or(Cow::Borrowed("<empty>"))
                })
                .node_ref(n3),
            )
    });

    surface.reconcile(FrameId(1));
    let [n0, n1, n2, n3] = surface.run_in_runtime(|| {
        let refs = refs_holder.borrow().expect("refs");
        [
            refs[0].get().expect("n0"),
            refs[1].get().expect("n1"),
            refs[2].get().expect("n2"),
            refs[3].get().expect("n3"),
        ]
    });

    assert_eq!(surface.store().row::<TextContent>(n0).text(), "alpha");
    assert_eq!(surface.store().row::<TextContent>(n1).text(), "flat-0");
    assert_eq!(surface.store().row::<TextContent>(n2).text(), "opt-a");
    assert_eq!(surface.store().row::<TextContent>(n3).text(), "memo:alpha");

    surface.run_in_runtime(|| {
        str_sig_holder.borrow().expect("str").set(String::from("beta"));
        flat_sig_holder.borrow().expect("flat").set(FlatStr::from("flat-1"));
        opt_static_holder.borrow().expect("opt").set(None);
    });
    surface.reconcile(FrameId(2));

    assert_eq!(surface.store().row::<TextContent>(n0).text(), "beta");
    assert_eq!(surface.store().row::<TextContent>(n1).text(), "flat-1");
    assert_eq!(surface.store().row::<TextContent>(n2).text(), "<none>");
    assert_eq!(surface.store().row::<TextContent>(n3).text(), "memo:beta");

    surface.run_in_runtime(|| {
        str_sig_holder.borrow().expect("str").set(String::new());
        opt_static_holder.borrow().expect("opt").set(Some("opt-b"));
    });
    surface.reconcile(FrameId(3));

    assert_eq!(surface.store().row::<TextContent>(n0).text(), "");
    assert_eq!(surface.store().row::<TextContent>(n2).text(), "opt-b");
    assert_eq!(surface.store().row::<TextContent>(n3).text(), "<empty>");
}
