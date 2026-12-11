use super::*;
use nativeview_abi::FocusMove;
use nativeview_backend_tui::{ColorDepth, TermColor};
use nativeview_color_picker::ColorPickerValue;
use nativeview_engine::StoreBackend;
use nativeview_store::{ChangeSet, Length, NodeStore, Rgba};
use nativeview_tables::tables::{
    AlignItems, ColorSchemeHint, Direction, Display, FlexDirection, TextContent,
};

#[test]
fn color_stepping_nearest_palette_and_formatting() {
    let blue = Rgba::rgb(0x3B, 0x82, 0xF6);
    assert_eq!(nearest_palette_index(blue), 11);

    let mut hex_buf = [0u8; 9];
    assert_eq!(format_hex_upper(blue, false, &mut hex_buf), "#3B82F6");
    assert_eq!(
        format_hex_upper(Rgba::new(0x3B, 0x82, 0xF6, 0x80), true, &mut hex_buf),
        "#3B82F680"
    );

    let mut hsv_buf = [0u8; 20];
    let readout = format_hsv_readout(blue, &mut hsv_buf);
    assert!(readout.starts_with("H:217 "), "unexpected HSV readout: {readout}");

    assert_eq!(
        step_color_channel(blue, ColorChannel::Red, 10, false),
        Rgba::rgb(0x45, 0x82, 0xF6)
    );
    assert_eq!(
        step_color_channel(Rgba::new(0x3B, 0x82, 0xF6, 0x80), ColorChannel::Alpha, -16, true),
        Rgba::new(0x3B, 0x82, 0xF6, 0x70)
    );
    let nudged = step_color_channel(blue, ColorChannel::Hue, 30, false);
    assert_ne!(nudged, blue);
}

#[test]
fn paints_swatch_hex_alpha_focus_disabled_rtl_and_defers_on_children() {
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let blue_node;
    let alpha_node;
    let disabled_node;
    let rtl_node;
    let with_child;
    let with_hidden;
    {
        let mut tx = store.tx();
        tx.edit::<Layout>(NodeId::ROOT)
            .flex_direction(FlexDirection::Column)
            .align_items(AlignItems::FlexStart)
            .width(Length::points(36.0 * 8.0))
            .height(Length::points(9.0 * 16.0));

        let mut n1 = tx.spawn();
        n1.edit::<Interaction>().focusable(true).tab_index(Some(0));
        blue_node = n1.id();
        ColorPickerValue {
            value: Rgba::rgb(0x3B, 0x82, 0xF6),
            supports_alpha: false,
            disabled: false,
            label: "Accent".into(),
            tint: None,
        }
        .write(&mut tx, blue_node);

        alpha_node = tx.create();
        ColorPickerValue {
            value: Rgba::new(0xEF, 0x44, 0x44, 0x80),
            supports_alpha: true,
            disabled: false,
            label: "Tint".into(),
            tint: None,
        }
        .write(&mut tx, alpha_node);

        disabled_node = tx.create();
        ColorPickerValue {
            value: Rgba::rgb(0x22, 0xC5, 0x5E),
            supports_alpha: false,
            disabled: true,
            label: "Disabled".into(),
            tint: None,
        }
        .write(&mut tx, disabled_node);

        rtl_node = tx.create();
        tx.edit::<Layout>(rtl_node).direction(Direction::Rtl);
        ColorPickerValue {
            value: Rgba::rgb(0xEA, 0xB3, 0x08),
            supports_alpha: false,
            disabled: false,
            label: "RTL".into(),
            tint: None,
        }
        .write(&mut tx, rtl_node);

        with_child = tx.create();
        ColorPickerValue {
            value: Rgba::rgb(0x11, 0x22, 0x33),
            supports_alpha: false,
            disabled: false,
            label: "".into(),
            tint: None,
        }
        .write(&mut tx, with_child);
        let mut vc = tx.spawn();
        vc.edit::<TextContent>().text("CustomSwatch");
        let vcid = vc.id();
        tx.set_children(with_child, &[vcid]);

        with_hidden = tx.create();
        ColorPickerValue {
            value: Rgba::rgb(0xAA, 0xBB, 0xCC),
            supports_alpha: false,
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
                blue_node,
                alpha_node,
                disabled_node,
                rtl_node,
                with_child,
                with_hidden,
            ],
        );
        tx.commit_into(&mut changes);
    }

    let mut backend = TuiBackend::new(36, 9);
    register_on(&mut backend);
    backend.commit(&store, &changes).expect("commit");

    let snap = backend.snapshot_text();
    assert!(snap.contains("[ ██ #3B82F6 ]"), "expected compact swatch trigger:\n{snap}");
    assert!(snap.contains("[ ▒▒ #EF444480 ]"), "expected translucent shade swatch:\n{snap}");
    assert!(snap.contains("[ ██ #22C55E ]"), "expected disabled swatch:\n{snap}");
    assert!(snap.contains("[ #EAB308 ██ ]"), "expected RTL swatch trigger:\n{snap}");
    assert!(snap.contains("CustomSwatch"), "visual child must render:\n{snap}");
    assert!(!snap.contains("#112233"), "color picker with visual child must defer:\n{snap}");
    assert!(snap.contains("[ ██ #AABBCC ]"), "hidden child must not defer:\n{snap}");

    // Verify true RGB swatch color on the cell grid.
    let swatch_cell = backend.grid().get(2, 0).expect("swatch cell");
    assert_eq!(swatch_cell.fg, TermColor::Rgb(0x3B, 0x82, 0xF6));

    // Focus highlights hex readout with REVERSE while keeping swatch cells un-reversed.
    assert_eq!(backend.traverse_focus(&store, FocusMove::Next), Some(blue_node));
    let focused = backend.snapshot_text();
    assert!(focused.contains("┃ ██ #3B82F6 ┃"), "expected heavy focus ring:\n{focused}");
    let focused_swatch = backend.grid().get(2, 0).expect("focused swatch");
    let focused_hex = backend.grid().get(5, 0).expect("focused hex");
    assert!(!focused_swatch.attrs.contains(CellAttrs::REVERSE));
    assert!(focused_hex.attrs.contains(CellAttrs::REVERSE));

    // Verify ANSI output across TrueColor, Ansi256, and Ansi16 color depths.
    let mut ansi = Vec::new();
    for (depth, marker) in [
        (ColorDepth::TrueColor, "38;2;59;130;246"),
        (ColorDepth::Ansi256, "38;5;"),
        (ColorDepth::Ansi16, "94"),
    ] {
        backend.set_color_depth(depth);
        backend.paint_with_store(&store);
        ansi.clear();
        backend.flush(None, &mut ansi);
        let s = String::from_utf8_lossy(&ansi);
        assert!(
            s.contains(marker),
            "expected {depth:?} ANSI marker {marker:?} in output: {s:?}"
        );
    }
}

#[test]
fn paints_expanded_palette_popup_dark_mode_and_narrow_widths() {
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    {
        let mut tx = store.tx();
        tx.edit::<Layout>(NodeId::ROOT)
            .flex_direction(FlexDirection::Column)
            .align_items(AlignItems::FlexStart)
            .width(Length::points(30.0 * 8.0))
            .height(Length::points(12.0 * 16.0));
        tx.edit::<Visual>(NodeId::ROOT)
            .color_scheme(ColorSchemeHint::Dark);

        let expanded = tx.create();
        tx.edit::<Accessibility>(expanded)
            .expanded(Some(AriaTriState::True));
        ColorPickerValue {
            value: Rgba::rgb(0x3B, 0x82, 0xF6),
            supports_alpha: false,
            disabled: false,
            label: "Palette".into(),
            tint: None,
        }
        .write(&mut tx, expanded);

        let narrow6 = tx.create();
        tx.edit::<Layout>(narrow6)
            .width(Length::points(6.0 * 8.0))
            .height(Length::points(16.0));
        ColorPickerValue {
            value: Rgba::rgb(0xEF, 0x44, 0x44),
            supports_alpha: false,
            disabled: false,
            label: "".into(),
            tint: None,
        }
        .write(&mut tx, narrow6);

        let tiny1 = tx.create();
        tx.edit::<Layout>(tiny1)
            .width(Length::points(8.0))
            .height(Length::points(16.0));
        ColorPickerValue {
            value: Rgba::rgb(0x22, 0xC5, 0x5E),
            supports_alpha: false,
            disabled: false,
            label: "".into(),
            tint: None,
        }
        .write(&mut tx, tiny1);

        tx.set_children(NodeId::ROOT, &[expanded, narrow6, tiny1]);
        tx.commit_into(&mut changes);
    }

    let mut backend = TuiBackend::new(30, 12);
    register_on(&mut backend);
    backend.commit(&store, &changes).expect("commit");

    let snap = backend.snapshot_text();
    assert!(snap.contains("#3B82F6"), "expected trigger hex:\n{snap}");
    assert!(snap.contains("▸██"), "expected nearest palette swatch marker:\n{snap}");
    assert!(snap.contains("H:217 "), "expected HSV readout in palette popup:\n{snap}");
    assert!(snap.contains("[ ██ ]"), "expected narrow 6-col swatch-only trigger:\n{snap}");
}
