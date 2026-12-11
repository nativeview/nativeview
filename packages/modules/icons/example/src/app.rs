//! Interactive `view!` showcase UI exercising `nativeview-icons` (`NVIP` v1 runtime pack,
//! `IconRegistry`, `IconFlags::MIRROR_RTL`, and `IconPack::suggest`), rendered via `nativeview-ui`
//! (`Icon`, `TextInput`, `Button`, `Badge`) on `nv.svg` across Skia desktop and Web/WASM.

use std::sync::Arc;

use nativeview_abi::{ColorRgba, FlexAlign, FlexJustify};
use nativeview_reactive::LocalSignal;
use nativeview_style::TypedStyle;
use nativeview_tables::layout_ext::LayoutDirection;
use nativeview_tables::tables::FlexWrap;
use nativeview_ui::{
    AppBrand, Appearance, Badge, BadgeVariant, Button, ButtonSize, ButtonVariant, Icon, IconSource,
    NativeTextInput, ThemeConfig, ThemeProvider, provide_icon_registry, use_theme,
};
use nativeview_view::{AnyView, Show, View, component, view};

use crate::state::{
    CATALOG, ShowcasePack, ShowcaseSize, ShowcaseSwatch, matches_query, matching_icon_count,
};

/// Recessed dark icon well backdrop providing high contrast for every tint swatch and clean
/// single-color margins for cropped Skia pixel checks.
pub const ICON_WELL_BG: ColorRgba = ColorRgba::rgb(15, 23, 42);

/// Accent border for the live search `TextInput`.
const SEARCH_BORDER: ColorRgba = ColorRgba::rgb(56, 189, 248);

/// Subtle highlight color for `MIRROR_RTL` captions on directional icons.
const MIRROR_CAPTION_COLOR: ColorRgba = ColorRgba::rgb(56, 189, 248);

/// Root interactive `view!` component for the standalone `nativeview-icons` showcase.
#[component]
pub fn ShowcaseApp() -> impl View {
    let pack = Arc::new(ShowcasePack::build().expect("valid static showcase NVIP icon pack"));
    provide_icon_registry(pack.registry());

    let query = LocalSignal::new(String::new());
    let query_gen = LocalSignal::new(1u32);
    let direction = LocalSignal::new(LayoutDirection::Ltr);
    let size = LocalSignal::new(ShowcaseSize::Px24);
    let swatch = LocalSignal::new(ShowcaseSwatch::Cyan);

    let bump_query_gen = move || {
        query_gen.set(query_gen.peek().wrapping_add(1).max(1));
    };

    let size_buttons: Vec<AnyView> = ShowcaseSize::ALL
        .into_iter()
        .map(|preset| {
            AnyView::new(view! {
                Button(
                    test_id: preset.test_id(),
                    size: ButtonSize::Sm,
                    variant: move || {
                        if size.get() == preset {
                            ButtonVariant::Primary
                        } else {
                            ButtonVariant::Outline
                        }
                    },
                    on_press: move |()| size.set(preset),
                ) {
                    Text(preset.label())
                }
            })
        })
        .collect();

    let swatch_buttons: Vec<AnyView> = ShowcaseSwatch::ALL
        .into_iter()
        .map(|item| {
            AnyView::new(view! {
                Button(
                    test_id: item.test_id(),
                    size: ButtonSize::Sm,
                    variant: move || {
                        if swatch.get() == item {
                            ButtonVariant::Primary
                        } else {
                            ButtonVariant::Outline
                        }
                    },
                    on_press: move |()| swatch.set(item),
                ) {
                    Node(
                        style: TypedStyle::row()
                            .align_items(FlexAlign::Center)
                            .gap(6.0),
                    ) {
                        Node(
                            style: TypedStyle::new()
                                .width_px(8.0)
                                .height_px(8.0)
                                .radius(4.0)
                                .bg(item.rgba()),
                        )
                        Text(item.label())
                    }
                }
            })
        })
        .collect();

    let icon_cards: Vec<AnyView> = CATALOG
        .into_iter()
        .map(|item| {
            let mirror_tag = if item.mirror_rtl() {
                "MIRROR_RTL"
            } else {
                "FIXED"
            };
            AnyView::new(Show::new(
                move || matches_query(item.name, &query.get()),
                move || {
                    view! {
                        Node(
                            test_id: item.card_test_id,
                            style: move || {
                                let t = use_theme();
                                TypedStyle::col()
                                    .width_px(174.0)
                                    .height_px(116.0)
                                    .align_items(FlexAlign::Center)
                                    .justify_content(FlexJustify::Center)
                                    .gap(7.0)
                                    .padding(10.0)
                                    .radius(10.0)
                                    .bg(t.surface.raised)
                                    .border(1.0, t.border.default)
                            },
                        ) {
                            Node(
                                style: TypedStyle::new()
                                    .flex_row()
                                    .width_px(48.0)
                                    .height_px(48.0)
                                    .align_items(FlexAlign::Center)
                                    .justify_content(FlexJustify::Center)
                                    .radius(8.0)
                                    .bg(ICON_WELL_BG),
                            ) {
                                Icon(
                                    icon: IconSource::from(item.full_id),
                                    size: move || size.get().icon_size(),
                                    tint: move || swatch.get().rgba(),
                                    label: item.label,
                                    test_id: item.svg_test_id,
                                )
                            }
                            Text(
                                item.name,
                                style: move || {
                                    TypedStyle::new()
                                        .font_size(12.0)
                                        .font_weight(600)
                                        .color(use_theme().text.primary)
                                },
                            )
                            Text(
                                mirror_tag,
                                style: move || {
                                    let c = if item.mirror_rtl() {
                                        MIRROR_CAPTION_COLOR
                                    } else {
                                        use_theme().text.tertiary
                                    };
                                    TypedStyle::new()
                                        .font_size(10.0)
                                        .font_weight(600)
                                        .color(c)
                                },
                            )
                        }
                    }
                },
            ))
        })
        .collect();

    let pack_for_empty = Arc::clone(&pack);
    let pack_for_telemetry_bytes = Arc::clone(&pack);
    let pack_for_telemetry_suggest = Arc::clone(&pack);
    let pack_bytes_badge = format!("NVIP v1 · {} B", pack.byte_len());
    let pack_resolved_total = pack.resolved_count();

    let empty_state = Show::new(
        move || matching_icon_count(&query.get()) == 0,
        move || {
            let pack_s0 = Arc::clone(&pack_for_empty);
            let pack_s0_label = Arc::clone(&pack_for_empty);
            let pack_s0_click = Arc::clone(&pack_for_empty);
            let pack_s1 = Arc::clone(&pack_for_empty);
            let pack_s1_label = Arc::clone(&pack_for_empty);
            let pack_s1_click = Arc::clone(&pack_for_empty);
            view! {
                Node(
                    test_id: "empty-suggestions-card",
                    style: move || {
                        let t = use_theme();
                        TypedStyle::col()
                            .width_pct(100.0)
                            .padding(18.0)
                            .gap(10.0)
                            .radius(10.0)
                            .bg(t.surface.raised)
                            .border(1.0, t.border.default)
                    },
                ) {
                    Text(
                        move || format!("No exact icon match for \"{}\"", query.get().trim()),
                        style: move || {
                            TypedStyle::new()
                                .font_size(13.0)
                                .font_weight(600)
                                .color(use_theme().text.primary)
                        },
                    )
                    Node(
                        style: TypedStyle::row()
                            .align_items(FlexAlign::Center)
                            .flex_wrap(FlexWrap::Wrap)
                            .gap(8.0),
                    ) {
                        Text(
                            "Did you mean:",
                            style: move || {
                                TypedStyle::new()
                                    .font_size(12.0)
                                    .color(use_theme().text.secondary)
                            },
                        )
                        Node(
                            style: TypedStyle::row()
                                .align_items(FlexAlign::Center)
                                .gap(6.0),
                        ) {
                            {Show::new(
                                move || !pack_s0.suggest(&query.get(), 2).is_empty(),
                                move || {
                                    let pack_lbl = Arc::clone(&pack_s0_label);
                                    let pack_clk = Arc::clone(&pack_s0_click);
                                    view! {
                                        Button(
                                            test_id: "suggestion-btn-0",
                                            size: ButtonSize::Sm,
                                            variant: ButtonVariant::Primary,
                                            on_press: move |()| {
                                                if let Some(first) = pack_clk.suggest(&query.peek(), 2).into_iter().next() {
                                                    query.set(first);
                                                    bump_query_gen();
                                                }
                                            },
                                        ) {
                                            Text(move || {
                                                pack_lbl
                                                    .suggest(&query.get(), 2)
                                                    .into_iter()
                                                    .next()
                                                    .unwrap_or_default()
                                            })
                                        }
                                    }
                                },
                            )}
                            {Show::new(
                                move || pack_s1.suggest(&query.get(), 2).len() >= 2,
                                move || {
                                    let pack_lbl = Arc::clone(&pack_s1_label);
                                    let pack_clk = Arc::clone(&pack_s1_click);
                                    view! {
                                        Button(
                                            test_id: "suggestion-btn-1",
                                            size: ButtonSize::Sm,
                                            variant: ButtonVariant::Secondary,
                                            on_press: move |()| {
                                                if let Some(second) = pack_clk.suggest(&query.peek(), 2).into_iter().nth(1) {
                                                    query.set(second);
                                                    bump_query_gen();
                                                }
                                            },
                                        ) {
                                            Text(move || {
                                                pack_lbl
                                                    .suggest(&query.get(), 2)
                                                    .into_iter()
                                                    .nth(1)
                                                    .unwrap_or_default()
                                            })
                                        }
                                    }
                                },
                            )}
                        }
                    }
                }
            }
        },
    );

    let theme = ThemeConfig::new(AppBrand::Default).resolve(Appearance::DARK);

    view! {
        ThemeProvider(theme: theme) {
            Node(
                test_id: "icons-showcase-root",
                style: move || {
                    let t = use_theme();
                    TypedStyle::col()
                        .width_pct(100.0)
                        .height_pct(100.0)
                        .padding(16.0)
                        .gap(12.0)
                        .bg(t.surface.base)
                        .color(t.text.primary)
                },
            ) {
                // Header
                Node(
                    style: TypedStyle::row()
                        .width_pct(100.0)
                        .justify_content(FlexJustify::SpaceBetween)
                        .align_items(FlexAlign::Center)
                        .flex_wrap(FlexWrap::Wrap)
                        .gap(8.0),
                ) {
                    Node(style: TypedStyle::col().gap(2.0)) {
                        Text(
                            "NativeView Icons Showcase",
                            test_id: "showcase-title",
                            style: move || {
                                TypedStyle::new()
                                    .font_size(18.0)
                                    .font_weight(700)
                                    .color(use_theme().text.primary)
                            },
                        )
                        Text(
                            "NVIP v1 binary pack · IconRegistry · nv.svg RTL mirroring & fuzzy search",
                            style: move || {
                                TypedStyle::new()
                                    .font_size(12.0)
                                    .color(use_theme().text.secondary)
                            },
                        )
                    }
                    Node(
                        style: TypedStyle::row()
                            .align_items(FlexAlign::Center)
                            .gap(6.0),
                    ) {
                        Badge(
                            test_id: "badge-pack",
                            variant: BadgeVariant::Accent,
                            label: pack_bytes_badge,
                        )
                        Badge(
                            test_id: "badge-dir",
                            variant: BadgeVariant::Neutral,
                            label: move || {
                                if direction.get() == LayoutDirection::Rtl {
                                    "Dir: RTL"
                                } else {
                                    "Dir: LTR"
                                }
                            },
                        )
                    }
                }

                // Controls & search panel
                Node(
                    style: move || {
                        let t = use_theme();
                        TypedStyle::col()
                            .width_pct(100.0)
                            .padding(12.0)
                            .gap(10.0)
                            .radius(10.0)
                            .bg(t.surface.raised)
                            .border(1.0, t.border.default)
                    },
                ) {
                    // Search bar row
                    Node(
                        style: TypedStyle::row()
                            .width_pct(100.0)
                            .align_items(FlexAlign::Center)
                            .gap(8.0),
                    ) {
                        NativeTextInput(
                            test_id: "icon-search-input",
                            accessibility_label: "Filter icons or test fuzzy suggestions",
                            value: move || query.get(),
                            value_gen: move || query_gen.get(),
                            placeholder: "Filter icons (try a typo like 'serch')...",
                            nv_style: TypedStyle::new()
                                .flex_grow(1.0)
                                .height_px(36.0)
                                .padding_xy(10.0, 8.0)
                                .radius(8.0)
                                .font_size(13.0)
                                .bg(ICON_WELL_BG)
                                .color(ColorRgba::rgb(248, 250, 252))
                                .border(1.0, SEARCH_BORDER),
                            on_change: move |next: String| query.set(next),
                        )
                        Button(
                            test_id: "search-clear-btn",
                            size: ButtonSize::Sm,
                            variant: ButtonVariant::Secondary,
                            on_press: move |()| {
                                query.set(String::new());
                                bump_query_gen();
                            },
                        ) {
                            Text("Clear")
                        }
                    }

                    // Direction, Size, and Color Swatches row
                    Node(
                        style: TypedStyle::row()
                            .width_pct(100.0)
                            .justify_content(FlexJustify::SpaceBetween)
                            .align_items(FlexAlign::Center)
                            .flex_wrap(FlexWrap::Wrap)
                            .gap(8.0),
                    ) {
                        Node(
                            style: TypedStyle::row()
                                .align_items(FlexAlign::Center)
                                .gap(6.0),
                        ) {
                            Button(
                                test_id: "dir-btn-ltr",
                                size: ButtonSize::Sm,
                                variant: move || {
                                    if direction.get() == LayoutDirection::Ltr {
                                        ButtonVariant::Primary
                                    } else {
                                        ButtonVariant::Outline
                                    }
                                },
                                on_press: move |()| direction.set(LayoutDirection::Ltr),
                            ) {
                                Text("LTR")
                            }
                            Button(
                                test_id: "dir-btn-rtl",
                                size: ButtonSize::Sm,
                                variant: move || {
                                    if direction.get() == LayoutDirection::Rtl {
                                        ButtonVariant::Primary
                                    } else {
                                        ButtonVariant::Outline
                                    }
                                },
                                on_press: move |()| direction.set(LayoutDirection::Rtl),
                            ) {
                                Text("RTL")
                            }
                        }

                        Node(
                            style: TypedStyle::row()
                                .align_items(FlexAlign::Center)
                                .gap(6.0),
                        ) {
                            {size_buttons}
                        }

                        Node(
                            style: TypedStyle::row()
                                .align_items(FlexAlign::Center)
                                .flex_wrap(FlexWrap::Wrap)
                                .gap(6.0),
                        ) {
                            {swatch_buttons}
                        }
                    }
                }

                // Icon grid (sets LayoutDirection so MIRROR_RTL icons flip in RTL while
                // non-directional icons remain unmirrored)
                Node(
                    test_id: "icon-grid",
                    style: move || {
                        TypedStyle::row()
                            .width_pct(100.0)
                            .flex_wrap(FlexWrap::Wrap)
                            .gap(10.0)
                            .direction(direction.get())
                    },
                ) {
                    {icon_cards}
                    {empty_state}
                }

                // Live telemetry strip
                Node(
                    test_id: "telemetry-strip",
                    style: move || {
                        let t = use_theme();
                        TypedStyle::row()
                            .width_pct(100.0)
                            .justify_content(FlexJustify::SpaceBetween)
                            .align_items(FlexAlign::Center)
                            .flex_wrap(FlexWrap::Wrap)
                            .padding_xy(14.0, 10.0)
                            .gap(12.0)
                            .radius(10.0)
                            .bg(t.surface.raised)
                            .border(1.0, t.border.default)
                    },
                ) {
                    Text(
                        format!(
                            "NVIP Pack: {} B · XXH64 {:08x}",
                            pack_for_telemetry_bytes.byte_len(),
                            pack_for_telemetry_bytes.pack_hash() as u32
                        ),
                        test_id: "telemetry-pack-bytes",
                        style: move || {
                            TypedStyle::new()
                                .font_size(12.0)
                                .font_weight(600)
                                .color(use_theme().text.primary)
                        },
                    )
                    Text(
                        move || {
                            format!(
                                "Resolved: {} / {}",
                                matching_icon_count(&query.get()),
                                pack_resolved_total
                            )
                        },
                        test_id: "telemetry-resolved",
                        style: move || {
                            TypedStyle::new()
                                .font_size(12.0)
                                .color(use_theme().text.secondary)
                        },
                    )
                    Text(
                        move || {
                            if direction.get() == LayoutDirection::Rtl {
                                "Direction: RTL"
                            } else {
                                "Direction: LTR"
                            }
                        },
                        test_id: "telemetry-dir",
                        style: move || {
                            TypedStyle::new()
                                .font_size(12.0)
                                .color(use_theme().text.secondary)
                        },
                    )
                    Text(
                        move || {
                            let suggestions = pack_for_telemetry_suggest.suggest(&query.get(), 2);
                            if suggestions.is_empty() {
                                "Suggestions: —".to_owned()
                            } else {
                                format!("Suggestions: {}", suggestions.join(", "))
                            }
                        },
                        test_id: "telemetry-suggestions",
                        style: move || {
                            TypedStyle::new()
                                .font_size(12.0)
                                .color(use_theme().text.primary)
                        },
                    )
                }
            }
        }
    }
}
