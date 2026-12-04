//! Interactive Hero Preview Card with live tabs (`view! Code` | `Live UI` | `Binary IR`).

use nativeview_abi::{ColorRgba, FlexAlign, FlexJustify};
use nativeview_docs::{DocsState, syntax_color, use_docs_state};
use nativeview_mdx::highlight_code;
use nativeview_reactive::{LocalSignal, Signal};
use nativeview_style::TypedStyle;
use nativeview_tables::media::MediaQuery;
use nativeview_tables::tables::{AriaRole, AriaTriState, FlexWrap, Overflow, TextAlign};
use nativeview_tables::{RowPatch, StylePatchExt};
use nativeview_ui::{accent_indicator, with_pressable_states, with_subtle_nav_states};
use nativeview_view::{component, AnyView, AriaProps, Match, Node, Text, View};

use crate::landing::PillBadge;

const HERO_VIEW_SAMPLE: &str = r#"#[component]
pub fn TelemetryCounter() -> impl View {
    let count = Signal::new(3i32);
    let host = LocalSignal::new("macOS AppKit");

    Node::new()
        .style(TypedStyle::new().gap(12.0).padding(16.0))
        .child(Text(move || format!("Count: {} · {}", count.get(), host.get())))
        .child(
            Node::new()
                .on_press(move |_| count.update(|c| *c += 1))
                .child(Text("+ Dispatch Frame")),
        )
}
// Exported via single C symbol: nv_get_interface(1..=6)"#;

fn render_code_panel(state: DocsState) -> AnyView {
    let highlighted = highlight_code(Some("rust"), HERO_VIEW_SAMPLE, &[]);
    let line_views: Vec<AnyView> = highlighted
        .into_iter()
        .map(|line| {
            let tok_views: Vec<AnyView> = line
                .tokens
                .into_iter()
                .map(|tok| {
                    let kind = tok.kind;
                    AnyView::new(Text(tok.text).style(move || {
                        let theme = state.theme();
                        TypedStyle::new()
                            .font_size(12.0)
                            .font_family(theme.typography.code.family.css())
                            .color(syntax_color(&theme.syntax, kind))
                    }))
                })
                .collect();
            AnyView::new(
                Node::new()
                    .style(
                        TypedStyle::new()
                            .width_pct(100.0)
                            .flex_row()
                            .align_items(FlexAlign::Center)
                            .gap(10.0),
                    )
                    .child(Text(line.line_no.to_string()).style(move || {
                        TypedStyle::new()
                            .min_width_px(18.0)
                            .font_size(11.0)
                            .font_family("monospace")
                            .color(state.theme().text.secondary)
                            .text_align(TextAlign::Right)
                    }))
                    .child(
                        Node::new()
                            .test_id("docs-code-tokens")
                            .style(TypedStyle::new().flex_row().flex_grow(1.0))
                            .children(tok_views),
                    ),
            )
        })
        .collect();
    AnyView::new(
        Node::new()
            .test_id("hero-panel-code")
            .style(TypedStyle::new().width_pct(100.0).flex_col().gap(3.0))
            .children(line_views),
    )
}

fn render_ir_panel(
    state: DocsState,
    counter: Signal<i32>,
    frame_seq: Signal<u32>,
    target_host: LocalSignal<&'static str>,
) -> AnyView {
    let seq_val = frame_seq.get();
    let count_val = counter.get();
    let host_label = target_host.get();
    let payload_text = format!("Count: {count_val} · {host_label}");
    let frame_bytes = 64 + payload_text.len() + 28;
    let count_hex = format!("{:02X}", (count_val & 0xff) as u8);
    let seq_hex = format!("{:04X}", seq_val);
    let mono = move |color_fn: fn(&nativeview_ui::Theme) -> ColorRgba| {
        move || {
            let theme = state.theme();
            TypedStyle::new()
                .font_size(12.0)
                .font_family(theme.typography.code.family.css())
                .color(color_fn(&theme))
        }
    };
    AnyView::new(
        Node::new()
            .test_id("hero-panel-ir")
            .style(TypedStyle::new().width_pct(100.0).flex_col().gap(10.0))
            .child(
                Node::new()
                    .style(
                        TypedStyle::new()
                            .flex_row()
                            .justify_content(FlexJustify::SpaceBetween)
                            .align_items(FlexAlign::Center)
                            .flex_wrap(FlexWrap::Wrap)
                            .gap(8.0),
                    )
                    .child(PillBadge::new(format!("NV02 Frame #{seq_val}")).accent(true))
                    .child(
                        Text(format!("{frame_bytes} B · Binary NV02")).style(move || {
                            let theme = state.theme();
                            TypedStyle::new()
                                .font_size(11.0)
                                .font_family(theme.typography.code.family.css())
                                .color(theme.status.success.text)
                        }),
                    ),
            )
            .child(
                Node::new()
                    .style(move || {
                        let theme = state.theme();
                        TypedStyle::new()
                            .width_pct(100.0)
                            .flex_col()
                            .gap(6.0)
                            .padding(12.0)
                            .radius(10.0)
                            .bg(theme.surface.base)
                            .border(1.0, theme.border.default)
                    })
                    .child(
                        Text(format!(
                            "HDR   4E 56 30 32 00 02 {seq_hex}   ; magic='NV02' ver=2"
                        ))
                        .style(mono(|t| t.text.link)),
                    )
                    .child(
                        Text("OP_01 CREATE_NODE   id=1 kind=View  style=flex-col")
                            .style(mono(|t| t.syntax.keyword)),
                    )
                    .child(
                        Text(format!("OP_02 SET_TEXT      id=2 utf8=\"{payload_text}\""))
                            .style(mono(|t| t.syntax.string)),
                    )
                    .child(
                        Text(format!("OP_03 SET_PROP_I32  id=3 key=count  val=0x{count_hex}"))
                            .style(mono(|t| t.syntax.number)),
                    )
                    .child(
                        Text("OP_04 SCENE_ROW     size=32B dirty=1")
                            .style(mono(|t| t.status.info.text)),
                    )
                    .child(
                        Text("OP_05 COMMIT_FRAME  encode=2.02us decode=1.81us")
                            .style(mono(|t| t.text.secondary)),
                    ),
            )
            .child(
                Text("Live state reflects the Live UI tab — click + or switch host target and inspect the updated binary opcodes.")
                    .style(move || {
                        TypedStyle::new()
                            .font_size(12.0)
                            .color(state.theme().text.secondary)
                    }),
            ),
    )
}

fn render_live_panel(
    state: DocsState,
    counter: Signal<i32>,
    frame_seq: Signal<u32>,
    target_host: LocalSignal<&'static str>,
) -> AnyView {
    let hosts: [&'static str; 3] = ["macOS AppKit", "Skia Metal", "Web WASM"];
    let host_pills: Vec<AnyView> = hosts
        .into_iter()
        .map(|h| {
            let slug: String = h
                .chars()
                .map(|c| if c == ' ' { '-' } else { c.to_ascii_lowercase() })
                .collect();
            AnyView::new(
                Node::new()
                    .test_id(format!("hero-host-{slug}"))
                    .aria(AriaProps::new().role(AriaRole::Button))
                    .style(move || {
                        let theme = state.theme();
                        let sel = target_host.get() == h;
                        let bg = if sel { theme.status.accent.subtle } else { theme.surface.base };
                        let bc = if sel { accent_indicator(&theme) } else { theme.border.default };
                        with_subtle_nav_states(
                            TypedStyle::new().flex_shrink(0.0).padding_xy(8.0, 3.0).radius(6.0).bg(bg).border(1.0, bc),
                            &theme,
                            sel,
                        )
                    })
                    .on_press(move |_| {
                        target_host.set(h);
                        frame_seq.update(|s| *s += 1);
                    })
                    .child(Text(h).style(move || {
                        let theme = state.theme();
                        TypedStyle::new().font_size(11.0).font_weight(600).color(
                            if target_host.get() == h { theme.text.link } else { theme.text.secondary },
                        )
                    })),
            )
        })
        .collect();

    let counter_btn = |tid: &'static str,
                       a11y: &'static str,
                       label: &'static str,
                       weight: u16,
                       px: f32,
                       colors: fn(&nativeview_ui::Theme) -> (ColorRgba, ColorRgba, ColorRgba, ColorRgba),
                       on_tap: Box<dyn Fn()>| {
        Node::new()
            .test_id(tid)
            .aria(AriaProps::new().role(AriaRole::Button).label(a11y))
            .style(move || {
                let theme = state.theme();
                let (bg, border, press_bg, _) = colors(&theme);
                with_pressable_states(
                    TypedStyle::new().padding_xy(px, 8.0).radius(8.0).bg(bg).border(1.0, border),
                    &theme,
                    press_bg,
                    false,
                )
            })
            .on_press(move |_| on_tap())
            .child(Text(label).style(move || {
                let (_, _, _, fg) = colors(&state.theme());
                TypedStyle::new().font_size(13.0).font_weight(weight).color(fg)
            }))
    };

    AnyView::new(
        Node::new()
            .test_id("hero-panel-live")
            .style(TypedStyle::new().width_pct(100.0).flex_col().gap(14.0))
            .child(
                Node::new()
                    .style(
                        TypedStyle::new()
                            .width_pct(100.0)
                            .flex_row()
                            .justify_content(FlexJustify::SpaceBetween)
                            .align_items(FlexAlign::Center)
                            .flex_wrap(FlexWrap::Wrap)
                            .gap(8.0)
                            .at(
                                MediaQuery::max_width(959),
                                RowPatch::new().flex_col().align_items(FlexAlign::FlexStart).gap(6.0),
                            ),
                    )
                    .child(Text("RENDER TARGET").style(move || {
                        TypedStyle::new().font_size(11.0).font_weight(700).color(state.theme().text.secondary)
                    }))
                    .child(
                        Node::new()
                            .style(TypedStyle::new().flex_row().align_items(FlexAlign::Center).gap(5.0).flex_wrap(FlexWrap::Wrap))
                            .children(host_pills),
                    ),
            )
            .child(
                Node::new()
                    .style(move || {
                        let theme = state.theme();
                        TypedStyle::new()
                            .width_pct(100.0)
                            .flex_col()
                            .gap(14.0)
                            .padding(18.0)
                            .radius(12.0)
                            .bg(theme.surface.base)
                            .border(1.0, theme.border.default)
                    })
                    .child(
                        Node::new()
                            .style(TypedStyle::new().width_pct(100.0).flex_row().justify_content(FlexJustify::SpaceBetween).align_items(FlexAlign::Center))
                            .child(
                                Node::new()
                                    .style(TypedStyle::new().flex_col().gap(3.0))
                                    .child(Text("LIVE NV SIGNAL WIDGET").style(move || {
                                        TypedStyle::new().font_size(11.0).font_weight(600).color(state.theme().text.secondary)
                                    }))
                                    .child(
                                        Text(move || format!("Count: {}", counter.get()))
                                            .test_id("hero-live-count")
                                            .style(move || {
                                                TypedStyle::new().font_size(26.0).font_weight(800).color(state.theme().text.primary)
                                            }),
                                    ),
                            )
                            .child(Match::new(
                                move || target_host.get(),
                                move |h: &&'static str| PillBadge::new((*h).to_string()).accent(true),
                            )),
                    )
                    .child(
                        Node::new()
                            .style(TypedStyle::new().flex_row().align_items(FlexAlign::Center).gap(8.0).flex_wrap(FlexWrap::Wrap))
                            .child(counter_btn(
                                "hero-live-inc",
                                "Increment hero counter",
                                "+ Increment",
                                700,
                                14.0,
                                |t| {
                                    let fill = t.status.accent.solid;
                                    (fill, fill, fill, t.text.on_accent)
                                },
                                Box::new(move || {
                                    counter.update(|c| *c += 1);
                                    frame_seq.update(|s| *s += 1);
                                }),
                            ))
                            .child(counter_btn(
                                "hero-live-dec",
                                "Decrement hero counter",
                                "- 1",
                                600,
                                12.0,
                                |t| (t.surface.subtle, t.border.default, t.surface.subtle, t.text.primary),
                                Box::new(move || {
                                    counter.update(|c| *c -= 1);
                                    frame_seq.update(|s| *s += 1);
                                }),
                            ))
                            .child(counter_btn(
                                "hero-live-reset",
                                "Reset hero counter",
                                "Reset",
                                500,
                                12.0,
                                |t| (ColorRgba::TRANSPARENT, t.border.default, t.surface.base, t.text.secondary),
                                Box::new(move || {
                                    counter.set(0);
                                    frame_seq.update(|s| *s += 1);
                                }),
                            )),
                    ),
            )
            .child(
                Node::new()
                    .style(move || {
                        let theme = state.theme();
                        TypedStyle::new()
                            .width_pct(100.0)
                            .flex_row()
                            .justify_content(FlexJustify::SpaceBetween)
                            .align_items(FlexAlign::Center)
                            .flex_wrap(FlexWrap::Wrap)
                            .gap(6.0)
                            .padding_xy(10.0, 7.0)
                            .radius(8.0)
                            .bg(theme.surface.base)
                            .border(1.0, theme.border.default)
                    })
                    .child(
                        Text(move || {
                            let payload_len =
                                format!("Count: {} · {}", counter.get(), target_host.get()).len();
                            format!(
                                "Frame #{} · {} B NV02 · 32B NvNodeRow",
                                frame_seq.get(),
                                64 + payload_len + 28
                            )
                        })
                        .test_id("hero-live-frame")
                        .style(move || {
                            TypedStyle::new().font_size(11.0).font_family("monospace").color(state.theme().text.secondary)
                        }),
                    )
                    .child(Text("0.98 ns ABI").style(move || {
                        TypedStyle::new().font_size(11.0).font_family("monospace").font_weight(700).color(state.theme().status.success.text)
                    })),
            ),
    )
}

/// Interactive Hero Preview Card with live tabs (`view! Code` | `Live UI` | `Binary IR`).
#[component]
pub(crate) fn HeroInteractiveCard() -> impl View {
    let state = use_docs_state();
    let active_tab = LocalSignal::new("live");
    let counter = Signal::new(3i32);
    let frame_seq = Signal::new(1u32);
    let target_host = LocalSignal::new("macOS AppKit");

    let tabs: [(&'static str, &'static str, &'static str); 3] = [
        ("live", "Live UI", "hero-tab-live"),
        ("code", "view! Code", "hero-tab-code"),
        ("ir", "Binary IR", "hero-tab-ir"),
    ];

    let tab_buttons: Vec<AnyView> = tabs
        .into_iter()
        .map(|(id, label, tid)| {
            AnyView::new(
                Node::new()
                    .test_id(tid)
                    .aria(AriaProps::new().role(AriaRole::Tab).selected(move || {
                        Some(if active_tab.get() == id {
                            AriaTriState::True
                        } else {
                            AriaTriState::False
                        })
                    }))
                    .style(move || {
                        let theme = state.theme();
                        let selected = active_tab.get() == id;
                        let bg = if selected {
                            theme.status.accent.subtle
                        } else {
                            ColorRgba::TRANSPARENT
                        };
                        let bc = if selected {
                            accent_indicator(&theme)
                        } else {
                            ColorRgba::TRANSPARENT
                        };
                        with_subtle_nav_states(
                            TypedStyle::new()
                                .padding_xy(10.0, 4.0)
                                .radius(6.0)
                                .bg(bg)
                                .border(1.0, bc),
                            &theme,
                            selected,
                        )
                    })
                    .on_press(move |_| active_tab.set(id))
                    .child(Text(label).style(move || {
                        let theme = state.theme();
                        TypedStyle::new()
                            .font_size(12.0)
                            .font_weight(600)
                            .color(if active_tab.get() == id {
                                theme.text.link
                            } else {
                                theme.text.secondary
                            })
                    })),
            )
        })
        .collect();

    let tab_body = Match::new(
        move || active_tab.get(),
        move |tab: &&'static str| match *tab {
            "code" => render_code_panel(state),
            "ir" => render_ir_panel(state, counter, frame_seq, target_host),
            _ => render_live_panel(state, counter, frame_seq, target_host),
        },
    );

    Node::new()
        .test_id("landing-hero-preview")
        .style(move || {
            let theme = state.theme();
            TypedStyle::new()
                .width_px(540.0)
                .max_width_pct(100.0)
                .flex_shrink(0.0)
                .flex_col()
                .radius(14.0)
                .bg(theme.surface.base)
                .border(1.0, theme.border.default)
                .overflow_mode(Overflow::Hidden)
                .at(MediaQuery::max_width(959), RowPatch::new().width_pct(100.0))
        })
        .child(
            Node::new()
                .style(move || {
                    let theme = state.theme();
                    TypedStyle::new()
                        .width_pct(100.0)
                        .flex_row()
                        .justify_content(FlexJustify::SpaceBetween)
                        .align_items(FlexAlign::Center)
                        .gap(8.0)
                        .padding_xy(14.0, 10.0)
                        .bg(theme.surface.subtle)
                        .border(1.0, theme.border.default)
                        .at(
                            MediaQuery::max_width(959),
                            RowPatch::new()
                                .flex_col()
                                .align_items(FlexAlign::FlexStart)
                                .gap(10.0),
                        )
                })
                .child(
                    Node::new()
                        .style(
                            TypedStyle::new()
                                .flex_row()
                                .align_items(FlexAlign::Center)
                                .gap(6.0),
                        )
                        .child(Node::new().style(move || {
                            TypedStyle::new()
                                .width_px(9.0)
                                .height_px(9.0)
                                .radius(999.0)
                                .bg(state.theme().status.danger.solid)
                        }))
                        .child(Node::new().style(move || {
                            TypedStyle::new()
                                .width_px(9.0)
                                .height_px(9.0)
                                .radius(999.0)
                                .bg(state.theme().status.warning.solid)
                        }))
                        .child(Node::new().style(move || {
                            TypedStyle::new()
                                .width_px(9.0)
                                .height_px(9.0)
                                .radius(999.0)
                                .bg(state.theme().status.success.solid)
                        }))
                        .child(Text("telemetry_counter.rs").style(move || {
                            let theme = state.theme();
                            TypedStyle::new()
                                .font_size(12.0)
                                .font_family(theme.typography.code.family.css())
                                .color(theme.text.secondary)
                                .padding_x(6.0)
                        })),
                )
                .child(
                    Node::new()
                        .aria(AriaProps::new().role(AriaRole::TabList))
                        .style(move || {
                            let theme = state.theme();
                            TypedStyle::new()
                                .flex_row()
                                .align_items(FlexAlign::Center)
                                .gap(4.0)
                                .padding(3.0)
                                .radius(8.0)
                                .bg(theme.surface.canvas)
                                .border(1.0, theme.border.default)
                                .at(
                                    MediaQuery::max_width(959),
                                    RowPatch::new()
                                        .width_pct(100.0)
                                        .justify_content(FlexJustify::SpaceBetween),
                                )
                        })
                        .children(tab_buttons),
                ),
        )
        .child(
            Node::new()
                .test_id("hero-preview-body")
                .aria(AriaProps::new().role(AriaRole::TabPanel))
                .style(move || {
                    TypedStyle::new()
                        .width_pct(100.0)
                        .min_height_px(236.0)
                        .flex_col()
                        .justify_content(FlexJustify::SpaceBetween)
                        .padding(18.0)
                        .gap(16.0)
                        .bg(state.theme().surface.sunken)
                })
                .child(tab_body),
        )
}
