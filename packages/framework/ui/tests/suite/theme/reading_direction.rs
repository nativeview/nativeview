//! Components whose rows begin where people begin to read, on the screen as Skia lays it out.

use std::sync::Arc;

use nativeview_abi::{FrameId, SurfaceId};
use nativeview_backend_skia::{CosmicTextEngine, SkiaBackend};
use nativeview_engine::{StoreBackend, Viewport};
use nativeview_i18n::CalendarDate;
use nativeview_interop::traits::{Locale, TraitOverrides};
use nativeview_style::TypedStyle;
use nativeview_tables::{LayoutDirection, TestIdExt};
use nativeview_ui::{CellPaintGrid, ScheduleViewMode, TimeGridScheduleView, WindowTitlebar};
use nativeview_view::{AnyView, IntoAnyView, Node, ReactiveSurface, Text, TraitScope, view};

/// Where something of these names stands, from the left, in an app that says its direction itself or does not.
fn places(view: fn() -> AnyView, language: &'static str, own: Option<LayoutDirection>, ids: &[&str]) -> Vec<f32> {
    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
        let style = TypedStyle::new().flex_col().width_px(900.0);
        let app = Node::new().style(own.map_or(style.clone(), |own| style.direction(own))).child(view());
        TraitScope::new(TraitOverrides::new().with::<Locale>(Locale::new(language)), app.into_any_view())
    });
    let mut screen = SkiaBackend::with_layout_and_text_engine(
        nativeview_layout::TaffyStoreLayout::new(),
        Arc::new(CosmicTextEngine::new_without_system_fonts()),
    );
    screen.set_viewport(SurfaceId::ROOT, Viewport { width: 900.0, height: 700.0, scale_factor: 1.0 });
    surface.commit_to(FrameId(1), &mut screen).expect("a frame");
    let place = |id: &&str| {
        let node = surface.store().find_by_test_id(id).expect(id);
        screen.layout_of(node).expect("a place on the screen").x
    };
    ids.iter().map(place).collect()
}

fn schedule(mode: ScheduleViewMode) -> AnyView {
    let monday = CalendarDate::new(2026, 6, 15).expect("a day");
    view! { TimeGridScheduleView(anchor_date: monday, mode: mode) }.into_any_view()
}

/// Once, and not a second time where the app says the direction, too.
#[test]
fn rows_are_mirrored_once() {
    let month = ["schedule-month-day-2026-06-15", "schedule-month-day-2026-06-16", "schedule-month-day-2026-06-19"];
    let week = ["schedule-day-2026-06-15", "schedule-day-2026-06-16", "schedule-day-2026-06-19"];
    let cells = ["cell-paint-0-0", "cell-paint-0-1", "cell-paint-0-2"];
    type RowCase = (&'static str, fn() -> AnyView, [&'static str; 3]);
    let cases: [RowCase; 5] = [
        ("month", || schedule(ScheduleViewMode::Month), month),
        ("week", || schedule(ScheduleViewMode::Week), week),
        (
            "cells",
            || {
                let names = vec!["One".to_owned(), "Two".to_owned()];
                view! { CellPaintGrid(rows: 2usize, cols: 3usize, row_labels: names) }.into_any_view()
            },
            cells,
        ),
        (
            "titlebar",
            || {
                let part = |id: &'static str| Text(id).test_id(id).into_any_view();
                WindowTitlebar::builder()
                    .title("Title".to_owned())
                    .test_id("bar")
                    .leading(part("first"))
                    .trailing(part("last"))
                    .build()
                    .into_any_view()
            },
            ["first", "bar-drag", "last"],
        ),
        (
            "window buttons",
            || WindowTitlebar::builder().test_id("bar").show_window_controls(true).build().into_any_view(),
            ["bar-min", "bar-max", "bar-close"],
        ),
    ];
    for (name, view, ids) in cases {
        let english = places(view, "en-US", None, &ids);
        assert!(english.is_sorted_by(|a, b| a < b), "{name}: {english:?}");
        let arabic = places(view, "ar", None, &ids);
        assert!(arabic.is_sorted_by(|a, b| a > b), "{name}: {arabic:?}");
        assert_eq!(places(view, "ar", Some(LayoutDirection::Rtl), &ids), arabic, "{name}");
    }
}
