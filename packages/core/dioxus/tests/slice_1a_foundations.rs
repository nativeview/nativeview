//! Integration tests for Slice 1A foundations in `nativeview-dioxus`:
//! - Leaf-diffing `TableAttr` (`Single` / `Many`, `chain`, `chain_opt`, no-leak & no-churn)
//! - Decoupled `PressAction` / `ToggleAction` (`Clone`, `PartialEq`, `Debug`, Dioxus `#[component]`)

use std::cell::Cell;
use std::rc::Rc;

use dioxus_core::{AttributeValue, ElementId, IntoAttributeValue, WriteMutations};
use nativeview_abi::SurfaceId;
use nativeview_dioxus::prelude::*;
use nativeview_dioxus::{NvMutationWriter, TableAttr, TableWriter, NV_TABLE_ATTR};
use nativeview_store::{NodeId, NvTable, Str, Transaction};
use nativeview_tables::tables::{DebugId, Transform, Visual};

#[derive(NvTable)]
#[nv_table(name = "nv.test.leaf_b", storage = "sparse")]
#[allow(dead_code)]
struct DummyLeafBTable {
    #[effect(semantics)]
    pub label: Str,
}

#[test]
fn table_attr_leaf_diffing_has_zero_stale_leaks_and_zero_spurious_churn() {
    #[derive(Clone)]
    struct Counts {
        writes: Rc<Cell<u32>>,
        clears: Rc<Cell<u32>>,
    }
    impl Counts {
        fn new() -> Self {
            Self {
                writes: Rc::new(Cell::new(0)),
                clears: Rc::new(Cell::new(0)),
            }
        }
    }

    struct LeafA {
        z: i32,
        c: Counts,
    }
    impl TableWriter for LeafA {
        fn write_to(&self, tx: &mut Transaction<'_>, node: NodeId) {
            self.c.writes.set(self.c.writes.get() + 1);
            tx.edit::<Visual>(node).z_index(Some(self.z));
        }
        fn clear_from(&self, tx: &mut Transaction<'_>, node: NodeId) {
            self.c.clears.set(self.c.clears.get() + 1);
            tx.detach::<Visual>(node);
        }
        #[expect(clippy::disallowed_methods, reason = "test TableWriter equality")]
        fn writes_same(&self, other: &dyn TableWriter) -> bool {
            (other as &dyn std::any::Any)
                .downcast_ref::<Self>()
                .is_some_and(|o| o.z == self.z)
        }
    }

    struct LeafB {
        label: &'static str,
        c: Counts,
    }
    impl TableWriter for LeafB {
        fn write_to(&self, tx: &mut Transaction<'_>, node: NodeId) {
            self.c.writes.set(self.c.writes.get() + 1);
            tx.edit::<DummyLeafBTable>(node).label(self.label);
        }
        fn clear_from(&self, tx: &mut Transaction<'_>, node: NodeId) {
            self.c.clears.set(self.c.clears.get() + 1);
            tx.detach::<DummyLeafBTable>(node);
        }
        #[expect(clippy::disallowed_methods, reason = "test TableWriter equality")]
        fn writes_same(&self, other: &dyn TableWriter) -> bool {
            (other as &dyn std::any::Any)
                .downcast_ref::<Self>()
                .is_some_and(|o| o.label == self.label)
        }
    }

    struct LeafC {
        tx_x: f32,
        c: Counts,
    }
    impl TableWriter for LeafC {
        fn write_to(&self, tx: &mut Transaction<'_>, node: NodeId) {
            self.c.writes.set(self.c.writes.get() + 1);
            tx.edit::<Transform>(node).translate_x(self.tx_x);
        }
        fn clear_from(&self, tx: &mut Transaction<'_>, node: NodeId) {
            self.c.clears.set(self.c.clears.get() + 1);
            tx.detach::<Transform>(node);
        }
        #[expect(clippy::disallowed_methods, reason = "test TableWriter equality")]
        fn writes_same(&self, other: &dyn TableWriter) -> bool {
            (other as &dyn std::any::Any)
                .downcast_ref::<Self>()
                .is_some_and(|o| o.tx_x == self.tx_x)
        }
    }

    let ca = Counts::new();
    let cb = Counts::new();
    let cc = Counts::new();

    // Test chain_opt edge cases and nested flattening.
    assert!(TableAttr::chain_opt(None, None).is_none());
    let single_a = TableAttr::new(LeafA { z: 1, c: ca.clone() });
    assert_eq!(TableAttr::chain_opt(Some(single_a.clone()), None), Some(single_a.clone()));
    assert_eq!(TableAttr::chain_opt(None, Some(single_a.clone())), Some(single_a.clone()));

    let mut writer = NvMutationWriter::new(SurfaceId::ROOT);
    writer.with_transaction(|tx| {
        tx.create_placeholder(ElementId(1));
        tx.set_attribute(NV_TABLE_ATTR, None, &single_a.clone().into_value(), ElementId(1));
        tx.append_children(ElementId(0), 1);
    });
    let node = writer.resolve_el(ElementId(1)).unwrap();
    assert_eq!((ca.writes.get(), ca.clears.get()), (1, 0));
    assert_eq!(writer.store().try_row::<Visual>(node).unwrap().z_index(), Some(1));

    // Upgrade Single(A(1)) -> Many([A(1), B("v1")]): A must NOT be cleared or rewritten!
    let ab1 = TableAttr::chain(
        TableAttr::new(LeafA { z: 1, c: ca.clone() }),
        TableAttr::new(LeafB { label: "v1", c: cb.clone() }),
    );
    writer.with_transaction(|tx| {
        tx.set_attribute(NV_TABLE_ATTR, None, &ab1.clone().into_value(), ElementId(1));
    });
    assert_eq!((ca.writes.get(), ca.clears.get()), (1, 0), "unchanged leaf A must not rewrite or detach");
    assert_eq!((cb.writes.get(), cb.clears.get()), (1, 0));
    assert_eq!(writer.store().try_row::<DummyLeafBTable>(node).unwrap().label(), "v1");

    // Re-apply identical Many([A(1), B("v1")]): 0 writes, 0 clears.
    let ab1_copy = TableAttr::chain(
        TableAttr::new(LeafA { z: 1, c: ca.clone() }),
        TableAttr::new(LeafB { label: "v1", c: cb.clone() }),
    );
    writer.with_transaction(|tx| {
        tx.set_attribute(NV_TABLE_ATTR, None, &ab1_copy.into_value(), ElementId(1));
    });
    assert_eq!((ca.writes.get(), ca.clears.get()), (1, 0));
    assert_eq!((cb.writes.get(), cb.clears.get()), (1, 0));

    // Update B in place ([A(1), B("v2")]): A untouched, B updated in place without clear_from.
    let ab2 = TableAttr::chain(
        TableAttr::new(LeafA { z: 1, c: ca.clone() }),
        TableAttr::new(LeafB { label: "v2", c: cb.clone() }),
    );
    writer.with_transaction(|tx| {
        tx.set_attribute(NV_TABLE_ATTR, None, &ab2.into_value(), ElementId(1));
    });
    assert_eq!((ca.writes.get(), ca.clears.get()), (1, 0));
    assert_eq!((cb.writes.get(), cb.clears.get()), (2, 0), "in-place leaf update must not detach");
    assert_eq!(writer.store().try_row::<DummyLeafBTable>(node).unwrap().label(), "v2");

    // Nested chain flattening + swap B -> C: B MUST clear (zero stale leaf B), A untouched, C written.
    let ac = TableAttr::chain(
        TableAttr::chain(
            TableAttr::new(LeafA { z: 1, c: ca.clone() }),
            TableAttr::new(LeafC { tx_x: 12.0, c: cc.clone() }),
        ),
        table_attr::<DebugId, _>("leaf-d", |tx, n, &tag| {
            tx.edit::<DebugId>(n).test_id(tag);
        }),
    );
    writer.with_transaction(|tx| {
        tx.set_attribute(NV_TABLE_ATTR, None, &ac.into_value(), ElementId(1));
    });
    assert_eq!((ca.writes.get(), ca.clears.get()), (1, 0));
    assert_eq!((cb.writes.get(), cb.clears.get()), (2, 1), "dropped leaf B must call clear_from");
    assert_eq!((cc.writes.get(), cc.clears.get()), (1, 0));
    assert!(!writer.store().has::<DummyLeafBTable>(node), "dropped leaf B table must not leak");
    assert_eq!(writer.store().try_row::<Transform>(node).unwrap().translate_x(), 12.0);
    assert_eq!(
        writer.store().try_row::<DebugId>(node).unwrap().test_id(),
        "leaf-d"
    );

    // Shrink back to Single(A(1)): C and DebugId must clear cleanly, A untouched!
    writer.with_transaction(|tx| {
        tx.set_attribute(
            NV_TABLE_ATTR,
            None,
            &TableAttr::new(LeafA { z: 1, c: ca.clone() }).into_value(),
            ElementId(1),
        );
    });
    assert_eq!((ca.writes.get(), ca.clears.get()), (1, 0));
    assert_eq!((cc.writes.get(), cc.clears.get()), (1, 1));
    assert!(!writer.store().has::<Transform>(node), "dropped Transform must not leak");
    assert!(!writer.store().has::<DebugId>(node), "dropped value-keyed table must not leak");
    assert_eq!(writer.store().try_row::<Visual>(node).unwrap().z_index(), Some(1));

    // Removing the entire attribute clears A cleanly.
    writer.with_transaction(|tx| {
        tx.set_attribute(NV_TABLE_ATTR, None, &AttributeValue::None, ElementId(1));
    });
    assert_eq!((ca.writes.get(), ca.clears.get()), (1, 1));
    assert!(!writer.store().has::<Visual>(node));
}

#[test]
fn press_and_toggle_actions_work_as_dioxus_component_props() {
    let pressed = Rc::new(Cell::new(0u32));
    let toggled = Rc::new(Cell::new(None::<bool>));

    fn write_z(tx: &mut Transaction<'_>, node: NodeId, z: &i32) {
        tx.edit::<Visual>(node).z_index(Some(*z));
    }

    let p_hits = Rc::clone(&pressed);
    let press = PressAction::new(table_attr::<Visual, _>(7, write_z), move || {
        p_hits.set(p_hits.get() + 1);
    });
    let press_clone = press.clone();
    assert_eq!(press, press_clone);
    assert!(format!("{press:?}").contains("PressAction"));
    press.call();
    assert_eq!(pressed.get(), 1);

    let press_table_only = PressAction::table_only(table_attr::<Visual, _>(7, write_z));
    assert_eq!(
        press_table_only,
        PressAction::table_only(table_attr::<Visual, _>(7, write_z))
    );
    assert_ne!(press_table_only, press);
    press_table_only.call();
    assert_eq!(pressed.get(), 1);

    let t_hits = Rc::clone(&toggled);
    let toggle = ToggleAction::new(table_attr::<Visual, _>(9, write_z), move |v| {
        t_hits.set(Some(v));
    });
    assert_eq!(toggle, toggle.clone());
    assert!(format!("{toggle:?}").contains("ToggleAction"));
    toggle.call(true);
    assert_eq!(toggled.get(), Some(true));
    toggle.call(false);
    assert_eq!(toggled.get(), Some(false));

    // Compile-time + runtime check that both work seamlessly as Dioxus `#[component]` props.
    #[component]
    fn ActionHost(press: Option<PressAction>, toggle: Option<ToggleAction>) -> Element {
        let composed = TableAttr::chain_opt(
            press.as_ref().map(|p| p.table_attr.clone()),
            toggle.as_ref().map(|t| t.table_attr.clone()),
        );
        rsx! {
            view { nv_table: composed }
        }
    }

    let mut vdom = VirtualDom::new_with_props(
        ActionHost,
        ActionHostProps {
            press: Some(press),
            toggle: Some(toggle),
        },
    );
    let mut writer = NvMutationWriter::new(SurfaceId::ROOT);
    writer.with_transaction(|tx| vdom.rebuild(tx));
    let root_children = writer.store().children(NodeId::ROOT);
    assert_eq!(root_children.len(), 1);
    assert_eq!(
        writer.store().try_row::<Visual>(root_children[0]).unwrap().z_index(),
        Some(9)
    );
}
