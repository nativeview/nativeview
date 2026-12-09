//! Integration tests verifying `RecipeTheme`, `class:`, `slots:`, Web SSR `data-slot` emission,
//! and Headless/Skia layout+visual parity across all post-S5 migrated `nativeview-ui` controls.

use std::sync::Arc;

use nativeview_abi::{ColorRgba, FrameId, SurfaceId};
use nativeview_backend_headless::HeadlessBackend;
use nativeview_backend_skia::{CosmicTextEngine, PixelBuffer, SkiaBackend};
use nativeview_backend_web::WebBackend;
use nativeview_engine::{StoreBackend, Viewport};
use nativeview_style::tw;
use nativeview_tables::tables::{Layout, Visual};
use nativeview_tables::TestIdExt;
use nativeview_ui::prelude::*;
use nativeview_ui::ContextMenu;
use nativeview_view::{view, AnyView, ReactiveSurface, Text};

#[test]
fn migrated_overlays_inputs_data_and_nav_emit_web_data_slot_and_apply_recipe_theme() {
    let custom_theme = RecipeTheme::default()
        .extend_select(|_, slots| {
            slots.trigger = core::mem::take(&mut slots.trigger).merge(tw!("rounded-full"));
        })
        .extend_popover(|_, slots| {
            slots.trigger = core::mem::take(&mut slots.trigger).merge(tw!("rounded-xl"));
        })
        .extend_navbar(|_, slots| {
            slots.root = core::mem::take(&mut slots.root).merge(tw!("border-primary"));
        })
        .extend_separator(|_, slots| {
            slots.root = core::mem::take(&mut slots.root).merge(tw!("bg-primary"));
        });

    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
        let rt = custom_theme.clone();
        let select_opts = vec![ListOption::new("rust", "Rust"), ListOption::new("swift", "Swift")];
        let cb_opts = vec![ComboboxOption::new("a", "Alpha"), ComboboxOption::new("b", "Beta")];
        let menu_items = vec![MenuItem::new("edit", "Edit"), MenuItem::new("del", "Delete").destructive(true)];
        let radio_opts = vec![ListOption::new("sm", "Small"), ListOption::new("lg", "Large")];
        let acc_items = vec![AccordionItem::new("q1", "Question 1", "Answer 1")];

        view! {
            ThemeProvider(theme: Theme::LIGHT) {
                RecipeThemeProvider(theme: rt) {
                    AppShell(
                        test_id: "shell",
                        class: "p-1",
                        top: AnyView::new(view! {
                            Navbar(test_id: "nav", class: "px-5") {
                                Toolbar(test_id: "toolbar", class: "p-2") {
                                    ToolbarGroup(test_id: "toolbar-group") {
                                        Text("Actions")
                                    }
                                }
                            }
                        }),
                    ) {
                        Select(
                            test_id: "sel",
                            label: "Language",
                            options: select_opts,
                            value: "rust",
                            class: "p-1",
                            slots: SelectSlots {
                                trigger: tw!("px-6"),
                                ..Default::default()
                            },
                        )
                        Combobox(
                            test_id: "cb",
                            label: "Search",
                            options: cb_opts,
                            class: "p-1",
                        )
                        Popover(
                            test_id: "pop",
                            open: true,
                            trigger_label: "Open Popover",
                            class: "p-1",
                        ) {
                            Text("Popover body")
                        }
                        DropdownMenu(
                            test_id: "dd",
                            open: true,
                            trigger_label: "Menu",
                            items: menu_items.clone(),
                        )
                        ContextMenu(
                            test_id: "cm",
                            items: menu_items,
                        ) {
                            Text("Right click")
                        }
                        HoverCard(
                            test_id: "hc",
                            open: true,
                            trigger: AnyView::new(Text("Hover me")),
                        ) {
                            Text("Card body")
                        }
                        Tooltip(
                            test_id: "tip",
                            open: true,
                            content: "Helpful hint",
                        ) {
                            Text("Target")
                        }
                        Sheet(test_id: "sheet", open: true, title: "Drawer", close_label: "Close") {
                            Text("Sheet body")
                        }
                        BottomSheet(test_id: "bsheet", open: true, title: "Bottom") {
                            Text("Bottom body")
                        }
                        Slider(test_id: "slider", label: "Volume", value: 42.0, show_value: true)
                        RangeSlider(test_id: "rslider", label: "Price", low: 10.0, high: 80.0, show_value: true)
                        RadioGroup(test_id: "rg", label: "Size", options: radio_opts, value: "sm")
                        Progress(test_id: "prog", value: 0.5, class: "h-2")
                        Gauge(test_id: "gauge", value: 0.75)
                        Accordion(test_id: "acc", items: acc_items, default_open_id: "q1")
                        Collapsible(test_id: "col", default_open: true, trigger: AnyView::new(Text("Toggle"))) {
                            Text("Collapsible body")
                        }
                        DatePicker(test_id: "dp", label: "Start")
                        DateRangePicker(test_id: "drp", label: "Range")
                        Separator(test_id: "sep")
                        Table(test_id: "tbl", caption: "Metrics") {
                            TableHead {
                                TableRow {
                                    TableHeaderCell { Text("Name") }
                                }
                            }
                            TableBody {
                                TableRow {
                                    TableCell { Text("Latency") }
                                }
                            }
                            TableFoot {
                                TableRow {
                                    TableCell { Text("Total") }
                                }
                            }
                        }
                    }
                }
            }
        }
    });

    let mut headless = HeadlessBackend::new();
    headless.set_viewport(
        SurfaceId::ROOT,
        Viewport { width: 1024.0, height: 900.0, scale_factor: 1.0 },
    );
    surface.commit_to(FrameId(1), &mut headless).expect("headless commit");

    // Verify RecipeTheme::extend_select (rounded-full) + SelectSlots::trigger (px-6 = 24px)
    let sel_trigger = surface.store().find_by_test_id("sel-trigger").expect("sel-trigger");
    let vis = surface.store().try_row::<Visual>(sel_trigger).expect("visual");
    assert!(
        vis.border_radius() >= 999.0,
        "RecipeTheme::extend_select rounded-full must apply: {:?}",
        vis.border_radius()
    );
    let lay = surface.store().try_row::<Layout>(sel_trigger).expect("layout");
    assert!(
        (lay.padding_left().value() - 24.0).abs() < 0.5,
        "SelectSlots::trigger px-6 (24px) must apply: {:?}",
        lay.padding_left()
    );

    // Verify Web SSR emits data-slot attributes for all migrated controls.
    let mut web = WebBackend::new();
    web.set_viewport(
        SurfaceId::ROOT,
        Viewport { width: 1024.0, height: 900.0, scale_factor: 1.0 },
    );
    surface.commit_to(FrameId(2), &mut web).expect("web commit");
    let html = web.render_html(surface.store());

    for expected_slot in [
        "data-slot=\"app-shell\"",
        "data-slot=\"navbar\"",
        "data-slot=\"toolbar\"",
        "data-slot=\"toolbar-group\"",
        "data-slot=\"select\"",
        "data-slot=\"select-trigger\"",
        "data-slot=\"combobox\"",
        "data-slot=\"combobox-input\"",
        "data-slot=\"popover\"",
        "data-slot=\"popover-content\"",
        "data-slot=\"dropdown-menu\"",
        "data-slot=\"dropdown-menu-content\"",
        "data-slot=\"context-menu\"",
        "data-slot=\"hover-card\"",
        "data-slot=\"hover-card-content\"",
        "data-slot=\"tooltip\"",
        "data-slot=\"tooltip-bubble\"",
        "data-slot=\"sheet\"",
        "data-slot=\"bottom-sheet\"",
        "data-slot=\"slider\"",
        "data-slot=\"range-slider\"",
        "data-slot=\"radio-group\"",
        "data-slot=\"progress\"",
        "data-slot=\"gauge\"",
        "data-slot=\"accordion\"",
        "data-slot=\"disclosure\"",
        "data-slot=\"collapsible\"",
        "data-slot=\"date-picker\"",
        "data-slot=\"date-range-picker\"",
        "data-slot=\"separator\"",
        "data-slot=\"table\"",
        "data-slot=\"table-head\"",
        "data-slot=\"table-body\"",
        "data-slot=\"table-foot\"",
        "data-slot=\"table-row\"",
        "data-slot=\"table-header-cell\"",
        "data-slot=\"table-cell\"",
    ] {
        assert!(
            html.contains(expected_slot),
            "Web SSR output missing {expected_slot}"
        );
    }
}

#[test]
fn recipe_theme_and_slot_overrides_render_visibly_on_skia() {
    let custom_theme = RecipeTheme::default().extend_navbar(|_, slots| {
        slots.root = core::mem::take(&mut slots.root).merge(tw!("bg-primary"));
    });

    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
        let rt = custom_theme.clone();
        view! {
            ThemeProvider(theme: Theme::LIGHT) {
                RecipeThemeProvider(theme: rt) {
                    Node(class: "flex flex-col w-full h-full bg-background p-4 gap-3") {
                        Navbar(test_id: "skia-nav") {
                            Text("Brand")
                        }
                        Select(
                            test_id: "skia-sel",
                            options: vec![ListOption::new("a", "Alpha")],
                            value: "a",
                            slots: SelectSlots {
                                trigger: tw!("bg-destructive"),
                                ..Default::default()
                            },
                        )
                    }
                }
            }
        }
    });

    let mut skia = SkiaBackend::with_layout_and_text_engine(
        nativeview_layout::TaffyStoreLayout::new(),
        Arc::new(CosmicTextEngine::new_without_system_fonts()),
    );
    skia.set_viewport(
        SurfaceId::ROOT,
        Viewport { width: 420.0, height: 220.0, scale_factor: 1.0 },
    );
    surface.commit_to(FrameId(1), &mut skia).expect("skia commit");

    let mut buf = PixelBuffer::new(420, 220);
    skia.rasterize(&mut buf, ColorRgba::BLACK);

    let nav_id = surface.store().find_by_test_id("skia-nav").expect("skia-nav");
    let nav_rect = skia.layout_of(nav_id).expect("nav rect");
    let nav_px = buf
        .get_rgb((nav_rect.x + nav_rect.width - 8.0).round() as u32, (nav_rect.y + nav_rect.height * 0.5).round() as u32)
        .expect("nav px");
    // Primary blue in Theme::LIGHT has high blue channel vs red
    assert!(
        nav_px.2 > nav_px.0 + 40,
        "Navbar RecipeTheme::extend_navbar(bg-primary) must paint primary blue on Skia: {nav_px:?}"
    );

    let sel_id = surface.store().find_by_test_id("skia-sel-trigger").expect("skia-sel-trigger");
    let sel_rect = skia.layout_of(sel_id).expect("sel rect");
    let sel_px = buf
        .get_rgb((sel_rect.x + sel_rect.width * 0.5).round() as u32, (sel_rect.y + sel_rect.height * 0.5).round() as u32)
        .expect("sel px");
    // Destructive red in Theme::LIGHT has high red channel vs blue
    assert!(
        sel_px.0 > sel_px.2 + 40,
        "SelectSlots::trigger(bg-destructive) must paint destructive red on Skia: {sel_px:?}"
    );
}
