//! Direct-FFI video playback control-plane actions shared by `VideoShowcaseApp`.

use std::sync::Arc;

use nativeview_app::DirectHostHandle;
use nativeview_reactive::LocalSignal;
use nativeview_video::{DirectVideoClient, VideoPlayerConfig};

use crate::state::{VideoShowcaseState, DEMO_SEEK_TARGET_MS, VIDEO_SOURCE_PRESETS};

/// Resolves a live [`DirectVideoClient`] from `host` without subscribing.
pub fn resolve_video_client(host: &DirectHostHandle) -> Option<DirectVideoClient> {
    let env = host.peek_env()?;
    // SAFETY: `env` stays live until the host unbinds via `bind_direct_host(None)`.
    unsafe { DirectVideoClient::from_env(env, Arc::clone(host.local_async())) }
}

fn with_video_client(
    host: &DirectHostHandle,
    state: LocalSignal<VideoShowcaseState>,
    op: &str,
    run: impl FnOnce(DirectVideoClient),
) {
    let Some(client) = resolve_video_client(host) else {
        state.with_mut(|st| st.record_failure(op, "Video Direct-FFI host not bound"));
        return;
    };
    run(client);
}

fn refresh_snapshot_with_client(
    client: &DirectVideoClient,
    state: LocalSignal<VideoShowcaseState>,
    sid: u32,
    op: &str,
) {
    match client.playback_state(sid) {
        Ok(snapshot) => state.with_mut(|st| {
            st.snapshot = Some(snapshot);
            st.last_op = op.to_owned();
            st.last_error = None;
        }),
        Err(status) => state.with_mut(|st| st.record_failure(op, format!("{status:?}"))),
    }
}

/// Queries `DirectVideoClient::capabilities` and stores the POD flags into `state`.
pub fn query_video_capabilities(
    host: &DirectHostHandle,
    state: LocalSignal<VideoShowcaseState>,
    op: &str,
) {
    with_video_client(host, state, op, |client| match client.capabilities() {
        Ok(caps) => state.with_mut(|st| {
            st.capabilities = Some(caps);
            st.last_op = op.to_owned();
            st.last_error = None;
        }),
        Err(status) => state.with_mut(|st| st.record_failure(op, format!("{status:?}"))),
    });
}

/// Allocates a new video session configured with the currently selected source URI.
///
/// Calls `create_session` before closing any prior session so an `InvalidArg` failure leaves
/// the active session intact.
pub fn create_video_session(host: &DirectHostHandle, state: LocalSignal<VideoShowcaseState>) {
    with_video_client(host, state, "Create Session", |client| {
        let (prev_sid, preset_idx) = state.with(|st| (st.session_id, st.selected_preset));
        let uri = VIDEO_SOURCE_PRESETS[preset_idx].uri;
        let config = VideoPlayerConfig {
            source_uri: uri.to_owned(),
            autoplay: false,
            muted: true,
            looping: false,
            allow_background_audio: false,
            volume: 0.75,
            playback_rate: 1.0,
            progress_interval_ms: 250,
        };
        match client.create_session(config) {
            Ok(sid) => {
                if prev_sid != 0 {
                    let _ = client.close_session(prev_sid);
                }
                state.with_mut(|st| {
                    st.session_id = sid;
                    st.snapshot = None;
                    st.active_source = uri.to_owned();
                });
                refresh_snapshot_with_client(&client, state, sid, "Created Session");
            }
            Err(status) => state.with_mut(|st| {
                st.record_failure("Create Session", format!("{status:?}"));
            }),
        }
    });
}

/// Replaces the active media source via `DirectVideoClient::set_source`.
pub fn apply_selected_source(host: &DirectHostHandle, state: LocalSignal<VideoShowcaseState>) {
    with_video_client(host, state, "Set Source", |client| {
        let (sid, preset_idx) = state.with(|st| (st.session_id, st.selected_preset));
        let uri = VIDEO_SOURCE_PRESETS[preset_idx].uri;
        match client.set_source(sid, uri) {
            Ok(()) => {
                state.with_mut(|st| st.active_source = uri.to_owned());
                refresh_snapshot_with_client(&client, state, sid, "Set Source");
            }
            Err(status) => state.with_mut(|st| st.record_failure("Set Source", format!("{status:?}"))),
        }
    });
}

/// Starts playback (`DirectVideoClient::play`).
pub fn video_play(host: &DirectHostHandle, state: LocalSignal<VideoShowcaseState>) {
    with_video_client(host, state, "Play", |client| {
        let sid = state.with(|st| st.session_id);
        match client.play(sid) {
            Ok(()) => refresh_snapshot_with_client(&client, state, sid, "Playing"),
            Err(status) => state.with_mut(|st| st.record_failure("Play", format!("{status:?}"))),
        }
    });
}

/// Pauses playback (`DirectVideoClient::pause`).
pub fn video_pause(host: &DirectHostHandle, state: LocalSignal<VideoShowcaseState>) {
    with_video_client(host, state, "Pause", |client| {
        let sid = state.with(|st| st.session_id);
        match client.pause(sid) {
            Ok(()) => refresh_snapshot_with_client(&client, state, sid, "Paused"),
            Err(status) => state.with_mut(|st| st.record_failure("Pause", format!("{status:?}"))),
        }
    });
}

/// Seeks the active session to [`DEMO_SEEK_TARGET_MS`].
pub fn video_seek_demo(host: &DirectHostHandle, state: LocalSignal<VideoShowcaseState>) {
    with_video_client(host, state, "Seek", |client| {
        let sid = state.with(|st| st.session_id);
        match client.seek_ms(sid, DEMO_SEEK_TARGET_MS) {
            Ok(()) => refresh_snapshot_with_client(&client, state, sid, "Seeked 15s"),
            Err(status) => state.with_mut(|st| st.record_failure("Seek", format!("{status:?}"))),
        }
    });
}

/// Sets linear volume on the active session (`DirectVideoClient::set_volume`).
pub fn video_set_volume(
    host: &DirectHostHandle,
    state: LocalSignal<VideoShowcaseState>,
    volume: f32,
) {
    with_video_client(host, state, "Set Volume", |client| {
        let sid = state.with(|st| st.session_id);
        match client.set_volume(sid, volume) {
            Ok(()) => refresh_snapshot_with_client(&client, state, sid, "Set Volume"),
            Err(status) => state.with_mut(|st| st.record_failure("Set Volume", format!("{status:?}"))),
        }
    });
}

/// Toggles mute state (`DirectVideoClient::set_muted`).
pub fn video_toggle_muted(host: &DirectHostHandle, state: LocalSignal<VideoShowcaseState>) {
    with_video_client(host, state, "Set Muted", |client| {
        let (sid, next_muted) = state.with(|st| {
            let cur = st.snapshot.map(|s| s.muted).unwrap_or(true);
            (st.session_id, !cur)
        });
        match client.set_muted(sid, next_muted) {
            Ok(()) => refresh_snapshot_with_client(&client, state, sid, "Toggled Mute"),
            Err(status) => state.with_mut(|st| st.record_failure("Set Muted", format!("{status:?}"))),
        }
    });
}

/// Toggles seamless looping (`DirectVideoClient::set_looping`).
pub fn video_toggle_looping(host: &DirectHostHandle, state: LocalSignal<VideoShowcaseState>) {
    with_video_client(host, state, "Set Looping", |client| {
        let (sid, next_loop) = state.with(|st| {
            let cur = st.snapshot.map(|s| s.looping).unwrap_or(false);
            (st.session_id, !cur)
        });
        match client.set_looping(sid, next_loop) {
            Ok(()) => refresh_snapshot_with_client(&client, state, sid, "Toggled Loop"),
            Err(status) => {
                state.with_mut(|st| st.record_failure("Set Looping", format!("{status:?}")));
            }
        }
    });
}

/// Updates playback speed multiplier (`DirectVideoClient::set_playback_rate`).
pub fn video_set_rate(
    host: &DirectHostHandle,
    state: LocalSignal<VideoShowcaseState>,
    rate: f32,
    op: &str,
) {
    with_video_client(host, state, op, |client| {
        let sid = state.with(|st| st.session_id);
        match client.set_playback_rate(sid, rate) {
            Ok(()) => refresh_snapshot_with_client(&client, state, sid, op),
            Err(status) => state.with_mut(|st| st.record_failure(op, format!("{status:?}"))),
        }
    });
}

/// Refreshes the 48-byte POD [`nativeview_video::VideoPlaybackSnapshot`].
pub fn refresh_video_snapshot(host: &DirectHostHandle, state: LocalSignal<VideoShowcaseState>) {
    with_video_client(host, state, "Playback State", |client| {
        let sid = state.with(|st| st.session_id);
        refresh_snapshot_with_client(&client, state, sid, "Refreshed State");
    });
}

/// Closes the active playback session and resets `session_id` to `0`.
pub fn close_video_session(host: &DirectHostHandle, state: LocalSignal<VideoShowcaseState>) {
    with_video_client(host, state, "Close Session", |client| {
        let sid = state.with(|st| st.session_id);
        match client.close_session(sid) {
            Ok(()) => state.with_mut(|st| {
                st.session_id = 0;
                st.snapshot = None;
                st.active_source.clear();
                st.last_op = "Closed Session".to_owned();
                st.last_error = None;
            }),
            Err(status) => {
                state.with_mut(|st| st.record_failure("Close Session", format!("{status:?}")));
            }
        }
    });
}
