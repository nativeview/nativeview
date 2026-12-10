//! `key_events` internals: raw node ids and text-like input types.

use nativeview_abi::KeyOutcome;
use nativeview_engine::ext::input::Disposition;
use nativeview_store::NodeId;

use crate::document_host::{KEY_CONSUMED, KEY_UNCONSUMED};
use crate::key_events::*;

#[test]
fn consumed_or_default_prevented_keys_never_bubble_to_the_host() {
    for (disposition, prevented, expected) in [
        (Disposition::PassThrough, false, KEY_UNCONSUMED),
        (Disposition::PassThrough, true, KEY_CONSUMED),
        (Disposition::Consumed, false, KEY_CONSUMED),
        (Disposition::Consumed, true, KEY_CONSUMED),
        (Disposition::ConsumedPreventDefault, false, KEY_CONSUMED),
        (Disposition::ConsumedPreventDefault, true, KEY_CONSUMED),
    ] {
        assert_eq!(routed_key_disposition(disposition, prevented), expected, "{disposition:?} {prevented}");
    }
}

#[test]
fn text_like_input_types_and_raw_node_ids() {
    for t in [
        "text", "search", "EMAIL", "password", "number", "date", "",
    ] {
        assert!(is_text_like_input_type(t), "{t}");
    }
    for t in [
        "checkbox", "Radio", "range", "RANGE", "submit", "button", "file", "color", "hidden",
    ] {
        assert!(!is_text_like_input_type(t), "{t}");
    }
    let id = NodeId::new(0x12_3456, 7);
    assert_eq!(NodeId::from_raw(id.raw()), Some(id));
    assert_eq!(NodeId::from_raw(0), None, "the null node is never a target");
    assert_eq!(parse_dom_node_id(&id.raw().to_string()), Some(id));
    assert_eq!(parse_dom_node_id("1"), Some(NodeId::ROOT));
    for bad in ["0", "", "-3", "x1", "4294967296"] {
        assert_eq!(parse_dom_node_id(bad), None, "{bad}");
    }
}

#[test]
fn has_active_interceptors_tracks_dynamic_activity_and_default_actions() {
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::Arc;

    use nativeview_abi::ValidatedEvent;
    use nativeview_engine::ext::input::{DefaultAction, InputInterceptor, KEY_DOWN};

    struct ToggleInterceptor(Arc<AtomicBool>);
    impl InputInterceptor<WebKeyContext> for ToggleInterceptor {
        fn is_active(&self) -> bool {
            self.0.load(Ordering::Relaxed)
        }
        fn intercept(&mut self, _: &ValidatedEvent<'_>, _: &mut WebKeyContext) -> Disposition {
            Disposition::PassThrough
        }
    }

    struct NoopDefault;
    impl DefaultAction<WebKeyContext> for NoopDefault {
        fn run(&mut self, _: &ValidatedEvent<'_>, _: &mut WebKeyContext) -> Disposition {
            Disposition::PassThrough
        }
    }

    let hooks = WebKeyHooks::default();
    assert!(!hooks.has_active_interceptors());

    let active = Arc::new(AtomicBool::new(false));
    hooks
        .interceptors
        .borrow_mut()
        .push(KEY_DOWN, Box::new(ToggleInterceptor(Arc::clone(&active))));
    assert!(
        !hooks.has_active_interceptors(),
        "inactive interceptor must allow lazy keydown detachment"
    );

    active.store(true, Ordering::Relaxed);
    assert!(hooks.has_active_interceptors());

    active.store(false, Ordering::Relaxed);
    assert!(!hooks.has_active_interceptors());

    let def_id = hooks
        .default_actions
        .borrow_mut()
        .push(KEY_DOWN, Box::new(NoopDefault));
    assert!(
        hooks.has_active_interceptors(),
        "registered default action must keep keydown attached"
    );
    assert!(remove_hook(&hooks.default_actions, def_id));
    assert!(!hooks.has_active_interceptors());
}

#[test]
fn enter_on_native_input_switch_prevents_default_implicit_form_submit() {
    use nativeview_abi::EventFlags;

    assert!(should_prevent_default_widget_key(
        "Enter",
        EventFlags::default(),
        false,
        "INPUT",
        Some("switch"),
        false,
        ArrowAxes::NONE,
        true,
    ));
    assert!(!should_prevent_default_widget_key(
        "Enter",
        EventFlags::default(),
        false,
        "INPUT",
        Some("checkbox"),
        false,
        ArrowAxes::NONE,
        true,
    ));
    assert!(!should_prevent_default_widget_key(
        "Enter",
        EventFlags::default(),
        false,
        "DIV",
        Some("switch"),
        false,
        ArrowAxes::NONE,
        true,
    ));
}

#[test]
fn app_consumed_native_button_enter_and_space_prevent_default_without_breaking_unconsumed_buttons() {
    use nativeview_abi::{EventFlags, SurfaceId};

    let hooks = WebKeyHooks::default();
    let button_cx = WebKeyContext { is_native_button: true, ..WebKeyContext::default() };

    for key in ["Enter", " "] {
        let down = WebKeyDown { cx: button_cx.clone(), ..WebKeyDown::new(key, "", 0) };
        assert_eq!(
            hooks.run(SurfaceId::ROOT, &down, || Some(KeyOutcome::Consumed)),
            Disposition::ConsumedPreventDefault,
            "consumed {key:?} on <button> must preventDefault to stop duplicate click synthesis"
        );
        assert_eq!(
            hooks.run(SurfaceId::ROOT, &down, || Some(KeyOutcome::Unconsumed)),
            Disposition::PassThrough,
            "unconsumed {key:?} on <button> must stay PassThrough so native button click still fires"
        );
    }

    // Shift+Space on <button> and Enter on non-button stay plain Consumed (never break scroll/non-buttons).
    let shift_space = WebKeyDown {
        modifiers: EventFlags::MOD_SHIFT,
        cx: button_cx,
        ..WebKeyDown::new(" ", "Space", 32)
    };
    assert_eq!(
        hooks.run(SurfaceId::ROOT, &shift_space, || Some(KeyOutcome::Consumed)),
        Disposition::Consumed
    );
    let non_button = WebKeyDown::new("Enter", "Enter", 13);
    assert_eq!(
        hooks.run(SurfaceId::ROOT, &non_button, || Some(KeyOutcome::Consumed)),
        Disposition::Consumed
    );
}


/// The app's `cx.prevent_default()` on a key down inside a text control (`<textarea>`,
/// `<input>`) suppresses the browser default (Tab focus move, native undo, browser shortcuts);
/// `stop_propagation()` alone, or no listener, keeps it so typing stays native.
#[test]
fn app_prevent_default_suppresses_text_control_defaults_and_stop_propagation_keeps_them() {
    use nativeview_abi::{EventFlags, SurfaceId};

    let hooks = WebKeyHooks::default();
    let textarea = WebKeyContext { is_multiline_input: true, ..WebKeyContext::default() };
    let keys = [
        ("Tab", "Tab", EventFlags::EMPTY),
        ("Tab", "Tab", EventFlags::MOD_SHIFT),
        ("z", "KeyZ", EventFlags::MOD_META),
        ("z", "KeyZ", EventFlags::MOD_CTRL),
        ("k", "KeyK", EventFlags::MOD_META),
        ("Enter", "Enter", EventFlags::MOD_CTRL),
        ("Enter", "Enter", EventFlags::EMPTY),
        ("a", "KeyA", EventFlags::EMPTY),
    ];
    for (key, code, modifiers) in keys {
        for cx in [textarea.clone(), WebKeyContext::default()] {
            let down = WebKeyDown {
                modifiers,
                in_text_input: true,
                cx,
                ..WebKeyDown::new(key, code, 0)
            };
            for (outcome, expected) in [
                (Some(KeyOutcome::DefaultPrevented), Disposition::ConsumedPreventDefault),
                (Some(KeyOutcome::Consumed), Disposition::Consumed),
                (Some(KeyOutcome::Unconsumed), Disposition::PassThrough),
                (None, Disposition::PassThrough),
            ] {
                assert_eq!(
                    hooks.run(SurfaceId::ROOT, &down, || outcome),
                    expected,
                    "{modifiers:?}+{key} with app {outcome:?}"
                );
            }
        }
    }
}
