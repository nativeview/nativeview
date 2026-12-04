//! Tests for `Interaction::global_key_target`, generic `TableListenerAttr`, and extended
//! `TableEventData` (`words`, `flags`, `text()`) round-trip across `EventBatchBuf`.

use std::cell::RefCell;
use std::rc::Rc;

use nve_abi::table::TableKey;
use nve_abi::{
    EventBatchBuf, EventEnum, EventFlags, EventId, EventSet, FrameId, NodeId, SurfaceId,
    TimestampUs,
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

    // Narrow listeners to Progress only -> Loaded bit clears, data stays intact.
    let mut tx = store.tx();
    let narrower = table_listener_attr::<CustomWidget>(EventSet::one(CustomWidgetEvent::Progress));
    narrower.write_to(&mut tx, node);
    tx.commit_into(&mut changes);
    assert_eq!(store.row::<CustomWidget>(node).level(), 42);
    assert_eq!(
        store.node_events_mask(CustomWidget::slot(), node),
        CustomWidgetEvent::Progress.bit()
    );

    // Clearing the listener attr unsubscribes its bits without detaching CustomWidget's row.
    let mut tx = store.tx();
    narrower.clear_from(&mut tx, node);
    tx.commit_into(&mut changes);
    assert!(store.has::<CustomWidget>(node));
    assert_eq!(store.row::<CustomWidget>(node).level(), 42);
    assert_eq!(store.node_events_mask(CustomWidget::slot(), node), 0);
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

    // Round-trip through the NVEV v2 wire bytes and ingress validation.
    let wire = batch.to_wire_bytes();
    let decoded = EventBatchBuf::decode_wire(&wire).expect("valid NVEV v2 wire");
    let validated = decoded.as_validated();
    assert!(surface.dispatch_events(validated));

    let events = captured.borrow();
    assert_eq!(events.len(), 2);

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
}
