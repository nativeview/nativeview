//! Detached Remote DevTools connection header bar (status indicator, editable `ws://` target
//! endpoint, Connect/Reconnect button, RTT badge, and live viewport telemetry).

use nativeview_abi::{FlexAlign, FlexJustify};
use nativeview_reactive::untrack;
use nativeview_style::TypedStyle;
use nativeview_tables::tables::{CursorKind, FlexWrap};
use nativeview_ui::Input;
use nativeview_view::{view, Node, Show, Text, View};

use crate::dock::DevToolsDockMode;
use crate::palette::DevToolsPalette;
use crate::remote::ConnectionStatus;
use crate::state::DevToolsState;
use crate::MONO_FONT;

/// Renders the remote WebSocket connection bar when DevTools is in Detached mode or connected to
/// an explicit remote endpoint.
pub(crate) fn connection_bar_view(
    state: DevToolsState,
    pal: impl Fn() -> DevToolsPalette + Copy + 'static,
) -> impl View {
    let s_vis = state.clone();
    Show::new(
        move || {
            s_vis.dock_mode.get() == DevToolsDockMode::Detached
                || !s_vis.remote_info.get().url.is_empty()
        },
        move || {
            let s_dot = state.clone();
            let s_lbl = state.clone();
            let s_val = state.clone();
            let s_gen = state.clone();
            let s_chg = state.clone();
            let s_sub = state.clone();
            let s_btn = state.clone();
            let s_rtt = state.clone();
            let s_vp = state.clone();
            let has_reconnect = state.reconnect_fn().is_some();

            Node::new()
                .test_id("nv-devtools-remote-bar")
                .style(move || {
                    let p = pal();
                    TypedStyle::new()
                        .flex_row()
                        .flex_wrap(FlexWrap::Wrap)
                        .flex_shrink(0.0)
                        .align_items(FlexAlign::Center)
                        .justify_content(FlexJustify::SpaceBetween)
                        .gap(8.0)
                        .padding_xy(10.0, 5.0)
                        .bg(p.bg)
                        .border_width(1.0)
                        .border_color(p.border)
                })
                .child(
                    // Left: live status dot + label + editable ws:// URL + Connect button
                    Node::new()
                        .style(
                            TypedStyle::new()
                                .flex_row()
                                .flex_grow(1.0)
                                .min_width_px(220.0)
                                .align_items(FlexAlign::Center)
                                .gap(6.0),
                        )
                        .child(Node::new().test_id("nv-dt-remote-dot").style(move || {
                            let p = pal();
                            let color = match s_dot.remote_info.get().status {
                                ConnectionStatus::Connected => p.edited,
                                ConnectionStatus::Connecting => p.warn,
                                ConnectionStatus::Disconnected(_) => p.error,
                            };
                            TypedStyle::new()
                                .width_px(8.0)
                                .height_px(8.0)
                                .border_radius(999.0)
                                .bg(color)
                        }))
                        .child(
                            Node::new()
                                .test_id("nv-dt-remote-status")
                                .style(move || {
                                    let p = pal();
                                    let color = match s_lbl.remote_info.get().status {
                                        ConnectionStatus::Connected => p.edited,
                                        ConnectionStatus::Connecting => p.warn,
                                        ConnectionStatus::Disconnected(_) => p.error,
                                    };
                                    TypedStyle::new()
                                        .font_family(MONO_FONT)
                                        .font_size(10.5)
                                        .font_weight(700)
                                        .text_color(color)
                                })
                                .child(Text({
                                    let s = state.clone();
                                    move || s.remote_info.get().status.label().to_owned()
                                })),
                        )
                        .child(
                            Node::new()
                                .style(TypedStyle::new().flex_grow(1.0).min_width_px(160.0))
                                .child(view! {
                                    Input(
                                        test_id: "nv-dt-remote-url",
                                        placeholder: "ws://127.0.0.1:4123",
                                        value: move || s_val.remote_url_draft.get(),
                                        value_gen: move || s_gen.remote_url_gen.get(),
                                        on_change: move |v: String| s_chg.update_remote_url_draft(v),
                                        on_submit: move |v: String| {
                                            s_sub.reconnect_remote(Some(&v));
                                        },
                                    )
                                }),
                        )
                        .child(
                            Node::new()
                                .test_id("nv-dt-remote-connect")
                                .style(move || {
                                    let p = pal();
                                    TypedStyle::new()
                                        .cursor(CursorKind::Pointer)
                                        .padding_xy(8.0, 4.0)
                                        .border_radius(5.0)
                                        .border_width(1.0)
                                        .border_color(p.accent)
                                        .bg(p.accent)
                                        .font_size(10.5)
                                        .font_weight(600)
                                        .text_color(p.accent_fg)
                                })
                                .on_press(move |_| {
                                    let draft = untrack(|| s_btn.remote_url_draft.get());
                                    if has_reconnect {
                                        s_btn.reconnect_remote(Some(&draft));
                                    } else {
                                        s_btn.refresh();
                                    }
                                })
                                .child(Text(if has_reconnect { "Connect" } else { "Sync" })),
                        ),
                )
                .child(
                    // Right: RTT latency + Viewport telemetry
                    Node::new()
                        .style(
                            TypedStyle::new()
                                .flex_row()
                                .align_items(FlexAlign::Center)
                                .gap(6.0),
                        )
                        .child(
                            Node::new()
                                .test_id("nv-dt-remote-rtt")
                                .style(move || {
                                    let p = pal();
                                    TypedStyle::new()
                                        .padding_xy(6.0, 2.0)
                                        .border_radius(4.0)
                                        .border_width(1.0)
                                        .border_color(p.border)
                                        .bg(p.bg_subtle)
                                        .font_family(MONO_FONT)
                                        .font_size(10.0)
                                        .text_color(p.text_muted)
                                })
                                .child(Text(move || {
                                    match s_rtt.remote_info.get().last_rtt_us {
                                        Some(us) if us >= 1000 => {
                                            format!("RTT {:.1}ms", us as f64 / 1000.0)
                                        }
                                        Some(us) => format!("RTT {us}µs"),
                                        None => "RTT —".to_owned(),
                                    }
                                })),
                        )
                        .child(
                            Node::new()
                                .test_id("nv-dt-remote-viewport")
                                .style(move || {
                                    let p = pal();
                                    TypedStyle::new()
                                        .padding_xy(6.0, 2.0)
                                        .border_radius(4.0)
                                        .border_width(1.0)
                                        .border_color(p.border)
                                        .bg(p.bg_subtle)
                                        .font_family(MONO_FONT)
                                        .font_size(10.0)
                                        .text_color(p.text_muted)
                                })
                                .child(Text(move || match s_vp.tree.get() {
                                    Some(t) => format!(
                                        "{:.0}×{:.0} @{:.1}x · {} nodes",
                                        t.viewport_w,
                                        t.viewport_h,
                                        t.scale_factor,
                                        t.total_live_nodes
                                    ),
                                    None => "No target snapshot".to_owned(),
                                })),
                        ),
                )
        },
    )
}
