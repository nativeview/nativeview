//! Integration tests proving `nativeview-ui` controls (`Button`, `Switch`, `Card`, `Col`, `Row`)
//! compose cleanly with `nativeview-widgets-view` in both:
//! 1. Widget batch mode (`ViewWidgetBatchSession`): writes `nv.widget.action` / `nv.widget.style`
//!    / `nv.toggle` while keeping `Interaction::LISTENERS` free of in-process press listeners.
//! 2. In-process app mode (`ReactiveSurface` + `provide_widget_domain`): dispatches press & toggle
//!    actions into `WidgetDomainDispatcher` and dual-mode `ControlAction::new` callbacks, and
//!    respects `disabled: true`.

use std::cell::Cell;
use std::rc::Rc;

use nativeview_abi::{
    EventBatchBuf, FrameId, InteractionEvent, NodeId as AbiNodeId, SurfaceId, TimestampUs,
};
use nativeview_reactive::{LocalSignal, ScopeId, provide_context_in_scope, try_use_context};
use nativeview_tables::tables::Interaction;
use nativeview_toggle::Toggle;
use nativeview_ui::{
    Button, ButtonSize, ButtonVariant, Card, Col, PressAction, Row, Switch, ToggleAction,
};
use nativeview_view::{AnyView, ModifierList, ReactiveSurface, Text};
use nativeview_widgets::{
    WIDGET_ACTION_TAKES_TOGGLE_BOOL, WIDGET_STYLE_ACCENTABLE,
    WIDGET_STYLE_CONTAINER_RELATIVE_SHAPE, WIDGET_STYLE_PRIVACY_SENSITIVE, WidgetAction,
    WidgetActionPayload, WidgetBatchSession, WidgetEntryInput, WidgetFamily, WidgetStyle,
    register_widget_tables,
};
use nativeview_widgets_view::{
    ViewWidgetBatchSession, provide_widget_domain, push_widget_toggle_event, use_widget_entry,
    widget_action_effect, widget_press_action, widget_press_action_for_domain, widget_style,
    widget_style_modifier, widget_toggle_action, widget_toggle_action_for_domain,
};

use super::common::{TodoOp, TodoState, find_node_by_test_id, quick_complete, set_todo_done};

#[test]
fn ui_controls_in_widget_batch_session_emit_tables_without_in_process_listeners() {
    register_widget_tables();

    let mut session = ViewWidgetBatchSession::new(
        || {
            let entry = use_widget_entry();
            let card_style = widget_style_modifier(move || {
                let privacy = entry.with(|e| e.effective_epoch_s % 2 == 1);
                widget_style()
                    .container_relative_shape()
                    .accentable()
                    .privacy_sensitive_if(privacy)
                    .into_value()
            });

            let complete_btn = Button::builder()
                .test_id("ui-batch-btn")
                .variant(ButtonVariant::Primary)
                .size(ButtonSize::Sm)
                .action(PressAction::from_modifier(move || widget_action_effect(
                    move || {
                        let id = entry.with(|e| e.effective_epoch_s as u64);
                        quick_complete(id)
                    },
                )))
                .children(AnyView::new(Text("Complete")))
                .build();

            let toggle_sw = Switch::builder()
                .test_id("ui-batch-switch")
                .checked(move || entry.with(|e| !e.state_bytes.is_empty() && e.state_bytes[0] != 0))
                .label("Done")
                .action(ToggleAction::from_modifier(move ||
                    widget_toggle_action_for_domain::<TodoState>(set_todo_done(42)),
                ))
                .build();

            let row = Row::builder()
                .gap(8.0)
                .children(AnyView::new((complete_btn, toggle_sw)))
                .build();

            let col = Col::builder().gap(6.0).children(AnyView::new(row)).build();

            Card::builder()
                .test_id("ui-batch-card")
                .with(ModifierList::new().with(card_style))
                .children(AnyView::new(col))
                .build()
        },
        "ui_batch_test",
        WidgetFamily::SystemMedium,
        &[],
        None,
    );

    let input0 = WidgetEntryInput {
        kind: "ui_batch_test",
        family: WidgetFamily::SystemMedium,
        config: &[],
        effective_epoch_s: 10,
        state_bytes: &[0],
    };
    let (card0, btn0, sw0) = {
        let store = session.render_entry(&input0).expect("render entry 0");
        let card = find_node_by_test_id(store, "ui-batch-card").expect("card");
        let btn = find_node_by_test_id(store, "ui-batch-btn").expect("btn");
        let sw = find_node_by_test_id(store, "ui-batch-switch").expect("switch");

        let style_row = store.try_row::<WidgetStyle>(card).expect("WidgetStyle row");
        assert_eq!(
            style_row.style_flags().0,
            WIDGET_STYLE_CONTAINER_RELATIVE_SHAPE | WIDGET_STYLE_ACCENTABLE
        );

        let btn_action = store
            .try_row::<WidgetAction>(btn)
            .expect("btn WidgetAction");
        assert_eq!(btn_action.action_id(), quick_complete::ACTION_ID);
        let btn_payload = store
            .resource::<WidgetActionPayload>(btn_action.payload())
            .expect("btn payload");
        assert_eq!(
            quick_complete::decode_and_invoke(btn_payload, None).expect("decode btn"),
            TodoOp::Complete { id: 10 }
        );
        // Declarative PressAction::from_modifier in batch mode must keep Press listener off.
        let btn_has_press = store
            .try_row::<Interaction>(btn)
            .is_some_and(|r| r.listeners().contains(InteractionEvent::Press));
        assert!(
            !btn_has_press,
            "batch-mode Button with PressAction::from_modifier must not subscribe InteractionEvent::Press"
        );

        let sw_toggle = store.try_row::<Toggle>(sw).expect("Toggle row");
        assert!(!sw_toggle.checked());
        let sw_action = store.try_row::<WidgetAction>(sw).expect("sw WidgetAction");
        assert_eq!(sw_action.action_id(), set_todo_done::ACTION_ID);
        assert_eq!(sw_action.action_flags().0, WIDGET_ACTION_TAKES_TOGGLE_BOOL);
        let sw_has_press = store
            .try_row::<Interaction>(sw)
            .is_some_and(|r| r.listeners().contains(InteractionEvent::Press));
        assert!(
            !sw_has_press,
            "batch-mode Switch with ToggleAction::from_modifier must not subscribe InteractionEvent::Press"
        );
        (card, btn, sw)
    };

    // Entry 1 updates style, button action payload, and switch checked state in-place on the same nodes.
    let input1 = WidgetEntryInput {
        effective_epoch_s: 11,
        state_bytes: &[1],
        ..input0
    };
    let store1 = session.render_entry(&input1).expect("render entry 1");
    let card1 = find_node_by_test_id(store1, "ui-batch-card").expect("card 1");
    let btn1 = find_node_by_test_id(store1, "ui-batch-btn").expect("btn 1");
    let sw1 = find_node_by_test_id(store1, "ui-batch-switch").expect("sw 1");
    assert_eq!((card0, btn0, sw0), (card1, btn1, sw1));

    let style_row1 = store1.try_row::<WidgetStyle>(card1).expect("WidgetStyle 1");
    assert_eq!(
        style_row1.style_flags().0,
        WIDGET_STYLE_CONTAINER_RELATIVE_SHAPE
            | WIDGET_STYLE_ACCENTABLE
            | WIDGET_STYLE_PRIVACY_SENSITIVE
    );
    let btn_action1 = store1.try_row::<WidgetAction>(btn1).expect("btn action 1");
    let btn_payload1 = store1
        .resource::<WidgetActionPayload>(btn_action1.payload())
        .expect("btn payload 1");
    assert_eq!(
        quick_complete::decode_and_invoke(btn_payload1, None).expect("decode btn 1"),
        TodoOp::Complete { id: 11 }
    );
    assert!(store1.try_row::<Toggle>(sw1).expect("Toggle 1").checked());
}

#[test]
fn ui_controls_in_app_mode_dispatch_domain_and_dual_mode_actions_and_respect_disabled() {
    register_widget_tables();

    let dual_press_hits = Rc::new(Cell::new(0u32));
    let dual_toggle_last = Rc::new(Cell::new(None::<bool>));
    let disabled_hits = Rc::new(Cell::new(0u32));

    let dp_cb = Rc::clone(&dual_press_hits);
    let dt_cb = Rc::clone(&dual_toggle_last);
    let dis_cb = Rc::clone(&disabled_hits);

    let mut surface = ReactiveSurface::new(SurfaceId::new(110, 0), move || {
        let domain_sig: LocalSignal<TodoState> = try_use_context().expect("domain signal provided");
        let _ = provide_widget_domain(domain_sig);

        let domain_btn = Button::builder()
            .test_id("app-domain-btn")
            .action(PressAction::from_modifier(move ||
                widget_press_action_for_domain::<TodoState>(quick_complete(7)),
            ))
            .children(AnyView::new(Text("Domain Complete")))
            .build();

        let dp = Rc::clone(&dp_cb);
        let dual_btn = Button::builder()
            .test_id("app-dual-btn")
            .action(PressAction::new(
                || widget_press_action(quick_complete(8)),
                move |()| dp.set(dp.get() + 1),
            ))
            .children(AnyView::new(Text("Dual Complete")))
            .build();

        let dis_b = Rc::clone(&dis_cb);
        let disabled_btn = Button::builder()
            .test_id("app-disabled-btn")
            .disabled(true)
            .action(PressAction::new(
                || widget_press_action(quick_complete(9)),
                move |()| dis_b.set(dis_b.get() + 1),
            ))
            .children(AnyView::new(Text("Disabled")))
            .build();

        let domain_sw = Switch::builder()
            .test_id("app-domain-switch")
            .checked(move || domain_sig.with(|s| s.done))
            .label("Domain Switch")
            .action(ToggleAction::from_modifier(move ||
                widget_toggle_action_for_domain::<TodoState>(set_todo_done(7)),
            ))
            .build();

        let dt = Rc::clone(&dt_cb);
        let dual_sw = Switch::builder()
            .test_id("app-dual-switch")
            .checked(move || domain_sig.with(|s| s.done))
            .label("Dual Switch")
            .action(ToggleAction::new(
                || widget_toggle_action(set_todo_done(8)),
                move |next| dt.set(Some(next)),
            ))
            .build();

        Col::builder()
            .gap(8.0)
            .children(AnyView::new((
                domain_btn,
                dual_btn,
                disabled_btn,
                domain_sw,
                dual_sw,
            )))
            .build()
    });

    let domain_sig = surface.in_root_scope(|| {
        let sig = LocalSignal::new_in_scope(ScopeId::ROOT, TodoState::default());
        provide_context_in_scope(ScopeId::ROOT, sig);
        sig
    });

    let _ = surface.reconcile(FrameId(1));

    let store = surface.store();
    let domain_btn_id = find_node_by_test_id(store, "app-domain-btn").expect("domain btn");
    let dual_btn_id = find_node_by_test_id(store, "app-dual-btn").expect("dual btn");
    let disabled_btn_id = find_node_by_test_id(store, "app-disabled-btn").expect("disabled btn");
    let domain_sw_id = find_node_by_test_id(store, "app-domain-switch").expect("domain sw");
    let dual_sw_id = find_node_by_test_id(store, "app-dual-switch").expect("dual sw");

    // Every button/switch carries its declarative `nv.widget.action` row.
    for id in [
        domain_btn_id,
        dual_btn_id,
        disabled_btn_id,
        domain_sw_id,
        dual_sw_id,
    ] {
        assert!(
            store.has::<WidgetAction>(id),
            "node {id:?} must carry WidgetAction"
        );
    }

    // 1. Pressing domain Button dispatches `TodoOp::Complete` into `WidgetDomainDispatcher`.
    let mut ev1 = EventBatchBuf::new();
    ev1.push_press(
        surface.surface_id(),
        AbiNodeId::from_raw_or_null(domain_btn_id.raw()),
        TimestampUs(10),
        1.0,
        1.0,
    );
    assert!(surface.dispatch_events(ev1.as_validated()));
    let _ = surface.reconcile(FrameId(2));
    let st = surface.in_root_scope(|| domain_sig.peek());
    assert!(st.done);
    assert_eq!(st.completed_clicks, 1);

    // 2. Pressing dual-mode Button invokes its `ControlAction::new` callback.
    let mut ev2 = EventBatchBuf::new();
    ev2.push_press(
        surface.surface_id(),
        AbiNodeId::from_raw_or_null(dual_btn_id.raw()),
        TimestampUs(20),
        1.0,
        1.0,
    );
    assert!(surface.dispatch_events(ev2.as_validated()));
    assert_eq!(dual_press_hits.get(), 1);

    // 3. Pressing disabled Button does NOT invoke its callback.
    let mut ev3 = EventBatchBuf::new();
    ev3.push_press(
        surface.surface_id(),
        AbiNodeId::from_raw_or_null(disabled_btn_id.raw()),
        TimestampUs(30),
        1.0,
        1.0,
    );
    assert!(!surface.dispatch_events(ev3.as_validated()));
    assert_eq!(disabled_hits.get(), 0);

    // 4. Widget toggle event on domain Switch dispatches `TodoOp::SetDone { done: false }`.
    let mut ev4 = EventBatchBuf::new();
    push_widget_toggle_event(
        &mut ev4,
        surface.surface_id(),
        AbiNodeId::from_raw_or_null(domain_sw_id.raw()),
        TimestampUs(40),
        false,
    );
    assert!(surface.dispatch_events(ev4.as_validated()));
    let _ = surface.reconcile(FrameId(3));
    assert!(!surface.in_root_scope(|| domain_sig.peek()).done);
    assert!(
        !surface
            .store()
            .try_row::<Toggle>(domain_sw_id)
            .expect("Toggle row")
            .checked()
    );

    // 5. Pressing dual-mode Switch in app mode toggles via `InteractionEvent::Press` (`false -> true`).
    let mut ev5 = EventBatchBuf::new();
    ev5.push_press(
        surface.surface_id(),
        AbiNodeId::from_raw_or_null(dual_sw_id.raw()),
        TimestampUs(50),
        1.0,
        1.0,
    );
    assert!(surface.dispatch_events(ev5.as_validated()));
    assert_eq!(dual_toggle_last.get(), Some(true));
}
