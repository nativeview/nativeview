//! Integration tests for Slice 1A foundations in `nve-dioxus`:
//! - `AdaptiveColor` in `TypedStyle` (builders, `merge`/`merge_opt`, `apply`, `clear_diff_from`)
//! - Leaf-diffing `TableAttr` (`Single` / `Many`, `chain`, `chain_opt`, no-leak & no-churn)
//! - Decoupled `PressAction` / `ToggleAction` (`Clone`, `PartialEq`, `Debug`, Dioxus `#[component]`)

use std::cell::Cell;
use std::rc::Rc;

use dioxus_core::{AttributeValue, ElementId, IntoAttributeValue, WriteMutations};
use nve_abi::{ColorRgba, SurfaceId};
use nve_dioxus::prelude::*;
use nve_dioxus::{NveMutationWriter, TableAttr, TableWriter, TypedStyle, NVE_TABLE_ATTR};
use nve_store::{NodeId, Rgba, Transaction};
use nve_tables::tables::{AdaptivePaint, Link, Transform, Typography, Visual};

#[test]
fn adaptive_color_builders_merge_apply_and_clear_lifecycle() {
    let light_bg = ColorRgba::rgb(255, 255, 255);
    let dark_bg = ColorRgba::rgb(18, 18, 22);
    let light_fg = ColorRgba::rgb(15, 23, 42);
    let dark_fg = ColorRgba::rgb(241, 245, 249);
    let light_border = ColorRgba::rgb(226, 232, 240);
    let dark_border = ColorRgba::rgb(51, 65, 85);

    // 1. Dynamic pairs + SystemColor builders populate both Light snapshot and AdaptivePaintSpec.
    let base = TypedStyle::new()
        .bg(AdaptiveColor::pair_with_tone(light_bg, dark_bg, SemanticTone::Emphasis))
        .color(SystemColor::LabelPrimary)
        .border(1.0, AdaptiveColor::system_with_fallbacks(SystemColor::BorderSubtle, light_border, dark_border));

    let ap = base.adaptive_paint().expect("adaptive paint present");
    assert_eq!(ap.bg_system, SystemColor::None);
    assert_eq!(ap.bg_tone, SemanticTone::Emphasis);
    assert_eq!(ap.dark_bg, Some(dark_bg));
    assert_eq!(ap.fg_system, SystemColor::LabelPrimary);
    assert_eq!(ap.border_system, SystemColor::BorderSubtle);
    assert_eq!(ap.dark_border, Some(dark_border));
    assert_eq!(base.style().background, light_bg);
    assert_eq!(base.style().border_color, light_border);

    // 2. merge_opt: overriding `bg` with a Fixed color clears bg's adaptive channel while keeping fg/border.
    let fixed_override = TypedStyle::new().bg(ColorRgba::rgb(250, 204, 21));
    assert!(fixed_override.adaptive_paint().is_none());
    let merged = base.clone().merge_opt(Some(&fixed_override));
    assert_eq!(merged.style().background, ColorRgba::rgb(250, 204, 21));
    let merged_ap = merged.adaptive_paint().expect("fg/border still adaptive");
    assert_eq!(merged_ap.bg_system, SystemColor::None);
    assert_eq!(merged_ap.bg_tone, SemanticTone::Default);
    assert_eq!(merged_ap.dark_bg, None);
    assert_eq!(merged_ap.fg_system, SystemColor::LabelPrimary);
    assert_eq!(merged_ap.border_system, SystemColor::BorderSubtle);

    // 3. Overriding all remaining channels with Fixed drops `adaptive_paint` back to `None`.
    let all_fixed = merged.merge_opt(Some(
        &TypedStyle::new()
            .color(light_fg)
            .border_color(light_border),
    ));
    assert!(all_fixed.adaptive_paint().is_none());

    // 4. Direct builder overwrite from adaptive -> fixed also clears `adaptive_paint`.
    let overwritten = TypedStyle::new()
        .bg(SystemColor::SurfaceBase)
        .bg(ColorRgba::WHITE);
    assert!(overwritten.adaptive_paint().is_none());

    // 5. Apply -> update -> revert to Fixed -> clear_diff_from in NodeStore.
    let mut writer = NveMutationWriter::new(SurfaceId::ROOT);
    writer.with_transaction(|tx| {
        tx.create_placeholder(ElementId(1));
        tx.set_attribute(NVE_TYPED_STYLE_ATTR, None, &base.clone().into_value(), ElementId(1));
        tx.append_children(ElementId(0), 1);
    });
    let node = writer.resolve_el(ElementId(1)).unwrap();
    let row = writer.store().try_row::<AdaptivePaint>(node).expect("AdaptivePaint attached");
    assert_eq!(row.bg_system(), SystemColor::None);
    assert_eq!(row.bg_tone(), SemanticTone::Emphasis);
    assert_eq!(row.dark_bg(), Some(Rgba::from(dark_bg)));
    assert_eq!(row.fg_system(), SystemColor::LabelPrimary);
    assert_eq!(row.border_system(), SystemColor::BorderSubtle);
    assert_eq!(row.dark_border(), Some(Rgba::from(dark_border)));

    // Updating to a different adaptive subset (only fg Dynamic) resets bg/border fields cleanly.
    let fg_only = TypedStyle::new().color(AdaptiveColor::pair(light_fg, dark_fg));
    writer.with_transaction(|tx| {
        tx.set_attribute(NVE_TYPED_STYLE_ATTR, None, &fg_only.into_value(), ElementId(1));
    });
    let row = writer.store().try_row::<AdaptivePaint>(node).expect("AdaptivePaint retained");
    assert_eq!(row.bg_system(), SystemColor::None);
    assert_eq!(row.bg_tone(), SemanticTone::Default);
    assert_eq!(row.dark_bg(), None);
    assert_eq!(row.fg_system(), SystemColor::None);
    assert_eq!(row.fg_tone(), SemanticTone::Default);
    assert_eq!(row.dark_fg(), Some(Rgba::from(dark_fg)));
    assert_eq!(row.border_system(), SystemColor::None);
    assert_eq!(row.dark_border(), None);

    // Switching to a Fixed style detaches AdaptivePaint completely.
    let fixed_only = TypedStyle::new().color(ColorRgba::BLACK);
    writer.with_transaction(|tx| {
        tx.set_attribute(NVE_TYPED_STYLE_ATTR, None, &fixed_only.into_value(), ElementId(1));
    });
    assert!(
        !writer.store().has::<AdaptivePaint>(node),
        "switching from adaptive to fixed must detach AdaptivePaint"
    );
    assert_eq!(writer.store().try_row::<Typography>(node).unwrap().color(), Rgba::BLACK);

    // Re-attach adaptive and remove nve_style (`AttributeValue::None`) -> detaches AdaptivePaint.
    writer.with_transaction(|tx| {
        tx.set_attribute(NVE_TYPED_STYLE_ATTR, None, &base.into_value(), ElementId(1));
    });
    assert!(writer.store().has::<AdaptivePaint>(node));
    writer.with_transaction(|tx| {
        tx.set_attribute(NVE_TYPED_STYLE_ATTR, None, &AttributeValue::None, ElementId(1));
    });
    assert!(
        !writer.store().has::<AdaptivePaint>(node),
        "clearing nve_style must detach AdaptivePaint"
    );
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
        href: &'static str,
        c: Counts,
    }
    impl TableWriter for LeafB {
        fn write_to(&self, tx: &mut Transaction<'_>, node: NodeId) {
            self.c.writes.set(self.c.writes.get() + 1);
            tx.edit::<Link>(node).href(self.href);
        }
        fn clear_from(&self, tx: &mut Transaction<'_>, node: NodeId) {
            self.c.clears.set(self.c.clears.get() + 1);
            tx.detach::<Link>(node);
        }
        #[expect(clippy::disallowed_methods, reason = "test TableWriter equality")]
        fn writes_same(&self, other: &dyn TableWriter) -> bool {
            (other as &dyn std::any::Any)
                .downcast_ref::<Self>()
                .is_some_and(|o| o.href == self.href)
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

    let mut writer = NveMutationWriter::new(SurfaceId::ROOT);
    writer.with_transaction(|tx| {
        tx.create_placeholder(ElementId(1));
        tx.set_attribute(NVE_TABLE_ATTR, None, &single_a.clone().into_value(), ElementId(1));
        tx.append_children(ElementId(0), 1);
    });
    let node = writer.resolve_el(ElementId(1)).unwrap();
    assert_eq!((ca.writes.get(), ca.clears.get()), (1, 0));
    assert_eq!(writer.store().try_row::<Visual>(node).unwrap().z_index(), Some(1));

    // Upgrade Single(A(1)) -> Many([A(1), B("v1")]): A must NOT be cleared or rewritten!
    let ab1 = TableAttr::chain(
        TableAttr::new(LeafA { z: 1, c: ca.clone() }),
        TableAttr::new(LeafB { href: "https://v1", c: cb.clone() }),
    );
    writer.with_transaction(|tx| {
        tx.set_attribute(NVE_TABLE_ATTR, None, &ab1.clone().into_value(), ElementId(1));
    });
    assert_eq!((ca.writes.get(), ca.clears.get()), (1, 0), "unchanged leaf A must not rewrite or detach");
    assert_eq!((cb.writes.get(), cb.clears.get()), (1, 0));
    assert_eq!(writer.store().try_row::<Link>(node).unwrap().href(), "https://v1");

    // Re-apply identical Many([A(1), B("v1")]): 0 writes, 0 clears.
    let ab1_copy = TableAttr::chain(
        TableAttr::new(LeafA { z: 1, c: ca.clone() }),
        TableAttr::new(LeafB { href: "https://v1", c: cb.clone() }),
    );
    writer.with_transaction(|tx| {
        tx.set_attribute(NVE_TABLE_ATTR, None, &ab1_copy.into_value(), ElementId(1));
    });
    assert_eq!((ca.writes.get(), ca.clears.get()), (1, 0));
    assert_eq!((cb.writes.get(), cb.clears.get()), (1, 0));

    // Update B in place ([A(1), B("v2")]): A untouched, B updated in place without clear_from.
    let ab2 = TableAttr::chain(
        TableAttr::new(LeafA { z: 1, c: ca.clone() }),
        TableAttr::new(LeafB { href: "https://v2", c: cb.clone() }),
    );
    writer.with_transaction(|tx| {
        tx.set_attribute(NVE_TABLE_ATTR, None, &ab2.into_value(), ElementId(1));
    });
    assert_eq!((ca.writes.get(), ca.clears.get()), (1, 0));
    assert_eq!((cb.writes.get(), cb.clears.get()), (2, 0), "in-place leaf update must not detach");
    assert_eq!(writer.store().try_row::<Link>(node).unwrap().href(), "https://v2");

    // Nested chain flattening + swap B -> C: B MUST clear (zero stale Link), A untouched, C written.
    let ac = TableAttr::chain(
        TableAttr::chain(
            TableAttr::new(LeafA { z: 1, c: ca.clone() }),
            TableAttr::new(LeafC { tx_x: 12.0, c: cc.clone() }),
        ),
        table_attr::<AdaptivePaint, _>(SystemColor::Accent, |tx, n, &sys| {
            tx.edit::<AdaptivePaint>(n).bg_system(sys);
        }),
    );
    writer.with_transaction(|tx| {
        tx.set_attribute(NVE_TABLE_ATTR, None, &ac.into_value(), ElementId(1));
    });
    assert_eq!((ca.writes.get(), ca.clears.get()), (1, 0));
    assert_eq!((cb.writes.get(), cb.clears.get()), (2, 1), "dropped leaf B must call clear_from");
    assert_eq!((cc.writes.get(), cc.clears.get()), (1, 0));
    assert!(!writer.store().has::<Link>(node), "dropped Link table must not leak");
    assert_eq!(writer.store().try_row::<Transform>(node).unwrap().translate_x(), 12.0);
    assert_eq!(
        writer.store().try_row::<AdaptivePaint>(node).unwrap().bg_system(),
        SystemColor::Accent
    );

    // Shrink back to Single(A(1)): C and AdaptivePaint must clear cleanly, A untouched!
    writer.with_transaction(|tx| {
        tx.set_attribute(
            NVE_TABLE_ATTR,
            None,
            &TableAttr::new(LeafA { z: 1, c: ca.clone() }).into_value(),
            ElementId(1),
        );
    });
    assert_eq!((ca.writes.get(), ca.clears.get()), (1, 0));
    assert_eq!((cc.writes.get(), cc.clears.get()), (1, 1));
    assert!(!writer.store().has::<Transform>(node), "dropped Transform must not leak");
    assert!(!writer.store().has::<AdaptivePaint>(node), "dropped value-keyed table must not leak");
    assert_eq!(writer.store().try_row::<Visual>(node).unwrap().z_index(), Some(1));

    // Removing the entire attribute clears A cleanly.
    writer.with_transaction(|tx| {
        tx.set_attribute(NVE_TABLE_ATTR, None, &AttributeValue::None, ElementId(1));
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
            view { nve_table: composed }
        }
    }

    let mut vdom = VirtualDom::new_with_props(
        ActionHost,
        ActionHostProps {
            press: Some(press),
            toggle: Some(toggle),
        },
    );
    let mut writer = NveMutationWriter::new(SurfaceId::ROOT);
    writer.with_transaction(|tx| vdom.rebuild(tx));
    let root_children = writer.store().children(NodeId::ROOT);
    assert_eq!(root_children.len(), 1);
    assert_eq!(
        writer.store().try_row::<Visual>(root_children[0]).unwrap().z_index(),
        Some(9)
    );
}
