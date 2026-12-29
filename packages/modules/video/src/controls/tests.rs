use super::*;
use crate::spec::{VideoCapabilities, VideoPlaybackSnapshot, VideoPlaybackState};
use nativeview_media_fit::ViewBox;

fn full_caps() -> VideoCapabilities {
    VideoCapabilities {
        supported: true,
        supports_hardware_decode: true,
        supports_external_texture: true,
        supports_rate_control: true,
        supports_pip: true,
        reserved0: 0,
        reserved1: 0,
        reserved2: 0,
    }
}

fn playing_snap(pos_ms: u64, dur_ms: u64) -> VideoPlaybackSnapshot {
    VideoPlaybackSnapshot {
        position_ms: pos_ms,
        duration_ms: dur_ms,
        buffered_ms: dur_ms / 2,
        volume: 0.8,
        playback_rate: 1.0,
        video_width: 1920,
        video_height: 1080,
        state: VideoPlaybackState::Playing,
        muted: false,
        looping: false,
        allow_background_audio: false,
        reserved: 0,
    }
}

fn cmds_vec(sink: &VideoCommandSink) -> Vec<VideoControlCommand> {
    sink.iter().collect()
}

#[test]
fn doherty_spinner_never_flashes_under_300ms_and_shows_after_300ms() {
    let mut ctrl = VideoControlsController::new(VideoControlsConfig::default(), full_caps());
    let mut cmds = VideoCommandSink::new();
    let mut buf = playing_snap(10_000, 60_000);
    buf.state = VideoPlaybackState::Buffering;

    ctrl.sync_snapshot(buf, 1_000, &mut cmds);
    assert!(!ctrl.state().spinner_visible);
    assert_eq!(ctrl.next_deadline_ms(), Some(1_300));
    ctrl.tick(1_299, &mut cmds);
    assert!(!ctrl.state().spinner_visible);

    ctrl.sync_snapshot(playing_snap(10_100, 60_000), 1_299, &mut cmds);
    assert!(!ctrl.state().spinner_visible);

    ctrl.sync_snapshot(buf, 2_000, &mut cmds);
    ctrl.tick(2_300, &mut cmds);
    assert!(ctrl.state().spinner_visible);
    ctrl.sync_snapshot(playing_snap(10_200, 60_000), 2_400, &mut cmds);
    assert!(!ctrl.state().spinner_visible);
}

#[test]
fn hold_speed_disarms_when_paused_or_rate_unsupported_preventing_infinite_wakeup() {
    let mut caps = full_caps();
    caps.supports_rate_control = false;
    let mut ctrl = VideoControlsController::new(VideoControlsConfig::default(), caps);
    let mut cmds = VideoCommandSink::new();
    ctrl.sync_snapshot(playing_snap(5_000, 60_000), 100, &mut cmds);

    ctrl.stage_pointer_down(200, 0.5, true);
    assert_eq!(ctrl.next_deadline_ms(), Some(550));
    ctrl.tick(550, &mut cmds);
    assert!(!ctrl.state().hold_speed_active);
    // Consumed hold MUST NOT re-schedule expired 550ms deadline!
    assert_ne!(ctrl.next_deadline_ms(), Some(550));
    // Releasing consumed hold does NOT spuriously toggle controls.
    assert!(ctrl.state().controls_visible);
    ctrl.stage_pointer_up(700, &mut cmds);
    assert!(ctrl.state().controls_visible);
    assert!(cmds.is_empty());
}

#[test]
fn hold_for_2x_engages_restores_on_release_cancel_pause_and_scrub_entry() {
    let mut ctrl = VideoControlsController::new(VideoControlsConfig::default(), full_caps());
    let mut cmds = VideoCommandSink::new();
    let mut snap = playing_snap(5_000, 60_000);
    snap.playback_rate = 1.25;
    ctrl.sync_snapshot(snap, 100, &mut cmds);

    ctrl.stage_pointer_down(200, 0.5, true);
    ctrl.tick(550, &mut cmds);
    assert!(ctrl.state().hold_speed_active);
    assert_eq!(cmds_vec(&cmds), vec![VideoControlCommand::SetPlaybackRate(2.0)]);
    cmds.clear();

    // Entering scrub mid-hold restores prior rate cleanly.
    ctrl.begin_scrub(600, 0.4, None::<fn(u64, u64) -> Option<ScrubPreviewFrame>>, &mut cmds);
    assert!(!ctrl.state().hold_speed_active);
    assert_eq!(cmds_vec(&cmds), vec![VideoControlCommand::SetPlaybackRate(1.25)]);
    ctrl.cancel_scrub(650);
    cmds.clear();

    // Mid-flight cancel also restores rate.
    ctrl.stage_pointer_down(1_000, 0.8, false);
    ctrl.tick(1_400, &mut cmds);
    assert!(ctrl.state().hold_speed_active);
    cmds.clear();
    ctrl.stage_pointer_cancel(&mut cmds);
    assert!(!ctrl.state().hold_speed_active);
    assert_eq!(cmds_vec(&cmds), vec![VideoControlCommand::SetPlaybackRate(1.25)]);
}

#[test]
fn auto_hide_schedules_on_play_button_and_respects_focus_hover_and_reduced_motion() {
    let mut ctrl = VideoControlsController::new(VideoControlsConfig::default(), full_caps());
    let mut cmds = VideoCommandSink::new();
    let mut paused = playing_snap(1_000, 60_000);
    paused.state = VideoPlaybackState::Paused;
    ctrl.sync_snapshot(paused, 100, &mut cmds);
    cmds.clear();

    // Clicking Play button schedules auto-hide at now + 3000ms.
    ctrl.toggle_play_pause(200, &mut cmds);
    assert_eq!(cmds_vec(&cmds), vec![VideoControlCommand::Play]);
    assert_eq!(ctrl.next_deadline_ms(), Some(3_200));

    // Focusing controls cancels auto-hide so focused buttons are never hidden.
    ctrl.set_controls_focused(true, 1_000);
    assert_eq!(ctrl.next_deadline_ms(), None);
    ctrl.tick(5_000, &mut cmds);
    assert!(ctrl.state().controls_visible);

    // Blurring re-arms auto-hide; hovering scrub pauses it again.
    ctrl.set_controls_focused(false, 5_000);
    assert_eq!(ctrl.next_deadline_ms(), Some(8_000));
    ctrl.hover_scrub(0.5, None::<fn(u64, u64) -> Option<ScrubPreviewFrame>>);
    assert_eq!(ctrl.next_deadline_ms(), None);
    ctrl.leave_scrub(6_000);
    assert_eq!(ctrl.next_deadline_ms(), Some(9_000));

    // Reduced motion disables auto-hide completely.
    let mut rm = ctrl.config().clone();
    rm.reduced_motion = true;
    ctrl.set_config(rm);
    assert_eq!(ctrl.next_deadline_ms(), None);
    ctrl.tick(20_000, &mut cmds);
    assert!(ctrl.state().controls_visible);
}

#[test]
fn transactional_media_key_swap_flushes_old_key_and_protects_pending_resume_seek() {
    let store = std::sync::Arc::new(MemoryResumeStore::new());
    let s1 = std::sync::Arc::clone(&store);
    let s2 = std::sync::Arc::clone(&store);
    let s3 = std::sync::Arc::clone(&store);

    let mut ctrl = VideoControlsController::new(VideoControlsConfig::default(), full_caps());
    ctrl.set_resume_store(Some(Box::new(FnResumeStore::new(
        move |k| s1.load(k),
        move |k, p| s2.save(k, p),
        move |k| s3.clear(k),
    ))));

    let mut cmds = VideoCommandSink::new();
    ctrl.set_media_key("ep-1", 120_000, 100, &mut cmds);
    ctrl.sync_snapshot(playing_snap(45_000, 120_000), 3_000, &mut cmds);
    cmds.clear();

    // Save resume position for ep-2, then swap from ep-1 -> ep-2.
    store.save("ep-2", 62_000);
    ctrl.set_media_key("ep-2", 180_000, 3_500, &mut cmds);
    assert_eq!(store.load("ep-1"), Some(45_000), "old media position flushed under old key");
    assert_eq!(cmds_vec(&cmds), vec![VideoControlCommand::SeekMs(62_000)]);
    cmds.clear();

    // Stale pre-seek snapshot at pos=0 MUST NOT overwrite position or clobber ep-2's resume!
    ctrl.sync_snapshot(playing_snap(0, 180_000), 3_600, &mut cmds);
    assert_eq!(ctrl.state().playback.position_ms, 62_000);
    assert_eq!(store.load("ep-2"), Some(62_000));

    // Once host catches up near target, normal progress saving resumes.
    ctrl.sync_snapshot(playing_snap(63_000, 180_000), 6_000, &mut cmds);
    assert_eq!(ctrl.state().playback.position_ms, 63_000);
    assert_eq!(store.load("ep-2"), Some(63_000));
}

#[test]
fn rtl_scrub_velocity_handoff_reversal_and_duration_change() {
    let cfg = VideoControlsConfig {
        rtl: true,
        ..VideoControlsConfig::default()
    };
    let mut ctrl = VideoControlsController::new(cfg, full_caps());
    let mut cmds = VideoCommandSink::new();
    ctrl.sync_snapshot(playing_snap(10_000, 100_000), 100, &mut cmds);
    cmds.clear();

    let provider = |ms: u64, dur: u64| {
        let idx = ((ms * 4) / dur.max(1)).min(3) as u32;
        Some(ScrubPreviewFrame {
            uri: "/sprites/clip.webp".into(),
            view_box: ViewBox::grid_cell(4, 1, idx, 0),
        })
    };

    // RTL: physical left (0.2) corresponds to 80% along timeline!
    ctrl.begin_scrub(1_000, 0.8, Some(provider), &mut cmds);
    assert_eq!(ctrl.state().scrub.preview_ms.0, 20_000);
    ctrl.update_scrub(1_100, 0.4, Some(provider));
    assert_eq!(ctrl.state().scrub.preview_ms.0, 60_000);
    assert!(ctrl.state().scrub.velocity_ratio_per_sec > 0.0);

    // Mid-drag reversal flips velocity sign.
    ctrl.update_scrub(1_200, 0.7, Some(provider));
    assert_eq!(ctrl.state().scrub.preview_ms.0, 30_000);
    assert!(ctrl.state().scrub.velocity_ratio_per_sec < 0.0);

    // Mid-drag duration update rescales preview_ms cleanly.
    ctrl.sync_snapshot(playing_snap(10_000, 200_000), 1_250, &mut cmds);
    assert_eq!(ctrl.state().scrub.preview_ms.0, 60_000);

    let commit = ctrl.commit_scrub(1_300, &mut cmds).expect("scrub committed");
    assert_eq!(commit.position_ms.0, 60_000);
    assert!(commit.release_velocity < 0.0, "release velocity handoff must preserve drag direction");
    assert_eq!(cmds_vec(&cmds), vec![VideoControlCommand::SeekMs(60_000)]);
}

#[test]
fn keyboard_arrows_fullscreen_captions_and_ime_text_input_guards() {
    let mut ctrl = VideoControlsController::new(VideoControlsConfig::default(), full_caps());
    let mut cmds = VideoCommandSink::new();
    ctrl.sync_snapshot(playing_snap(20_000, 60_000), 100, &mut cmds);
    cmds.clear();

    let mut in_text = VideoKeyInput::plain(VideoKey::ArrowRight);
    in_text.target_is_text_input = true;
    assert_eq!(ctrl.handle_key(in_text, 200, &mut cmds), VideoKeyOutcome::Ignored);

    let mut composing = VideoKeyInput::plain(VideoKey::KeyF);
    composing.is_composing = true;
    assert_eq!(ctrl.handle_key(composing, 200, &mut cmds), VideoKeyOutcome::Ignored);
    assert!(cmds.is_empty());

    assert_eq!(
        ctrl.handle_key(VideoKeyInput::plain(VideoKey::KeyF), 300, &mut cmds),
        VideoKeyOutcome::Handled
    );
    assert_eq!(cmds_vec(&cmds), vec![VideoControlCommand::SetFullscreen(true)]);
    cmds.clear();

    // Escape exits fullscreen cleanly.
    assert_eq!(
        ctrl.handle_key(VideoKeyInput::plain(VideoKey::Escape), 350, &mut cmds),
        VideoKeyOutcome::Handled
    );
    assert_eq!(cmds_vec(&cmds), vec![VideoControlCommand::SetFullscreen(false)]);
    cmds.clear();

    assert_eq!(
        ctrl.handle_key(VideoKeyInput::plain(VideoKey::KeyC), 400, &mut cmds),
        VideoKeyOutcome::Handled
    );
    assert_eq!(cmds_vec(&cmds), vec![VideoControlCommand::SetCaptionsEnabled(true)]);
    cmds.clear();

    assert_eq!(
        ctrl.handle_key(VideoKeyInput::plain(VideoKey::ArrowUp), 500, &mut cmds),
        VideoKeyOutcome::Handled
    );
    assert_eq!(cmds_vec(&cmds), vec![VideoControlCommand::SetVolume(0.85)]);
}

#[test]
fn touch_double_tap_accumulates_and_reverses_direction() {
    let mut ctrl = VideoControlsController::new(VideoControlsConfig::default(), full_caps());
    let mut cmds = VideoCommandSink::new();
    ctrl.sync_snapshot(playing_snap(30_000, 120_000), 100, &mut cmds);
    cmds.clear();

    // Double-tap right (+10s), triple-tap right (+20s).
    ctrl.stage_pointer_down(1_000, 0.85, true);
    ctrl.stage_pointer_up(1_020, &mut cmds);
    ctrl.stage_pointer_down(1_120, 0.85, true);
    ctrl.stage_pointer_up(1_140, &mut cmds);
    assert_eq!(cmds_vec(&cmds), vec![VideoControlCommand::SeekMs(40_000)]);
    assert_eq!(ctrl.state().skip_feedback.unwrap().total_delta_ms.0, 10_000);
    cmds.clear();

    ctrl.stage_pointer_down(1_240, 0.85, true);
    ctrl.stage_pointer_up(1_260, &mut cmds);
    assert_eq!(cmds_vec(&cmds), vec![VideoControlCommand::SeekMs(50_000)]);
    assert_eq!(ctrl.state().skip_feedback.unwrap().total_delta_ms.0, 20_000);
    cmds.clear();

    // Mid-streak reversal to left zone starts fresh -10s streak.
    ctrl.stage_pointer_down(1_360, 0.15, true);
    ctrl.stage_pointer_up(1_380, &mut cmds);
    ctrl.stage_pointer_down(1_460, 0.15, true);
    ctrl.stage_pointer_up(1_480, &mut cmds);
    assert_eq!(cmds_vec(&cmds), vec![VideoControlCommand::SeekMs(40_000)]);
    assert_eq!(ctrl.state().skip_feedback.unwrap().direction, SkipDirection::Back);
    assert_eq!(ctrl.state().skip_feedback.unwrap().total_delta_ms.0, 10_000);
}

#[test]
fn memory_resume_store_updates_existing_key_in_place_and_time_formatting() {
    let store = MemoryResumeStore::new();
    store.save("clip-1", 10_000);
    store.save("clip-1", 25_000);
    assert_eq!(store.load("clip-1"), Some(25_000));
    store.clear("clip-1");
    assert_eq!(store.load("clip-1"), None);

    let mut buf = String::with_capacity(16);
    format_media_time_into(3_909_000, &mut buf);
    assert_eq!(buf, "1:05:09");
    assert_eq!(format_media_time(83_000), "1:23");
    assert_eq!(format_rate_label(2.0), "2×");
    assert_eq!(format_rate_label(1.5), "1.5×");
    assert_eq!(format_rate_label(1.25), "1.25×");
}

#[test]
fn generation_fencing_pending_seek_ttl_pointer_id_and_nan_hold_rate() {
    let store = MemoryResumeStore::new();
    store.save("clip-b", 40_000);

    let cfg = VideoControlsConfig {
        hold_speed_rate: f32::NAN,
        ..VideoControlsConfig::default()
    };
    let mut ctrl = VideoControlsController::new(cfg, full_caps());
    ctrl.set_resume_store(Some(Box::new(store)));
    let mut cmds = VideoCommandSink::new();

    let g1 = ctrl.set_media_key("clip-a", 100_000, 100, &mut cmds);
    ctrl.sync_snapshot_for_generation(g1, playing_snap(15_000, 100_000), 200, &mut cmds);
    cmds.clear();

    // NaN configured hold rate falls back cleanly to policy 2.0x and derives announcement.
    ctrl.stage_pointer_down_with_id(1_000, 7, 0.5, 0.5, false);
    // Secondary pointer down/up must not hijack pointer 7's active hold.
    ctrl.stage_pointer_down_with_id(1_050, 8, 0.2, 0.2, false);
    ctrl.stage_pointer_up_with_id(1_060, 8, &mut cmds);
    assert!(cmds.is_empty());
    ctrl.tick(1_360, &mut cmds);
    assert!(ctrl.state().hold_speed_active);
    assert_eq!(ctrl.state().playback.playback_rate, 2.0);
    assert_eq!(ctrl.state().announcement, "2× speed");
    cmds.clear();
    ctrl.stage_pointer_cancel_with_id(7, &mut cmds);
    assert!(!ctrl.state().hold_speed_active);
    assert_eq!(cmds_vec(&cmds), vec![VideoControlCommand::SetPlaybackRate(1.0)]);
    cmds.clear();

    // Drag movement before hold engages disarms the hold so release neither boosts nor toggles play.
    ctrl.stage_pointer_down_with_id(2_000, 9, 0.5, 0.5, false);
    ctrl.stage_pointer_move_with_id(9, 0.7, 0.5);
    ctrl.tick(2_400, &mut cmds);
    assert!(!ctrl.state().hold_speed_active);
    ctrl.stage_pointer_up_with_id(2_450, 9, &mut cmds);
    assert!(cmds.is_empty());

    // Media swap increments generation, resets playback state/announcement, and fences stale g1.
    let g2 = ctrl.set_media_key("clip-b", 120_000, 3_000, &mut cmds);
    assert_ne!(g1, g2);
    assert_eq!(ctrl.state().playback.state, VideoPlaybackState::Idle);
    assert!(ctrl.state().announcement.is_empty());
    assert_eq!(cmds_vec(&cmds), vec![VideoControlCommand::SeekMs(40_000)]);
    cmds.clear();
    assert!(!ctrl.sync_snapshot_for_generation(g1, playing_snap(15_000, 100_000), 3_100, &mut cmds));
    assert_eq!(ctrl.state().playback.position_ms, 40_000);

    // Failed resume seek expires cleanly after TTL so earlier snapshots are not suppressed forever.
    ctrl.tick(8_500, &mut cmds);
    assert!(ctrl.sync_snapshot_for_generation(g2, playing_snap(2_000, 120_000), 8_600, &mut cmds));
    assert_eq!(ctrl.state().playback.position_ms, 2_000);

    // Final release sampling in commit_scrub_at seeks to the release ratio with non-zero velocity.
    ctrl.begin_scrub::<fn(u64, u64) -> Option<ScrubPreviewFrame>>(9_000, 0.25, None, &mut cmds);
    cmds.clear();
    let commit = ctrl.commit_scrub_at(9_100, Some(0.5), &mut cmds).expect("commit");
    assert_eq!(commit.position_ms.0, 60_000);
    assert!(commit.release_velocity > 0.0, "expected positive scrub velocity, got {}", commit.release_velocity);
    assert_eq!(cmds_vec(&cmds), vec![VideoControlCommand::SeekMs(60_000)]);
}

#[test]
fn held_key_repeat_suppression_escape_cancel_and_teardown() {
    let mut ctrl = VideoControlsController::new(VideoControlsConfig::default(), full_caps());
    let mut cmds = VideoCommandSink::new();
    ctrl.sync_snapshot(playing_snap(30_000, 120_000), 100, &mut cmds);
    cmds.clear();

    // Repeated toggle keys (Space, K, M, F, C, P) must be ignored while arrows keep stepping.
    for key in [
        VideoKey::Space,
        VideoKey::KeyK,
        VideoKey::KeyM,
        VideoKey::KeyF,
        VideoKey::KeyC,
        VideoKey::KeyP,
    ] {
        let mut rep = VideoKeyInput::plain(key);
        rep.repeat = true;
        assert_eq!(ctrl.handle_key(rep, 200, &mut cmds), VideoKeyOutcome::Ignored);
    }
    assert!(cmds.is_empty());
    let mut rep_right = VideoKeyInput::plain(VideoKey::ArrowRight);
    rep_right.repeat = true;
    assert_eq!(ctrl.handle_key(rep_right, 250, &mut cmds), VideoKeyOutcome::Handled);
    assert_eq!(cmds_vec(&cmds), vec![VideoControlCommand::SeekMs(35_000)]);
    cmds.clear();

    // Escape cancels active scrub so a subsequent commit_scrub_at returns None (no false commit).
    ctrl.begin_scrub::<fn(u64, u64) -> Option<ScrubPreviewFrame>>(500, 0.25, None, &mut cmds);
    assert_eq!(ctrl.handle_key(VideoKeyInput::plain(VideoKey::Escape), 550, &mut cmds), VideoKeyOutcome::Handled);
    assert_eq!(ctrl.commit_scrub_at(600, Some(0.8), &mut cmds), None);
    assert!(cmds.is_empty());

    // Centralized teardown restores hold speed, clears skip_feedback/hover/tap/focus, and clears timers.
    ctrl.stage_pointer_down_with_id(1_000, 3, 0.5, 0.5, false);
    ctrl.tick(1_400, &mut cmds);
    assert!(ctrl.state().hold_speed_active);
    cmds.clear();
    ctrl.set_controls_focused(true, 1_450);
    ctrl.hover_scrub::<fn(u64, u64) -> Option<ScrubPreviewFrame>>(0.4, None);
    // Double-tap right populates skip_feedback HUD; switching to native controls must clear it.
    ctrl.stage_pointer_cancel(&mut cmds);
    cmds.clear();
    ctrl.stage_pointer_down(1_500, 0.85, true);
    ctrl.stage_pointer_up(1_510, &mut cmds);
    ctrl.stage_pointer_down(1_560, 0.85, true);
    ctrl.stage_pointer_up(1_570, &mut cmds);
    assert!(ctrl.state().skip_feedback.is_some());
    cmds.clear();

    ctrl.teardown_custom_interactions(None, &mut cmds);
    assert!(!ctrl.state().hold_speed_active);
    assert!(!ctrl.state().scrub.hovering);
    assert!(ctrl.state().skip_feedback.is_none());
    assert_eq!(ctrl.next_deadline_ms(), None);

    // Re-entering custom controls with an explicit clock rearms auto-hide from that timestamp.
    ctrl.on_custom_controls_entered(Some(10_000));
    assert!(ctrl.state().controls_visible);
    assert_eq!(ctrl.next_deadline_ms(), Some(10_000 + DEFAULT_CONTROLS_AUTO_HIDE_MS));
    ctrl.tick(10_000 + DEFAULT_CONTROLS_AUTO_HIDE_MS, &mut cmds);
    assert!(!ctrl.state().controls_visible);

    // Default-view re-entry (no clock_ms -> None) must NOT schedule an expired deadline; it
    // defers arming until the next fresh monotonic timestamp arrives.
    ctrl.teardown_custom_interactions(None, &mut cmds);
    ctrl.on_custom_controls_entered(None);
    assert!(ctrl.state().controls_visible);
    assert_eq!(ctrl.next_deadline_ms(), None, "deferred re-entry must not arm expired deadline");
    ctrl.sync_snapshot(playing_snap(55_000, 120_000), 50_000, &mut cmds);
    assert_eq!(ctrl.next_deadline_ms(), Some(50_000 + DEFAULT_CONTROLS_AUTO_HIDE_MS));
    ctrl.tick(50_000 + DEFAULT_CONTROLS_AUTO_HIDE_MS, &mut cmds);
    assert!(!ctrl.state().controls_visible);
}

#[test]
fn pip_toggle_separates_requested_from_host_confirmed_state() {
    use crate::VideoEvent;

    let mut ctrl = VideoControlsController::new(VideoControlsConfig::default(), full_caps());
    let mut cmds = VideoCommandSink::new();
    assert!(ctrl.toggle_pip(&mut cmds));
    let g1 = ctrl.state().pip_request_gen;
    assert_eq!(g1, 1);
    assert!(ctrl.state().pip_requested);
    assert!(ctrl.state().pip_in_flight);
    assert!(!ctrl.state().pip_active, "must not mark active before host confirms");
    assert!(ctrl.state().announcement.is_empty(), "must not announce before host confirms");
    assert_eq!(cmds_vec(&cmds), vec![VideoControlCommand::SetPictureInPicture(true)]);
    cmds.clear();

    // Duplicate tap while g1 is still in-flight coalesces cleanly without bumping generation.
    assert!(!ctrl.toggle_pip(&mut cmds));
    assert_eq!(ctrl.state().pip_request_gen, g1);
    assert!(cmds.is_empty());

    // Host rejection reconciles requested back to inactive cleanly and clears in-flight.
    assert!(ctrl.handle_video_event(&VideoEvent::PipChanged {
        session_id: 1, active: false, rejected: true, request_gen: g1,
    }));
    assert!(!ctrl.state().pip_requested);
    assert!(!ctrl.state().pip_in_flight);
    assert!(!ctrl.state().pip_active);
    assert!(ctrl.state().announcement.is_empty());

    // Second request bumps generation; stale g1 or future g99 events are fenced cleanly.
    assert!(ctrl.toggle_pip(&mut cmds));
    let g2 = ctrl.state().pip_request_gen;
    assert_eq!(g2, 2);
    assert!(!ctrl.handle_video_event(&VideoEvent::PipChanged {
        session_id: 1, active: false, rejected: true, request_gen: g1,
    }));
    assert!(!ctrl.handle_video_event(&VideoEvent::PipChanged {
        session_id: 1, active: true, rejected: false, request_gen: 99,
    }));
    // Wrong session id or stale media generation is rejected by session-scoped handler.
    let mg = ctrl.media_generation();
    assert!(!ctrl.handle_video_event_for_session(1, mg, &VideoEvent::PipChanged {
        session_id: 2, active: true, rejected: false, request_gen: g2,
    }));
    assert!(!ctrl.handle_video_event_for_session(1, mg.wrapping_add(1), &VideoEvent::PipChanged {
        session_id: 1, active: true, rejected: false, request_gen: g2,
    }));
    assert!(ctrl.state().pip_requested, "fenced events must not alter pending request");

    // Host confirmation updates active state and announces once.
    assert!(ctrl.handle_video_event_for_session(1, mg, &VideoEvent::PipChanged {
        session_id: 1, active: true, rejected: false, request_gen: g2,
    }));
    assert!(ctrl.state().pip_active);
    assert!(ctrl.state().pip_requested);
    assert!(!ctrl.state().pip_in_flight);
    assert_eq!(ctrl.state().announcement, "Entered Picture-in-Picture");
    cmds.clear();

    // Exit request rejection (e.g. Android unsupported programmatic exit) reconciles requested back to active.
    assert!(ctrl.toggle_pip(&mut cmds));
    let g3 = ctrl.state().pip_request_gen;
    assert!(!ctrl.state().pip_requested);
    assert!(ctrl.state().pip_active);
    assert!(ctrl.handle_video_event(&VideoEvent::PipChanged {
        session_id: 1, active: true, rejected: true, request_gen: g3,
    }));
    assert!(ctrl.state().pip_active);
    assert!(ctrl.state().pip_requested, "rejected exit must restore pip_requested=true");

    // Unsolicited OS exit (request_gen == 0) clears both states and announces exit.
    assert!(ctrl.handle_video_event(&VideoEvent::PipChanged {
        session_id: 1, active: false, rejected: false, request_gen: 0,
    }));
    assert!(!ctrl.state().pip_active);
    assert!(!ctrl.state().pip_requested);
    assert_eq!(ctrl.state().announcement, "Exited Picture-in-Picture");
}
