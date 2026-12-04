//! Tests for `Interaction::global_key_target`, generic `TableListenerAttr`, and extended
//! `TableEventData` (`words`, `flags`, `text()`) round-trip across `EventBatchBuf`.

use std::cell::RefCell;
use std::rc::Rc;

use dioxus_core::ScopeId;
use nve_abi::table::TableKey;
use nve_abi::{
    EventBatchBuf, EventEnum, EventFlags, EventId, EventSet, FrameId, InteractionEvent, NodeId,
    SurfaceId, TimestampUs,
};
use nve_dioxus::prelude::*;
use nve_dioxus::{table_attr, table_attr_fn, table_listener_attr, DioxusSurface, TableListenerAttr};
use nve_store::{ChangeSet, NodeStore, NveTable};
use nve_tables::tables::{Interaction, Shortcuts};

#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
enum CustomWidgetEvent {
    Loaded = 0,
    Progress = 1,
    Error = 2,
}

impl EventEnum for CustomWidgetEvent {
    const COUNT: usize = 3;
    const ALL: &'static [Self] = &[Self::Loaded, Self::Progress, Self::Error];
    const EVENT_SET: nve_abi::table::ValueSetDesc = nve_abi::table::ValueSetDesc {
        name: "CustomWidgetEventSet",
        flags: true,
        values: &[
            ("Loaded", 1 << 0),
            ("Progress", 1 << 1),
            ("Error", 1 << 2),
        ],
    };

    fn event_id(self) -> EventId {
        EventId(self as u32)
    }

    fn from_event_id(id: EventId) -> Option<Self> {
        match id.raw() {
            0 => Some(Self::Loaded),
            1 => Some(Self::Progress),
            2 => Some(Self::Error),
            _ => None,
        }
    }
}

#[allow(dead_code)]
#[derive(NveTable)]
#[nve_table(
    name = "nve.test.custom_widget",
    storage = "sparse",
    flags = "publish",
    events = CustomWidgetEvent
)]
struct CustomWidget {
    #[effect(paint)]
    pub level: u32,
}

fn global_key_app() -> Element {
    let log: Rc<RefCell<Vec<String>>> = consume_context();
    let global_attr = table_attr_fn(|tx, node| {
        tx.edit::<Interaction>(node).global_key_target(true);
    });
    rsx! {
        view {
            nve_table: global_attr,
            onkeydown: move |ev: KeyEvent| {
                log.borrow_mut().push(ev.data().key.clone());
            },
            view {}
        }
    }
}

fn table_event_app() -> Element {
    let log: Rc<RefCell<Vec<TableEventData>>> = consume_context();
    let sub = TableListenerAttr::<CustomWidget>::one(CustomWidgetEvent::Progress)
        .with(CustomWidgetEvent::Error);
    rsx! {
        view {
            nve_table: sub,
            ontableevent: move |ev: TableEvent| {
                log.borrow_mut().push((*ev.data()).clone());
            },
        }
    }
}

#[test]
fn global_key_target_receives_fallback_keydown_without_shortcuts_row() {
    let seen: Rc<RefCell<Vec<String>>> = Rc::new(RefCell::new(Vec::new()));
    let mut surface =
        DioxusSurface::new_with_context(SurfaceId::ROOT, global_key_app, Rc::clone(&seen));
    surface.reconcile(FrameId(1));

    let store = surface.store();
    let global_node = store.children(NodeId::ROOT)[0];
    assert!(store.row::<Interaction>(global_node).global_key_target());
    assert!(
        !store.has::<Shortcuts>(global_node),
        "global_key_target must work without a Shortcuts table row"
    );

    // Send KeyDown targeted at NodeId::ROOT (outside `global_node`), so bubbling misses
    // `global_node` and exercises the `resolve_shortcuts_listener` fallback.
    let mut batch = EventBatchBuf::new();
    batch.push_key_down(
        SurfaceId::ROOT,
        NodeId::ROOT,
        TimestampUs(100),
        "k",
        "KeyK",
        EventFlags::MOD_META,
        75,
    );
    let validated = batch.as_validated();
    assert!(surface.dispatch_events(validated));
    assert_eq!(*seen.borrow(), vec!["k".to_owned()]);
}

#[test]
fn table_listener_attr_subscribes_updates_and_clears_without_detaching_table_data() {
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let mut tx = store.tx();
    let node = tx.create();
    // Attach both data writer and listener writer for CustomWidget.
    let data = table_attr::<CustomWidget, u32>(42, |tx, n, &v| {
        tx.edit::<CustomWidget>(n).level(v);
    });
    let listeners = TableListenerAttr::<CustomWidget>::one(CustomWidgetEvent::Loaded)
        .with(CustomWidgetEvent::Progress)
        .into_attr();
    let combined = TableAttr::chain(data.clone(), listeners);
    combined.write_to(&mut tx, node);
    tx.commit_into(&mut changes);

    assert_eq!(store.row::<CustomWidget>(node).level(), 42);
    assert_eq!(
        store.node_events_mask(CustomWidget::slot(), node),
        CustomWidgetEvent::Loaded.bit() | CustomWidgetEvent::Progress.bit()
    );

    // Chained TableListenerAttr<T> bitwise-ORs into existing bits without overwriting siblings.
    let mut tx = store.tx();
    let extra = TableAttr::chain(
        TableListenerAttr::<CustomWidget>::one(CustomWidgetEvent::Error).into_attr(),
        TableListenerAttr::<CustomWidget>::one(CustomWidgetEvent::Loaded).into_attr(),
    );
    extra.write_to(&mut tx, node);
    tx.commit_into(&mut changes);
    assert_eq!(store.row::<CustomWidget>(node).level(), 42);
    assert_eq!(
        store.node_events_mask(CustomWidget::slot(), node),
        CustomWidgetEvent::Loaded.bit()
            | CustomWidgetEvent::Progress.bit()
            | CustomWidgetEvent::Error.bit()
    );

    // Clearing only the Error+Loaded listeners preserves Progress and keeps CustomWidget attached.
    let mut tx = store.tx();
    extra.clear_from(&mut tx, node);
    tx.commit_into(&mut changes);
    assert!(store.has::<CustomWidget>(node));
    assert_eq!(store.row::<CustomWidget>(node).level(), 42);
    assert_eq!(
        store.node_events_mask(CustomWidget::slot(), node),
        CustomWidgetEvent::Progress.bit()
    );
}

#[derive(Clone, Copy)]
struct DiffPhaseCtrl {
    /// 0 = data(42) + Loaded|Progress
    /// 1 = data(42) + Progress (narrow)
    /// 2 = data(42) + chain(Progress, Error) (widen via chained TableListenerAttrs)
    /// 3 = chain(Progress, Error) (sibling data attr removed while TableListenerAttr stays!)
    /// 4 = Progress (drop second chained TableListenerAttr)
    /// 5 = None (remove all table attrs)
    phase: Signal<u8>,
}

fn diff_table_listener_app() -> Element {
    let ctrl: DiffPhaseCtrl = consume_context();
    let phase = (ctrl.phase)();
    let data = table_attr::<CustomWidget, u32>(42, |tx, n, &v| {
        tx.edit::<CustomWidget>(n).level(v);
    });
    let attr: Option<TableAttr> = match phase {
        0 => Some(TableAttr::chain(
            data,
            TableListenerAttr::<CustomWidget>::one(CustomWidgetEvent::Loaded)
                .with(CustomWidgetEvent::Progress)
                .into_attr(),
        )),
        1 => Some(TableAttr::chain(
            data,
            table_listener_attr::<CustomWidget>(EventSet::one(CustomWidgetEvent::Progress)),
        )),
        2 => TableAttr::chain_all([
            Some(data),
            Some(TableListenerAttr::<CustomWidget>::one(CustomWidgetEvent::Progress).into_attr()),
            Some(TableListenerAttr::<CustomWidget>::one(CustomWidgetEvent::Error).into_attr()),
        ]),
        3 => Some(TableAttr::chain(
            TableListenerAttr::<CustomWidget>::one(CustomWidgetEvent::Progress).into_attr(),
            TableListenerAttr::<CustomWidget>::one(CustomWidgetEvent::Error).into_attr(),
        )),
        4 => Some(TableListenerAttr::<CustomWidget>::one(CustomWidgetEvent::Progress).into_attr()),
        _ => None,
    };
    // Compose `TableListenerAttr<Interaction>` alongside RSX `onclick` (`Press`) + `onkeydown`!
    let interaction_attr: Option<TableAttr> = match phase {
        0 => Some(
            TableListenerAttr::<Interaction>::one(InteractionEvent::Wheel)
                .with(InteractionEvent::PointerEnter)
                .into_attr(),
        ),
        1 => Some(TableListenerAttr::<Interaction>::one(InteractionEvent::Wheel).into_attr()),
        2 => Some(TableAttr::chain(
            TableListenerAttr::<Interaction>::one(InteractionEvent::Wheel).into_attr(),
            TableListenerAttr::<Interaction>::one(InteractionEvent::PointerLeave).into_attr(),
        )),
        3 | 4 => Some(TableListenerAttr::<Interaction>::one(InteractionEvent::PointerLeave).into_attr()),
        _ => None,
    };
    let merged = TableAttr::chain_opt(attr, interaction_attr);
    rsx! {
        view {
            nve_table: merged,
            onclick: |_| {},
            onkeydown: |_| {},
        }
    }
}

#[test]
fn table_listener_attr_apply_diff_rerenders_compose_narrow_widen_and_retain_across_sibling_removal() {
    let mut surface = DioxusSurface::new(SurfaceId::ROOT, diff_table_listener_app);
    let mut ctrl = surface.in_root_scope(|| {
        let c = DiffPhaseCtrl {
            phase: Signal::new_in_scope(0u8, ScopeId::ROOT),
        };
        dioxus_core::provide_context(c);
        c
    });
    let rsx_bits = InteractionEvent::Press.bit() | InteractionEvent::KeyDown.bit();

    // Phase 0 (add): data(42) + Loaded|Progress; Interaction has Press|KeyDown + Wheel|PointerEnter.
    surface.reconcile(FrameId(1));
    let node = surface.store().children(NodeId::ROOT)[0];
    assert_eq!(surface.store().row::<CustomWidget>(node).level(), 42);
    assert_eq!(
        surface.store().node_events_mask(CustomWidget::slot(), node),
        CustomWidgetEvent::Loaded.bit() | CustomWidgetEvent::Progress.bit()
    );
    assert_eq!(
        surface.store().node_events_mask(Interaction::slot(), node),
        rsx_bits | InteractionEvent::Wheel.bit() | InteractionEvent::PointerEnter.bit()
    );

    // Phase 1 (narrow): Loaded clears, Progress + data(42) stay; PointerEnter clears, RSX bits stay.
    surface.in_root_scope(|| ctrl.phase.set(1));
    surface.reconcile(FrameId(2));
    assert_eq!(surface.store().row::<CustomWidget>(node).level(), 42);
    assert_eq!(
        surface.store().node_events_mask(CustomWidget::slot(), node),
        CustomWidgetEvent::Progress.bit()
    );
    assert_eq!(
        surface.store().node_events_mask(Interaction::slot(), node),
        rsx_bits | InteractionEvent::Wheel.bit()
    );

    // Phase 2 (widen via chained TableListenerAttrs): Progress|Error; RSX + Wheel|PointerLeave.
    surface.in_root_scope(|| ctrl.phase.set(2));
    surface.reconcile(FrameId(3));
    assert_eq!(surface.store().row::<CustomWidget>(node).level(), 42);
    assert_eq!(
        surface.store().node_events_mask(CustomWidget::slot(), node),
        CustomWidgetEvent::Progress.bit() | CustomWidgetEvent::Error.bit()
    );
    assert_eq!(
        surface.store().node_events_mask(Interaction::slot(), node),
        rsx_bits | InteractionEvent::Wheel.bit() | InteractionEvent::PointerLeave.bit()
    );

    // Phase 3 (sibling data-attr removed while chained TableListenerAttrs stay mounted):
    // CustomWidget's `level` resets (detached & re-created), yet Progress|Error MUST NOT be lost!
    surface.in_root_scope(|| ctrl.phase.set(3));
    surface.reconcile(FrameId(4));
    assert!(surface.store().has::<CustomWidget>(node));
    assert_eq!(surface.store().row::<CustomWidget>(node).level(), 0);
    assert_eq!(
        surface.store().node_events_mask(CustomWidget::slot(), node),
        CustomWidgetEvent::Progress.bit() | CustomWidgetEvent::Error.bit()
    );
    assert_eq!(
        surface.store().node_events_mask(Interaction::slot(), node),
        rsx_bits | InteractionEvent::PointerLeave.bit()
    );

    // Phase 4 (drop second chained leaf): Error clears, Progress stays.
    surface.in_root_scope(|| ctrl.phase.set(4));
    surface.reconcile(FrameId(5));
    assert_eq!(
        surface.store().node_events_mask(CustomWidget::slot(), node),
        CustomWidgetEvent::Progress.bit()
    );

    // Phase 5 (remove attribute completely): all TableListenerAttr bits clear, RSX bits remain!
    surface.in_root_scope(|| ctrl.phase.set(5));
    surface.reconcile(FrameId(6));
    assert_eq!(surface.store().node_events_mask(CustomWidget::slot(), node), 0);
    assert_eq!(
        surface.store().node_events_mask(Interaction::slot(), node),
        rsx_bits
    );
}

#[derive(Clone)]
struct MultiGlobalCtrl {
    /// 0 = 32 regular buttons only (0 global targets)
    /// 1 = t1 (global, no onkeydown) + t2 (global, onkeydown -> "t2")
    /// 2 = t1 (global, onkeydown -> "t1") + t2 (global, onkeydown -> "t2")
    /// 3 = t1 (global=false, onkeydown -> "t1") + t2 (global, onkeydown -> "t2")
    /// 4 = unmounted global targets (0 global targets again)
    phase: Signal<u8>,
    hits: Rc<RefCell<Vec<String>>>,
}

fn multi_global_key_app() -> Element {
    let ctrl: MultiGlobalCtrl = consume_context();
    let phase = (ctrl.phase)();
    let hits1 = Rc::clone(&ctrl.hits);
    let hits2 = Rc::clone(&ctrl.hits);
    let t1_global = table_attr::<Interaction, bool>(phase == 1 || phase == 2, |tx, n, &on| {
        tx.edit::<Interaction>(n).global_key_target(on);
    });
    let t2_global = table_attr::<Interaction, bool>(true, |tx, n, &on| {
        tx.edit::<Interaction>(n).global_key_target(on);
    });
    rsx! {
        view {
            for i in 0..32u32 {
                button { key: "{i}", onclick: |_| {}, "btn" }
            }
            if phase == 1 {
                view { nve_table: t1_global }
                view {
                    nve_table: t2_global,
                    onkeydown: move |ev: KeyEvent| {
                        hits2.borrow_mut().push(format!("t2:{}", ev.data().key));
                    },
                }
            } else if phase == 2 || phase == 3 {
                view {
                    nve_table: t1_global,
                    onkeydown: move |ev: KeyEvent| {
                        hits1.borrow_mut().push(format!("t1:{}", ev.data().key));
                    },
                }
                view {
                    nve_table: t2_global,
                    onkeydown: move |ev: KeyEvent| {
                        hits2.borrow_mut().push(format!("t2:{}", ev.data().key));
                    },
                }
            }
        }
    }
}

#[test]
fn resolve_shortcuts_listener_o1_empty_skip_and_multi_target_resolution() {
    let hits: Rc<RefCell<Vec<String>>> = Rc::new(RefCell::new(Vec::new()));
    let mut surface = DioxusSurface::new(SurfaceId::ROOT, multi_global_key_app);
    let mut ctrl = surface.in_root_scope(|| {
        let c = MultiGlobalCtrl {
            phase: Signal::new_in_scope(0u8, ScopeId::ROOT),
            hits: Rc::clone(&hits),
        };
        dioxus_core::provide_context(c.clone());
        c
    });

    let send_k = |surface: &mut DioxusSurface| {
        let mut batch = EventBatchBuf::new();
        batch.push_key_down(
            SurfaceId::ROOT,
            NodeId::ROOT,
            TimestampUs(200),
            "k",
            "KeyK",
            EventFlags::MOD_META,
            75,
        );
        surface.dispatch_events(batch.as_validated())
    };

    // Phase 0: 32 interactive buttons, 0 global targets -> O(1) skip, KeyDown unhandled.
    surface.reconcile(FrameId(1));
    assert!(!send_k(&mut surface));
    assert!(hits.borrow().is_empty());

    // Phase 1: t1 has global_key_target without onkeydown, t2 has both -> t2 handles fallback.
    surface.in_root_scope(|| ctrl.phase.set(1));
    surface.reconcile(FrameId(2));
    assert!(send_k(&mut surface));
    assert_eq!(*hits.borrow(), vec!["t2:k".to_owned()]);

    // Phase 2: both t1 and t2 listen -> first active target (t1) handles fallback.
    surface.in_root_scope(|| ctrl.phase.set(2));
    surface.reconcile(FrameId(3));
    assert!(send_k(&mut surface));
    assert_eq!(*hits.borrow(), vec!["t2:k".to_owned(), "t1:k".to_owned()]);

    // Phase 3: t1 clears global_key_target -> t2 handles fallback again.
    surface.in_root_scope(|| ctrl.phase.set(3));
    surface.reconcile(FrameId(4));
    assert!(send_k(&mut surface));
    assert_eq!(
        *hits.borrow(),
        vec!["t2:k".to_owned(), "t1:k".to_owned(), "t2:k".to_owned()]
    );

    // Phase 4: both global targets unmounted -> O(1) skip restored, KeyDown unhandled.
    surface.in_root_scope(|| ctrl.phase.set(4));
    surface.reconcile(FrameId(5));
    assert!(!send_k(&mut surface));
    assert_eq!(hits.borrow().len(), 3);
}

#[test]
fn table_event_data_round_trips_words_flags_and_utf8_text_across_abi() {
    let captured: Rc<RefCell<Vec<TableEventData>>> = Rc::new(RefCell::new(Vec::new()));
    let mut surface =
        DioxusSurface::new_with_context(SurfaceId::ROOT, table_event_app, Rc::clone(&captured));
    surface.reconcile(FrameId(1));

    let node = surface.store().children(NodeId::ROOT)[0];
    let table_key: TableKey = CustomWidget::DESC.key;
    assert_eq!(
        surface
            .store()
            .node_events_mask(CustomWidget::slot(), node),
        CustomWidgetEvent::Progress.bit() | CustomWidgetEvent::Error.bit()
    );

    let words = [
        10u32,
        20u32,
        3.5f32.to_bits(),
        0xDEAD_BEEFu32,
        42u32,
        99u32,
    ];
    let mut batch = EventBatchBuf::new();
    // 1. Raw binary table event (no UTF8_BYTES).
    batch.push_table_event(
        table_key,
        SurfaceId::ROOT,
        node,
        TimestampUs(500),
        CustomWidgetEvent::Progress.event_id(),
        EventFlags::MOD_SHIFT,
        words,
        &[0x01, 0xFF, 0x7F],
    );
    // 2. UTF-8 text table event (with UTF8_BYTES + NO_BUBBLE).
    batch.push_event_text(
        table_key,
        SurfaceId::ROOT,
        node,
        TimestampUs(501),
        CustomWidgetEvent::Error,
        EventFlags::NO_BUBBLE | EventFlags::MOD_CTRL,
        words,
        "decode failed: café 🚀",
    );
    // 3. Empty-string UTF-8 text table event (`UTF8_BYTES` set, `bytesLen == 0`, `text() == Some("")`).
    let empty_words = [1u32, 2, 3, 4, 5, 6];
    batch.push_event_text(
        table_key,
        SurfaceId::ROOT,
        node,
        TimestampUs(502),
        CustomWidgetEvent::Progress,
        EventFlags::MOD_ALT,
        empty_words,
        "",
    );

    // Round-trip through the NVEV v2 wire bytes and ingress validation.
    let wire = batch.to_wire_bytes();
    let decoded = EventBatchBuf::decode_wire(&wire).expect("valid NVEV v2 wire");
    let validated = decoded.as_validated();
    assert!(surface.dispatch_events(validated));

    let events = captured.borrow();
    assert_eq!(events.len(), 3);

    assert_eq!(events[0].table_key, table_key);
    assert_eq!(events[0].event_id, CustomWidgetEvent::Progress.event_id());
    assert_eq!(events[0].flags, EventFlags::MOD_SHIFT);
    assert_eq!(events[0].words, words);
    assert_eq!(events[0].word_f32(2), 3.5);
    assert_eq!(events[0].payload, vec![0x01, 0xFF, 0x7F]);
    assert_eq!(events[0].text(), None);

    assert_eq!(events[1].table_key, table_key);
    assert_eq!(events[1].event_id, CustomWidgetEvent::Error.event_id());
    assert_eq!(
        events[1].flags,
        EventFlags::NO_BUBBLE | EventFlags::MOD_CTRL | EventFlags::UTF8_BYTES
    );
    assert_eq!(events[1].words, words);
    assert_eq!(events[1].text(), Some("decode failed: café 🚀"));
    assert_eq!(events[1].payload, "decode failed: café 🚀".as_bytes());

    assert_eq!(events[2].table_key, table_key);
    assert_eq!(events[2].event_id, CustomWidgetEvent::Progress.event_id());
    assert_eq!(events[2].flags, EventFlags::MOD_ALT | EventFlags::UTF8_BYTES);
    assert_eq!(events[2].words, empty_words);
    assert!(events[2].payload.is_empty());
    assert_eq!(events[2].text(), Some(""));
}
