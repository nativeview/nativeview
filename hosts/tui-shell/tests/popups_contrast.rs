//! In-process `vt100` ANSI rendering & Light/Dark WCAG contrast tests for expanded standalone
//! popups and normal/focused/selected/disabled picker states across `TrueColor`, `Ansi256`, and
//! `Ansi16`.

mod common;

use common::{assert_vt_text_contrast, new_vt_parser, register_popup_leaves, render_into_vt100};
use nativeview_abi::{ColorRgba, FocusMove, NodeId};
use nativeview_backend_tui::{ColorDepth, TuiBackend};
use nativeview_color_picker::ColorPickerValue;
use nativeview_date_picker::{pack_date, DatePickerValue};
use nativeview_engine::StoreBackend;
use nativeview_select::{SelectIndex, SelectOptionItem, SelectOptions, SelectValue};
use nativeview_store::{ChangeSet, Length, NodeStore, Rgba};
use nativeview_tables::tables::{
    Accessibility, AlignItems, AriaTriState, ColorSchemeHint, FlexDirection, Interaction, Layout,
    Visual,
};
use nativeview_time_picker::{pack_time, TimePickerValue, TIME_NONE};

#[test]
fn in_process_expanded_standalone_popups_render_cleanly_through_vt100() {
    let cols = 78u16;
    let rows = 16u16;
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    {
        let mut tx = store.tx();
        tx.edit::<Layout>(NodeId::ROOT)
            .flex_direction(FlexDirection::Row)
            .align_items(AlignItems::FlexStart)
            .width(Length::points(f32::from(cols) * 8.0))
            .height(Length::points(f32::from(rows) * 16.0));
        tx.edit::<Visual>(NodeId::ROOT)
            .color_scheme(ColorSchemeHint::Dark);

        let sel = tx.create();
        tx.edit::<Accessibility>(sel)
            .expanded(Some(AriaTriState::True));
        SelectValue {
            options: Some(SelectOptions::new(vec![
                SelectOptionItem::new("us", "United States"),
                SelectOptionItem::new("de", "Germany"),
                SelectOptionItem::new("jp", "Japan"),
            ])),
            selected_index: SelectIndex(1),
            placeholder: "".into(),
            sizing_labels: String::new(),
            disabled: false,
            label: "Country".into(),
            tint: None,
        }
        .write(&mut tx, sel);

        let dp = tx.create();
        tx.edit::<Accessibility>(dp)
            .expanded(Some(AriaTriState::True));
        DatePickerValue {
            value: pack_date(2026, 12, 11).expect("valid date"),
            min: pack_date(2026, 12, 5).expect("valid min"),
            max: pack_date(2026, 12, 25).expect("valid max"),
            disabled: false,
            placeholder: "".into(),
            label: "Date".into(),
            tint: None,
        }
        .write(&mut tx, dp);

        let tp = tx.create();
        tx.edit::<Accessibility>(tp)
            .expanded(Some(AriaTriState::True));
        TimePickerValue {
            value: pack_time(14, 30, 0).expect("valid time"),
            min: TIME_NONE,
            max: TIME_NONE,
            step_seconds: 60,
            use_24h: false,
            disabled: false,
            placeholder: "".into(),
            label: "Time".into(),
            tint: None,
        }
        .write(&mut tx, tp);

        let cp = tx.create();
        tx.edit::<Accessibility>(cp)
            .expanded(Some(AriaTriState::True));
        ColorPickerValue {
            value: Rgba::rgb(0x3B, 0x82, 0xF6),
            supports_alpha: false,
            disabled: false,
            label: "Color".into(),
            tint: None,
        }
        .write(&mut tx, cp);

        tx.set_children(NodeId::ROOT, &[sel, dp, tp, cp]);
        tx.commit_into(&mut changes);
    }

    let mut backend = TuiBackend::new(cols, rows);
    register_popup_leaves(&mut backend);
    backend.commit(&store, &changes).expect("commit");

    let mut parser = new_vt_parser(cols, rows);
    let _ = render_into_vt100(&mut backend, &mut parser);
    let screen = parser.screen().contents();
    assert!(screen.contains("▸ Germany"), "expected select popup:\n{screen}");
    assert!(
        screen.contains("December 2026") && screen.contains("Mo Tu We Th Fr Sa Su"),
        "expected calendar popup:\n{screen}"
    );
    assert!(
        screen.contains("2:30 PM") && screen.contains('▲') && screen.contains('▼'),
        "expected time stepper popup:\n{screen}"
    );
    assert!(
        screen.contains("#3B82F6") && screen.contains("▸██") && screen.contains("H:217 "),
        "expected color palette popup:\n{screen}"
    );
}

#[test]
fn in_process_light_and_dark_wcag_contrast_across_color_depths_and_states() {
    let cols = 78u16;
    let rows = 20u16;

    for (scheme, canvas, default_fg, default_bg, mode_label) in [
        (
            ColorSchemeHint::Dark,
            Rgba::rgb(15, 23, 42),
            (241, 245, 249),
            (15, 23, 42),
            "Dark",
        ),
        (
            ColorSchemeHint::Light,
            Rgba::rgb(248, 250, 252),
            (15, 23, 42),
            (248, 250, 252),
            "Light",
        ),
    ] {
        let mut store = NodeStore::new();
        let mut changes = ChangeSet::default();
        let focused_sel;
        {
            let mut tx = store.tx();
            tx.edit::<Layout>(NodeId::ROOT)
                .flex_direction(FlexDirection::Column)
                .align_items(AlignItems::FlexStart)
                .width(Length::points(f32::from(cols) * 8.0))
                .height(Length::points(f32::from(rows) * 16.0));
            tx.edit::<Visual>(NodeId::ROOT)
                .color_scheme(scheme)
                .background(canvas);

            let triggers_row = tx.create();
            tx.edit::<Layout>(triggers_row)
                .flex_direction(FlexDirection::Row)
                .align_items(AlignItems::FlexStart);

            let norm_sel = tx.create();
            SelectValue {
                options: Some(SelectOptions::new(vec![SelectOptionItem::new(
                    "norm",
                    "NormalOpt",
                )])),
                selected_index: SelectIndex(0),
                placeholder: "".into(),
                sizing_labels: String::new(),
                disabled: false,
                label: "Norm".into(),
                tint: None,
            }
            .write(&mut tx, norm_sel);

            focused_sel = tx.create();
            tx.edit::<Interaction>(focused_sel).focusable(true);
            SelectValue {
                options: Some(SelectOptions::new(vec![SelectOptionItem::new(
                    "foc",
                    "FocusedOpt",
                )])),
                selected_index: SelectIndex(0),
                placeholder: "".into(),
                sizing_labels: String::new(),
                disabled: false,
                label: "Foc".into(),
                tint: None,
            }
            .write(&mut tx, focused_sel);

            let dis_sel = tx.create();
            SelectValue {
                options: Some(SelectOptions::new(vec![SelectOptionItem::new(
                    "dis",
                    "DisabledOpt",
                )])),
                selected_index: SelectIndex(0),
                placeholder: "".into(),
                sizing_labels: String::new(),
                disabled: true,
                label: "Dis".into(),
                tint: None,
            }
            .write(&mut tx, dis_sel);

            let dis_dp = tx.create();
            DatePickerValue {
                value: pack_date(2026, 7, 4).expect("valid date"),
                min: 0,
                max: 0,
                disabled: true,
                placeholder: "".into(),
                label: "DisDate".into(),
                tint: None,
            }
            .write(&mut tx, dis_dp);

            tx.set_children(triggers_row, &[norm_sel, focused_sel, dis_sel, dis_dp]);

            let popups_row = tx.create();
            tx.edit::<Layout>(popups_row)
                .flex_direction(FlexDirection::Row)
                .align_items(AlignItems::FlexStart);

            let exp_sel = tx.create();
            tx.edit::<Accessibility>(exp_sel)
                .expanded(Some(AriaTriState::True));
            SelectValue {
                options: Some(SelectOptions::new(vec![
                    SelectOptionItem::new("us", "United States"),
                    SelectOptionItem::new("de", "Germany"),
                ])),
                selected_index: SelectIndex(1),
                placeholder: "".into(),
                sizing_labels: String::new(),
                disabled: false,
                label: "Country".into(),
                tint: None,
            }
            .write(&mut tx, exp_sel);

            let exp_dp = tx.create();
            tx.edit::<Accessibility>(exp_dp)
                .expanded(Some(AriaTriState::True));
            DatePickerValue {
                value: pack_date(2026, 12, 11).expect("valid date"),
                min: 0,
                max: 0,
                disabled: false,
                placeholder: "".into(),
                label: "Date".into(),
                tint: None,
            }
            .write(&mut tx, exp_dp);

            let exp_tp = tx.create();
            tx.edit::<Accessibility>(exp_tp)
                .expanded(Some(AriaTriState::True));
            TimePickerValue {
                value: pack_time(14, 30, 0).expect("valid time"),
                min: TIME_NONE,
                max: TIME_NONE,
                step_seconds: 60,
                use_24h: true,
                disabled: false,
                placeholder: "".into(),
                label: "Time".into(),
                tint: None,
            }
            .write(&mut tx, exp_tp);

            let exp_cp = tx.create();
            tx.edit::<Accessibility>(exp_cp)
                .expanded(Some(AriaTriState::True));
            ColorPickerValue {
                value: Rgba::rgb(0x3B, 0x82, 0xF6),
                supports_alpha: false,
                disabled: false,
                label: "Color".into(),
                tint: None,
            }
            .write(&mut tx, exp_cp);

            tx.set_children(popups_row, &[exp_sel, exp_dp, exp_tp, exp_cp]);
            tx.set_children(NodeId::ROOT, &[triggers_row, popups_row]);
            tx.commit_into(&mut changes);
        }

        let mut backend = TuiBackend::new(cols, rows);
        register_popup_leaves(&mut backend);
        backend.set_default_bg(ColorRgba::from_u32(canvas.to_word()));
        backend.commit(&store, &changes).expect("commit");
        assert_eq!(
            backend.traverse_focus(&store, FocusMove::Next),
            Some(focused_sel),
            "expected focused_sel to receive focus"
        );

        for depth in [ColorDepth::TrueColor, ColorDepth::Ansi256, ColorDepth::Ansi16] {
            let mut parser = vt100::Parser::new(
                core::num::NonZeroU16::new(rows).expect("rows > 0"),
                core::num::NonZeroU16::new(cols).expect("cols > 0"),
                0,
            );
            backend.set_color_depth(depth);
            backend.paint_with_store(&store);
            let _ = render_into_vt100(&mut backend, &mut parser);
            let scr = parser.screen();

            let text_min = if depth == ColorDepth::Ansi16 { 3.0 } else { 4.5 };
            let disabled_min = if depth == ColorDepth::Ansi16 { 2.5 } else { 3.0 };

            assert_vt_text_contrast(
                scr,
                "NormalOpt",
                text_min,
                default_fg,
                default_bg,
                &format!("{mode_label}/{depth:?} normal trigger"),
            );
            assert_vt_text_contrast(
                scr,
                "FocusedOpt",
                text_min,
                default_fg,
                default_bg,
                &format!("{mode_label}/{depth:?} focused trigger"),
            );
            assert_vt_text_contrast(
                scr,
                "DisabledOpt",
                disabled_min,
                default_fg,
                default_bg,
                &format!("{mode_label}/{depth:?} disabled select"),
            );
            assert_vt_text_contrast(
                scr,
                "2026-07-04",
                disabled_min,
                default_fg,
                default_bg,
                &format!("{mode_label}/{depth:?} disabled date-picker"),
            );

            let sel_cell = assert_vt_text_contrast(
                scr,
                "Germany",
                text_min,
                default_fg,
                default_bg,
                &format!("{mode_label}/{depth:?} selected select option"),
            );
            assert!(
                !sel_cell.inverse(),
                "{mode_label}/{depth:?}: selected select option must not use REVERSE"
            );

            let day_cell = assert_vt_text_contrast(
                scr,
                "11",
                text_min,
                default_fg,
                default_bg,
                &format!("{mode_label}/{depth:?} selected calendar day"),
            );
            assert!(
                !day_cell.inverse(),
                "{mode_label}/{depth:?}: selected calendar day must not use REVERSE"
            );

            let seg_cell = assert_vt_text_contrast(
                scr,
                "30",
                text_min,
                default_fg,
                default_bg,
                &format!("{mode_label}/{depth:?} active time segment"),
            );
            assert!(
                !seg_cell.inverse(),
                "{mode_label}/{depth:?}: active time segment must not use REVERSE"
            );

            assert_vt_text_contrast(
                scr,
                "H:217",
                text_min,
                default_fg,
                default_bg,
                &format!("{mode_label}/{depth:?} color HSV readout"),
            );
        }
    }
}
