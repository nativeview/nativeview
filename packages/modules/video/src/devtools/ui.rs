//! NativeView DevTools UI (main tab + node-attached `Elements` section) for `"nv.video"`.

use std::collections::HashSet;
use std::sync::{Arc, Mutex};

use nativeview_abi::{ColorRgba, FlexAlign, FlexJustify, NodeId};
use nativeview_reactive::LocalSignal;
use nativeview_style::TypedStyle;
use nativeview_view::devtools::kit::{
    dt_badge, dt_button, dt_empty, dt_kv, dt_scroll_pane, dt_section, dt_toolbar, DtPalette,
};
use nativeview_view::devtools::PluginUiContext;
use nativeview_view::{AnyView, IntoAnyView, Match, Node, Text};

use super::recorder::{
    playback_state_str, sampling_str, VideoDevToolsRecorder, VideoLogEntry,
    VideoPlayerInspectEntry,
};
use super::LiveVideoCache;
use crate::{VideoEventKind, VideoPlaybackState};

pub(super) fn build_tab_view(
    ctx: PluginUiContext,
    cache: Arc<Mutex<LiveVideoCache>>,
    recorder: Option<VideoDevToolsRecorder>,
) -> AnyView {
    let local_rev = LocalSignal::new(0u64);
    let pal = move || ctx.palette();

    let rec_clear = recorder.clone();
    let toolbar = dt_toolbar(
        pal,
        vec![dt_button("video-clear-log", "Clear Log", pal, move || {
            if let Some(ref r) = rec_clear {
                r.clear_log();
            }
            local_rev.set(local_rev.get().wrapping_add(1));
        })],
    )
    .into_any_view();

    let cache_key = Arc::clone(&cache);
    let rec_key = recorder.clone();
    let body = Match::new(
        move || {
            let cache_rev = cache_key.lock().unwrap_or_else(|e| e.into_inner()).revision;
            let rec_rev = rec_key.as_ref().map_or(0, VideoDevToolsRecorder::revision);
            (
                ctx.refresh_tick.get(),
                local_rev.get(),
                ctx.selected_node.get(),
                ctx.dark_mode.get(),
                cache_rev,
                rec_rev,
            )
        },
        move |&(_, _, selected, dark_mode, _, _)| {
            let p = DtPalette::for_mode(dark_mode);
            let players = cache.lock().unwrap_or_else(|e| e.into_inner()).players.clone();
            let attached: HashSet<u32> = players.iter().map(|pl| pl.session_id.0).collect();
            let playing = players
                .iter()
                .filter(|pl| pl.playback.is_some_and(|s| s.state == VideoPlaybackState::Playing))
                .count();
            let paused = players
                .iter()
                .filter(|pl| pl.playback.is_some_and(|s| s.state == VideoPlaybackState::Paused))
                .count();

            let summary_rows = vec![
                dt_kv("Live Video Nodes", players.len().to_string(), pal),
                dt_kv("Playing", playing.to_string(), pal),
                dt_kv("Paused", paused.to_string(), pal),
            ];

            let player_rows: Vec<AnyView> = if players.is_empty() {
                vec![dt_empty("No VideoPlayer nodes in scene.", pal)]
            } else {
                players
                    .into_iter()
                    .map(|pl| {
                        let is_selected = selected == Some(pl.node_id.raw());
                        render_player_card(&pl, is_selected, p)
                    })
                    .collect()
            };

            let mut container = Node::new()
                .style(TypedStyle::new().flex_col().gap(8.0))
                .child(dt_section("Summary", pal, summary_rows))
                .child(dt_section("Live Video Players", pal, player_rows));

            if let Some(ref rec) = recorder {
                let orphans: Vec<_> = rec
                    .sessions()
                    .into_iter()
                    .filter(|s| !attached.contains(&s.session_id.0))
                    .collect();
                if !orphans.is_empty() {
                    let orphan_rows = orphans
                        .into_iter()
                        .map(|s| {
                            dt_kv(
                                format!("session #{}", s.session_id),
                                format!(
                                    "{} · {}",
                                    playback_state_str(s.snapshot.state),
                                    if s.source_uri.is_empty() {
                                        "(none)"
                                    } else {
                                        &s.source_uri
                                    }
                                ),
                                pal,
                            )
                        })
                        .collect();
                    container = container.child(dt_section("Unbound Sessions", pal, orphan_rows));
                }

                let log = rec.log();
                let log_rows: Vec<AnyView> = if log.is_empty() {
                    vec![dt_empty("No playback events recorded.", pal)]
                } else {
                    log.into_iter().rev().map(|e| render_log_row(e, p)).collect()
                };
                container = container.child(dt_section("Playback Log", pal, log_rows));
            } else {
                container = container.child(dt_section(
                    "Playback Log",
                    pal,
                    vec![dt_empty(
                        "Attach a VideoDevToolsRecorder for playback event telemetry.",
                        pal,
                    )],
                ));
            }

            container.into_any_view()
        },
    )
    .into_any_view();

    dt_scroll_pane(pal, vec![toolbar, body]).into_any_view()
}

pub(super) fn build_node_section(
    node_id: NodeId,
    ctx: PluginUiContext,
    cache: Arc<Mutex<LiveVideoCache>>,
) -> Option<AnyView> {
    let entry = cache
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .inspected_node
        .clone()
        .filter(|e| e.node_id == node_id)?;

    let pal = move || ctx.palette();
    let p = ctx.palette();
    let (status_lbl, fg, bg) = status_badge_style(entry.playback.map(|s| s.state), p);

    let mut badges = Node::new()
        .style(
            TypedStyle::new()
                .flex_row()
                .align_items(FlexAlign::Center)
                .gap(6.0),
        )
        .child(dt_badge(status_lbl, fg, bg));
    if let Some(snap) = entry.playback {
        if snap.muted {
            badges = badges.child(dt_badge("MUTED", p.warn, p.warn_bg));
        }
        if snap.looping {
            badges = badges.child(dt_badge("LOOP", p.tag, p.bg));
        }
    }

    let mut rows: Vec<AnyView> = vec![
        badges.into_any_view(),
        dt_kv(
            "Node / Session",
            format!("#{} · session #{}", entry.node_id, entry.session_id),
            pal,
        ),
        dt_kv(
            "Source URI",
            if entry.source_uri.is_empty() {
                "(none)".to_owned()
            } else {
                entry.source_uri.clone()
            },
            pal,
        ),
        dt_kv(
            "Presentation",
            format!(
                "fit={} · controls={} · sampling={}",
                entry.fit.as_str(),
                if entry.controls { "on" } else { "off" },
                sampling_str(entry.sampling)
            ),
            pal,
        ),
    ];

    if let Some(snap) = entry.playback {
        rows.push(dt_kv(
            "Position / Duration",
            format!(
                "{} / {}",
                format_ms(snap.position_ms),
                format_ms(snap.duration_ms)
            ),
            pal,
        ));
        rows.push(dt_kv(
            "Rate / Volume",
            format!("{:.2}x · {:.0}%", snap.playback_rate, snap.volume * 100.0),
            pal,
        ));
        if snap.video_width > 0 && snap.video_height > 0 {
            rows.push(dt_kv(
                "Resolution",
                format!("{}x{}", snap.video_width, snap.video_height),
                pal,
            ));
        }
    }
    if !entry.poster_uri.is_empty() {
        rows.push(dt_kv("Poster", entry.poster_uri.clone(), pal));
    }
    if let Some(err) = entry.last_error {
        rows.push(dt_kv("Error", err, pal));
    }

    Some(dt_section("Video Player", pal, rows).into_any_view())
}

fn status_badge_style(
    state: Option<VideoPlaybackState>,
    p: DtPalette,
) -> (&'static str, ColorRgba, ColorRgba) {
    match state {
        Some(VideoPlaybackState::Playing) => ("PLAYING", p.success, p.success_bg),
        Some(VideoPlaybackState::Paused) => ("PAUSED", p.warn, p.warn_bg),
        Some(VideoPlaybackState::Buffering) => ("BUFFERING", p.warn, p.warn_bg),
        Some(VideoPlaybackState::Loading) => ("LOADING", p.tag, p.bg),
        Some(VideoPlaybackState::Ready) => ("READY", p.tag, p.bg),
        Some(VideoPlaybackState::Ended) => ("ENDED", p.text_muted, p.bg),
        Some(VideoPlaybackState::Failed) => ("FAILED", p.error, p.error_bg),
        Some(VideoPlaybackState::Idle) => ("IDLE", p.text_muted, p.bg),
        None => ("UNBOUND", p.text_muted, p.bg),
    }
}

fn render_player_card(pl: &VideoPlayerInspectEntry, selected: bool, p: DtPalette) -> AnyView {
    let (status_lbl, fg, bg) = status_badge_style(pl.playback.map(|s| s.state), p);

    let mut header_left = Node::new()
        .style(
            TypedStyle::new()
                .flex_row()
                .align_items(FlexAlign::Center)
                .gap(6.0),
        )
        .child(dt_badge(status_lbl, fg, bg))
        .child(
            Node::new()
                .style(TypedStyle::new().text_color(p.text).font_size(11.0).font_weight(600))
                .child(Text(format!("Node #{} (session #{})", pl.node_id, pl.session_id))),
        );

    if let Some(snap) = pl.playback {
        if snap.muted {
            header_left = header_left.child(dt_badge("MUTED", p.warn, p.warn_bg));
        }
        if snap.looping {
            header_left = header_left.child(dt_badge("LOOP", p.tag, p.bg));
        }
    }

    let timing = match pl.playback {
        Some(snap) => format!(
            "{} / {} · {:.2}x",
            format_ms(snap.position_ms),
            format_ms(snap.duration_ms),
            snap.playback_rate
        ),
        None => format!("fit={} · controls={}", pl.fit.as_str(), pl.controls),
    };

    let src_display = if pl.source_uri.is_empty() {
        "(no source URI)".to_owned()
    } else {
        pl.source_uri.clone()
    };

    let mut card = Node::new()
        .style(
            TypedStyle::new()
                .flex_col()
                .gap(4.0)
                .padding_xy(8.0, 6.0)
                .border_radius(5.0)
                .border_width(1.0)
                .border_color(if selected { p.accent } else { p.border })
                .bg(if selected { p.bg_selected } else { p.bg_elevated }),
        )
        .child(
            Node::new()
                .style(
                    TypedStyle::new()
                        .flex_row()
                        .align_items(FlexAlign::Center)
                        .justify_content(FlexJustify::SpaceBetween)
                        .gap(6.0),
                )
                .child(header_left)
                .child(
                    Node::new()
                        .style(TypedStyle::new().text_color(p.text_muted).font_size(10.0))
                        .child(Text(timing)),
                ),
        )
        .child(
            Node::new()
                .style(TypedStyle::new().text_color(p.text).font_size(11.0))
                .child(Text(src_display)),
        );

    if let Some(ref err) = pl.last_error {
        card = card.child(
            Node::new()
                .style(TypedStyle::new().text_color(p.error).font_size(10.0))
                .child(Text(format!("Error: {err}"))),
        );
    }

    card.into_any_view()
}

fn render_log_row(entry: VideoLogEntry, p: DtPalette) -> AnyView {
    let (fg, bg) = match entry.kind {
        VideoEventKind::Error => (p.error, p.error_bg),
        VideoEventKind::Ready => (p.success, p.success_bg),
        VideoEventKind::StateChanged
        | VideoEventKind::Progress
        | VideoEventKind::Ended
        | VideoEventKind::PipChanged => (p.tag, p.bg),
    };

    Node::new()
        .style(
            TypedStyle::new()
                .flex_row()
                .align_items(FlexAlign::Center)
                .justify_content(FlexJustify::SpaceBetween)
                .gap(6.0)
                .padding_xy(6.0, 4.0)
                .border_radius(4.0)
                .border_width(1.0)
                .border_color(if entry.kind == VideoEventKind::Error {
                    p.error
                } else {
                    p.border
                })
                .bg(p.bg_elevated),
        )
        .child(
            Node::new()
                .style(
                    TypedStyle::new()
                        .flex_row()
                        .align_items(FlexAlign::Center)
                        .gap(6.0),
                )
                .child(dt_badge(entry.kind.badge_label(), fg, bg))
                .child(
                    Node::new()
                        .style(TypedStyle::new().text_color(p.text).font_size(11.0))
                        .child(Text(format!("#{} session #{}", entry.seq, entry.session_id))),
                ),
        )
        .child(
            Node::new()
                .style(TypedStyle::new().text_color(p.text_muted).font_size(10.0))
                .child(Text(entry.detail)),
        )
        .into_any_view()
}

fn format_ms(ms: u64) -> String {
    let total_secs = ms / 1000;
    let mins = total_secs / 60;
    let secs = total_secs % 60;
    format!("{mins:02}:{secs:02}")
}
