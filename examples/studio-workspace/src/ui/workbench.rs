//! Multi-Viewport Meta Workbench view (`ActiveView::Workbench`) built on shared `nativeview-ui`
//! components (`Card`, `TabsRoot`, `TabList`, `TabTrigger`, `Button`, `Badge`).
//!
//! Renders a synchronized live Multi-Viewport preview grid (**Desktop `1280x800`**,
//! **Tablet `820x1180`**, **Mobile `390x844`**) reflecting live Studio design tokens, layout
//! engine, and issue/doc counts, alongside 9 live **Connected Host Surfaces** cards.
//!
//! Subscribes to the `workbench`, `style`, and `sync` domains.

use nativeview_abi::{ColorRgba, FlexAlign, FlexDirection, FlexJustify};
use nativeview_style::TypedStyle;
use nativeview_ui::{
    Badge, BadgeVariant, Button, ButtonSize, ButtonVariant, Card, CardVariant, TabList, TabTrigger,
    TabsRoot,
};
use nativeview_view::{AnyView, Node, Prop, Show, View, component, view};

use crate::state::{HOST_SURFACES, HostSurfaceSpec, SyncTelemetryState, WorkbenchPreset};
use crate::theme::badge_min_w;
use crate::ui::store::{StudioStore, use_studio};
use crate::ui::style::{
    StudioStyleExt, badge_dims, data_attrs_effect, fixed_dims, min_w_dims, pressable_mod,
    row_between, scroll_mod, text_style, use_studio_style,
};

fn format_tenths_ms(tenths: u32) -> String {
    format!("{}.{}ms", tenths / 10, tenths % 10)
}

fn parse_preset(val: &str) -> WorkbenchPreset {
    match val {
        "desktop" => WorkbenchPreset::Desktop,
        "tablet" => WorkbenchPreset::Tablet,
        "mobile" => WorkbenchPreset::Mobile,
        _ => WorkbenchPreset::All,
    }
}

fn telemetry_summary(t: &SyncTelemetryState) -> String {
    format!(
        "{} | {} peers | {} | {} | RTT {}",
        t.transport.label(),
        t.connected_peers,
        t.format_kbps(),
        t.format_compression(),
        t.format_rtt()
    )
}

/// One miniature live viewport of the workspace.
#[component]
fn PreviewFrame(
    test_id: &'static str,
    title: &'static str,
    dims: &'static str,
    layout_tag: &'static str,
    columns: u8,
) -> impl View {
    let store = use_studio();

    let left_col = if columns >= 2 {
        let bar_style = move || {
            TypedStyle::new()
                .width_pct(100.0)
                .height_px(6.0)
                .bg(use_studio_style().t.surface.subtle)
                .radius(2.0)
        };
        AnyView::new(view! {
            Node(
                style: move || {
                    let s = use_studio_style();
                    TypedStyle::new()
                        .width_px(28.0)
                        .flex_shrink(0.0)
                        .flex_col()
                        .gap(3.0)
                        .padding(3.0)
                        .bg(s.t.surface.base)
                        .radius(s.t.radius.sm)
                },
            ) {
                Node(
                    style: move || {
                        TypedStyle::new()
                            .width_pct(100.0)
                            .height_px(6.0)
                            .bg(use_studio_style().t.status.accent.solid)
                            .radius(2.0)
                    },
                ) {}
                Node(style: bar_style) {}
                Node(style: bar_style) {}
            }
        })
    } else {
        AnyView::new(())
    };

    let right_col = if columns >= 3 {
        AnyView::new(view! {
            Node(
                style: move || {
                    let s = use_studio_style();
                    TypedStyle::new()
                        .width_px(26.0)
                        .flex_shrink(0.0)
                        .flex_col()
                        .gap(3.0)
                        .padding(3.0)
                        .bg(s.t.surface.sunken)
                        .radius(s.t.radius.sm)
                        .border(1.0, s.t.border.default)
                },
            ) {
                Node(
                    style: move || {
                        let s = use_studio_style();
                        TypedStyle::new()
                            .width_pct(100.0)
                            .height_px(8.0)
                            .bg(s.t.status.accent.subtle)
                            .radius(2.0)
                            .border(1.0, s.t.status.accent.border)
                    },
                ) {}
                Node(
                    style: move || {
                        TypedStyle::new()
                            .width_pct(100.0)
                            .height_px(8.0)
                            .bg(use_studio_style().t.surface.subtle)
                            .radius(2.0)
                    },
                ) {}
            }
        })
    } else {
        AnyView::new(())
    };

    view! {
        Card(
            variant: CardVariant::Outlined,
            test_id: test_id,
            padding: move || if use_studio_style().m.card_pad <= 8 { 5.0 } else { 7.0 },
            gap: 5.0,
            nv_style: move || {
                let s = use_studio_style();
                let preview_radius = s.m.card_radius.min(14) as f32;
                let inner_pad = if s.m.card_pad <= 8 { 5.0 } else { 7.0 };
                TypedStyle::new()
                    .flex_1()
                    .padding(inner_pad)
                    .gap(5.0)
                    .bg(s.t.surface.base)
                    .radius(preview_radius)
                    .outline(s.card())
            },
        ) {
            {Show::new(
                move || store.workbench.with(|w| w.state.show_device_chrome),
                move || {
                    view! {
                        Node(style: row_between()) {
                            Text(
                                title,
                                style: move || text_style(use_studio_style().t.text.primary, 10.0),
                            )
                            Badge(
                                label: dims,
                                variant: BadgeVariant::Neutral,
                                nv_style: move || {
                                    let s = use_studio_style();
                                    s.compact_control(
                                        badge_dims(badge_min_w(dims) as f32, 16.0),
                                        3,
                                        s.m.pill_radius,
                                        Some(true),
                                    )
                                },
                            )
                        }
                    }
                },
            )}
            Node(
                style: move || {
                    let s = use_studio_style();
                    TypedStyle::new()
                        .width_pct(100.0)
                        .flex_shrink(0.0)
                        .flex_col()
                        .padding(6.0)
                        .gap(5.0)
                        .bg(s.t.surface.canvas)
                        .radius(s.m.button_radius as f32)
                        .outline(s.control(true))
                },
            ) {
                Node(
                    style: move || {
                        let s = use_studio_style();
                        row_between()
                            .height_px(18.0)
                            .padding_x(5.0)
                            .bg(s.t.surface.base)
                            .radius(s.t.radius.sm)
                    },
                ) {
                    Text(
                        "AETHER",
                        style: move || text_style(use_studio_style().t.text.link, 9.0),
                    )
                    Text(
                        layout_tag,
                        style: move || text_style(use_studio_style().t.text.tertiary, 8.0),
                    )
                }
                Node(
                    style: TypedStyle::new()
                        .width_pct(100.0)
                        .flex_shrink(0.0)
                        .flex_row()
                        .gap(4.0),
                ) {
                    {left_col}
                    Node(
                        style: move || {
                            let s = use_studio_style();
                            TypedStyle::new()
                                .flex_1()
                                .flex_col()
                                .gap(3.0)
                                .padding(4.0)
                                .bg(s.t.surface.raised)
                                .radius(s.m.pill_radius as f32)
                                .border(1.0, s.t.border.default)
                        },
                    ) {
                        Text(
                            move || {
                                store.workbench.with(|w| {
                                    let p = w.preview();
                                    format!("{} | {}", p.top_task_key, p.active_doc_slug)
                                })
                            },
                            style: move || text_style(use_studio_style().t.text.primary, 9.0),
                        )
                        Text(
                            move || {
                                store.workbench.with(|w| {
                                    let p = w.preview();
                                    format!("{} issues | {} docs", p.issue_count, p.doc_count)
                                })
                            },
                            style: move || text_style(use_studio_style().t.text.secondary, 8.0),
                        )
                        Text(
                            move || {
                                store.style.with(|st| {
                                    let c = &st.config;
                                    format!(
                                        "{} | {}px | {}",
                                        c.accent.label(),
                                        c.radius.px(),
                                        c.layout_engine.label()
                                    )
                                })
                            },
                            style: move || text_style(use_studio_style().t.text.link, 8.0),
                        )
                    }
                    {right_col}
                }
            }
        }
    }
}

fn host_card(store: StudioStore, spec: &'static HostSurfaceSpec) -> impl View {
    let slug = spec.slug;
    let rtt_offset = spec.rtt_offset_tenths;
    view! {
        Node(
            test_id: format!("wb-host-{slug}"),
            with: pressable_mod(),
            style: move || {
                let s = use_studio_style();
                let is_sel = store.workbench.with(|w| w.state.selected_host_slug == slug);
                let bg = if is_sel {
                    s.t.surface.sunken
                } else {
                    s.t.surface.raised
                };
                TypedStyle::new()
                    .flex_1()
                    .flex_col()
                    .padding(7.0)
                    .gap(3.0)
                    .bg(bg)
                    .radius(s.m.button_radius as f32)
                    .outline(s.control(is_sel))
            },
            on_press: move |_| store.update(|st| st.select_workbench_host(slug)),
        ) {
            Node(
                style: TypedStyle::new()
                    .width_pct(100.0)
                    .flex_row()
                    .justify_content(FlexJustify::SpaceBetween)
                    .align_items(FlexAlign::Center),
            ) {
                Text(
                    spec.name,
                    style: move || text_style(use_studio_style().t.text.primary, 10.0),
                )
                Badge(
                    label: "LIVE",
                    variant: BadgeVariant::Success,
                    nv_style: move || {
                        let s = use_studio_style();
                        s.compact_control(
                            badge_dims(34.0, 15.0),
                            2,
                            s.t.radius.sm as u32,
                            None,
                        )
                    },
                )
            }
            Text(
                spec.pipeline,
                style: move || text_style(use_studio_style().t.text.tertiary, 9.0),
            )
            Text(
                move || {
                    store.sync.with(|sy| {
                        let t = &sy.telemetry;
                        let rtt = if t.rtt_ms_tenths == 0 {
                            0
                        } else {
                            t.rtt_ms_tenths + rtt_offset
                        };
                        format!(
                            "{} | {} | {}",
                            t.format_kbps(),
                            t.format_compression(),
                            format_tenths_ms(rtt)
                        )
                    })
                },
                style: move || text_style(use_studio_style().t.text.secondary, 9.0),
            )
        }
    }
}

fn hosts_grid_rows(store: StudioStore, chunk_size: usize) -> impl View {
    let mut grid = Node::new()
        .test_id("wb-hosts-grid")
        .style(TypedStyle::new().width_pct(100.0).flex_shrink(0.0).flex_col().gap(6.0));
    for chunk in HOST_SURFACES.chunks(chunk_size) {
        let mut row = Node::new()
            .style(TypedStyle::new().width_pct(100.0).flex_shrink(0.0).flex_row().gap(6.0));
        for spec in chunk {
            row = row.child(host_card(store, spec));
        }
        grid = grid.child(row);
    }
    grid
}

#[component]
pub(crate) fn WorkbenchView(is_mobile: Prop<bool>) -> impl View {
    let store = use_studio();
    let is_mobile = is_mobile.into_copy();

    let preset_tab = move |p: WorkbenchPreset, tid: &'static str, lbl: &'static str| {
        view! {
            TabTrigger(
                value: p.as_str(),
                test_id: tid,
                nv_style: move || {
                    let s = use_studio_style();
                    let active = store.workbench.with(|w| w.state.preset == p);
                    s.compact_control(
                        TypedStyle::new().flex_1().height_px(24.0),
                        2,
                        s.m.pill_radius,
                        Some(active),
                    )
                },
            ) {
                {lbl}
            }
        }
    };

    let viewport_attrs = data_attrs_effect(move || {
        let preset = store.workbench.with(|w| w.state.preset.as_str());
        [("workbench-preset", preset.to_owned())]
    });

    (
        view! {
            Card(
                variant: CardVariant::Outlined,
                test_id: "wb-controls",
                padding: 8.0,
                gap: 5.0,
                nv_style: move || {
                    let s = use_studio_style();
                    s.card_surface(8, 5, s.t.surface.base, s.m.button_radius)
                },
            ) {
                Node(
                    style: move || {
                        let s = use_studio_style();
                        TypedStyle::new()
                            .width_pct(100.0)
                            .flex_shrink(0.0)
                            .flex_row()
                            .gap(4.0)
                            .align_items(FlexAlign::Center)
                            .outline(s.row())
                    },
                ) {
                    Node(style: TypedStyle::new().flex_1()) {
                        TabsRoot(
                            value: move || Some(store.workbench.with(|w| w.state.preset.as_str())),
                            id_prefix: "wb-preset",
                            nv_style: TypedStyle::new().width_pct(100.0).gap(0.0),
                            on_change: move |next: String| {
                                let p = parse_preset(&next);
                                store.update(|st| st.set_workbench_preset(p));
                            },
                        ) {
                            TabList(
                                accessibility_label: "Workbench viewport preset",
                                nv_style: TypedStyle::new()
                                    .width_pct(100.0)
                                    .flex_row()
                                    .gap(4.0)
                                    .padding(0.0)
                                    .bg(ColorRgba::TRANSPARENT)
                                    .border(0.0, ColorRgba::TRANSPARENT)
                                    .radius(0.0),
                            ) {
                                {preset_tab(WorkbenchPreset::All, "wb-preset-all", "All (3)")}
                                {preset_tab(
                                    WorkbenchPreset::Desktop,
                                    "wb-preset-desktop",
                                    "Desktop",
                                )}
                                {preset_tab(
                                    WorkbenchPreset::Tablet,
                                    "wb-preset-tablet",
                                    "Tablet",
                                )}
                                {preset_tab(
                                    WorkbenchPreset::Mobile,
                                    "wb-preset-mobile",
                                    "Mobile",
                                )}
                            }
                        }
                    }
                    Button(
                        variant: ButtonVariant::Secondary,
                        size: ButtonSize::Sm,
                        test_id: "wb-toggle-chrome",
                        nv_style: move || {
                            let s = use_studio_style();
                            let show = store.workbench.with(|w| w.state.show_device_chrome);
                            s.compact_control(
                                fixed_dims(56.0, 24.0),
                                2,
                                s.m.pill_radius,
                                Some(show),
                            )
                        },
                        on_press: move |()| store.update(|st| st.toggle_workbench_chrome()),
                    ) {
                        "Chrome"
                    }
                }
                Text(
                    move || {
                        let config = store.style.with(|s| s.config);
                        store.workbench.with(|w| {
                            let p = w.preview();
                            format!(
                                "{} | {}px | {} | {} | {} issues | {} docs",
                                config.accent.label(),
                                config.radius.px(),
                                config.density.label(),
                                config.layout_engine.label(),
                                p.issue_count,
                                p.doc_count
                            )
                        })
                    },
                    test_id: "wb-live-tokens",
                    style: move || text_style(use_studio_style().t.text.tertiary, 10.0),
                )
            }
        },
        view! {
            Node(
                with: scroll_mod(),
                style: move || {
                    let s = use_studio_style();
                    TypedStyle::new()
                        .width_pct(100.0)
                        .flex_1()
                        .flex_col()
                        .gap(s.m.list_gap as f32)
                        .outline(s.row())
                },
            ) {
                Node(
                    test_id: "wb-viewport-grid",
                    with: viewport_attrs,
                    style: move || {
                        TypedStyle::new()
                            .width_pct(100.0)
                            .flex_shrink(0.0)
                            .flex_direction(if is_mobile.get() {
                                FlexDirection::Column
                            } else {
                                FlexDirection::Row
                            })
                            .gap(6.0)
                    },
                ) {
                    {Show::new(
                        move || store.workbench.with(|w| w.state.preset.includes_desktop()),
                        || {
                            view! {
                                PreviewFrame(
                                    test_id: "wb-frame-desktop",
                                    title: "Desktop",
                                    dims: "1280x800",
                                    layout_tag: "3-col",
                                    columns: 3,
                                )
                            }
                        },
                    )}
                    {Show::new(
                        move || store.workbench.with(|w| w.state.preset.includes_tablet()),
                        || {
                            view! {
                                PreviewFrame(
                                    test_id: "wb-frame-tablet",
                                    title: "Tablet",
                                    dims: "820x1180",
                                    layout_tag: "2-col",
                                    columns: 2,
                                )
                            }
                        },
                    )}
                    {Show::new(
                        move || store.workbench.with(|w| w.state.preset.includes_mobile()),
                        || {
                            view! {
                                PreviewFrame(
                                    test_id: "wb-frame-mobile",
                                    title: "Mobile",
                                    dims: "390x844",
                                    layout_tag: "1-col",
                                    columns: 1,
                                )
                            }
                        },
                    )}
                }

                Card(
                    variant: CardVariant::Outlined,
                    test_id: "wb-telemetry-banner",
                    padding: 7.0,
                    gap: 6.0,
                    nv_style: move || {
                        let s = use_studio_style();
                        s.card_surface(7, 6, s.t.surface.base, s.m.button_radius)
                            .flex_row()
                            .justify_content(FlexJustify::SpaceBetween)
                            .align_items(FlexAlign::Center)
                    },
                ) {
                    Node(style: TypedStyle::new().flex_1().flex_col().gap(2.0)) {
                        Text(
                            "CONNECTED HOST SURFACES (9)",
                            style: move || text_style(use_studio_style().t.text.primary, 10.0),
                        )
                        Text(
                            move || store.sync.with(|sy| telemetry_summary(&sy.telemetry)),
                            style: move || text_style(use_studio_style().t.text.link, 9.0),
                        )
                    }
                    Button(
                        variant: ButtonVariant::Secondary,
                        size: ButtonSize::Sm,
                        test_id: "wb-sync-cycle",
                        nv_style: move || {
                            let s = use_studio_style();
                            let lbl = store.sync.with(|sy| sy.telemetry.transport.label());
                            s.compact_control(
                                min_w_dims(badge_min_w(lbl) as f32, 22.0),
                                4,
                                s.m.pill_radius,
                                Some(true),
                            )
                        },
                        on_press: move |()| store.update(|st| st.cycle_sync_transport()),
                    ) {
                        Text(move || store.sync.with(|sy| sy.telemetry.transport.label()))
                    }
                }

                {Show::new(
                    move || is_mobile.get(),
                    move || hosts_grid_rows(store, 1),
                )
                .fallback(move || hosts_grid_rows(store, 3))}
            }
        },
    )
}
