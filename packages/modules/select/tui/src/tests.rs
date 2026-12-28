use super::*;
use nativeview_abi::FocusMove;
use nativeview_engine::StoreBackend;
use nativeview_select::{SelectIndex, SelectOptionItem, SelectOptions, SelectValue};
use nativeview_store::{ChangeSet, Length, NodeStore};
use nativeview_backend_tui::contrast_ratio;
use nativeview_tables::tables::{
    AlignItems, ColorSchemeHint, Direction, Display, FlexDirection, Layout, TextContent,
};

#[test]
fn paints_closed_placeholder_focused_disabled_rtl_and_defers_on_children() {
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let selected_node;
    let placeholder_node;
    let disabled_node;
    let rtl_node;
    let with_child;
    let with_hidden;
    {
        let mut tx = store.tx();
        tx.edit::<Layout>(NodeId::ROOT)
            .flex_direction(FlexDirection::Column)
            .align_items(AlignItems::FlexStart)
            .width(Length::points(40.0 * 8.0))
            .height(Length::points(10.0 * 16.0));

        let mut n1 = tx.spawn();
        n1.edit::<Interaction>().focusable(true).tab_index(Some(0));
        selected_node = n1.id();
        SelectValue {
            options: Some(SelectOptions::new(vec![
                SelectOptionItem::new("us", "United States"),
                SelectOptionItem::new("de", "Germany"),
            ])),
            selected_index: SelectIndex(1),
            placeholder: "Choose...".into(),
            sizing_labels: String::new(),
            disabled: false,
            label: "Country".into(),
            tint: None,
        }
        .write(&mut tx, selected_node);

        placeholder_node = tx.create();
        SelectValue {
            options: Some(SelectOptions::new(vec![SelectOptionItem::new("a", "Alpha")])),
            selected_index: SelectIndex::NONE,
            placeholder: "Pick one".into(),
            sizing_labels: String::new(),
            disabled: false,
            label: "Item".into(),
            tint: None,
        }
        .write(&mut tx, placeholder_node);

        disabled_node = tx.create();
        SelectValue {
            options: Some(SelectOptions::new(vec![SelectOptionItem::new("x", "Locked")])),
            selected_index: SelectIndex(0),
            placeholder: "".into(),
            sizing_labels: String::new(),
            disabled: true,
            label: "Locked".into(),
            tint: None,
        }
        .write(&mut tx, disabled_node);

        rtl_node = tx.create();
        tx.edit::<Layout>(rtl_node).direction(Direction::Rtl);
        SelectValue {
            options: Some(SelectOptions::new(vec![SelectOptionItem::new("ar", "RTL")])),
            selected_index: SelectIndex(0),
            placeholder: "".into(),
            sizing_labels: String::new(),
            disabled: false,
            label: "RTL".into(),
            tint: None,
        }
        .write(&mut tx, rtl_node);

        with_child = tx.create();
        SelectValue {
            options: Some(SelectOptions::new(vec![SelectOptionItem::new("s", "Suppressed")])),
            selected_index: SelectIndex(0),
            placeholder: "".into(),
            sizing_labels: String::new(),
            disabled: false,
            label: "".into(),
            tint: None,
        }
        .write(&mut tx, with_child);
        let mut vc = tx.spawn();
        vc.edit::<TextContent>().text("ComposedTrigger");
        let vcid = vc.id();
        tx.set_children(with_child, &[vcid]);

        with_hidden = tx.create();
        SelectValue {
            options: Some(SelectOptions::new(vec![SelectOptionItem::new("h", "VisibleLeaf")])),
            selected_index: SelectIndex(0),
            placeholder: "".into(),
            sizing_labels: String::new(),
            disabled: false,
            label: "".into(),
            tint: None,
        }
        .write(&mut tx, with_hidden);
        let hc = tx.create();
        tx.edit::<Layout>(hc).display(Display::None);
        tx.set_children(with_hidden, &[hc]);

        tx.set_children(
            NodeId::ROOT,
            &[
                selected_node,
                placeholder_node,
                disabled_node,
                rtl_node,
                with_child,
                with_hidden,
            ],
        );
        tx.commit_into(&mut changes);
    }

    let mut backend = TuiBackend::new(40, 10);
    register_on(&mut backend);
    backend.commit(&store, &changes).expect("commit");

    let snap = backend.snapshot_text();
    assert!(snap.contains("[ Germany       ▾ ]"), "expected selected trigger:\n{snap}");
    assert!(snap.contains("[ Pick one ▾ ]"), "expected placeholder trigger:\n{snap}");
    assert!(snap.contains("[ Locked ▾ ]"), "expected disabled trigger:\n{snap}");
    assert!(snap.contains("[ ▾ RTL ]"), "expected RTL mirrored chevron:\n{snap}");
    assert!(snap.contains("ComposedTrigger"), "visual child must paint:\n{snap}");
    assert!(!snap.contains("Suppressed"), "select with visual child must defer:\n{snap}");
    assert!(snap.contains("[ VisibleLeaf ▾ ]"), "hidden child must not defer:\n{snap}");

    let disabled_cell = backend.grid().get(2, 2).expect("disabled cell");
    assert!(disabled_cell.attrs.contains(CellAttrs::DIM));

    assert_eq!(backend.traverse_focus(&store, FocusMove::Next), Some(selected_node));
    let focused = backend.snapshot_text();
    assert!(focused.contains("┃ Germany       ▾ ┃"), "expected heavy focus ring:\n{focused}");
}

#[test]
fn paints_expanded_popup_with_scroll_dark_mode_wide_chars_and_narrow_widths() {
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    {
        let mut tx = store.tx();
        tx.edit::<Layout>(NodeId::ROOT)
            .flex_direction(FlexDirection::Column)
            .align_items(AlignItems::FlexStart)
            .width(Length::points(36.0 * 8.0))
            .height(Length::points(12.0 * 16.0));
        tx.edit::<Visual>(NodeId::ROOT)
            .color_scheme(ColorSchemeHint::Dark);

        let expanded = tx.create();
        tx.edit::<Accessibility>(expanded)
            .expanded(Some(AriaTriState::True));
        SelectValue {
            options: Some(SelectOptions::new(vec![
                SelectOptionItem::new("0", "Zero"),
                SelectOptionItem::new("1", "One"),
                SelectOptionItem::new("2", "Two").disabled(true),
                SelectOptionItem::new("3", "Three"),
                SelectOptionItem::new("4", "Four"),
                SelectOptionItem::new("5", "Five"),
                SelectOptionItem::new("6", "Six"),
                SelectOptionItem::new("7", "Seven"),
            ])),
            selected_index: SelectIndex(5),
            placeholder: "".into(),
            sizing_labels: String::new(),
            disabled: false,
            label: "Number".into(),
            tint: None,
        }
        .write(&mut tx, expanded);

        let wide_narrow = tx.create();
        tx.edit::<Layout>(wide_narrow)
            .width(Length::points(10.0 * 8.0))
            .height(Length::points(16.0));
        SelectValue {
            options: Some(SelectOptions::new(vec![SelectOptionItem::new(
                "jp",
                "東京都渋谷区",
            )])),
            selected_index: SelectIndex(0),
            placeholder: "".into(),
            sizing_labels: String::new(),
            disabled: false,
            label: "".into(),
            tint: None,
        }
        .write(&mut tx, wide_narrow);

        let tiny1 = tx.create();
        tx.edit::<Layout>(tiny1)
            .width(Length::points(8.0))
            .height(Length::points(16.0));
        SelectValue {
            options: Some(SelectOptions::new(vec![SelectOptionItem::new("a", "Alpha")])),
            selected_index: SelectIndex(0),
            placeholder: "".into(),
            sizing_labels: String::new(),
            disabled: false,
            label: "".into(),
            tint: None,
        }
        .write(&mut tx, tiny1);

        let tiny3 = tx.create();
        tx.edit::<Layout>(tiny3)
            .width(Length::points(3.0 * 8.0))
            .height(Length::points(16.0));
        SelectValue {
            options: Some(SelectOptions::new(vec![SelectOptionItem::new("a", "Alpha")])),
            selected_index: SelectIndex(0),
            placeholder: "".into(),
            sizing_labels: String::new(),
            disabled: false,
            label: "".into(),
            tint: None,
        }
        .write(&mut tx, tiny3);

        tx.set_children(NodeId::ROOT, &[expanded, wide_narrow, tiny1, tiny3]);
        tx.commit_into(&mut changes);
    }

    let mut backend = TuiBackend::new(36, 12);
    register_on(&mut backend);
    backend.commit(&store, &changes).expect("commit");

    let snap = backend.snapshot_text();
    assert!(snap.contains("[ Five  ▴ ]"), "expected expanded trigger chevron:\n{snap}");
    assert!(snap.contains("▸ Five"), "expected selected popup option:\n{snap}");
    assert!(snap.contains('↑'), "expected upward scroll indicator:\n{snap}");
    assert!(snap.contains("[ 東京 ▾ ]"), "expected clipped wide CJK preserving chevron:\n{snap}");
    assert!(snap.contains("[▾]"), "expected 3-col compact chevron:\n{snap}");

    // Narrow w=6 must preserve label characters (`[Alp▾]`), not drop label text.
    let mut s2 = NodeStore::new();
    let mut c2 = ChangeSet::default();
    {
        let mut tx = s2.tx();
        tx.edit::<Layout>(NodeId::ROOT)
            .flex_direction(FlexDirection::Column)
            .align_items(AlignItems::FlexStart)
            .width(Length::points(24.0 * 8.0))
            .height(Length::points(10.0 * 16.0));
        tx.edit::<Visual>(NodeId::ROOT)
            .color_scheme(ColorSchemeHint::Dark);

        let w6 = tx.create();
        tx.edit::<Layout>(w6)
            .width(Length::points(6.0 * 8.0))
            .height(Length::points(16.0));
        SelectValue {
            options: Some(SelectOptions::new(vec![SelectOptionItem::new("a", "Alpha")])),
            selected_index: SelectIndex(0),
            placeholder: "".into(),
            sizing_labels: String::new(),
            disabled: false,
            label: "".into(),
            tint: None,
        }
        .write(&mut tx, w6);

        let rtl_open = tx.create();
        tx.edit::<Layout>(rtl_open).direction(Direction::Rtl);
        tx.edit::<Accessibility>(rtl_open)
            .expanded(Some(AriaTriState::True));
        SelectValue {
            options: Some(SelectOptions::new(vec![
                SelectOptionItem::new("a", "One"),
                SelectOptionItem::new("b", "Two"),
            ])),
            selected_index: SelectIndex(1),
            placeholder: "".into(),
            sizing_labels: String::new(),
            disabled: false,
            label: "".into(),
            tint: None,
        }
        .write(&mut tx, rtl_open);

        tx.set_children(NodeId::ROOT, &[w6, rtl_open]);
        tx.commit_into(&mut c2);
    }
    let mut b2 = TuiBackend::new(24, 10);
    register_on(&mut b2);
    b2.commit(&s2, &c2).expect("commit w6+rtl");
    let snap2 = b2.snapshot_text();
    assert!(snap2.contains("[Alp▾]"), "w=6 must keep 3 label cols:\n{snap2}");
    assert!(snap2.contains("Two ◂"), "RTL popup must mirror marker & right-align:\n{snap2}");

    // Selected option text contrast against accent fill must meet WCAG >= 4.5:1.
    let sel_cell = b2.grid().get(4, 3).expect("selected option cell");
    let fg = sel_cell.fg.to_rgb().map(|(r, g, b)| ColorRgba::rgb(r, g, b)).expect("fg");
    let bg = b2.grid().cell_bg_rgba(4, 3);
    assert!(
        contrast_ratio(fg, bg) >= 4.5,
        "selected option contrast {:.2} must be >= 4.5:1",
        contrast_ratio(fg, bg)
    );
}
