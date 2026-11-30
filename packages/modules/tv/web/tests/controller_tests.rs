//! `WebTvController` key decisions through `WebBackend::replay_key_down` (native: nodes are
//! registered through `with_engine` instead of DOM rect collection).

use std::cell::RefCell;
use std::rc::Rc;

use nve_backend_web::{ArrowAxes, KeyDownReplay, WebBackend, WebKeyContext};
use nve_abi::EventBatchBuf;
use nve_engine::ext::input::{Disposition, InputInterceptor};
use nve_tv::{NodeId, RemoteAction, SpatialFocusNode, SpatialRect, WebTvPlatform};
use nve_tv_web::{SelectActivation, WebTvConfig, WebTvController};

const CONSUMED: Disposition = Disposition::ConsumedPreventDefault;
const PASS: Disposition = Disposition::PassThrough;

fn n(index: u32) -> NodeId {
    NodeId::new(index, 0)
}

fn key(key: &str, key_code: u32) -> KeyDownReplay<'_> {
    KeyDownReplay::new(key, "", key_code)
}

fn held(key: &str, key_code: u32, timestamp_us: u64) -> KeyDownReplay<'_> {
    KeyDownReplay {
        repeat: true,
        timestamp_us,
        ..KeyDownReplay::new(key, "", key_code)
    }
}

fn register_row(tv: &WebTvController) {
    tv.with_engine(|engine| {
        for i in 0..3 {
            let rect = SpatialRect::new(i as f32 * 120.0, 0.0, 100.0, 80.0);
            engine.register(SpatialFocusNode::new(n(i + 1), rect));
        }
    })
    .expect("engine is free");
}

/// Backend + controller over a 3-card row with ids 1..=3.
fn setup(platform: WebTvPlatform) -> (WebBackend, WebTvController) {
    let mut backend = WebBackend::new();
    let tv = WebTvController::install(&mut backend, WebTvConfig::for_platform(platform));
    register_row(&tv);
    (backend, tv)
}

fn focused(tv: &WebTvController) -> Option<NodeId> {
    tv.with_engine(|e| e.focused()).flatten()
}

type Calls = Rc<RefCell<Vec<(RemoteAction, Option<NodeId>)>>>;

/// Records every action; handles those in `handled`.
fn record(tv: &WebTvController, handled: &'static [RemoteAction]) -> Calls {
    let calls = Calls::default();
    let log = Rc::clone(&calls);
    tv.set_action_handler(move |action, node| {
        log.borrow_mut().push((action, node));
        handled.contains(&action)
    });
    calls
}

#[test]
fn directional_keys_move_focus_and_prevent_default_even_when_blocked() {
    let (backend, tv) = setup(WebTvPlatform::Standard);
    assert_eq!(backend.replay_key_down(&key("ArrowRight", 39), false), CONSUMED);
    assert_eq!(focused(&tv), Some(n(1)), "first move initializes focus");
    assert_eq!(backend.replay_key_down(&key("ArrowRight", 39), false), CONSUMED);
    assert_eq!(backend.replay_key_down(&key("ArrowRight", 39), false), CONSUMED);
    assert_eq!(focused(&tv), Some(n(3)));
    assert_eq!(
        backend.replay_key_down(&key("ArrowRight", 39), false),
        CONSUMED,
        "edge still eats the key"
    );
    assert_eq!(backend.replay_key_down(&key("ArrowUp", 38), false), CONSUMED);
    assert_eq!(focused(&tv), Some(n(3)));
}

#[test]
fn pages_without_focusables_keep_native_arrow_scrolling_and_its_repeats() {
    let mut backend = WebBackend::new();
    let _tv = WebTvController::install(&mut backend, WebTvConfig::detect());
    assert_eq!(backend.replay_key_down(&key("ArrowDown", 40), false), PASS);
    assert_eq!(
        backend.replay_key_down(&held("ArrowDown", 40, 10), false),
        PASS,
        "throttled repeat too"
    );
}

#[test]
fn dom_focus_target_resyncs_engine_focus_before_moving() {
    let (backend, tv) = setup(WebTvPlatform::Standard);
    let info = KeyDownReplay {
        target_node: Some(n(3)),
        ..key("ArrowLeft", 37)
    };
    assert_eq!(backend.replay_key_down(&info, false), CONSUMED);
    assert_eq!(
        focused(&tv),
        Some(n(2)),
        "moved from the DOM-focused node, not engine state"
    );
}

#[test]
fn vendor_legacy_codes_are_resolved_per_platform() {
    let (backend, tv) = setup(WebTvPlatform::AndroidTv);
    assert_eq!(
        backend.replay_key_down(&key("Unidentified", 22), false),
        CONSUMED,
        "DPAD_RIGHT"
    );
    assert_eq!(focused(&tv), Some(n(1)));

    let (backend, tv) = setup(WebTvPlatform::Tizen);
    let calls = record(
        &tv,
        &[
            RemoteAction::Back,
            RemoteAction::Exit,
            RemoteAction::Play,
            RemoteAction::Pause,
            RemoteAction::PlayPause,
            RemoteAction::Stop,
            RemoteAction::Rewind,
            RemoteAction::FastForward,
            RemoteAction::ColorRed,
            RemoteAction::ColorGreen,
            RemoteAction::ColorYellow,
            RemoteAction::ColorBlue,
            RemoteAction::ChannelUp,
            RemoteAction::ChannelDown,
            RemoteAction::Info,
        ],
    );
    for (k, code) in [
        ("Unidentified", 10009),
        ("Unidentified", 415),
        ("Unidentified", 19),
        ("Unidentified", 10252),
        ("Unidentified", 413),
        ("Unidentified", 412),
        ("Unidentified", 417),
        ("Unidentified", 403),
        ("Unidentified", 404),
        ("Unidentified", 405),
        ("Unidentified", 406),
        ("Unidentified", 427),
        ("Unidentified", 428),
        ("Unidentified", 457),
        ("Unidentified", 10182),
    ] {
        assert_eq!(backend.replay_key_down(&key(k, code), false), CONSUMED, "Tizen {code}");
    }
    assert_eq!(
        calls.borrow().iter().map(|(a, _)| *a).collect::<Vec<_>>(),
        vec![
            RemoteAction::Back,
            RemoteAction::Play,
            RemoteAction::Pause,
            RemoteAction::PlayPause,
            RemoteAction::Stop,
            RemoteAction::Rewind,
            RemoteAction::FastForward,
            RemoteAction::ColorRed,
            RemoteAction::ColorGreen,
            RemoteAction::ColorYellow,
            RemoteAction::ColorBlue,
            RemoteAction::ChannelUp,
            RemoteAction::ChannelDown,
            RemoteAction::Info,
            RemoteAction::Exit,
        ]
    );
    // Tizen 10009 Back inside a text control blurs it first without reaching the app handler.
    let before = calls.borrow().len();
    let tizen_back_in_input = KeyDownReplay {
        in_text_input: true,
        ..key("Unidentified", 10009)
    };
    assert_eq!(backend.replay_key_down(&tizen_back_in_input, false), CONSUMED);
    assert_eq!(calls.borrow().len(), before);
    assert_eq!(tv.platform(), WebTvPlatform::Tizen);

    let (backend, tv) = setup(WebTvPlatform::WebOs);
    let calls = record(
        &tv,
        &[
            RemoteAction::Back,
            RemoteAction::Play,
            RemoteAction::Pause,
            RemoteAction::Stop,
            RemoteAction::Rewind,
            RemoteAction::FastForward,
            RemoteAction::ColorRed,
            RemoteAction::ColorGreen,
            RemoteAction::ColorYellow,
            RemoteAction::ColorBlue,
            RemoteAction::ChannelUp,
            RemoteAction::ChannelDown,
            RemoteAction::Info,
        ],
    );
    for (k, code) in [
        ("Unidentified", 461),
        ("Unidentified", 415),
        ("Unidentified", 19),
        ("Unidentified", 413),
        ("Unidentified", 412),
        ("Unidentified", 417),
        ("Unidentified", 403),
        ("Unidentified", 404),
        ("Unidentified", 405),
        ("Unidentified", 406),
        ("PageUp", 33),
        ("PageDown", 34),
        ("Unidentified", 457),
    ] {
        assert_eq!(backend.replay_key_down(&key(k, code), false), CONSUMED, "webOS {code}");
    }
    assert_eq!(
        calls.borrow().iter().map(|(a, _)| *a).collect::<Vec<_>>(),
        vec![
            RemoteAction::Back,
            RemoteAction::Play,
            RemoteAction::Pause,
            RemoteAction::Stop,
            RemoteAction::Rewind,
            RemoteAction::FastForward,
            RemoteAction::ColorRed,
            RemoteAction::ColorGreen,
            RemoteAction::ColorYellow,
            RemoteAction::ColorBlue,
            RemoteAction::ChannelUp,
            RemoteAction::ChannelDown,
            RemoteAction::Info,
        ]
    );
    // webOS 461 Back inside a text input also blurs first without colliding with normal typing.
    let before = calls.borrow().len();
    let webos_back_in_input = KeyDownReplay {
        in_text_input: true,
        ..key("Unidentified", 461)
    };
    assert_eq!(backend.replay_key_down(&webos_back_in_input, false), CONSUMED);
    assert_eq!(calls.borrow().len(), before);
    assert_eq!(
        backend.replay_key_down(
            &KeyDownReplay {
                in_text_input: true,
                ..key("a", 65)
            },
            false
        ),
        PASS
    );
    assert_eq!(tv.platform(), WebTvPlatform::WebOs);
}

#[test]
fn text_inputs_ime_and_shortcuts_pass_through_and_back_releases_the_input() {
    let (backend, tv) = setup(WebTvPlatform::Standard);
    let calls = record(&tv, &[RemoteAction::Back]);
    let caret = KeyDownReplay {
        in_text_input: true,
        ..key("ArrowLeft", 37)
    };
    assert_eq!(backend.replay_key_down(&caret, false), PASS);
    let mut escape_up = KeyDownReplay {
        in_text_input: true,
        ..key("ArrowDown", 40)
    };
    assert_eq!(
        backend.replay_key_down(&escape_up, false),
        CONSUMED,
        "single-line vertical escape"
    );
    escape_up.cx.is_multiline_input = true;
    assert_eq!(
        backend.replay_key_down(&escape_up, false),
        PASS,
        "textarea keeps every arrow"
    );
    let composing = KeyDownReplay {
        is_composing: true,
        ..key("ArrowDown", 229)
    };
    assert_eq!(backend.replay_key_down(&composing, false), PASS);
    let shortcut = KeyDownReplay {
        modifiers: nve_abi::EventFlags::MOD_CTRL,
        ..key("ArrowRight", 39)
    };
    assert_eq!(backend.replay_key_down(&shortcut, false), PASS);
    assert_eq!(backend.replay_key_down(&key("a", 65), false), PASS);
    assert_eq!(focused(&tv), Some(n(1)), "only the escape key moved focus");
    // Back inside a text control blurs it first; the app only sees the next Back.
    let back_in_input = KeyDownReplay {
        in_text_input: true,
        ..key("Escape", 27)
    };
    assert_eq!(backend.replay_key_down(&back_in_input, false), CONSUMED);
    assert!(
        calls.borrow().is_empty(),
        "the blur press never reaches the app"
    );
    assert_eq!(
        backend.replay_key_down(&held("Escape", 27, 50_000), false),
        CONSUMED,
        "its repeat too"
    );
    assert_eq!(backend.replay_key_down(&key("Escape", 27), false), CONSUMED);
    assert_eq!(*calls.borrow(), [(RemoteAction::Back, Some(n(1)))]);
}

#[test]
fn widgets_that_own_arrows_receive_them_on_their_axes() {
    let (backend, tv) = setup(WebTvPlatform::Standard);
    assert_eq!(backend.replay_key_down(&key("ArrowRight", 39), false), CONSUMED);
    let in_tablist = |k, code| KeyDownReplay {
        cx: WebKeyContext { owned_arrows: ArrowAxes::HORIZONTAL, ..WebKeyContext::default() },
        target_node: Some(n(1)),
        ..key(k, code)
    };
    assert_eq!(
        backend.replay_key_down(&in_tablist("ArrowRight", 39), false),
        PASS,
        "tab switching"
    );
    let repeat = KeyDownReplay {
        repeat: true,
        timestamp_us: 10,
        ..in_tablist("ArrowRight", 39)
    };
    assert_eq!(
        backend.replay_key_down(&repeat, false),
        PASS,
        "held arrow keeps reaching the widget"
    );
    assert_eq!(focused(&tv), Some(n(1)));
    assert_eq!(
        backend.replay_key_down(&in_tablist("ArrowDown", 40), false),
        CONSUMED,
        "leave vertically"
    );
    let opted_out = KeyDownReplay {
        cx: WebKeyContext { owned_arrows: ArrowAxes::BOTH, ..WebKeyContext::default() },
        ..key("ArrowUp", 38)
    };
    assert_eq!(
        backend.replay_key_down(&opted_out, false),
        PASS,
        "data-nve-spatial-nav=off"
    );
    // Non-arrow TV keys inside such widgets are still TV keys.
    let enter = KeyDownReplay {
        cx: WebKeyContext { owned_arrows: ArrowAxes::BOTH, ..WebKeyContext::default() },
        ..key("MediaPlayPause", 179)
    };
    let calls = record(&tv, &[RemoteAction::PlayPause]);
    assert_eq!(backend.replay_key_down(&enter, false), CONSUMED);
    assert_eq!(calls.borrow().len(), 1);
}

#[test]
fn unhandled_actions_pass_through_and_handlers_reenter_the_controller() {
    let (backend, tv) = setup(WebTvPlatform::Standard);
    assert_eq!(
        backend.replay_key_down(&key("MediaPlayPause", 179), false),
        PASS,
        "no handler"
    );
    let calls = Rc::new(RefCell::new(Vec::new()));
    let log = Rc::clone(&calls);
    let weak = tv.downgrade();
    tv.set_action_handler(move |action, node| {
        let Some(tv) = weak.upgrade() else {
            return false;
        };
        // The state is free while app code runs: engine access and a nested key both work.
        let engine_focus = tv.with_engine(|e| e.focused()).flatten();
        let nested = (action == RemoteAction::ColorGreen).then(|| {
            let mut batch = EventBatchBuf::new();
            key("ArrowRight", 39).write(&mut batch);
            let ev = batch.as_validated().get(0).expect("key down");
            InputInterceptor::intercept(&mut tv.clone(), &ev, &mut WebKeyContext::default())
        });
        log.borrow_mut().push((action, node, engine_focus, nested));
        action == RemoteAction::ColorRed
    });
    assert_eq!(backend.replay_key_down(&key("ArrowRight", 39), false), CONSUMED);
    assert_eq!(backend.replay_key_down(&key("ColorF0Red", 403), false), CONSUMED);
    assert_eq!(backend.replay_key_down(&key("ColorF1Green", 404), false), PASS);
    // Natively there is no DOM element to activate: Select passes through.
    assert_eq!(backend.replay_key_down(&key("Enter", 13), false), PASS);
    assert_eq!(
        *calls.borrow(),
        [
            (RemoteAction::ColorRed, Some(n(1)), Some(n(1)), None),
            (
                RemoteAction::ColorGreen,
                Some(n(1)),
                Some(n(1)),
                Some(CONSUMED)
            ),
            (RemoteAction::Select, Some(n(2)), Some(n(2)), None),
        ]
    );
}

#[test]
fn handlers_replaced_or_cleared_while_running_are_never_restored() {
    let (backend, tv) = setup(WebTvPlatform::Standard);
    let calls = Rc::new(RefCell::new(Vec::new()));
    let (log, weak) = (Rc::clone(&calls), tv.downgrade());
    tv.set_action_handler(move |action, _| {
        log.borrow_mut().push(("first", action));
        if let Some(tv) = weak.upgrade() {
            let log = Rc::clone(&log);
            tv.set_action_handler(move |action, _| {
                log.borrow_mut().push(("second", action));
                true
            });
        }
        true
    });
    assert_eq!(backend.replay_key_down(&key("Info", 457), false), CONSUMED);
    assert_eq!(backend.replay_key_down(&key("Info", 457), false), CONSUMED);
    assert_eq!(
        *calls.borrow(),
        [
            ("first", RemoteAction::Info),
            ("second", RemoteAction::Info)
        ]
    );

    let weak = tv.downgrade();
    tv.set_action_handler(move |_, _| {
        weak.upgrade()
            .inspect(WebTvController::clear_action_handler)
            .is_some()
    });
    assert_eq!(backend.replay_key_down(&key("Guide", 458), false), CONSUMED);
    assert_eq!(
        backend.replay_key_down(&key("Guide", 458), false),
        PASS,
        "cleared from inside itself"
    );
    // Engine access is exclusive: a nested `with_engine` reports busy instead of panicking.
    assert_eq!(tv.with_engine(|_| tv.with_engine(|e| e.len())), Some(None));
}

#[test]
fn held_keys_repeat_only_for_auto_repeating_actions_and_mirror_their_first_press() {
    let (backend, tv) = setup(WebTvPlatform::Standard);
    assert_eq!(backend.replay_key_down(&key("ArrowRight", 39), false), CONSUMED);
    assert_eq!(
        backend.replay_key_down(&held("ArrowRight", 39, 40_000), false),
        CONSUMED,
        "throttled, eaten"
    );
    assert_eq!(focused(&tv), Some(n(1)));
    assert_eq!(
        backend.replay_key_down(&held("ArrowRight", 39, 140_000), false),
        CONSUMED
    );
    assert_eq!(focused(&tv), Some(n(2)));

    let calls = record(&tv, &[RemoteAction::Back, RemoteAction::ChannelUp]);
    // Handled Back: one dispatch, its OS repeats consumed but never re-dispatched.
    assert_eq!(backend.replay_key_down(&key("GoBack", 0), false), CONSUMED);
    for t in [200_000, 400_000, 600_000] {
        assert_eq!(backend.replay_key_down(&held("GoBack", 0, t), false), CONSUMED);
    }
    // Unhandled Enter / PlayPause: the first press passes, so do its repeats (native behavior).
    assert_eq!(backend.replay_key_down(&key("MediaPlayPause", 179), false), PASS);
    assert_eq!(
        backend.replay_key_down(&held("MediaPlayPause", 179, 700_000), false),
        PASS
    );
    // Channel zapping auto-repeats through the handler at the throttle rate.
    let zap_press = KeyDownReplay {
        timestamp_us: 800_000,
        ..key("ChannelUp", 427)
    };
    assert_eq!(backend.replay_key_down(&zap_press, false), CONSUMED);
    assert_eq!(
        backend.replay_key_down(&held("ChannelUp", 427, 810_000), false),
        CONSUMED
    );
    assert_eq!(
        backend.replay_key_down(&held("ChannelUp", 427, 950_000), false),
        CONSUMED
    );
    let back = (RemoteAction::Back, Some(n(2)));
    let zap = (RemoteAction::ChannelUp, Some(n(2)));
    assert_eq!(
        *calls.borrow(),
        [back, (RemoteAction::PlayPause, Some(n(2))), zap, zap],
        "Back once, the 10 ms channel repeat dropped, the 140 ms one dispatched"
    );

    // RemoteAction::Exit must not auto-repeat either.
    let (tizen_backend, tizen_tv) = setup(WebTvPlatform::Tizen);
    let exit_calls = record(&tizen_tv, &[RemoteAction::Exit]);
    assert_eq!(tizen_backend.replay_key_down(&key("Unidentified", 10182), false), CONSUMED);
    for t in [200_000, 400_000, 600_000] {
        assert_eq!(
            tizen_backend.replay_key_down(&held("Unidentified", 10182, t), false),
            CONSUMED,
            "held Exit repeat is suppressed and mirrors the handled press"
        );
    }
    assert_eq!(*exit_calls.borrow(), [(RemoteAction::Exit, None)]);
}

#[test]
fn earlier_interceptors_win_and_later_ones_see_pass_through_keys() {
    struct ArrowLeftOwner;
    impl InputInterceptor<WebKeyContext> for ArrowLeftOwner {
        fn intercept(&mut self, ev: &nve_abi::ValidatedEvent<'_>, _: &mut WebKeyContext) -> Disposition {
            if ev.key() == "ArrowLeft" {
                Disposition::Consumed
            } else {
                Disposition::PassThrough
            }
        }
    }
    let mut backend = WebBackend::new();
    backend.add_key_interceptor(ArrowLeftOwner);
    let tv = WebTvController::install(&mut backend, WebTvConfig::for_platform(WebTvPlatform::Xbox));
    tv.with_engine(|e| {
        e.register(SpatialFocusNode::new(
            n(7),
            SpatialRect::new(0.0, 0.0, 10.0, 10.0),
        ));
    });
    assert_eq!(
        backend.replay_key_down(&key("ArrowLeft", 37), false),
        Disposition::Consumed
    );
    assert_eq!(focused(&tv), None, "the TV controller never saw ArrowLeft");
    assert_eq!(
        backend.replay_key_down(&key("GamepadDPadDown", 204), false),
        CONSUMED
    );
    assert_eq!(focused(&tv), Some(n(7)));
}

#[test]
fn controllers_never_leak_through_their_handler_and_uninstall_releases_everything() {
    let mut backend = WebBackend::new();
    let tv = WebTvController::install(&mut backend, WebTvConfig::detect());
    let probe = tv.downgrade();
    let weak = tv.downgrade();
    tv.set_action_handler(move |_, _| weak.upgrade().is_some());
    drop(tv);
    assert!(
        probe.upgrade().is_some(),
        "the backend's interceptor keeps it alive"
    );
    drop(backend);
    assert!(
        probe.upgrade().is_none(),
        "weak handler capture: no Rc cycle"
    );

    // A strong capture is a cycle until `uninstall` breaks it.
    let mut backend = WebBackend::new();
    let tv = WebTvController::install(&mut backend, WebTvConfig::detect());
    register_row(&tv);
    let strong = tv.clone();
    tv.set_action_handler(move |_, _| strong.platform() == WebTvPlatform::Standard);
    let probe = tv.downgrade();
    tv.uninstall(&mut backend);
    assert_eq!(
        backend.replay_key_down(&key("ArrowRight", 39), false),
        PASS,
        "interceptor removed"
    );
    drop(tv);
    assert!(probe.upgrade().is_none());
}

#[test]
fn select_activation_is_native_only_for_enter_on_focused_natively_activatable_elements() {
    use SelectActivation::{Native, PassThrough, ShowPicker, SyntheticClick};
    let focused_target =
        |key, tag, input_type| SelectActivation::for_target(key, tag, input_type, true, false);
    assert_eq!(focused_target("Enter", "BUTTON", ""), Native);
    assert_eq!(
        SelectActivation::for_target("Enter", "BUTTON", "", true, true),
        PassThrough,
        "expanded composite button keeps KeyDown(Enter) for menu selection"
    );
    assert_eq!(
        SelectActivation::for_target("GamepadA", "BUTTON", "", true, true),
        SyntheticClick
    );
    assert_eq!(focused_target("Enter", "A", ""), Native);
    assert_eq!(focused_target("Enter", "SUMMARY", ""), Native);
    assert_eq!(focused_target("Enter", "INPUT", "Submit"), Native);
    assert_eq!(focused_target("Enter", "INPUT", "checkbox"), SyntheticClick);
    assert_eq!(focused_target("Enter", "DIV", ""), SyntheticClick);
    assert_eq!(focused_target("GamepadA", "BUTTON", ""), SyntheticClick);
    assert_eq!(
        focused_target("", "A", ""),
        SyntheticClick,
        "gamepad poller"
    );
    assert_eq!(
        SelectActivation::for_target("Enter", "BUTTON", "", false, false),
        SyntheticClick,
        "DOM focus drifted to <body>: the browser would activate nothing"
    );
    for (key, holds) in [("Enter", true), ("Enter", false), ("", false)] {
        assert_eq!(
            SelectActivation::for_target(key, "SELECT", "", holds, false),
            ShowPicker
        );
    }
    assert_eq!(
        nve_tv_web::platform::register_platform_keys(WebTvPlatform::Tizen),
        0
    );
    assert!(!nve_tv_web::platform::exit_to_platform(
        WebTvPlatform::WebOs
    ));
    assert!(!nve_tv_web::platform::set_xbox_gamepad_emulation(false));
    assert_eq!(
        nve_tv_web::platform::detect_platform(),
        WebTvPlatform::Standard
    );
}

#[test]
fn back_runs_after_the_app_keydown_and_only_when_the_app_left_it_unconsumed() {
    let (backend, tv) = setup(WebTvPlatform::Tizen);
    let calls = record(&tv, &[RemoteAction::Back]);
    // HTML CloseWatcher order: the app's `KeyDown` handler consumed Back (e.g. a combobox
    // closed its own popup), so neither overlays nor the action handler see it.
    for back in [key("GoBack", 0), key("Escape", 27), key("Unidentified", 10009)] {
        assert_eq!(backend.replay_key_down(&back, true), PASS, "{}", back.key);
    }
    assert!(calls.borrow().is_empty());
    // Unconsumed: the default action routes it to the handler.
    assert_eq!(backend.replay_key_down(&key("Unidentified", 10009), false), CONSUMED);
    assert_eq!(calls.borrow().len(), 1);
    // Releasing a focused text control stays a pre-dispatch interception: the app never sees it.
    let back_in_input = KeyDownReplay { in_text_input: true, ..key("Unidentified", 10009) };
    assert_eq!(backend.replay_key_down(&back_in_input, true), CONSUMED);
    assert_eq!(calls.borrow().len(), 1);
    // Non-Back actions still run before the app's `KeyDown`, whatever the app would do.
    assert_eq!(backend.replay_key_down(&key("ArrowRight", 39), true), CONSUMED);
}
