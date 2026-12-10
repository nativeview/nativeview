//! `WebTvController` key decisions through `WebBackend::run_key_down` (native: nodes are
//! registered through `with_engine` instead of DOM rect collection).

use std::cell::RefCell;
use std::rc::Rc;

use nativeview_backend_web::{ArrowAxes, WebKeyDown, WebBackend, WebKeyContext};
use nativeview_abi::EventBatchBuf;
use nativeview_engine::ext::input::{Disposition, InputInterceptor};
use nativeview_tv::{NodeId, RemoteAction, SpatialFocusNode, SpatialRect, WebTvPlatform};
use nativeview_tv_web::{DomFocus, SelectActivation, WebTvConfig, WebTvController};

const CONSUMED: Disposition = Disposition::ConsumedPreventDefault;
const PASS: Disposition = Disposition::PassThrough;

fn n(index: u32) -> NodeId {
    NodeId::new(index, 0)
}

fn key(key: &str, key_code: u32) -> WebKeyDown<'_> {
    WebKeyDown::new(key, "", key_code)
}

fn held(key: &str, key_code: u32, timestamp_us: u64) -> WebKeyDown<'_> {
    WebKeyDown {
        repeat: true,
        timestamp_us,
        ..WebKeyDown::new(key, "", key_code)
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
    assert_eq!(backend.run_key_down(&key("ArrowRight", 39), || Some(nativeview_abi::KeyOutcome::Unconsumed)), CONSUMED);
    assert_eq!(focused(&tv), Some(n(1)), "first move initializes focus");
    assert_eq!(backend.run_key_down(&key("ArrowRight", 39), || Some(nativeview_abi::KeyOutcome::Unconsumed)), CONSUMED);
    assert_eq!(backend.run_key_down(&key("ArrowRight", 39), || Some(nativeview_abi::KeyOutcome::Unconsumed)), CONSUMED);
    assert_eq!(focused(&tv), Some(n(3)));
    assert_eq!(
        backend.run_key_down(&key("ArrowRight", 39), || Some(nativeview_abi::KeyOutcome::Unconsumed)),
        CONSUMED,
        "edge still eats the key"
    );
    assert_eq!(backend.run_key_down(&key("ArrowUp", 38), || Some(nativeview_abi::KeyOutcome::Unconsumed)), CONSUMED);
    assert_eq!(focused(&tv), Some(n(3)));
}

#[test]
fn pages_without_focusables_keep_native_arrow_scrolling_and_its_repeats() {
    let mut backend = WebBackend::new();
    let _tv = WebTvController::install(&mut backend, WebTvConfig::detect());
    assert_eq!(backend.run_key_down(&key("ArrowDown", 40), || Some(nativeview_abi::KeyOutcome::Unconsumed)), PASS);
    assert_eq!(
        backend.run_key_down(&held("ArrowDown", 40, 10), || Some(nativeview_abi::KeyOutcome::Unconsumed)),
        PASS,
        "throttled repeat too"
    );
}

#[test]
fn dom_focus_target_resyncs_engine_focus_before_moving() {
    let (backend, tv) = setup(WebTvPlatform::Standard);
    let info = WebKeyDown {
        target_node: Some(n(3)),
        ..key("ArrowLeft", 37)
    };
    assert_eq!(backend.run_key_down(&info, || Some(nativeview_abi::KeyOutcome::Unconsumed)), CONSUMED);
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
        backend.run_key_down(&key("Unidentified", 22), || Some(nativeview_abi::KeyOutcome::Unconsumed)),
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
        assert_eq!(backend.run_key_down(&key(k, code), || Some(nativeview_abi::KeyOutcome::Unconsumed)), CONSUMED, "Tizen {code}");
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
    let tizen_back_in_input = WebKeyDown {
        in_text_input: true,
        ..key("Unidentified", 10009)
    };
    assert_eq!(backend.run_key_down(&tizen_back_in_input, || Some(nativeview_abi::KeyOutcome::Unconsumed)), CONSUMED);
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
        assert_eq!(backend.run_key_down(&key(k, code), || Some(nativeview_abi::KeyOutcome::Unconsumed)), CONSUMED, "webOS {code}");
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
    let webos_back_in_input = WebKeyDown {
        in_text_input: true,
        ..key("Unidentified", 461)
    };
    assert_eq!(backend.run_key_down(&webos_back_in_input, || Some(nativeview_abi::KeyOutcome::Unconsumed)), CONSUMED);
    assert_eq!(calls.borrow().len(), before);
    assert_eq!(
        backend.run_key_down(
            &WebKeyDown {
                in_text_input: true,
                ..key("a", 65)
            },
            || Some(nativeview_abi::KeyOutcome::Unconsumed)
        ),
        PASS
    );
    assert_eq!(tv.platform(), WebTvPlatform::WebOs);
}

#[test]
fn text_inputs_ime_and_shortcuts_pass_through_and_back_releases_the_input() {
    let (backend, tv) = setup(WebTvPlatform::Standard);
    let calls = record(&tv, &[RemoteAction::Back]);
    let caret = WebKeyDown {
        in_text_input: true,
        ..key("ArrowLeft", 37)
    };
    assert_eq!(backend.run_key_down(&caret, || Some(nativeview_abi::KeyOutcome::Unconsumed)), PASS);
    let mut escape_up = WebKeyDown {
        in_text_input: true,
        ..key("ArrowDown", 40)
    };
    assert_eq!(
        backend.run_key_down(&escape_up, || Some(nativeview_abi::KeyOutcome::Unconsumed)),
        CONSUMED,
        "single-line vertical escape"
    );
    escape_up.cx.is_multiline_input = true;
    assert_eq!(
        backend.run_key_down(&escape_up, || Some(nativeview_abi::KeyOutcome::Unconsumed)),
        PASS,
        "textarea keeps every arrow"
    );
    let composing = WebKeyDown {
        is_composing: true,
        ..key("ArrowDown", 229)
    };
    assert_eq!(backend.run_key_down(&composing, || Some(nativeview_abi::KeyOutcome::Unconsumed)), PASS);
    let shortcut = WebKeyDown {
        modifiers: nativeview_abi::EventFlags::MOD_CTRL,
        ..key("ArrowRight", 39)
    };
    assert_eq!(backend.run_key_down(&shortcut, || Some(nativeview_abi::KeyOutcome::Unconsumed)), PASS);
    assert_eq!(backend.run_key_down(&key("a", 65), || Some(nativeview_abi::KeyOutcome::Unconsumed)), PASS);
    assert_eq!(focused(&tv), Some(n(1)), "only the escape key moved focus");
    // Back inside a text control blurs it first; the app only sees the next Back.
    let back_in_input = WebKeyDown {
        in_text_input: true,
        ..key("Escape", 27)
    };
    assert_eq!(backend.run_key_down(&back_in_input, || Some(nativeview_abi::KeyOutcome::Unconsumed)), CONSUMED);
    assert!(
        calls.borrow().is_empty(),
        "the blur press never reaches the app"
    );
    assert_eq!(
        backend.run_key_down(&held("Escape", 27, 50_000), || Some(nativeview_abi::KeyOutcome::Unconsumed)),
        CONSUMED,
        "its repeat too"
    );
    assert_eq!(backend.run_key_down(&key("Escape", 27), || Some(nativeview_abi::KeyOutcome::Unconsumed)), CONSUMED);
    assert_eq!(*calls.borrow(), [(RemoteAction::Back, Some(n(1)))]);
}

#[test]
fn keys_the_page_already_prevented_never_move_focus() {
    let (backend, tv) = setup(WebTvPlatform::Standard);
    assert_eq!(backend.run_key_down(&key("ArrowRight", 39), || Some(nativeview_abi::KeyOutcome::Unconsumed)), CONSUMED);
    let taken = WebKeyDown {
        cx: WebKeyContext { page_prevented: true, ..WebKeyContext::default() },
        ..key("ArrowRight", 39)
    };
    assert_eq!(backend.run_key_down(&taken, || Some(nativeview_abi::KeyOutcome::Unconsumed)), PASS);
    assert_eq!(focused(&tv), Some(n(1)), "focus stays where the page left it");
}

#[test]
fn back_blur_remembers_the_field_so_the_next_move_starts_there() {
    let (backend, tv) = setup(WebTvPlatform::Standard);
    assert_eq!(focused(&tv), None);
    let back_in_field = WebKeyDown {
        in_text_input: true,
        target_node: Some(n(3)),
        ..key("Escape", 27)
    };
    assert_eq!(backend.run_key_down(&back_in_field, || Some(nativeview_abi::KeyOutcome::Unconsumed)), CONSUMED);
    assert_eq!(focused(&tv), Some(n(3)), "engine synced to the blurred field");
    // DOM focus is now `<body>` (no target node): the move continues from the field.
    assert_eq!(backend.run_key_down(&key("ArrowLeft", 37), || Some(nativeview_abi::KeyOutcome::Unconsumed)), CONSUMED);
    assert_eq!(focused(&tv), Some(n(2)));
}

#[test]
fn widgets_that_own_arrows_receive_them_on_their_axes() {
    let (backend, tv) = setup(WebTvPlatform::Standard);
    assert_eq!(backend.run_key_down(&key("ArrowRight", 39), || Some(nativeview_abi::KeyOutcome::Unconsumed)), CONSUMED);
    let in_tablist = |k, code| WebKeyDown {
        cx: WebKeyContext { owned_arrows: ArrowAxes::HORIZONTAL, ..WebKeyContext::default() },
        target_node: Some(n(1)),
        ..key(k, code)
    };
    assert_eq!(
        backend.run_key_down(&in_tablist("ArrowRight", 39), || Some(nativeview_abi::KeyOutcome::Unconsumed)),
        PASS,
        "tab switching"
    );
    let repeat = WebKeyDown {
        repeat: true,
        timestamp_us: 10,
        ..in_tablist("ArrowRight", 39)
    };
    assert_eq!(
        backend.run_key_down(&repeat, || Some(nativeview_abi::KeyOutcome::Unconsumed)),
        PASS,
        "held arrow keeps reaching the widget"
    );
    assert_eq!(focused(&tv), Some(n(1)));
    assert_eq!(
        backend.run_key_down(&in_tablist("ArrowDown", 40), || Some(nativeview_abi::KeyOutcome::Unconsumed)),
        CONSUMED,
        "leave vertically"
    );
    let opted_out = WebKeyDown {
        cx: WebKeyContext { owned_arrows: ArrowAxes::BOTH, ..WebKeyContext::default() },
        ..key("ArrowUp", 38)
    };
    assert_eq!(
        backend.run_key_down(&opted_out, || Some(nativeview_abi::KeyOutcome::Unconsumed)),
        PASS,
        "data-nv-spatial-nav=off"
    );
    // Non-arrow TV keys inside such widgets are still TV keys.
    let enter = WebKeyDown {
        cx: WebKeyContext { owned_arrows: ArrowAxes::BOTH, ..WebKeyContext::default() },
        ..key("MediaPlayPause", 179)
    };
    let calls = record(&tv, &[RemoteAction::PlayPause]);
    assert_eq!(backend.run_key_down(&enter, || Some(nativeview_abi::KeyOutcome::Unconsumed)), CONSUMED);
    assert_eq!(calls.borrow().len(), 1);
}

#[test]
fn unhandled_actions_pass_through_and_handlers_reenter_the_controller() {
    let (backend, tv) = setup(WebTvPlatform::Standard);
    assert_eq!(
        backend.run_key_down(&key("MediaPlayPause", 179), || Some(nativeview_abi::KeyOutcome::Unconsumed)),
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
            key("ArrowRight", 39).write(nativeview_abi::SurfaceId::ROOT, &mut batch);
            let ev = batch.as_validated().get(0).expect("key down");
            InputInterceptor::intercept(&mut tv.clone(), &ev, &mut WebKeyContext::default())
        });
        log.borrow_mut().push((action, node, engine_focus, nested));
        action == RemoteAction::ColorRed
    });
    assert_eq!(backend.run_key_down(&key("ArrowRight", 39), || Some(nativeview_abi::KeyOutcome::Unconsumed)), CONSUMED);
    assert_eq!(backend.run_key_down(&key("ColorF0Red", 403), || Some(nativeview_abi::KeyOutcome::Unconsumed)), CONSUMED);
    assert_eq!(backend.run_key_down(&key("ColorF1Green", 404), || Some(nativeview_abi::KeyOutcome::Unconsumed)), PASS);
    // Natively there is no DOM element to activate: Select passes through.
    assert_eq!(backend.run_key_down(&key("Enter", 13), || Some(nativeview_abi::KeyOutcome::Unconsumed)), PASS);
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
    assert_eq!(backend.run_key_down(&key("Info", 457), || Some(nativeview_abi::KeyOutcome::Unconsumed)), CONSUMED);
    assert_eq!(backend.run_key_down(&key("Info", 457), || Some(nativeview_abi::KeyOutcome::Unconsumed)), CONSUMED);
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
    assert_eq!(backend.run_key_down(&key("Guide", 458), || Some(nativeview_abi::KeyOutcome::Unconsumed)), CONSUMED);
    assert_eq!(
        backend.run_key_down(&key("Guide", 458), || Some(nativeview_abi::KeyOutcome::Unconsumed)),
        PASS,
        "cleared from inside itself"
    );
    // Engine access is exclusive: a nested `with_engine` reports busy instead of panicking.
    assert_eq!(tv.with_engine(|_| tv.with_engine(|e| e.len())), Some(None));
}

#[test]
fn held_keys_repeat_only_for_auto_repeating_actions_and_mirror_their_first_press() {
    let (backend, tv) = setup(WebTvPlatform::Standard);
    assert_eq!(backend.run_key_down(&key("ArrowRight", 39), || Some(nativeview_abi::KeyOutcome::Unconsumed)), CONSUMED);
    assert_eq!(
        backend.run_key_down(&held("ArrowRight", 39, 40_000), || Some(nativeview_abi::KeyOutcome::Unconsumed)),
        CONSUMED,
        "throttled, eaten"
    );
    assert_eq!(focused(&tv), Some(n(1)));
    assert_eq!(
        backend.run_key_down(&held("ArrowRight", 39, 140_000), || Some(nativeview_abi::KeyOutcome::Unconsumed)),
        CONSUMED
    );
    assert_eq!(focused(&tv), Some(n(2)));

    let calls = record(&tv, &[RemoteAction::Back, RemoteAction::ChannelUp]);
    // Handled Back: one dispatch, its OS repeats consumed but never re-dispatched.
    assert_eq!(backend.run_key_down(&key("GoBack", 0), || Some(nativeview_abi::KeyOutcome::Unconsumed)), CONSUMED);
    for t in [200_000, 400_000, 600_000] {
        assert_eq!(backend.run_key_down(&held("GoBack", 0, t), || Some(nativeview_abi::KeyOutcome::Unconsumed)), CONSUMED);
    }
    // Unhandled Enter / PlayPause: the first press passes, so do its repeats (native behavior).
    assert_eq!(backend.run_key_down(&key("MediaPlayPause", 179), || Some(nativeview_abi::KeyOutcome::Unconsumed)), PASS);
    assert_eq!(
        backend.run_key_down(&held("MediaPlayPause", 179, 700_000), || Some(nativeview_abi::KeyOutcome::Unconsumed)),
        PASS
    );
    // Channel zapping auto-repeats through the handler at the throttle rate.
    let zap_press = WebKeyDown {
        timestamp_us: 800_000,
        ..key("ChannelUp", 427)
    };
    assert_eq!(backend.run_key_down(&zap_press, || Some(nativeview_abi::KeyOutcome::Unconsumed)), CONSUMED);
    assert_eq!(
        backend.run_key_down(&held("ChannelUp", 427, 810_000), || Some(nativeview_abi::KeyOutcome::Unconsumed)),
        CONSUMED
    );
    assert_eq!(
        backend.run_key_down(&held("ChannelUp", 427, 950_000), || Some(nativeview_abi::KeyOutcome::Unconsumed)),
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
    assert_eq!(tizen_backend.run_key_down(&key("Unidentified", 10182), || Some(nativeview_abi::KeyOutcome::Unconsumed)), CONSUMED);
    for t in [200_000, 400_000, 600_000] {
        assert_eq!(
            tizen_backend.run_key_down(&held("Unidentified", 10182, t), || Some(nativeview_abi::KeyOutcome::Unconsumed)),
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
        fn intercept(&mut self, ev: &nativeview_abi::ValidatedEvent<'_>, _: &mut WebKeyContext) -> Disposition {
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
        backend.run_key_down(&key("ArrowLeft", 37), || Some(nativeview_abi::KeyOutcome::Unconsumed)),
        Disposition::Consumed
    );
    assert_eq!(focused(&tv), None, "the TV controller never saw ArrowLeft");
    assert_eq!(
        backend.run_key_down(&key("GamepadDPadDown", 204), || Some(nativeview_abi::KeyOutcome::Unconsumed)),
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
        backend.run_key_down(&key("ArrowRight", 39), || Some(nativeview_abi::KeyOutcome::Unconsumed)),
        PASS,
        "interceptor removed"
    );
    drop(tv);
    assert!(probe.upgrade().is_none());
}

#[test]
fn select_activation_is_native_only_for_enter_on_focused_natively_activatable_elements() {
    use DomFocus::{Elsewhere, Nothing, Target};
    use SelectActivation::{Native, PassThrough, Refocus, ShowPicker, SyntheticClick};
    let focused_target =
        |key, tag, input_type| SelectActivation::for_target(key, tag, input_type, Target, false);
    assert_eq!(focused_target("Enter", "BUTTON", ""), Native);
    assert_eq!(
        SelectActivation::for_target("Enter", "BUTTON", "", Target, true),
        PassThrough,
        "expanded composite button keeps KeyDown(Enter) for menu selection"
    );
    assert_eq!(
        SelectActivation::for_target("GamepadA", "BUTTON", "", Target, true),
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
        SelectActivation::for_target("Enter", "BUTTON", "", Elsewhere, false),
        SyntheticClick,
        "a non-NV child holds focus: the browser would activate the child, not the node"
    );
    for (key, tag) in [("Enter", "BUTTON"), ("", "SELECT"), ("Enter", "DIV")] {
        assert_eq!(
            SelectActivation::for_target(key, tag, "", Nothing, false),
            Refocus,
            "{key:?} {tag}: nothing focused (<body>), only the engine remembers the node"
        );
    }
    for (key, focus) in [("Enter", Target), ("Enter", Elsewhere), ("", Elsewhere)] {
        assert_eq!(
            SelectActivation::for_target(key, "SELECT", "", focus, false),
            ShowPicker
        );
    }
    assert_eq!(
        nativeview_tv_web::platform::register_platform_keys(WebTvPlatform::Tizen),
        0
    );
    assert!(!nativeview_tv_web::platform::exit_to_platform(
        WebTvPlatform::WebOs
    ));
    assert_eq!(
        nativeview_tv_web::platform::swap_gamepad_input_emulation("gamepad"),
        None
    );
    assert_eq!(
        nativeview_tv_web::platform::detect_platform(),
        WebTvPlatform::Standard
    );
}

#[test]
fn back_runs_after_the_app_keydown_and_only_when_the_app_left_it_unconsumed() {
    let (backend, tv) = setup(WebTvPlatform::Tizen);
    let calls = record(&tv, &[RemoteAction::Back]);
    // HTML CloseWatcher order: the app's `KeyDown` handler consumed Back (e.g. a combobox
    // closed its own popup), so neither overlays nor the action handler see it, and the
    // browser's own default (`Escape`: CloseWatcher; vendor Back: history navigation, Edge on
    // Xbox included) is suppressed.
    for back in [
        key("GoBack", 0),
        key("Escape", 27),
        key("Unidentified", 10009),
        key("XF86Back", 0),
        key("BrowserBack", 166),
    ] {
        assert_eq!(backend.run_key_down(&back, || Some(nativeview_abi::KeyOutcome::Consumed)), CONSUMED, "{}", back.key);
    }
    let (xbox, _xbox_tv) = setup(WebTvPlatform::Xbox);
    assert_eq!(xbox.run_key_down(&key("GamepadB", 196), || Some(nativeview_abi::KeyOutcome::Consumed)), CONSUMED);
    assert!(calls.borrow().is_empty());
    // A consumed non-Back key keeps its default; an unconsumed Back nobody handles keeps the
    // browser's (history navigation for a vendor Back).
    assert_eq!(backend.run_key_down(&key("a", 65), || Some(nativeview_abi::KeyOutcome::Consumed)), Disposition::Consumed);
    tv.clear_action_handler();
    assert_eq!(backend.run_key_down(&key("XF86Back", 0), || Some(nativeview_abi::KeyOutcome::Unconsumed)), PASS);
    let calls = record(&tv, &[RemoteAction::Back]);
    // Unconsumed: the default action routes it to the handler.
    assert_eq!(backend.run_key_down(&key("Unidentified", 10009), || Some(nativeview_abi::KeyOutcome::Unconsumed)), CONSUMED);
    assert_eq!(calls.borrow().len(), 1);
    // Releasing a focused text control stays a pre-dispatch interception: the app never sees it.
    let back_in_input = WebKeyDown { in_text_input: true, ..key("Unidentified", 10009) };
    assert_eq!(backend.run_key_down(&back_in_input, || Some(nativeview_abi::KeyOutcome::Consumed)), CONSUMED);
    assert_eq!(calls.borrow().len(), 1);
    // Non-Back actions still run before the app's `KeyDown`, whatever the app would do.
    assert_eq!(backend.run_key_down(&key("ArrowRight", 39), || Some(nativeview_abi::KeyOutcome::Consumed)), CONSUMED);
}

/// Gamepad `B` (no `keydown`) takes the keyboard Back's path as a synthetic `KeyDown("GoBack")`:
/// the app's `KeyDown` first, the TV default action (overlay / action handler) only when the app
/// left it unconsumed.
#[test]
fn gamepad_back_reaches_the_app_first_like_a_remote_back() {
    let backend = Rc::new(RefCell::new(WebBackend::new()));
    let tv = WebTvController::install(
        &mut backend.borrow_mut(),
        WebTvConfig::for_platform(WebTvPlatform::Standard),
    );
    register_row(&tv);
    let order = Rc::new(RefCell::new(Vec::<String>::new()));
    let app_consumes = Rc::new(std::cell::Cell::new(false));
    let (weak, log, consumes) = (Rc::downgrade(&backend), Rc::clone(&order), Rc::clone(&app_consumes));
    backend.borrow_mut().set_on_event(move || {
        let backend = weak.upgrade().expect("backend");
        let keys: Vec<String> = backend.borrow_mut().with_pending_events(|batch| {
            let keys = batch.as_validated().iter().map(|ev| format!("app {}", ev.key())).collect();
            batch.clear();
            keys
        });
        log.borrow_mut().extend(keys);
        backend.borrow().report_key_outcome(if consumes.get() {
            nativeview_abi::KeyOutcome::Consumed
        } else {
            nativeview_abi::KeyOutcome::Unconsumed
        });
    });
    let log = Rc::clone(&order);
    tv.set_action_handler(move |action, _| {
        log.borrow_mut().push(format!("handler {action:?}"));
        true
    });

    assert_eq!(tv.press_back_button(false, 5), CONSUMED);
    assert_eq!(*order.borrow(), ["app GoBack", "handler Back"]);

    order.borrow_mut().clear();
    app_consumes.set(true);
    assert_eq!(tv.press_back_button(false, 6), CONSUMED, "the app consumed it");
    assert_eq!(*order.borrow(), ["app GoBack"], "the action handler never sees a consumed Back");

    tv.uninstall(&mut backend.borrow_mut());
    order.borrow_mut().clear();
    assert_eq!(tv.press_back_button(false, 7), PASS, "uninstalled: no key path");
    assert!(order.borrow().is_empty());
}
