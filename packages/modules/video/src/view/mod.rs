//! Composable `view!` video player surface and familiar controls overlay (`features = ["view"]`).

mod controls;
mod transport;

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;

use nativeview_abi::{ColorRgba, InteractionEvent, NV_POINTER_TYPE_TOUCH};
use nativeview_media_fit::{Framing, ImageFit, ImageSampling};
use nativeview_reactive::{create_effect, on_cleanup, CopyProp, LocalSignal, Memo};
use nativeview_style::TypedStyle;
use nativeview_tables::tables::{AriaRole, Interaction, PointerCaptureMode, Position};
use nativeview_view::{component, table_effect, AnyView, AriaProps, Modifier, Node, Prop, Show, View};

use crate::controls::{
    ScrubPreviewFrame, VideoCommandSink, VideoControlCommand, VideoControlsController, VideoKey,
    VideoKeyInput, VideoKeyOutcome,
};
use crate::table::{VideoPlayer, VideoSessionId};
use crate::VideoEvent;

use self::controls::{build_overlay, is_key_eligible, FocusedControl, OverlayPointers};

/// Disposal guard returned by [`VideoEventSubscriber`] and invoked automatically on session swap,
/// subscriber replacement, or view unmount.
pub type VideoEventSubscription = Box<dyn FnOnce() + 'static>;

/// Scoped host event subscriber bridging Direct-FFI push streams (e.g. `EVENT_PIP_CHANGED`) into
/// [`VideoControlsController::handle_video_event_for_session`] for the active `session_id`.
pub type VideoEventSubscriber =
    Arc<dyn Fn(u32, Box<dyn Fn(VideoEvent) + 'static>) -> VideoEventSubscription + Send + Sync>;

/// Optional storyboard frame renderer invoked with the resolved frame and shared [`Framing`]
/// (`ImageFit::Cover` + `frame.view_box`).
pub type ScrubPreviewRenderer = Arc<dyn Fn(&ScrubPreviewFrame, Framing) -> AnyView + Send + Sync>;

/// Optional callback invoked when a scrub drag commits with `(target_ms, release_velocity)`.
pub type ScrubCommitCallback = Arc<dyn Fn(u64, f32) + Send + Sync>;

/// Presentation & familiar overlay props for [`VideoPlayerView`].
#[derive(Clone)]
pub struct VideoPlayerViewProps {
    /// Live control-plane session id (`0` = SSR / `initial_src` bootstrap).
    pub session_id: VideoSessionId,
    /// Shared framing (`fit`, `position`, `view_box`); defaults to `ImageFit::Contain` matching
    /// [`VideoPlayer`].
    pub framing: Framing,
    /// Texture sampling filter.
    pub sampling: ImageSampling,
    /// Optional poster image URI.
    pub poster_uri: String,
    /// Optional SSR bootstrap media URI when `session_id == 0`.
    pub initial_src: String,
    /// Use host-native controls (`true`) or mount the familiar custom overlay (`false`).
    pub native_controls: bool,
    /// Request Picture-in-Picture presentation.
    pub pip: bool,
    /// Accessible region label for screen readers.
    pub aria_label: String,
    /// Reactive host deadline scheduler invoked whenever `controller.next_deadline_ms()` changes
    /// (and with `None` on disposal or scheduler swap).
    pub on_schedule_deadline: Option<Arc<dyn Fn(Option<u64>) + Send + Sync>>,
    /// Optional scrub storyboard thumbnail provider (`(preview_ms, duration_ms) -> Option<ScrubPreviewFrame>`).
    pub preview_provider: Option<Arc<dyn Fn(u64, u64) -> Option<ScrubPreviewFrame> + Send + Sync>>,
    /// Optional custom storyboard frame renderer receiving `(frame, Framing)` (e.g. `Image`).
    pub render_preview_frame: Option<ScrubPreviewRenderer>,
    /// Optional callback receiving `(target_ms, release_velocity)` when a scrub drag commits.
    pub on_scrub_commit: Option<ScrubCommitCallback>,
    /// Optional monotonic clock (`ms`) queried when re-entering custom controls so auto-hide
    /// rearms from current time rather than a stale pointer timestamp.
    pub clock_ms: Option<Arc<dyn Fn() -> u64 + Send + Sync>>,
    /// Optional scoped host event subscriber delivering [`VideoEvent`] push updates (such as
    /// authoritative [`VideoEvent::PipChanged`]) fenced by active `session_id` and media generation.
    pub subscribe_events: Option<VideoEventSubscriber>,
}

impl Default for VideoPlayerViewProps {
    fn default() -> Self {
        Self {
            session_id: VideoSessionId::NONE,
            framing: Framing::new(ImageFit::Contain),
            sampling: ImageSampling::Auto,
            poster_uri: String::new(),
            initial_src: String::new(),
            native_controls: false,
            pip: false,
            aria_label: "Video player".to_owned(),
            on_schedule_deadline: None,
            preview_provider: None,
            render_preview_frame: None,
            on_scrub_commit: None,
            clock_ms: None,
            subscribe_events: None,
        }
    }
}

/// Composable `view!` video player wiring `nv.video_player` framing & PiP alongside familiar
/// controls: press-and-hold speed boost, keyboard arrow/media shortcuts with IME/text-input,
/// repeat, and focused-control guards, interactive RTL-aware scrubber with storyboard preview,
/// volume slider, playback rate selector, captions, fullscreen, Picture-in-Picture, and
/// Doherty-threshold (300 ms) loading spinner.
#[component]
pub fn VideoPlayerView(
    props: Prop<VideoPlayerViewProps>,
    controller: LocalSignal<VideoControlsController>,
    on_command: Arc<dyn Fn(VideoControlCommand) + Send + Sync>,
) -> impl View {
    let props_copy: CopyProp<VideoPlayerViewProps> = props.into_copy();
    let focus_target = LocalSignal::new(FocusedControl::None);
    let pointers = OverlayPointers::new();

    let on_cmd_dispatch = Arc::clone(&on_command);
    let dispatch: Arc<dyn Fn(&VideoCommandSink) + 'static> = Arc::new(move |cmds: &VideoCommandSink| {
        for c in cmds.iter() {
            on_cmd_dispatch(c);
        }
    });

    // Narrow reactive memos isolate steady-state playback/pointer updates from string cloning.
    let native_controls_memo = Memo::new(move || props_copy.with(|p| p.native_controls));
    let session_id_memo = Memo::new(move || props_copy.with(|p| p.session_id));
    let prop_pip_memo = Memo::new(move || props_copy.with(|p| p.pip));
    // Interactive PiP controls require a live session + reconciliation subscriber so `pip_in_flight`
    // can never strand indefinitely on an unsubscribed default `VideoPlayerView`.
    let pip_reconciled = Memo::new(move || {
        props_copy.with(|p| !p.session_id.is_none() && p.subscribe_events.is_some())
    });
    let media_gen_memo = Memo::new(move || controller.with(VideoControlsController::media_generation));
    let pip_in_flight_memo = Memo::new(move || controller.with(|c| c.state().pip_in_flight));

    // Scoped host push-event subscription keyed strictly by `(session_id, media_gen, subscriber ptr)`.
    // Unrelated prop updates (e.g. `pip` flipping `true -> false`) never dispose/resubscribe.
    // Session changes reset session-specific PiP state; subscriber-only swaps cancel in-flight only.
    type SubKey = (VideoSessionId, u64, Option<VideoEventSubscriber>);
    let active_event_sub: Rc<RefCell<Option<VideoEventSubscription>>> = Rc::new(RefCell::new(None));
    let active_sub_key: Rc<RefCell<Option<SubKey>>> = Rc::new(RefCell::new(None));
    let sub_token = Arc::new(AtomicU64::new(0));
    let had_sub = Rc::new(Cell::new(false));
    let active_event_sub_eff = Rc::clone(&active_event_sub);
    let active_sub_key_eff = Rc::clone(&active_sub_key);
    let sub_token_eff = Arc::clone(&sub_token);
    create_effect(move || {
        let sid = session_id_memo.get();
        let expected_gen = media_gen_memo.get();
        let cur_sub = props_copy.with(|p| p.subscribe_events.clone());
        let unchanged = active_sub_key_eff.borrow().as_ref().is_some_and(|(os, og, osub)| {
            *os == sid && *og == expected_gen && match (osub.as_ref(), cur_sub.as_ref()) {
                (Some(a), Some(b)) => Arc::ptr_eq(a, b),
                (None, None) => true,
                _ => false,
            }
        });
        if unchanged {
            return;
        }
        let prev_sid = active_sub_key_eff.borrow().as_ref().map_or(VideoSessionId::NONE, |(os, _, _)| *os);
        let session_changed = !prev_sid.is_none() && prev_sid != sid;
        let token = sub_token_eff.fetch_add(1, Ordering::SeqCst) + 1;
        if let Some(dispose) = active_event_sub_eff.borrow_mut().take() {
            dispose();
        }
        if session_changed {
            had_sub.set(false);
            controller.with_mut(VideoControlsController::reset_session_pip_state);
        } else if had_sub.replace(false) {
            controller.with_mut(VideoControlsController::cancel_pending_pip_request);
        }
        *active_sub_key_eff.borrow_mut() = Some((sid, expected_gen, cur_sub.clone()));
        if !sid.is_none()
            && let Some(sub) = cur_sub
        {
            had_sub.set(true);
            let sub_token_cb = Arc::clone(&sub_token_eff);
            let guard = sub(
                sid.0,
                Box::new(move |ev: VideoEvent| {
                    if sub_token_cb.load(Ordering::SeqCst) != token {
                        return;
                    }
                    let _ = controller.try_write(|c| {
                        let _ = c.handle_video_event_for_session(sid.0, expected_gen, &ev);
                    });
                }),
            );
            *active_event_sub_eff.borrow_mut() = Some(guard);
        }
    });

    // Track the latest unapplied external `props.pip` desire per session without discarding it while
    // unreconciled or while an earlier transition is in-flight; once reconciled and idle,
    // apply it once so an unchanged static `props.pip = true` never swallows an explicit user exit.
    let d_prop_pip = Arc::clone(&dispatch);
    let last_prop_pip: Rc<Cell<Option<(VideoSessionId, bool)>>> = Rc::new(Cell::new(None));
    let pending_prop_pip: Rc<Cell<Option<bool>>> = Rc::new(Cell::new(None));
    create_effect(move || {
        let sid = session_id_memo.get();
        let reconciled = pip_reconciled.get();
        let in_flight = pip_in_flight_memo.get();
        let next = prop_pip_memo.get();
        if last_prop_pip.replace(Some((sid, next))) != Some((sid, next)) {
            pending_prop_pip.set(Some(next));
        }
        if reconciled && !in_flight
            && let Some(desired) = pending_prop_pip.get()
        {
            pending_prop_pip.set(None);
            let mut cmds = VideoCommandSink::new();
            controller.with_mut(|c| {
                if c.state().pip_active != desired {
                    let _ = c.request_pip(desired, &mut cmds);
                }
            });
            d_prop_pip(&cmds);
        }
    });

    let pip_memo = Memo::new(move || {
        if pip_reconciled.get() {
            controller.with(|c| {
                let st = c.state();
                (st.pip_requested, st.pip_request_gen)
            })
        } else {
            (prop_pip_memo.get(), 0u32)
        }
    });
    let deadline_memo = Memo::new(move || {
        if native_controls_memo.get() {
            None
        } else {
            controller.with(VideoControlsController::next_deadline_ms)
        }
    });
    let time_secs = Memo::new(move || {
        controller.with(|c| {
            let st = c.state();
            let shown_ms = if st.scrub.dragging || st.scrub.hovering {
                st.scrub.preview_ms.0
            } else {
                st.playback.position_ms
            };
            (shown_ms / 1000, st.playback.duration_ms / 1000)
        })
    });

    // Clear active slider pointer ownership whenever media generation changes.
    let ptrs_media = pointers.clone();
    create_effect(move || {
        let _ = media_gen_memo.get();
        ptrs_media.clear_active();
    });

    // Centralized teardown when switching to native controls, and clean auto-hide rearm on re-entry.
    let d_native = Arc::clone(&dispatch);
    let ptrs_native = pointers.clone();
    let was_native = Rc::new(Cell::new(false));
    create_effect(move || {
        let is_native = native_controls_memo.get();
        let prev = was_native.replace(is_native);
        if is_native {
            ptrs_native.clear_active();
            focus_target.set(FocusedControl::None);
            let mut cmds = VideoCommandSink::new();
            controller.with_mut(|c| c.teardown_custom_interactions(None, &mut cmds));
            d_native(&cmds);
        } else if prev {
            // Never fall back to a stale timestamp or `0` (which would arm an immediately
            // expired deadline); pass `None` to defer arming until the next fresh timestamp arrives.
            let now_opt = props_copy.with(|p| p.clock_ms.as_ref().map(|f| f()));
            controller.with_mut(|c| c.on_custom_controls_entered(now_opt));
        }
    });

    // Reactively schedule/reschedule deadlines; cancel outgoing scheduler when replaced.
    type SchedFn = Arc<dyn Fn(Option<u64>) + Send + Sync>;
    let prev_sched: Rc<RefCell<Option<SchedFn>>> = Rc::new(RefCell::new(None));
    let last_deadline: Rc<Cell<Option<Option<u64>>>> = Rc::new(Cell::new(None));
    let prev_sched_eff = Rc::clone(&prev_sched);
    let last_deadline_eff = Rc::clone(&last_deadline);
    create_effect(move || {
        let next = deadline_memo.get();
        let cur_sched = props_copy.with(|p| p.on_schedule_deadline.clone());
        let sched_changed = match (prev_sched_eff.borrow().as_ref(), cur_sched.as_ref()) {
            (Some(a), Some(b)) => !Arc::ptr_eq(a, b),
            (None, None) => false,
            _ => true,
        };
        if sched_changed {
            if let Some(old) = prev_sched_eff.borrow().as_ref() {
                old(None);
            }
            *prev_sched_eff.borrow_mut() = cur_sched.clone();
            last_deadline_eff.set(Some(next));
            if let Some(sched) = cur_sched {
                sched(next);
            }
        } else if last_deadline_eff.get() != Some(next) {
            last_deadline_eff.set(Some(next));
            if let Some(sched) = cur_sched {
                sched(next);
            }
        }
    });

    // On disposal: invalidate subscription token first, dispose subscription, cancel pending PiP,
    // teardown custom interactions, and cancel any scheduled deadline.
    let on_cmd_cleanup = Arc::clone(&on_command);
    let prev_sched_clean = Rc::clone(&prev_sched);
    let ptrs_clean = pointers.clone();
    on_cleanup(move || {
        sub_token.fetch_add(1, Ordering::SeqCst);
        if let Some(dispose) = active_event_sub.borrow_mut().take() {
            dispose();
        }
        ptrs_clean.clear_active();
        let mut cmds = VideoCommandSink::new();
        let _ = controller.try_write(|c| {
            c.cancel_pending_pip_request();
            c.teardown_custom_interactions(None, &mut cmds);
        });
        for c in cmds.iter() {
            on_cmd_cleanup(c);
        }
        if let Some(old) = prev_sched_clean.borrow_mut().take() {
            old(None);
        }
    });

    let video_props_mod = table_effect(
        move || {
            props_copy.with(|p| {
                (
                    p.session_id,
                    p.framing,
                    p.sampling,
                    p.native_controls,
                    p.poster_uri.clone(),
                    p.initial_src.clone(),
                )
            })
        },
        move |tx, node, (sid, framing, sampling, native_controls, poster, init_src)| {
            tx.edit::<VideoPlayer>(node)
                .session_id(*sid)
                .framing(*framing)
                .sampling(*sampling)
                .controls(*native_controls)
                .poster_uri(poster)
                .initial_src(init_src);
        },
    );
    let video_pip_mod = table_effect(
        move || pip_memo.get(),
        move |tx, node, &(pip, pip_gen)| {
            tx.edit::<VideoPlayer>(node).pip(pip).pip_request_gen(pip_gen);
        },
    );

    let root_interaction = table_effect(
        move || !native_controls_memo.get(),
        move |tx, node, &interactive| {
            tx.edit::<Interaction>(node)
                .focusable(interactive)
                .tab_index(if interactive { Some(0) } else { None });
        },
    );

    let stage = build_stage(
        native_controls_memo,
        controller,
        Arc::clone(&dispatch),
        video_props_mod,
        video_pip_mod,
    );
    let d_overlay = Arc::clone(&dispatch);
    let ptrs_overlay = pointers.clone();
    let overlay_show = Show::new(
        move || !native_controls_memo.get(),
        move || {
            build_overlay(
                props_copy,
                controller,
                focus_target,
                pip_reconciled,
                ptrs_overlay.clone(),
                Arc::clone(&d_overlay),
                time_secs,
            )
        },
    );

    let d_key = Arc::clone(&dispatch);
    let ptrs_key = pointers;
    Node::new()
        .test_id("nv-video-player-root")
        .aria(
            AriaProps::new()
                .role(AriaRole::Region)
                .label(move || props_copy.with(|p| p.aria_label.clone())),
        )
        .with(root_interaction)
        .on_key(InteractionEvent::KeyDown, move |cx| {
            if cx.is_default_prevented() || native_controls_memo.get() {
                return;
            }
            let (input_opt, now_ms) = {
                let ev = cx.event();
                let Some(key) = VideoKey::from_dom_key(ev.key()) else {
                    return;
                };
                if key == VideoKey::KeyP && !pip_reconciled.get() {
                    return;
                }
                if !is_key_eligible(ev, key.allows_repeat()) {
                    return;
                }
                match focus_target.get() {
                    FocusedControl::Button if matches!(key, VideoKey::Space) => return,
                    FocusedControl::VolumeSlider
                        if key.allows_repeat() || key.is_scrub_key() =>
                    {
                        return;
                    }
                    FocusedControl::Scrubber if key.is_scrub_key() => {
                        return;
                    }
                    _ => {}
                }
                let now = ev.timestamp().0 / 1000;
                (
                    Some(VideoKeyInput {
                        key,
                        shift: ev.shift(),
                        ctrl: false,
                        alt: false,
                        meta: false,
                        is_composing: false,
                        target_is_text_input: false,
                        repeat: ev.repeat(),
                    }),
                    now,
                )
            };
            let Some(input) = input_opt else { return };
            let mut cmds = VideoCommandSink::new();
            if controller.with_mut(|c| c.handle_key(input, now_ms, &mut cmds))
                == VideoKeyOutcome::Handled
            {
                if input.key == VideoKey::Escape {
                    ptrs_key.clear_active();
                }
                cx.prevent_default();
                d_key(&cmds);
            }
        })
        .style(
            TypedStyle::col()
                .position(Position::Relative)
                .width_pct(100.0)
                .height_pct(100.0)
                .bg(ColorRgba::rgb(0, 0, 0)),
        )
        .child(stage)
        .child(overlay_show)
}

fn build_stage<M1: Modifier + 'static, M2: Modifier + 'static>(
    native_controls: Memo<bool>,
    controller: LocalSignal<VideoControlsController>,
    dispatch: Arc<dyn Fn(&VideoCommandSink) + 'static>,
    video_props_mod: M1,
    video_pip_mod: M2,
) -> Node {
    let stage_capture = table_effect(
        move || !native_controls.get(),
        move |tx, node, &interactive| {
            tx.edit::<Interaction>(node).capture_mode(if interactive {
                PointerCaptureMode::OnPrimaryDown
            } else {
                PointerCaptureMode::None
            });
        },
    );
    let (d_up, d_cancel, d_lost) = (Arc::clone(&dispatch), Arc::clone(&dispatch), dispatch);
    Node::new()
        .test_id("nv-video-stage")
        .style(TypedStyle::new().width_pct(100.0).height_pct(100.0))
        .with(video_props_mod)
        .with(video_pip_mod)
        .with(stage_capture)
        .on_pointer(InteractionEvent::PointerDown, move |cx| {
            if native_controls.get() { return; }
            let ev = cx.event();
            if !ev.is_primary() || ev.pointer_button() != 0 {
                return;
            }
            let now_ms = ev.timestamp().0 / 1000;
            let norm_x = ev.target_norm_x().unwrap_or(0.5);
            let norm_y = ev.target_norm_y().unwrap_or(0.5);
            let is_touch = ev.pointer_type() == NV_POINTER_TYPE_TOUCH;
            controller.with_mut(|c| {
                c.stage_pointer_down_with_id(now_ms, ev.pointer_id(), norm_x, norm_y, is_touch);
            });
        })
        .on_pointer(InteractionEvent::PointerMove, move |cx| {
            if native_controls.get() { return; }
            let ev = cx.event();
            let now_ms = ev.timestamp().0 / 1000;
            let norm_x = ev.target_norm_x().unwrap_or(0.5);
            let norm_y = ev.target_norm_y().unwrap_or(0.5);
            controller.with_mut(|c| {
                c.stage_pointer_move_with_id(ev.pointer_id(), norm_x, norm_y);
                c.pointer_move(now_ms, false);
            });
        })
        .on_pointer(InteractionEvent::PointerUp, move |cx| {
            if native_controls.get() { return; }
            let ev = cx.event();
            let now_ms = ev.timestamp().0 / 1000;
            let mut cmds = VideoCommandSink::new();
            controller.with_mut(|c| c.stage_pointer_up_with_id(now_ms, ev.pointer_id(), &mut cmds));
            d_up(&cmds);
        })
        .on_pointer(InteractionEvent::PointerCancel, move |cx| {
            if native_controls.get() { return; }
            let pid = cx.event().pointer_id();
            let mut cmds = VideoCommandSink::new();
            controller.with_mut(|c| c.stage_pointer_cancel_with_id(pid, &mut cmds));
            d_cancel(&cmds);
        })
        .on_pointer(InteractionEvent::LostPointerCapture, move |cx| {
            if native_controls.get() { return; }
            let pid = cx.event().pointer_id();
            let mut cmds = VideoCommandSink::new();
            controller.with_mut(|c| c.stage_pointer_cancel_with_id(pid, &mut cmds));
            d_lost(&cmds);
        })
        .on_pointer(InteractionEvent::PointerLeave, move |cx| {
            if native_controls.get() { return; }
            let now_ms = cx.event().timestamp().0 / 1000;
            controller.with_mut(|c| c.pointer_leave(now_ms));
        })
}
