//! Context menu popup content surface (`Content`) mounted in `OverlayLayer::Menu` while open in
//! `Custom` presentation mode.

use std::borrow::Cow;
use std::rc::Rc;

use nativeview_abi::InteractionEvent;
use nativeview_reactive::{
    CopyProp, create_effect, on_cleanup, provide_context, try_use_context, untrack,
};
use nativeview_style::{StyleSpec, TypedStyle};
use nativeview_tables::tables::{AriaRole, Interaction, PointerEvents};
use nativeview_view::{
    AnyModifier, AnyView, AriaProps, ChildrenFn, ModifierList, Node, OptProp, OptTextProp, Prop,
    Show, TypedEventModifier, View, component, table_fn,
};

use crate::focus::notify_focus_scope;
use crate::overlay::with_overlay_close;
#[cfg(feature = "overlays")]
use crate::overlay_motion::{
    OverlayGeometry, OverlayMotionConfig, OverlayMotionHandle, OverlayMotionOptions,
    use_overlay_motion_with,
};
#[cfg(feature = "overlays")]
use crate::positioning::{
    Placement, PositionOptions, Rect, Size, Viewport, compute_overlay_position,
};

use super::corridor::follow_focus;
use super::extras::{build_overlay_shell_mods, wrap_custom_stack};
#[cfg(feature = "overlays")]
use super::layout::DEFAULT_MENU_SIZE;
use super::state::{ContextMenuContext, MenuLevelContext, handle_menu_keydown};
use super::view::data_attrs_modifier;

type ComputePosFn = Rc<dyn Fn(&ContextMenuContext) -> (f32, f32, Option<f32>, Option<f32>)>;

#[allow(clippy::too_many_arguments)]
fn build_menu_surface(
    ctx: Option<ContextMenuContext>,
    id_copy: CopyProp<Option<Cow<'static, str>>>,
    tid_copy: CopyProp<Option<Cow<'static, str>>>,
    class_copy: CopyProp<StyleSpec>,
    nv_copy: CopyProp<Option<TypedStyle>>,
    compute_pos: ComputePosFn,
    children: ChildrenFn,
    attach_overlay_directly: bool,
    mounted_copy: CopyProp<bool>,
    #[cfg(feature = "overlays")] motion: Option<(OverlayMotionHandle, CopyProp<Placement>)>,
) -> AnyView {
    let level = MenuLevelContext::new(None, None);
    provide_context(level.clone());

    let mut mods = ModifierList::new();
    #[cfg(feature = "overlays")]
    {
        let lvl_move = level.clone();
        mods.push(AnyModifier::new(TypedEventModifier::<Interaction> {
            event: InteractionEvent::PointerMove,
            listener: Rc::new(move |cx| {
                lvl_move.handle_panel_pointer_move(
                    crate::hover_corridor::PointerSample::from_event(cx.event()),
                );
            }),
        }));
    }
    mods.push(table_fn(|tx, node| {
        tx.edit::<Interaction>(node)
            .focusable(true)
            .tab_index(Some(-1))
            .roving_focus_group(true);
    }));
    let mut cid = None;
    let mut close_hook = None;

    if let Some(c) = ctx.as_ref() {
        if attach_overlay_directly {
            let (ov_mods, open_copy, on_close) = build_overlay_shell_mods(c, mounted_copy);
            mods.extend_list(ov_mods);
            close_hook = Some((open_copy, on_close));
        }

        let lvl_rest = level.clone();
        mods.push(follow_focus(move || !lvl_rest.is_highlighted()));

        let lvl_key = level.clone();
        mods.push(AnyModifier::new(TypedEventModifier::<Interaction> {
            event: InteractionEvent::KeyDown,
            listener: Rc::new(move |cx| {
                handle_menu_keydown(cx, &lvl_key, None);
            }),
        }));

        let c_anchor = c.clone();
        let pos_data = Rc::clone(&compute_pos);
        mods.extend_list(data_attrs_modifier(move || {
            let (px, py, _, _) = pos_data(&c_anchor);
            vec![
                ("x".to_owned(), format!("{px:.2}")),
                ("y".to_owned(), format!("{py:.2}")),
            ]
        }));

        let resolved_cid = untrack(|| id_copy.get())
            .map(Cow::into_owned)
            .unwrap_or_else(|| c.content_id.clone());

        // Focus active menu item (or menu surface) while logically open, and restore focus if
        // unmounted. Guard on `c.open.get()` so queued roving updates during logical close / exit
        // motion never overwrite restored trigger focus.
        let lvl_focus = level.clone();
        let focus_cid = resolved_cid.clone();
        let focus_scope = c.focus_scope;
        let c_focus_open = c.open;
        create_effect(move || {
            if !c_focus_open.get() {
                return;
            }
            let target = lvl_focus
                .roving
                .with(|r| r.active_id().map(str::to_owned))
                .unwrap_or_else(|| focus_cid.clone());
            if let Some(scope_sig) = focus_scope {
                let _ = scope_sig.try_write(|scope| {
                    scope.register(&target);
                    let _ = scope.focus(&target);
                });
            }
            notify_focus_scope(&target);
        });
        let c_cleanup = c.clone();
        on_cleanup(move || {
            if untrack(|| !c_cleanup.open.get()) {
                c_cleanup.restore_focus();
            }
        });

        cid = Some(resolved_cid);
    }

    let ctx_style = ctx.clone();
    let pos_style = Rc::clone(&compute_pos);
    let style_fn = move || {
        let mut st = nv_copy.get().unwrap_or_default();
        if let Some(c) = ctx_style.as_ref() {
            let (px, py, max_w, max_h) = pos_style(c);
            st = st.position_fixed().inset_left_px(px).inset_top_px(py);
            if !attach_overlay_directly {
                st = st.pointer_events(PointerEvents::Auto);
            }
            if let Some(mw) = max_w {
                st = st.max_width_px(mw);
            }
            if let Some(mh) = max_h {
                st = st.max_height_px(mh);
            }
        }
        st
    };

    #[cfg(feature = "overlays")]
    if let Some((mh, pl_copy)) = motion {
        mods.push(AnyModifier::new(mh.modifier(
            move || pl_copy.get(),
            crate::menu::panel::is_rtl_locale,
        )));
    }

    let mut node = Node::new()
        .test_id(move || tid_copy.get())
        .data_slot("context-menu-content")
        .aria(AriaProps::new().role(AriaRole::Menu))
        .class(move || class_copy.get())
        .style(style_fn)
        .with(mods);
    if let Some(c) = ctx.as_ref() {
        node = node.node_ref(c.content_ref);
    }
    if let Some(id) = cid {
        node = node.debug_id(id);
    }
    if let Some((open_copy, on_close)) = close_hook {
        node = with_overlay_close(node, open_copy, on_close);
    }
    let menu_view = AnyView::new(node.child(children.call()));
    if attach_overlay_directly {
        return menu_view;
    }
    match ctx {
        Some(c) => wrap_custom_stack(&c, &level, mounted_copy, menu_view),
        None => menu_view,
    }
}

#[allow(clippy::too_many_arguments)]
fn build_content(
    id: OptTextProp,
    test_id: OptTextProp,
    compute_pos: ComputePosFn,
    #[cfg(feature = "overlays")] placement: CopyProp<Placement>,
    #[cfg(feature = "overlays")] motion_config: OptProp<OverlayMotionConfig>,
    #[cfg(feature = "overlays")] visit_surface: OptTextProp,
    class: Prop<StyleSpec>,
    nv_style: OptProp<TypedStyle>,
    with: ModifierList,
    children: ChildrenFn,
) -> AnyView {
    let ctx = try_use_context::<ContextMenuContext>();
    let id_copy = id.into_copy();
    let class_copy = class.into_copy();
    let nv_copy = nv_style.into_copy();
    let tid_copy = test_id.into_copy();

    let open_custom = CopyProp::from_derived({
        let ctx = ctx.clone();
        move || ctx.as_ref().is_some_and(|c| !c.is_native() && c.open.get())
    });
    #[cfg(feature = "overlays")]
    let motion = {
        let motion_config_copy = motion_config.into_copy();
        let motion_cfg = CopyProp::from_derived(move || {
            motion_config_copy
                .get()
                .unwrap_or(OverlayMotionConfig::STANDARD)
        });
        let ctx_geom = nativeview_reactive::StoredValue::new(ctx.clone());
        let resolved_surface = untrack(|| visit_surface.get())
            .or_else(|| untrack(|| id_copy.get()))
            .or_else(|| untrack(|| tid_copy.get()))
            .map(Cow::into_owned)
            .or_else(|| ctx.as_ref().map(|c| c.content_id.clone()));
        let mut opts = OverlayMotionOptions::reactive(motion_cfg)
            .geometry(move || {
                ctx_geom
                    .try_with(|opt| {
                        let c = opt.as_ref()?;
                        let anchor = c
                            .anchor_point
                            .get()
                            .map(|(x, y)| Rect::new(x, y, 0.0, 0.0))
                            .or_else(|| {
                                c.pressed_rect
                                    .get()
                                    .or_else(|| c.trigger_rect.get())
                                    .map(|r| Rect::new(r.x, r.y, r.width, r.height))
                            });
                        let explicit_size = c
                            .content_overlay_size
                            .get()
                            .map(|(w, h)| Size::new(w, h));
                        OverlayGeometry::from_measured_or_size(
                            anchor,
                            c.content_rect.get(),
                            explicit_size,
                        )
                    })
                    .ok()
                    .flatten()
            })
            .fallback_geometry(OverlayGeometry::from_size(
                DEFAULT_MENU_SIZE.0,
                DEFAULT_MENU_SIZE.1,
            ));
        if let Some(surface) = resolved_surface {
            opts = opts.visit_surface(surface);
        }
        use_overlay_motion_with(open_custom, opts)
    };
    #[cfg(feature = "overlays")]
    let mounted_copy = CopyProp::from_derived(move || motion.is_mounted());
    #[cfg(not(feature = "overlays"))]
    let mounted_copy = open_custom;

    #[cfg(feature = "overlays")]
    if let Some(c_anchor) = ctx.clone() {
        create_effect(move || {
            if !mounted_copy.get() && !open_custom.get() {
                c_anchor.clear_anchor();
            }
        });
    }

    let is_open_plain = Prop::Derived(Box::new({
        let ctx = ctx.clone();
        move || {
            mounted_copy.get()
                && ctx
                    .as_ref()
                    .is_some_and(|c| !c.is_native() && !c.has_custom_extras())
        }
    }));
    let is_open_stack = Prop::Derived(Box::new({
        let ctx = ctx.clone();
        move || {
            mounted_copy.get()
                && ctx
                    .as_ref()
                    .is_some_and(|c| !c.is_native() && c.has_custom_extras())
        }
    }));

    let plain_show = Show::new(is_open_plain, {
        let ctx = ctx.clone();
        let compute_pos = Rc::clone(&compute_pos);
        let children = children.clone();
        move || {
            build_menu_surface(
                ctx.clone(),
                id_copy,
                tid_copy,
                class_copy,
                nv_copy,
                Rc::clone(&compute_pos),
                children.clone(),
                true,
                mounted_copy,
                #[cfg(feature = "overlays")]
                Some((motion, placement)),
            )
        }
    });
    let stack_show = Show::new(is_open_stack, move || {
        build_menu_surface(
            ctx.clone(),
            id_copy,
            tid_copy,
            class_copy,
            nv_copy,
            Rc::clone(&compute_pos),
            children.clone(),
            false,
            mounted_copy,
            #[cfg(feature = "overlays")]
            Some((motion, placement)),
        )
    });
    let show_view = (plain_show, stack_show);

    if with.is_empty() {
        AnyView::new(show_view)
    } else {
        // Mount caller `with` modifiers on a persistent out-of-flow wrapper so close/reopen cycles
        // never drop caller-attached listeners or tables.
        AnyView::new(
            Node::new()
                .data_slot("context-menu-content-host")
                .style(TypedStyle::new().position_absolute())
                .with(with)
                .child(show_view),
        )
    }
}

/// Popup context menu surface mounted in `OverlayLayer::Menu` while open in `Custom` mode
/// (`role="menu"`), with Web `popover="auto"` top-layer semantics, pointer `(x, y)` anchoring,
/// roving focus (`ArrowUp`/`ArrowDown`/`Home`/`End`), and submenu coordination.
#[cfg(feature = "overlays")]
#[component]
#[allow(clippy::too_many_arguments)]
pub fn Content(
    #[prop(default)] id: OptTextProp,
    #[prop(default)] test_id: OptTextProp,
    #[prop(default)] overlay_size: OptProp<Size>,
    #[prop(default)] viewport: OptProp<Viewport>,
    #[prop(default)] position_options: OptProp<PositionOptions>,
    #[prop(default)] motion_config: OptProp<OverlayMotionConfig>,
    #[prop(default)] visit_surface: OptTextProp,
    #[prop(default)] class: Prop<StyleSpec>,
    #[prop(default)] nv_style: OptProp<TypedStyle>,
    #[prop(default)] with: ModifierList,
    children: ChildrenFn,
) -> impl View {
    let overlay_size = overlay_size.into_copy();
    let viewport = viewport.into_copy();
    let position_options = position_options.into_copy();
    if let Some(c) = try_use_context::<ContextMenuContext>() {
        let c_sync = c.clone();
        create_effect(move || {
            let sz = overlay_size.get().map(|s| (s.width, s.height));
            let vp = viewport.get().map(|v| (v.width, v.height));
            let _ = c_sync.content_overlay_size.try_set(sz);
            let _ = c_sync.content_viewport.try_set(vp);
        });
    }
    let compute_pos: ComputePosFn = Rc::new(move |c: &ContextMenuContext| {
        let has_extras = c.has_custom_extras();
        if !has_extras
            && let Some((x, y)) = c.anchor_point.get()
            && let Some(vp) = viewport.get()
        {
            let opts = position_options
                .get()
                .unwrap_or_else(|| PositionOptions::new(Placement::BottomStart).with_offset(0.0));
            let sz = overlay_size
                .get()
                .unwrap_or_else(|| Size::new(200.0, 160.0));
            let pos = compute_overlay_position(Rect::new(x, y, 0.0, 0.0), sz, vp, &opts);
            return (pos.x, pos.y, pos.max_width, pos.max_height);
        }
        let layout = c.compute_custom_layout();
        (layout.menu.x, layout.menu.y, None, None)
    });
    let resolved_placement = CopyProp::from_derived(move || {
        position_options
            .get()
            .map_or(Placement::BottomStart, |o| o.placement)
    });
    build_content(
        id,
        test_id,
        compute_pos,
        resolved_placement,
        motion_config,
        visit_surface,
        class,
        nv_style,
        with,
        children,
    )
}

/// Popup context menu surface mounted in `OverlayLayer::Menu` while open in `Custom` mode
/// (`role="menu"`), with Web `popover="auto"` top-layer semantics, pointer `(x, y)` anchoring,
/// roving focus (`ArrowUp`/`ArrowDown`/`Home`/`End`), and submenu coordination.
#[cfg(not(feature = "overlays"))]
#[component]
#[allow(clippy::too_many_arguments)]
pub fn Content(
    #[prop(default)] id: OptTextProp,
    #[prop(default)] test_id: OptTextProp,
    #[prop(default)] class: Prop<StyleSpec>,
    #[prop(default)] nv_style: OptProp<TypedStyle>,
    #[prop(default)] with: ModifierList,
    children: ChildrenFn,
) -> impl View {
    let compute_pos: ComputePosFn = Rc::new(|c: &ContextMenuContext| {
        let layout = c.compute_custom_layout();
        (layout.menu.x, layout.menu.y, None, None)
    });
    build_content(id, test_id, compute_pos, class, nv_style, with, children)
}
