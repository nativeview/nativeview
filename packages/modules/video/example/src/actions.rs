//! Direct-FFI video playback control-plane actions shared by `VideoShowcaseApp`.

use nativeview_abi::NvModStatus;
use nativeview_app::DirectHostHandle;
use nativeview_reactive::LocalSignal;
use nativeview_video::{DirectVideoClient, VideoPlayerConfig};

use crate::state::{VideoShowcaseState, DEMO_SEEK_TARGET_MS, VIDEO_SOURCE_PRESETS};

fn with_video_client(
    host: &DirectHostHandle,
    state: LocalSignal<VideoShowcaseState>,
    op: &str,
    run: impl FnOnce(&DirectVideoClient),
) {
    let Some(client) = host.client::<DirectVideoClient>() else {
        state.with_mut(|st| st.record_failure(op, "Video Direct-FFI host not bound"));
        return;
    };
    run(&client);
}

fn run_video_op<T>(
    host: &DirectHostHandle,
    state: LocalSignal<VideoShowcaseState>,
    op: &str,
    call: impl FnOnce(&DirectVideoClient) -> Result<T, NvModStatus>,
    on_ok: impl FnOnce(&DirectVideoClient, T),
) {
    with_video_client(host, state, op, |client| match call(client) {
        Ok(val) => on_ok(client, val),
        Err(status) => state.with_mut(|st| st.record_failure(op, format!("{status:?}"))),
    });
}

fn run_session_video_op(
    host: &DirectHostHandle,
    state: LocalSignal<VideoShowcaseState>,
    op: &str,
    ok_label: &str,
    call: impl FnOnce(&DirectVideoClient, u32) -> Result<(), NvModStatus>,
) {
    run_video_op(
        host,
        state,
        op,
        |c| {
            let sid = state.with(|st| st.session_id);
            call(c, sid).map(|()| sid)
        },
        |c, sid| refresh_snapshot_with_client(c, state, sid, ok_label),
    );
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
    run_video_op(host, state, op, DirectVideoClient::capabilities, |_, caps| {
        state.with_mut(|st| {
            st.capabilities = Some(caps);
            st.last_op = op.to_owned();
            st.last_error = None;
        });
    });
}

/// Allocates a new video session configured with the currently selected source URI.
///
/// Calls `create_session` before closing any prior session so an `InvalidArg` failure leaves
/// the active session intact.
pub fn create_video_session(host: &DirectHostHandle, state: LocalSignal<VideoShowcaseState>) {
    run_video_op(
        host,
        state,
        "Create Session",
        |c| {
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
            c.create_session(config).map(|sid| (prev_sid, sid, uri))
        },
        |client, (prev_sid, sid, uri)| {
            if prev_sid != 0 {
                let _ = client.close_session(prev_sid);
            }
            state.with_mut(|st| {
                st.session_id = sid;
                st.snapshot = None;
                st.active_source = uri.to_owned();
            });
            refresh_snapshot_with_client(client, state, sid, "Created Session");
        },
    );
}

/// Replaces the active media source via `DirectVideoClient::set_source`.
pub fn apply_selected_source(host: &DirectHostHandle, state: LocalSignal<VideoShowcaseState>) {
    run_video_op(
        host,
        state,
        "Set Source",
        |c| {
            let (sid, preset_idx) = state.with(|st| (st.session_id, st.selected_preset));
            let uri = VIDEO_SOURCE_PRESETS[preset_idx].uri;
            c.set_source(sid, uri).map(|()| (sid, uri))
        },
        |client, (sid, uri)| {
            state.with_mut(|st| st.active_source = uri.to_owned());
            refresh_snapshot_with_client(client, state, sid, "Set Source");
        },
    );
}

/// Starts playback (`DirectVideoClient::play`).
pub fn video_play(host: &DirectHostHandle, state: LocalSignal<VideoShowcaseState>) {
    run_session_video_op(host, state, "Play", "Playing", DirectVideoClient::play);
}

/// Pauses playback (`DirectVideoClient::pause`).
pub fn video_pause(host: &DirectHostHandle, state: LocalSignal<VideoShowcaseState>) {
    run_session_video_op(host, state, "Pause", "Paused", DirectVideoClient::pause);
}

/// Seeks the active session to [`DEMO_SEEK_TARGET_MS`].
pub fn video_seek_demo(host: &DirectHostHandle, state: LocalSignal<VideoShowcaseState>) {
    run_session_video_op(host, state, "Seek", "Seeked 15s", |c, sid| {
        c.seek_ms(sid, DEMO_SEEK_TARGET_MS)
    });
}

/// Sets linear volume on the active session (`DirectVideoClient::set_volume`).
pub fn video_set_volume(
    host: &DirectHostHandle,
    state: LocalSignal<VideoShowcaseState>,
    volume: f32,
) {
    run_session_video_op(host, state, "Set Volume", "Set Volume", |c, sid| {
        c.set_volume(sid, volume)
    });
}

/// Toggles mute state (`DirectVideoClient::set_muted`).
pub fn video_toggle_muted(host: &DirectHostHandle, state: LocalSignal<VideoShowcaseState>) {
    run_session_video_op(host, state, "Set Muted", "Toggled Mute", |c, sid| {
        let next_muted = state.with(|st| !st.snapshot.map(|s| s.muted).unwrap_or(true));
        c.set_muted(sid, next_muted)
    });
}

/// Toggles seamless looping (`DirectVideoClient::set_looping`).
pub fn video_toggle_looping(host: &DirectHostHandle, state: LocalSignal<VideoShowcaseState>) {
    run_session_video_op(host, state, "Set Looping", "Toggled Loop", |c, sid| {
        let next_loop = state.with(|st| !st.snapshot.map(|s| s.looping).unwrap_or(false));
        c.set_looping(sid, next_loop)
    });
}

/// Updates playback speed multiplier (`DirectVideoClient::set_playback_rate`).
pub fn video_set_rate(
    host: &DirectHostHandle,
    state: LocalSignal<VideoShowcaseState>,
    rate: f32,
    op: &str,
) {
    run_session_video_op(host, state, op, op, |c, sid| c.set_playback_rate(sid, rate));
}

/// Refreshes the 48-byte POD [`nativeview_video::VideoPlaybackSnapshot`].
pub fn refresh_video_snapshot(host: &DirectHostHandle, state: LocalSignal<VideoShowcaseState>) {
    with_video_client(host, state, "Playback State", |client| {
        let sid = state.with(|st| st.session_id);
        refresh_snapshot_with_client(client, state, sid, "Refreshed State");
    });
}

/// Closes the active playback session and resets `session_id` to `0`.
pub fn close_video_session(host: &DirectHostHandle, state: LocalSignal<VideoShowcaseState>) {
    run_video_op(
        host,
        state,
        "Close Session",
        |c| c.close_session(state.with(|st| st.session_id)),
        |_, ()| {
            state.with_mut(|st| {
                st.session_id = 0;
                st.snapshot = None;
                st.active_source.clear();
                st.last_op = "Closed Session".to_owned();
                st.last_error = None;
            });
        },
    );
}
