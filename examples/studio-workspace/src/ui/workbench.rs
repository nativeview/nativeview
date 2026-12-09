//! Multi-Viewport Meta Workbench view (`ActiveView::Workbench`) built on shared `nativeview-ui`
//! components (`Card`, `TabsRoot`, `TabList`, `TabTrigger`, `Button`, `Badge`).
//!
//! Renders a synchronized live Multi-Viewport preview grid (**Desktop `1280x800`**,
//! **Tablet `820x1180`**, **Mobile `390x844`**) reflecting live Studio design tokens, layout
//! engine, and issue/doc counts, alongside 9 live **Connected Host Surfaces** cards.
//!
//! Subscribes to the `workbench`, `style`, and `sync` domains.

use nativeview_style::{cn, tw, TypedStyle};
use nativeview_ui::{
    Badge, BadgeVariant, Button, ButtonSize, ButtonVariant, Card, CardVariant, TabList, TabTrigger,
    TabsRoot,
};
use nativeview_view::{AnyView, Node, Prop, Show, View, component, view};

use crate::state::{HOST_SURFACES, HostSurfaceSpec, SyncTelemetryState, WorkbenchPreset};
use crate::theme::badge_min_w;
use crate::ui::store::{StudioStore, use_studio};
use crate::ui::style::{
    data_attrs_effect, pressable_mod, scroll_mod, studio_control_class, use_studio_style,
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
        AnyView::new(view! {
            Node(class: "w-[28px] shrink-0 flex-col gap-[3px] p-[3px] bg-surface rounded-sm") {
                Node(class: "w-full h-1.5 bg-primary rounded-[2px]") {}
                Node(class: "w-full h-1.5 bg-subtle rounded-[2px]") {}
                Node(class: "w-full h-1.5 bg-subtle rounded-[2px]") {}
            }
        })
    } else {
        AnyView::new(())
    };

    let right_col = if columns >= 3 {
        AnyView::new(view! {
            Node(class: "w-[26px] shrink-0 flex-col gap-[3px] p-[3px] bg-sunken rounded-sm border border-border") {
                Node(class: "w-full h-2 bg-accent rounded-[2px] border border-accent-foreground") {}
                Node(class: "w-full h-2 bg-subtle rounded-[2px]") {}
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
            class: "flex-1 bg-surface border border-border",
            nv_style: move || {
                let s = use_studio_style();
                let mut st = TypedStyle::new().radius(s.m.card_radius.min(14) as f32);
                st.merge(&s.xray_card());
                st
            },
        ) {
            {Show::new(
                move || store.workbench.with(|w| w.state.show_device_chrome),
                move || {
                    view! {
                        Node(class: "w-full shrink-0 flex-row justify-between items-center") {
                            Text(title, class: "text-[10px] text-foreground")
                            Badge(
                                label: dims,
                                variant: BadgeVariant::Neutral,
                                class: cn((tw!("min-h-4 shrink-0 px-[3px]"), studio_control_class(true, true))),
                                nv_style: move || {
                                    let mut st = TypedStyle::new().min_width_px(badge_min_w(dims) as f32);
                                    st.merge(&use_studio_style().xray_control());
                                    st
                                },
                            )
                        }
                    }
                },
            )}
            Node(
                class: "w-full shrink-0 flex-col p-1.5 gap-[5px] bg-background rounded-md border border-accent-foreground",
                style: move || use_studio_style().xray_control(),
            ) {
                Node(class: "w-full shrink-0 flex-row justify-between items-center h-[18px] px-[5px] bg-surface rounded-sm") {
                    Text("AETHER", class: "text-[9px] text-accent-foreground")
                    Text(layout_tag, class: "text-[8px] text-muted-foreground")
                }
                Node(class: "w-full shrink-0 flex-row gap-1") {
                    {left_col}
                    Node(class: "flex-1 flex-col gap-[3px] p-1 bg-card rounded-full border border-border") {
                        Text(
                            move || {
                                store.workbench.with(|w| {
                                    let p = w.preview();
                                    format!("{} | {}", p.top_task_key, p.active_doc_slug)
                                })
                            },
                            class: "text-[9px] text-foreground",
                        )
                        Text(
                            move || {
                                store.workbench.with(|w| {
                                    let p = w.preview();
                                    format!("{} issues | {} docs", p.issue_count, p.doc_count)
                                })
                            },
                            class: "text-[8px] text-muted-foreground",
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
                            class: "text-[8px] text-accent-foreground",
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
            class: move || {
                let is_sel = store.workbench.with(|w| w.state.selected_host_slug == slug);
                cn((
                    tw!("flex-1 flex-col p-[7px] gap-[3px] rounded-md border"),
                    if is_sel {
                        tw!("bg-sunken border-accent-foreground")
                    } else {
                        tw!("bg-card border-border")
                    },
                ))
            },
            style: move || use_studio_style().xray_control(),
            on_press: move |_| store.update(|st| st.select_workbench_host(slug)),
        ) {
            Node(class: "w-full flex-row justify-between items-center") {
                Text(spec.name, class: "text-[10px] text-foreground")
                Badge(
                    label: "LIVE",
                    variant: BadgeVariant::Success,
                    class: "min-w-[34px] min-h-[15px] shrink-0 px-0.5 rounded-sm",
                )
            }
            Text(spec.pipeline, class: "text-[9px] text-muted-foreground")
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
                class: "text-[9px] text-muted-foreground",
            )
        }
    }
}

fn hosts_grid_rows(store: StudioStore, chunk_size: usize) -> impl View {
    let mut grid = Node::new()
        .test_id("wb-hosts-grid")
        .class(tw!("w-full shrink-0 flex-col gap-1.5"));
    for chunk in HOST_SURFACES.chunks(chunk_size) {
        let mut row = Node::new().class(tw!("w-full shrink-0 flex-row gap-1.5"));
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
                class: move || {
                    let active = store.workbench.with(|w| w.state.preset == p);
                    cn((
                        tw!("flex-1 h-6 px-0.5"),
                        studio_control_class(active, true),
                    ))
                },
                nv_style: move || use_studio_style().xray_control(),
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
                class: "w-full shrink-0 p-2 gap-[5px] bg-surface rounded-md border border-border",
                nv_style: move || use_studio_style().xray_card(),
            ) {
                Node(
                    class: "w-full shrink-0 flex-row gap-1 items-center",
                    style: move || use_studio_style().xray_row(),
                ) {
                    Node(class: "flex-1") {
                        TabsRoot(
                            value: move || Some(store.workbench.with(|w| w.state.preset.as_str())),
                            id_prefix: "wb-preset",
                            class: "w-full gap-0",
                            on_change: move |next: String| {
                                let p = parse_preset(&next);
                                store.update(|st| st.set_workbench_preset(p));
                            },
                        ) {
                            TabList(
                                accessibility_label: "Workbench viewport preset",
                                class: "w-full flex-row gap-1 p-0 bg-transparent border-0 rounded-none",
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
                        class: move || {
                            let show = store.workbench.with(|w| w.state.show_device_chrome);
                            cn((
                                tw!("w-[56px] h-6 min-h-6 shrink-0 px-0.5"),
                                studio_control_class(show, true),
                            ))
                        },
                        nv_style: move || use_studio_style().xray_control(),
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
                    class: "text-[10px] text-muted-foreground",
                )
            }
        },
        view! {
            Node(
                with: scroll_mod(),
                class: "w-full flex-1 flex-col gap-2",
                style: move || use_studio_style().xray_row(),
            ) {
                Node(
                    test_id: "wb-viewport-grid",
                    with: viewport_attrs,
                    class: move || {
                        cn((
                            tw!("w-full shrink-0 gap-1.5"),
                            if is_mobile.get() {
                                tw!("flex-col")
                            } else {
                                tw!("flex-row")
                            },
                        ))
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
                    class: "w-full shrink-0 flex-row justify-between items-center p-[7px] gap-1.5 bg-surface rounded-md border border-border",
                    nv_style: move || use_studio_style().xray_card(),
                ) {
                    Node(class: "flex-1 flex-col gap-0.5") {
                        Text("CONNECTED HOST SURFACES (9)", class: "text-[10px] text-foreground uppercase")
                        Text(
                            move || store.sync.with(|sy| telemetry_summary(&sy.telemetry)),
                            class: "text-[9px] text-accent-foreground",
                        )
                    }
                    Button(
                        variant: ButtonVariant::Secondary,
                        size: ButtonSize::Sm,
                        test_id: "wb-sync-cycle",
                        class: cn((tw!("min-h-[22px] shrink-0 px-1"), studio_control_class(true, true))),
                        nv_style: move || {
                            let lbl = store.sync.with(|sy| sy.telemetry.transport.label());
                            let mut st = TypedStyle::new().min_width_px(badge_min_w(lbl) as f32);
                            st.merge(&use_studio_style().xray_control());
                            st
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
