//! Liquid Glass (`nv.glass`) showcase card: demonstrates Regular, Clear, and Tinted glass
//! surfaces over a rich colorful backdrop, `ChromeMaterial` switching (`Platform` / `Glass` /
//! `Flat`) across `Toolbar`, `TabList`, `Button(variant: ButtonVariant::Glass)`, and `Sheet`, plus
//! nearby merging glass pills inside `GlassEffectContainer` with interactive spacing control.

use nativeview_abi::{ColorRgba, FlexAlign, FlexJustify};
use nativeview_reactive::LocalSignal;
use nativeview_style::TypedStyle;
use nativeview_tables::paint::GradientStop;
use nativeview_tables::tables::Overflow;
use nativeview_tables::FlexWrap;
use nativeview_ui::{
    glass_modifier, use_theme, Button, ButtonSize, ButtonVariant, ChromeMaterial,
    GlassEffectContainer, GlassSpec, Sheet, SheetEdge, SheetVariant, Slider, TabList,
    TabListVariant, TabPanel, TabTrigger, TabsRoot, ThemeProvider, Toolbar, ToolbarVariant,
};
use nativeview_view::{component, view, View};

use crate::i18n_copy::copy;
use crate::sections::DemoStage;
use crate::shell::AppHandle;

const CORAL: ColorRgba = ColorRgba::rgb(255, 94, 98);
const AMBER: ColorRgba = ColorRgba::rgb(255, 195, 113);
const CYAN: ColorRgba = ColorRgba::rgb(34, 211, 238);
const INDIGO: ColorRgba = ColorRgba::rgb(79, 70, 229);
const MAGENTA: ColorRgba = ColorRgba::rgb(217, 70, 239);
const EMERALD: ColorRgba = ColorRgba::rgb(16, 185, 129);

fn pill_spec(group: u32, spacing: f32) -> GlassSpec {
    GlassSpec::regular()
        .interactive(true)
        .continuous_corners(true)
        .merge_group(group)
        .merge_spacing(spacing)
}

#[component]
pub(crate) fn GlassCard(handle: AppHandle) -> impl View {
    let chrome_mode = LocalSignal::new(ChromeMaterial::Glass);
    let merge_spacing = LocalSignal::new(28.0f32);
    let tight_gap = LocalSignal::new(true);
    let active_tab = LocalSignal::new("photos".to_owned());
    let sheet_open = LocalSignal::new(false);
    let last_action = LocalSignal::new("Ready".to_owned());

    let pseudo = move || handle.read_state().pseudo_locale;

    view! {
        DemoStage(
            test_id: "ks-glass-card",
            title: move || Some(copy("Liquid Glass & Chrome Material", pseudo())),
            description: "Platform-native Liquid Glass on Apple OS 26+ (UIGlassEffect / NSGlassEffectView / .glassEffect) and shared-pyramid shader refraction, specular rim, and smooth-union shape merging across Skia, Android 13+, Flutter, Web, Windows Direct2D, GTK4, Qt, and TUI.",
        ) {
            // Controls row: ChromeMaterial selector + merge spacing controls
            Node(
                style: TypedStyle::new()
                    .width_pct(100.0)
                    .flex_row()
                    .flex_wrap(FlexWrap::Wrap)
                    .align_items(FlexAlign::Center)
                    .justify_content(FlexJustify::SpaceBetween)
                    .gap(10.0),
            ) {
                Node(
                    style: TypedStyle::new()
                        .flex_row()
                        .flex_wrap(FlexWrap::Wrap)
                        .align_items(FlexAlign::Center)
                        .gap(6.0),
                ) {
                    Text(
                        move || copy("ChromeMaterial:", pseudo()),
                        class: "text-xs font-semibold text-muted-foreground",
                    )
                    Button(
                        test_id: "ks-glass-chrome-platform",
                        variant: move || if chrome_mode.get() == ChromeMaterial::Platform { ButtonVariant::Primary } else { ButtonVariant::Secondary },
                        size: ButtonSize::Sm,
                        on_press: move |()| chrome_mode.set(ChromeMaterial::Platform),
                    ) {
                        Text("Platform")
                    }
                    Button(
                        test_id: "ks-glass-chrome-glass",
                        variant: move || if chrome_mode.get() == ChromeMaterial::Glass { ButtonVariant::Primary } else { ButtonVariant::Secondary },
                        size: ButtonSize::Sm,
                        on_press: move |()| chrome_mode.set(ChromeMaterial::Glass),
                    ) {
                        Text("Glass")
                    }
                    Button(
                        test_id: "ks-glass-chrome-flat",
                        variant: move || if chrome_mode.get() == ChromeMaterial::Flat { ButtonVariant::Primary } else { ButtonVariant::Secondary },
                        size: ButtonSize::Sm,
                        on_press: move |()| chrome_mode.set(ChromeMaterial::Flat),
                    ) {
                        Text("Flat")
                    }
                }

                Node(
                    style: TypedStyle::new()
                        .flex_row()
                        .align_items(FlexAlign::Center)
                        .gap(8.0),
                ) {
                    Text(
                        move || format!("Merge: {:.0} px", merge_spacing.get()),
                        test_id: "ks-glass-merge-label",
                        class: "text-xs font-medium text-muted-foreground",
                    )
                    Node(style: TypedStyle::new().width_px(130.0)) {
                        Slider(
                            test_id: "ks-glass-merge-slider",
                            value: move || f64::from(merge_spacing.get()),
                            min: 0.0,
                            max: 48.0,
                            step: 2.0,
                            accessibility_label: "Glass merge spacing",
                            on_change: move |v: f64| merge_spacing.set(v as f32),
                        )
                    }
                    Button(
                        test_id: "ks-glass-gap-toggle",
                        variant: ButtonVariant::Outline,
                        size: ButtonSize::Sm,
                        on_press: move |()| tight_gap.set(!tight_gap.peek()),
                    ) {
                        Text(move || if tight_gap.get() { "Tight Gap" } else { "Wide Gap" })
                    }
                }
            }

            // Rich colorful backdrop stage so refraction, saturation, specular rim, and merging are vivid.
            Node(
                test_id: "ks-glass-backdrop",
                style: TypedStyle::new()
                    .width_pct(100.0)
                    .min_height_px(320.0)
                    .padding(20.0)
                    .radius(22.0)
                    .position_relative()
                    .overflow(Overflow::Hidden)
                    .flex_col()
                    .gap(18.0)
                    .linear_gradient(135.0, [
                        GradientStop::new(0.0, INDIGO),
                        GradientStop::new(0.38, MAGENTA),
                        GradientStop::new(0.72, CORAL),
                        GradientStop::new(1.0, AMBER),
                    ]),
            ) {
                // High-contrast geometric backdrop shapes that visibly bend through the glass lens.
                Node(
                    style: TypedStyle::new()
                        .position_absolute()
                        .inset_top_px(-36.0)
                        .inset_left_px(24.0)
                        .width_px(160.0)
                        .height_px(160.0)
                        .radius(80.0)
                        .bg(CYAN.with_alpha(210)),
                ) {}
                Node(
                    style: TypedStyle::new()
                        .position_absolute()
                        .inset_bottom_px(-40.0)
                        .inset_right_px(36.0)
                        .width_px(190.0)
                        .height_px(190.0)
                        .radius(95.0)
                        .bg(EMERALD.with_alpha(200)),
                ) {}
                Node(
                    style: TypedStyle::new()
                        .position_absolute()
                        .inset_top_px(92.0)
                        .inset_left_px(280.0)
                        .width_px(140.0)
                        .height_px(140.0)
                        .radius(70.0)
                        .bg(ColorRgba::rgba(99, 102, 241, 185)),
                ) {}
                Node(
                    style: TypedStyle::new()
                        .position_absolute()
                        .inset_top_px(44.0)
                        .inset_right_px(110.0)
                        .width_px(92.0)
                        .height_px(92.0)
                        .radius(46.0)
                        .bg(ColorRgba::rgba(250, 204, 21, 220)),
                ) {}

                // 1. Variant showcase row: Regular, Clear, Tinted
                Node(
                    style: TypedStyle::new()
                        .width_pct(100.0)
                        .flex_row()
                        .flex_wrap(FlexWrap::Wrap)
                        .gap(14.0),
                ) {
                    Node(
                        test_id: "ks-glass-regular",
                        with: glass_modifier(Some(GlassSpec::regular().continuous_corners(true))),
                        style: TypedStyle::new()
                            .flex_grow(1.0)
                            .flex_basis_px(180.0)
                            .min_width_px(150.0)
                            .padding(16.0)
                            .radius(20.0)
                            .flex_col()
                            .gap(4.0),
                    ) {
                        Text(
                            "Regular",
                            style: TypedStyle::new()
                                .font_size(15.0)
                                .font_weight(700)
                                .color(ColorRgba::WHITE),
                        )
                        Text(
                            "Balanced frost, lens rim, and contrast.",
                            style: TypedStyle::new()
                                .font_size(12.0)
                                .color(ColorRgba::rgba(255, 255, 255, 224)),
                        )
                    }

                    Node(
                        test_id: "ks-glass-clear",
                        with: glass_modifier(Some(GlassSpec::clear().continuous_corners(true))),
                        style: TypedStyle::new()
                            .flex_grow(1.0)
                            .flex_basis_px(180.0)
                            .min_width_px(150.0)
                            .padding(16.0)
                            .radius(20.0)
                            .flex_col()
                            .gap(4.0),
                    ) {
                        Text(
                            "Clear",
                            style: TypedStyle::new()
                                .font_size(15.0)
                                .font_weight(700)
                                .color(ColorRgba::WHITE),
                        )
                        Text(
                            "High clarity over rich media backdrops.",
                            style: TypedStyle::new()
                                .font_size(12.0)
                                .color(ColorRgba::rgba(255, 255, 255, 224)),
                        )
                    }

                    Node(
                        test_id: "ks-glass-tinted",
                        with: glass_modifier(Some(
                            GlassSpec::tinted(ColorRgba::rgba(56, 189, 248, 92))
                                .interactive(true)
                                .continuous_corners(true),
                        )),
                        style: TypedStyle::new()
                            .flex_grow(1.0)
                            .flex_basis_px(180.0)
                            .min_width_px(150.0)
                            .padding(16.0)
                            .radius(20.0)
                            .flex_col()
                            .gap(4.0),
                    ) {
                        Text(
                            "Tinted",
                            style: TypedStyle::new()
                                .font_size(15.0)
                                .font_weight(700)
                                .color(ColorRgba::WHITE),
                        )
                        Text(
                            "Interactive cyan wash + boosted specular.",
                            style: TypedStyle::new()
                                .font_size(12.0)
                                .color(ColorRgba::rgba(255, 255, 255, 224)),
                        )
                    }
                }

                // 2. ChromeMaterial-reactive Toolbar, TabList, Glass Buttons, and Glass Sheet trigger
                ThemeProvider(
                    theme: move || use_theme().with_chrome_material(chrome_mode.get()),
                ) {
                    Node(
                        style: TypedStyle::new()
                            .width_pct(100.0)
                            .flex_col()
                            .gap(12.0),
                    ) {
                        Node(
                            style: TypedStyle::new()
                                .width_pct(100.0)
                                .flex_row()
                                .flex_wrap(FlexWrap::Wrap)
                                .align_items(FlexAlign::Center)
                                .justify_content(FlexJustify::SpaceBetween)
                                .gap(12.0),
                        ) {
                            Toolbar(
                                test_id: "ks-glass-toolbar",
                                variant: ToolbarVariant::Surface,
                                accessibility_label: "Liquid glass toolbar",
                                nv_style: TypedStyle::new().padding_xy(8.0, 6.0).gap(6.0),
                            ) {
                                Button(
                                    test_id: "ks-glass-btn-share",
                                    variant: ButtonVariant::Glass,
                                    size: ButtonSize::Sm,
                                    on_press: move |()| last_action.set("Shared snapshot".to_owned()),
                                ) {
                                    Text("Share")
                                }
                                Button(
                                    test_id: "ks-glass-btn-edit",
                                    variant: ButtonVariant::Glass,
                                    size: ButtonSize::Sm,
                                    on_press: move |()| last_action.set("Editing layers".to_owned()),
                                ) {
                                    Text("Edit")
                                }
                                Button(
                                    test_id: "ks-glass-btn-sheet",
                                    variant: ButtonVariant::Glass,
                                    size: ButtonSize::Sm,
                                    on_press: move |()| sheet_open.set(true),
                                ) {
                                    Text("Glass Sheet")
                                }
                            }

                            TabsRoot(
                                value: move || Some(active_tab.get()),
                                on_change: move |next: String| active_tab.set(next),
                                nv_style: TypedStyle::new().width_auto(),
                            ) {
                                TabList(
                                    test_id: "ks-glass-tablist",
                                    variant: TabListVariant::Surface,
                                    accessibility_label: "Glass showcase tabs",
                                    nv_style: TypedStyle::new().width_auto(),
                                ) {
                                    TabTrigger(value: "photos") { Text("Photos") }
                                    TabTrigger(value: "library") { Text("Library") }
                                    TabTrigger(value: "search") { Text("Search") }
                                }
                                TabPanel(
                                    value: "photos",
                                    nv_style: TypedStyle::new().display(nativeview_tables::tables::Display::None),
                                ) {
                                    Text("Photos")
                                }
                                TabPanel(
                                    value: "library",
                                    nv_style: TypedStyle::new().display(nativeview_tables::tables::Display::None),
                                ) {
                                    Text("Library")
                                }
                                TabPanel(
                                    value: "search",
                                    nv_style: TypedStyle::new().display(nativeview_tables::tables::Display::None),
                                ) {
                                    Text("Search")
                                }
                            }
                        }

                        Sheet(
                            open: move || sheet_open.get(),
                            edge: SheetEdge::Trailing,
                            variant: SheetVariant::Glass,
                            title: "Liquid Glass Inspector",
                            close_label: "Done",
                            on_open_change: move |open: bool| sheet_open.set(open),
                        ) {
                            Node(
                                style: TypedStyle::new()
                                    .flex_col()
                                    .gap(10.0)
                                    .padding(16.0),
                            ) {
                                Text(
                                    "This side-anchored Sheet uses SheetVariant::Glass, inheriting nv.glass over the dimmed modal backdrop.",
                                    class: "text-sm text-foreground",
                                )
                                Text(
                                    move || format!("Active tab: {} • Last action: {}", active_tab.get(), last_action.get()),
                                    class: "text-xs text-muted-foreground",
                                )
                            }
                        }
                    }
                }

                // 3. Nearby merging glass pills inside GlassEffectContainer
                Node(
                    style: TypedStyle::new()
                        .width_pct(100.0)
                        .flex_row()
                        .flex_wrap(FlexWrap::Wrap)
                        .align_items(FlexAlign::Center)
                        .justify_content(FlexJustify::SpaceBetween)
                        .gap(12.0),
                ) {
                    GlassEffectContainer(spacing: move || merge_spacing.get(), merge_group: 1u32) {
                        Node(
                            test_id: "ks-glass-merge-row",
                            style: move || {
                                TypedStyle::new()
                                    .flex_row()
                                    .align_items(FlexAlign::Center)
                                    .gap(if tight_gap.get() { 8.0 } else { 28.0 })
                            },
                        ) {
                            Node(
                                test_id: "ks-glass-pill-1",
                                with: glass_modifier(move || Some(pill_spec(1, merge_spacing.get()))),
                                style: TypedStyle::new().padding_xy(16.0, 9.0).radius(999.0),
                            ) {
                                Text(
                                    "Play",
                                    style: TypedStyle::new()
                                        .font_size(13.0)
                                        .font_weight(600)
                                        .color(ColorRgba::WHITE),
                                )
                            }
                            Node(
                                test_id: "ks-glass-pill-2",
                                with: glass_modifier(move || Some(pill_spec(1, merge_spacing.get()))),
                                style: TypedStyle::new().padding_xy(16.0, 9.0).radius(999.0),
                            ) {
                                Text(
                                    "Queue",
                                    style: TypedStyle::new()
                                        .font_size(13.0)
                                        .font_weight(600)
                                        .color(ColorRgba::WHITE),
                                )
                            }
                            Node(
                                test_id: "ks-glass-pill-3",
                                with: glass_modifier(move || Some(pill_spec(1, merge_spacing.get()))),
                                style: TypedStyle::new().padding_xy(16.0, 9.0).radius(999.0),
                            ) {
                                Text(
                                    "AirPlay",
                                    style: TypedStyle::new()
                                        .font_size(13.0)
                                        .font_weight(600)
                                        .color(ColorRgba::WHITE),
                                )
                            }
                        }
                    }

                    Node(
                        test_id: "ks-glass-status",
                        with: glass_modifier(Some(GlassSpec::clear().continuous_corners(true))),
                        style: TypedStyle::new().padding_xy(12.0, 6.0).radius(999.0),
                    ) {
                        Text(
                            move || format!("Tab: {} · {}", active_tab.get(), last_action.get()),
                            style: TypedStyle::new()
                                .font_size(12.0)
                                .font_weight(600)
                                .color(ColorRgba::WHITE),
                        )
                    }
                }
            }
        }
    }
}
