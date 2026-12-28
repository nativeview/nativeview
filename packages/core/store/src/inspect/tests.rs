use nativeview_abi::table::{FieldKind, TableKey};

use super::{
    find_table_slot_by_name, read_node_tables, read_table, InspectError, InspectValue,
    OverrideLedger, OverrideValue,
};
use crate::{
    ChangeSet, GridLine, Length, NodeId, NodeStore, NvTable, Rgba, SemanticColorBindings, SemanticColorSlot,
    Str, WordEnum, SEMANTIC_COLOR_COUNT,
};

#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, WordEnum)]
enum SampleAlign {
    #[default]
    Start = 0,
    Center = 1,
    End = 2,
}

#[allow(dead_code)]
#[derive(NvTable)]
#[nv_table(name = "test.inspect_sample", storage = "sparse")]
struct InspectSample {
    #[effect(paint)]
    flag: bool,
    #[effect(paint)]
    opt_flag: Option<bool>,
    #[effect(paint)]
    #[bits(6)]
    small_i: i8,
    #[effect(paint)]
    opt_u8: Option<u8>,
    #[effect(paint)]
    opt_f32: Option<f32>,
    #[effect(paint)]
    color: Rgba,
    #[effect(paint)]
    opt_color: Option<Rgba>,
    #[effect(layout)]
    width: Length,
    #[effect(layout)]
    opt_width: Option<Length>,
    #[effect(layout)]
    grid_col: GridLine,
    #[effect(layout)]
    opt_grid_col: Option<GridLine>,
    #[effect(layout)]
    align: SampleAlign,
    #[effect(layout)]
    opt_align: Option<SampleAlign>,
    #[effect(paint)]
    wide_u64: u64,
    #[effect(paint)]
    target: Option<NodeId>,
    #[effect(measure)]
    label: Str,
}

#[allow(dead_code)]
#[derive(NvTable)]
#[nv_table(name = "test.inspect_inherited", storage = "sparse", inherited)]
struct InspectInherited {
    #[effect(paint)]
    #[default(16.0f32)]
    font_size: f32,
    #[effect(paint)]
    color: Rgba,
}

#[test]
fn generic_reflect_decodes_all_field_kinds_and_opt_encodings() {
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let (node, other) = {
        let mut tx = store.tx();
        let other = tx.create();
        let n = tx.create();
        tx.set_children(NodeId::ROOT, &[n, other]);
        tx.edit::<InspectSample>(n)
            .flag(true)
            .opt_flag(Some(false))
            .small_i(-7)
            .opt_u8(Some(42))
            .opt_f32(Some(3.5))
            .color(Rgba::rgb(0x11, 0x22, 0x33))
            .opt_color(Some(Rgba::new(0xaa, 0xbb, 0xcc, 0x80)))
            .width(Length::points(120.0))
            .opt_width(Some(Length::percent(50.0)))
            .grid_col(GridLine::Span(3))
            .opt_grid_col(Some(GridLine::Line(-2)))
            .align(SampleAlign::End)
            .opt_align(Some(SampleAlign::Center))
            .wide_u64(0x1234_5678_9abc_def0)
            .target(Some(other))
            .label("hello devtools");
        tx.commit_into(&mut changes);
        (n, other)
    };

    let snap = read_table(&store, node, InspectSample::slot(), false).expect("table attached");
    assert_eq!(snap.name, "test.inspect_sample");
    let field = |name: &str| {
        snap.fields
            .iter()
            .find(|f| f.name == name)
            .unwrap_or_else(|| panic!("missing field {name}"))
    };

    assert_eq!(field("flag").value, InspectValue::Bool(true));
    assert_eq!(field("opt_flag").value, InspectValue::Bool(false));
    assert_eq!(field("small_i").value, InspectValue::I32(-7));
    assert_eq!(field("opt_u8").value, InspectValue::U32(42));
    assert_eq!(field("opt_f32").value, InspectValue::F32(3.5));
    assert_eq!(
        field("color").value,
        InspectValue::Color(Rgba::rgb(0x11, 0x22, 0x33))
    );
    assert_eq!(
        field("opt_color").value,
        InspectValue::Color(Rgba::new(0xaa, 0xbb, 0xcc, 0x80))
    );
    assert_eq!(field("width").value, InspectValue::Length(Length::points(120.0)));
    assert_eq!(
        field("opt_width").value,
        InspectValue::Length(Length::percent(50.0))
    );
    assert_eq!(
        field("grid_col").value,
        InspectValue::GridLine(GridLine::Span(3))
    );
    assert_eq!(
        field("opt_grid_col").value,
        InspectValue::GridLine(GridLine::Line(-2))
    );
    assert_eq!(
        field("align").value,
        InspectValue::Enum {
            raw: 2,
            variant: Some("End"),
            set_name: Some("SampleAlign"),
        }
    );
    assert_eq!(
        field("opt_align").value,
        InspectValue::Enum {
            raw: 1,
            variant: Some("Center"),
            set_name: Some("SampleAlign"),
        }
    );
    assert_eq!(field("wide_u64").value, InspectValue::U64(0x1234_5678_9abc_def0));
    assert_eq!(field("target").value, InspectValue::Node(other));
    assert_eq!(
        field("label").value,
        InspectValue::Str("hello devtools".to_owned())
    );
}

#[test]
fn override_ledger_applies_and_resets_attached_and_unattached_tables() {
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let node = {
        let mut tx = store.tx();
        let n = tx.create();
        tx.set_children(NodeId::ROOT, &[n]);
        tx.edit::<InspectSample>(n)
            .color(Rgba::rgb(10, 20, 30))
            .width(Length::points(80.0))
            .label("original");
        tx.commit_into(&mut changes);
        n
    };

    // Ensure inherited table slot is registered so find_table_slot_by_name resolves it.
    let inh_slot = InspectInherited::slot();
    assert_eq!(find_table_slot_by_name("test.inspect_inherited"), Some(inh_slot));

    let mut ledger = OverrideLedger::new();
    {
        let mut tx = store.tx();
        ledger
            .apply(
                &mut tx,
                node,
                InspectSample::slot(),
                "color",
                &OverrideValue::Color(Rgba::rgb(255, 0, 85)),
            )
            .unwrap();
        ledger
            .apply(
                &mut tx,
                node,
                InspectSample::slot(),
                "label",
                &OverrideValue::Str("live override!".to_owned()),
            )
            .unwrap();
        ledger
            .apply(
                &mut tx,
                node,
                InspectSample::slot(),
                "align",
                &OverrideValue::EnumName("center".to_owned()),
            )
            .unwrap();
        // Override an initially UNATTACHED inherited table.
        ledger
            .apply_by_name(
                &mut tx,
                node,
                "test.inspect_inherited",
                "font_size",
                &OverrideValue::F32(28.0),
            )
            .unwrap();
        tx.commit_into(&mut changes);
    }

    assert!(ledger.has_overrides(node));
    assert_eq!(store.row::<InspectSample>(node).color(), Rgba::rgb(255, 0, 85));
    assert_eq!(store.row::<InspectSample>(node).label(), "live override!");
    assert_eq!(store.row::<InspectSample>(node).align(), SampleAlign::Center);
    assert!(store.try_row::<InspectInherited>(node).is_some());
    let inh_snap = read_table(&store, node, inh_slot, false).unwrap();
    assert_eq!(inh_snap.fields[0].name, "font_size");
    assert!(inh_snap.fields[0].is_explicit);
    assert_eq!(inh_snap.fields[0].value, InspectValue::F32(28.0));

    // Resetting restores original values AND detaches the previously unattached inherited table.
    {
        let mut tx = store.tx();
        assert!(ledger.reset_node(&mut tx, node));
        tx.commit_into(&mut changes);
    }
    assert!(!ledger.has_overrides(node));
    assert_eq!(store.row::<InspectSample>(node).color(), Rgba::rgb(10, 20, 30));
    assert_eq!(store.row::<InspectSample>(node).label(), "original");
    assert_eq!(store.row::<InspectSample>(node).align(), SampleAlign::Start);
    assert!(store.try_row::<InspectInherited>(node).is_none());
    assert_eq!(read_node_tables(&store, node, false).len(), 1);
}

#[test]
fn parse_for_field_handles_colors_lengths_enums_and_none() {
    let d = &InspectSample::DESC;
    let f = |name: &str| d.fields.iter().find(|f| f.name == name).unwrap();

    assert_eq!(
        OverrideValue::parse_for_field(f("color"), "#f0a").unwrap(),
        OverrideValue::Color(Rgba::rgb(0xff, 0x00, 0xaa))
    );
    assert_eq!(
        OverrideValue::parse_for_field(f("width"), "50%").unwrap(),
        OverrideValue::Length(Length::percent(50.0))
    );
    assert_eq!(
        OverrideValue::parse_for_field(f("opt_width"), "none").unwrap(),
        OverrideValue::None
    );
    assert_eq!(
        OverrideValue::parse_for_field(f("opt_grid_col"), "span 4").unwrap(),
        OverrideValue::GridLine(GridLine::Span(4))
    );
    assert_eq!(
        OverrideValue::parse_for_field(f("align"), "Center").unwrap(),
        OverrideValue::EnumName("Center".to_owned())
    );
    assert_eq!(f("label").kind, FieldKind::Str);

    let mut store = NodeStore::new();
    let mut ledger = OverrideLedger::new();
    let mut tx = store.tx();
    let err = ledger
        .apply_by_key(
            &mut tx,
            NodeId::ROOT,
            TableKey::of("nonexistent.table"),
            "x",
            &OverrideValue::Bool(true),
        )
        .unwrap_err();
    assert!(matches!(err, InspectError::UnknownTable(_)));
}

#[allow(dead_code)]
#[derive(NvTable)]
#[nv_table(name = "nv.visual", storage = "dense")]
struct Themed {
    #[effect(paint)]
    background: Rgba,
    #[effect(paint)]
    border_color: Rgba,
    #[effect(paint)]
    #[default(1.0)]
    opacity: f32,
}

#[test]
fn a_theme_color_is_shown_and_overridden_in_the_theme_that_is_active() {
    let theme = |rgb: u8| [nativeview_abi::ColorRgba::rgb(rgb, rgb, rgb); SEMANTIC_COLOR_COUNT];
    let gray = |rgb: u8| InspectValue::Color(Rgba::rgb(rgb, rgb, rgb));
    let role = SemanticColorSlot::role(2);
    let bindings = SemanticColorBindings { background: role, ..SemanticColorBindings::EMPTY };
    let mut store = NodeStore::new();
    let node = store.tx().create();
    let shown = |store: &NodeStore, name: &str| {
        let table = read_table(store, node, Themed::slot(), false).unwrap();
        table.fields.iter().find(|f| f.name == name).map(|f| f.value.clone())
    };

    {
        let mut tx = store.tx();
        tx.edit::<Themed>(node).border_color(Rgba::rgb(7, 7, 7));
        // Before there is a theme, the row has the default and the color shows as such.
        tx.set_semantic_colors(node, bindings);
    }
    assert_eq!(shown(&store, "background"), None);
    let palette = store.tx().set_root_token_palette(theme(10));
    for rgb in [10, 90] {
        store.tx().update_token_palette(palette, theme(rgb));
        assert_eq!(shown(&store, "background"), Some(gray(rgb)));
        assert_eq!(shown(&store, "border_color"), Some(gray(7)), "a literal stays");
    }

    let mut ledger = OverrideLedger::new();
    let red = OverrideValue::Color(Rgba::rgb(255, 0, 0));
    for _ in 0..2 {
        ledger.apply(&mut store.tx(), node, Themed::slot(), "background", &red).unwrap();
        assert_eq!(shown(&store, "background"), Some(InspectValue::Color(Rgba::rgb(255, 0, 0))));
        assert_eq!(store.semantic_color_bindings(node), None, "the theme does not cover the override");
    }
    assert!(ledger.reset_node(&mut store.tx(), node));
    assert_eq!(store.semantic_color_bindings(node), Some(bindings));
    assert_eq!(shown(&store, "background"), Some(gray(90)));

    // A row that only the override made goes away again, and the theme stays.
    let bare = store.tx().create();
    store.tx().set_semantic_colors(bare, bindings);
    ledger.apply(&mut store.tx(), bare, Themed::slot(), "background", &red).unwrap();
    assert_eq!(ledger.reset_all(&mut store.tx()), 1);
    assert_eq!(store.semantic_color_bindings(bare), Some(bindings));
    assert!(read_table(&store, bare, Themed::slot(), true).is_none());
}
