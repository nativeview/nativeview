use super::*;
use nativeview_abi::ColorScheme;
use nativeview_backend_tui::{contrast_ratio, TermColor};
use nativeview_date_text::{DateTextMode, DateTextValue, RelativeTimestampStyle};
use nativeview_engine::StoreBackend;
use nativeview_store::{ChangeSet, Length, NodeStore, Rgba};
use nativeview_tables::tables::{AlignItems, Direction, FlexDirection, Layout, Visual};

#[test]
fn paints_all_six_modes_cell_multiples_typography_and_untruncated_long_fallback() {
    let long_fb = format!("{}TAIL", "x".repeat(70));
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let (countdown, timer, rel, off, time_n, date_n, styled, fb_node);
    {
        let mut tx = store.tx();
        tx.edit::<Layout>(NodeId::ROOT)
            .flex_direction(FlexDirection::Column)
            .align_items(AlignItems::FlexStart)
            .width(Length::points(80.0 * 8.0))
            .height(Length::points(10.0 * 16.0));

        countdown = tx.create();
        DateTextValue {
            start_epoch_s: 1_000,
            target_epoch_s: 1_095,
            mode: DateTextMode::BoundedCountdown,
            relative_style: RelativeTimestampStyle::Compact,
            fallback: "0:00".into(),
            time_zone: String::new(),
            locale: String::new(),
        }
        .write(&mut tx, countdown);

        timer = tx.create();
        DateTextValue {
            start_epoch_s: 1_000,
            target_epoch_s: 0,
            mode: DateTextMode::Timer,
            relative_style: RelativeTimestampStyle::Compact,
            fallback: String::new(),
            time_zone: String::new(),
            locale: String::new(),
        }
        .write(&mut tx, timer);

        rel = tx.create();
        DateTextValue {
            start_epoch_s: 0,
            target_epoch_s: 1_030 + 135 * 60,
            mode: DateTextMode::Relative,
            relative_style: RelativeTimestampStyle::Compact,
            fallback: String::new(),
            time_zone: String::new(),
            locale: String::new(),
        }
        .write(&mut tx, rel);

        off = tx.create();
        DateTextValue {
            start_epoch_s: 0,
            target_epoch_s: 1_030 - 300,
            mode: DateTextMode::Offset,
            relative_style: RelativeTimestampStyle::Compact,
            fallback: String::new(),
            time_zone: String::new(),
            locale: String::new(),
        }
        .write(&mut tx, off);

        time_n = tx.create();
        DateTextValue {
            start_epoch_s: 0,
            target_epoch_s: 1_709_215_509, // 2024-02-29T14:05:09Z
            mode: DateTextMode::Time,
            relative_style: RelativeTimestampStyle::Compact,
            fallback: String::new(),
            time_zone: String::new(),
            locale: String::new(),
        }
        .write(&mut tx, time_n);

        date_n = tx.create();
        DateTextValue {
            start_epoch_s: 0,
            target_epoch_s: 1_709_215_509,
            mode: DateTextMode::Date,
            relative_style: RelativeTimestampStyle::Compact,
            fallback: String::new(),
            time_zone: String::new(),
            locale: String::new(),
        }
        .write(&mut tx, date_n);

        styled = tx.create();
        tx.edit::<Layout>(styled)
            .width(Length::points(20.0 * 8.0))
            .height(Length::points(16.0));
        tx.edit::<Typography>(styled)
            .font_weight(700)
            .font_style(FontStyle::Italic)
            .text_align(TextAlign::Right)
            .color(Rgba::rgb(255, 80, 40));
        DateTextValue {
            start_epoch_s: 0,
            target_epoch_s: 1_709_215_509,
            mode: DateTextMode::Time,
            relative_style: RelativeTimestampStyle::Compact,
            fallback: String::new(),
            time_zone: String::new(),
            locale: String::new(),
        }
        .write(&mut tx, styled);

        fb_node = tx.create();
        DateTextValue {
            start_epoch_s: 0,
            target_epoch_s: 0,
            mode: DateTextMode::Timer,
            relative_style: RelativeTimestampStyle::Compact,
            fallback: long_fb.clone(),
            time_zone: String::new(),
            locale: String::new(),
        }
        .write(&mut tx, fb_node);

        tx.set_children(
            NodeId::ROOT,
            &[countdown, timer, rel, off, time_n, date_n, styled, fb_node],
        );
        tx.commit_into(&mut changes);
    }

    let mut backend = TuiBackend::new(80, 10);
    register_on_with_fixed_now(&mut backend, 1_030);
    backend.commit(&store, &changes).expect("commit");

    // Measure hook returns exact cell multiples matching formatted display width.
    let cd_rect = backend.layout_of(countdown).expect("countdown rect");
    assert_eq!(cd_rect.width, 4.0 * 8.0, "1:05 is 4 cells wide");
    assert_eq!(cd_rect.height, 16.0, "single row height");
    let date_rect = backend.layout_of(date_n).expect("date rect");
    assert_eq!(date_rect.width, 10.0 * 8.0, "2024-02-29 is 10 cells wide");

    let snap = backend.snapshot_text();
    assert!(snap.contains("1:05"), "expected countdown 1:05:\n{snap}");
    assert!(snap.contains("0:30"), "expected elapsed timer 0:30:\n{snap}");
    assert!(snap.contains("2h 15m"), "expected relative 2h 15m:\n{snap}");
    assert!(snap.contains("-5m"), "expected offset -5m:\n{snap}");
    assert!(snap.contains("14:05"), "expected UTC time 14:05:\n{snap}");
    assert!(snap.contains("2024-02-29"), "expected UTC date:\n{snap}");
    assert!(snap.contains(&long_fb), "expected untruncated >64 B fallback:\n{snap}");

    // Right-aligned styled row (row 6, width 20, "14:05" width 5 -> starts at col 15) has
    // explicit color, BOLD, and ITALIC attributes.
    let cell = backend.grid().get(15, 6).expect("styled cell");
    assert_eq!(backend.grid().glyph_str(15, 6), "1");
    assert_eq!(cell.fg, TermColor::Rgb(255, 80, 40));
    assert!(cell.attrs.contains(CellAttrs::BOLD));
    assert!(cell.attrs.contains(CellAttrs::ITALIC));

    // Time-varying classification matches DateText contract through the TuiTableSystem trait.
    let sys: &dyn TuiTableSystem = &DateTextTuiSystem::with_fixed_now(1_030);
    assert!(sys.may_be_time_varying());
    assert!(sys.is_time_varying(&store, countdown));
    assert!(!sys.is_time_varying(&store, date_n));
    assert!(!sys.is_time_varying(&store, fb_node));
    assert!(
        backend.needs_next_frame(),
        "active countdown/timer/relative nodes must keep backend.needs_next_frame() true"
    );
}

#[test]
fn backend_needs_next_frame_and_expired_countdown_drops_to_zero_idle_cpu() {
    let make_single = |val: DateTextValue| {
        let mut store = NodeStore::new();
        let mut changes = ChangeSet::default();
        let id;
        {
            let mut tx = store.tx();
            tx.edit::<Layout>(NodeId::ROOT)
                .width(Length::points(40.0 * 8.0))
                .height(Length::points(4.0 * 16.0));
            id = tx.create();
            val.write(&mut tx, id);
            tx.set_children(NodeId::ROOT, &[id]);
            tx.commit_into(&mut changes);
        }
        (store, changes, id)
    };

    // 1. Active BoundedCountdown -> needs_next_frame() == true.
    let (store_active, changes_active, _) = make_single(DateTextValue {
        start_epoch_s: 1_000,
        target_epoch_s: 1_095,
        mode: DateTextMode::BoundedCountdown,
        relative_style: RelativeTimestampStyle::Compact,
        fallback: "0:00".into(),
        time_zone: String::new(),
        locale: String::new(),
    });
    let mut backend = TuiBackend::new(40, 4);
    register_on_with_fixed_now(&mut backend, 1_030);
    backend.commit(&store_active, &changes_active).unwrap();
    assert!(backend.needs_next_frame());

    // 2. Expired BoundedCountdown (now >= target) -> needs_next_frame() == false (0% idle CPU).
    let (store_expired, changes_expired, _) = make_single(DateTextValue {
        start_epoch_s: 1_000,
        target_epoch_s: 1_030,
        mode: DateTextMode::BoundedCountdown,
        relative_style: RelativeTimestampStyle::Compact,
        fallback: "0:00".into(),
        time_zone: String::new(),
        locale: String::new(),
    });
    let mut backend_exp = TuiBackend::new(40, 4);
    register_on_with_fixed_now(&mut backend_exp, 1_030);
    backend_exp.commit(&store_expired, &changes_expired).unwrap();
    assert!(!backend_exp.needs_next_frame());
    assert!(backend_exp.snapshot_text().contains("0:00"));

    // 3. Static Date / Time -> needs_next_frame() == false.
    for mode in [DateTextMode::Date, DateTextMode::Time] {
        let (store_s, changes_s, _) = make_single(DateTextValue {
            start_epoch_s: 0,
            target_epoch_s: 1_709_215_509,
            mode,
            relative_style: RelativeTimestampStyle::Compact,
            fallback: String::new(),
            time_zone: String::new(),
            locale: String::new(),
        });
        let mut b = TuiBackend::new(40, 4);
        register_on_with_fixed_now(&mut b, 1_030);
        b.commit(&store_s, &changes_s).unwrap();
        assert!(!b.needs_next_frame(), "{mode:?} must not request animation frames");
    }

    // 4. Live wall-clock countdown ticks via `advance_animations(&store, 0.2)` and automatically
    //    drops `needs_next_frame()` to `false` once expired at `"0:00"`.
    let now_dur = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .expect("unix clock");
    let now_s = now_dur.as_secs() as i64;
    let (store_live, changes_live, _) = make_single(DateTextValue {
        start_epoch_s: now_s - 5,
        target_epoch_s: now_s + 1,
        mode: DateTextMode::BoundedCountdown,
        relative_style: RelativeTimestampStyle::Compact,
        fallback: "0:00".into(),
        time_zone: String::new(),
        locale: String::new(),
    });
    let mut live_backend = TuiBackend::new(40, 4);
    register_on(&mut live_backend);
    live_backend.commit(&store_live, &changes_live).unwrap();
    assert!(live_backend.needs_next_frame());
    assert!(
        live_backend.snapshot_text().contains("0:01"),
        "expected initial 0:01:\n{}",
        live_backend.snapshot_text()
    );

    let wait_ms = (1_020u32).saturating_sub(now_dur.subsec_millis()).max(20);
    std::thread::sleep(std::time::Duration::from_millis(u64::from(wait_ms)));
    let still_animating = live_backend.advance_animations(&store_live, 0.2);
    assert!(
        !still_animating && !live_backend.needs_next_frame(),
        "expired countdown must drop back to 0% idle CPU after advancing past target"
    );
    assert!(
        live_backend.snapshot_text().contains("0:00"),
        "advance_animations must repaint ticked countdown to 0:00:\n{}",
        live_backend.snapshot_text()
    );
}

#[test]
fn measure_hook_resolves_live_cell_metrics_after_set_cell_metrics_without_reregistering() {
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let id;
    {
        let mut tx = store.tx();
        tx.edit::<Layout>(NodeId::ROOT)
            .flex_direction(FlexDirection::Column)
            .align_items(AlignItems::FlexStart)
            .width(Length::points(400.0))
            .height(Length::points(200.0));
        id = tx.create();
        DateTextValue {
            start_epoch_s: 0,
            target_epoch_s: 1_709_215_509, // "2024-02-29" (10 cells)
            mode: DateTextMode::Date,
            relative_style: RelativeTimestampStyle::Compact,
            fallback: String::new(),
            time_zone: String::new(),
            locale: String::new(),
        }
        .write(&mut tx, id);
        tx.set_children(NodeId::ROOT, &[id]);
        tx.commit_into(&mut changes);
    }

    let mut backend = TuiBackend::new(40, 10);
    register_on_with_fixed_now(&mut backend, 1_030);
    backend.commit(&store, &changes).unwrap();
    let r0 = backend.layout_of(id).expect("initial rect");
    assert_eq!((r0.width, r0.height), (10.0 * 8.0, 16.0));

    // Update cell metrics without re-registering table systems or measure hooks.
    backend.set_cell_metrics(CellMetrics::new(10.0, 20.0));
    backend.commit(&store, &ChangeSet::default()).unwrap();
    let r1 = backend.layout_of(id).expect("updated rect");
    assert_eq!((r1.width, r1.height), (10.0 * 10.0, 20.0));
}

#[test]
fn handles_contrast_over_background_decorations_narrow_clip_rtl_and_light_dark_defaults() {
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let (pill, deco_n, narrow, rtl_start, rtl_end, default_fg);
    {
        let mut tx = store.tx();
        tx.edit::<Layout>(NodeId::ROOT)
            .flex_direction(FlexDirection::Column)
            .align_items(AlignItems::FlexStart)
            .width(Length::points(40.0 * 8.0))
            .height(Length::points(8.0 * 16.0));

        // Row 0: light pill background in Dark mode with no explicit Typography color.
        pill = tx.create();
        tx.edit::<Layout>(pill)
            .width(Length::points(12.0 * 8.0))
            .height(Length::points(16.0));
        tx.edit::<Visual>(pill).background(Rgba::rgb(241, 245, 249));
        DateTextValue {
            start_epoch_s: 0,
            target_epoch_s: 1_709_215_509,
            mode: DateTextMode::Time,
            relative_style: RelativeTimestampStyle::Compact,
            fallback: String::new(),
            time_zone: String::new(),
            locale: String::new(),
        }
        .write(&mut tx, pill);

        // Row 1: underline + line-through decorations.
        deco_n = tx.create();
        tx.edit::<Typography>(deco_n)
            .text_decoration(TextDecoration::UNDERLINE | TextDecoration::LINE_THROUGH);
        DateTextValue {
            start_epoch_s: 0,
            target_epoch_s: 1_709_215_509,
            mode: DateTextMode::Time,
            relative_style: RelativeTimestampStyle::Compact,
            fallback: String::new(),
            time_zone: String::new(),
            locale: String::new(),
        }
        .write(&mut tx, deco_n);

        // Row 2: narrow box (width 4 < "2024-02-29" 10 cols) must clip cleanly.
        narrow = tx.create();
        tx.edit::<Layout>(narrow)
            .width(Length::points(4.0 * 8.0))
            .height(Length::points(16.0));
        DateTextValue {
            start_epoch_s: 0,
            target_epoch_s: 1_709_215_509,
            mode: DateTextMode::Date,
            relative_style: RelativeTimestampStyle::Compact,
            fallback: String::new(),
            time_zone: String::new(),
            locale: String::new(),
        }
        .write(&mut tx, narrow);

        // Row 3: RTL Start ("14:05" width 5 inside width 10 -> starts at col 5).
        rtl_start = tx.create();
        tx.edit::<Layout>(rtl_start)
            .direction(Direction::Rtl)
            .width(Length::points(10.0 * 8.0))
            .height(Length::points(16.0));
        tx.edit::<Typography>(rtl_start).text_align(TextAlign::Start);
        DateTextValue {
            start_epoch_s: 0,
            target_epoch_s: 1_709_215_509,
            mode: DateTextMode::Time,
            relative_style: RelativeTimestampStyle::Compact,
            fallback: String::new(),
            time_zone: String::new(),
            locale: String::new(),
        }
        .write(&mut tx, rtl_start);

        // Row 4: RTL End ("14:05" width 5 inside width 10 -> starts at col 0).
        rtl_end = tx.create();
        tx.edit::<Layout>(rtl_end)
            .direction(Direction::Rtl)
            .width(Length::points(10.0 * 8.0))
            .height(Length::points(16.0));
        tx.edit::<Typography>(rtl_end).text_align(TextAlign::End);
        DateTextValue {
            start_epoch_s: 0,
            target_epoch_s: 1_709_215_509,
            mode: DateTextMode::Time,
            relative_style: RelativeTimestampStyle::Compact,
            fallback: String::new(),
            time_zone: String::new(),
            locale: String::new(),
        }
        .write(&mut tx, rtl_end);

        // Row 5: default foreground on canvas (Dark vs Light).
        default_fg = tx.create();
        DateTextValue {
            start_epoch_s: 0,
            target_epoch_s: 1_709_215_509,
            mode: DateTextMode::Time,
            relative_style: RelativeTimestampStyle::Compact,
            fallback: String::new(),
            time_zone: String::new(),
            locale: String::new(),
        }
        .write(&mut tx, default_fg);

        tx.set_children(
            NodeId::ROOT,
            &[pill, deco_n, narrow, rtl_start, rtl_end, default_fg],
        );
        tx.commit_into(&mut changes);
    }

    let mut backend = TuiBackend::new(40, 8);
    backend.set_color_scheme(ColorScheme::Dark);
    backend.set_default_bg(ColorRgba::rgb(15, 23, 42));
    register_on_with_fixed_now(&mut backend, 1_030);
    backend.commit(&store, &changes).unwrap();

    // 1. Light pill in Dark mode gets auto-contrasted fg (>= 4.5:1).
    let pill_cell = backend.grid().get(0, 0).expect("pill cell");
    let (fr, fg_g, fb) = pill_cell.fg.to_rgb().expect("pill fg rgb");
    let ratio = contrast_ratio(ColorRgba::rgb(fr, fg_g, fb), ColorRgba::rgb(241, 245, 249));
    assert!(ratio >= 4.5, "pill contrast too low: {ratio:.2}");

    // 2. Underline + LineThrough attributes applied.
    let deco_cell = backend.grid().get(0, 1).expect("deco cell");
    assert!(deco_cell.attrs.contains(CellAttrs::UNDERLINE));
    assert!(deco_cell.attrs.contains(CellAttrs::STRIKE));

    // 3. Narrow box clips "2024-02-29" at 4 cols ("2024", col 4 remains blank).
    let narrow_line: String = (0..6).map(|x| backend.grid().glyph_str(x, 2)).collect();
    assert_eq!(narrow_line, "2024  ");

    // 4. RTL Start aligns right (col 5..10), RTL End aligns left (col 0..5).
    assert_eq!(backend.grid().glyph_str(5, 3), "1");
    assert_eq!(backend.grid().glyph_str(0, 3), " ");
    assert_eq!(backend.grid().glyph_str(0, 4), "1");
    assert_eq!(backend.grid().glyph_str(5, 4), " ");

    // 5. Dark mode uses DEFAULT_FG_DARK; switching to Light mode uses DEFAULT_FG_LIGHT.
    let dark_cell = backend.grid().get(0, 5).expect("dark default cell");
    assert_eq!(
        dark_cell.fg,
        TermColor::Rgb(DEFAULT_FG_DARK.r, DEFAULT_FG_DARK.g, DEFAULT_FG_DARK.b)
    );
    backend.set_color_scheme(ColorScheme::Light);
    backend.set_default_bg(ColorRgba::rgb(248, 250, 252));
    backend.commit(&store, &ChangeSet::default()).unwrap();
    let light_cell = backend.grid().get(0, 5).expect("light default cell");
    assert_eq!(
        light_cell.fg,
        TermColor::Rgb(DEFAULT_FG_LIGHT.r, DEFAULT_FG_LIGHT.g, DEFAULT_FG_LIGHT.b)
    );
}
