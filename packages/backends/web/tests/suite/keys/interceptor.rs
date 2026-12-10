//! Public key-hook API (`nativeview_engine::ext::input` on the Web): interceptor / default-action ids
//! and removal, the live listener's order run headlessly ([`WebBackend::run_key_down`], the same
//! `WebKeyHooks::run` the listener and [`nativeview_backend_web::WebKeyDispatcher`] take),
//! (the per-widget arrow ownership table lives in `arrow_owner.rs`).

use std::cell::RefCell;
use std::rc::Rc;

use nativeview_abi::ValidatedEvent;
use nativeview_backend_web::{ArrowAxes, WebKeyDown, WebBackend, WebKeyContext};
use nativeview_engine::ext::input::{DefaultAction, Disposition, InputInterceptor};
use nativeview_store::NodeId;

type Seen = Rc<RefCell<Vec<(&'static str, String, bool)>>>;

/// Logs every call (name, key, multiline context) and answers `disposition`.
struct Hook {
    name: &'static str,
    disposition: Disposition,
    seen: Seen,
}

impl Hook {
    fn record(&self, ev: &ValidatedEvent<'_>, cx: &WebKeyContext) -> Disposition {
        self.seen.borrow_mut().push((self.name, ev.key().to_owned(), cx.is_multiline_input));
        self.disposition
    }
}

impl InputInterceptor<WebKeyContext> for Hook {
    fn intercept(&mut self, ev: &ValidatedEvent<'_>, cx: &mut WebKeyContext) -> Disposition {
        self.record(ev, cx)
    }
}

impl DefaultAction<WebKeyContext> for Hook {
    fn run(&mut self, ev: &ValidatedEvent<'_>, cx: &mut WebKeyContext) -> Disposition {
        self.record(ev, cx)
    }
}

fn hook(name: &'static str, disposition: Disposition, seen: &Seen) -> Hook {
    Hook { name, disposition, seen: Rc::clone(seen) }
}

#[test]
fn removed_interceptors_stop_running_and_ids_are_single_use() {
    let mut backend = WebBackend::new();
    let seen = Seen::default();
    let ids = ["first", "second"].map(|name| backend.add_key_interceptor(hook(name, Disposition::PassThrough, &seen)));
    assert_ne!(ids[0], ids[1]);
    let key = WebKeyDown::new("ArrowDown", "ArrowDown", 40);
    assert_eq!(backend.run_key_down(&key, || Some(nativeview_abi::KeyOutcome::Consumed)), Disposition::Consumed, "the app consumed it");
    assert!(backend.remove_key_interceptor(ids[0]));
    assert!(!backend.remove_key_interceptor(ids[0]));
    assert_eq!(backend.run_key_down(&key, || Some(nativeview_abi::KeyOutcome::Unconsumed)), Disposition::PassThrough);
    let names: Vec<_> = seen.borrow().iter().map(|(n, k, _)| (*n, k.clone())).collect();
    assert_eq!(
        names,
        [("first", "ArrowDown".into()), ("second", "ArrowDown".into()), ("second", "ArrowDown".into())]
    );
}

#[test]
fn default_actions_run_only_on_keys_nobody_consumed() {
    let mut backend = WebBackend::new();
    let seen = Seen::default();
    let interceptor = backend.add_key_interceptor(hook("interceptor", Disposition::PassThrough, &seen));
    let first = backend.add_key_default_action(hook("default", Disposition::PassThrough, &seen));
    backend.add_key_default_action(hook("closer", Disposition::ConsumedPreventDefault, &seen));
    let key = WebKeyDown {
        cx: WebKeyContext { is_multiline_input: true, ..WebKeyContext::default() },
        target_node: Some(NodeId::new(3, 0)),
        ..WebKeyDown::new("GoBack", "", 0)
    };

    assert_eq!(
        backend.run_key_down(&key, || Some(nativeview_abi::KeyOutcome::Consumed)),
        Disposition::ConsumedPreventDefault,
        "the app consumed a close key: no browser default"
    );
    assert_eq!(seen.borrow().len(), 1);
    assert_eq!(backend.run_key_down(&key, || Some(nativeview_abi::KeyOutcome::Unconsumed)), Disposition::ConsumedPreventDefault);
    assert_eq!(
        *seen.borrow(),
        [
            ("interceptor", "GoBack".into(), true),
            ("interceptor", "GoBack".into(), true),
            ("default", "GoBack".into(), true),
            ("closer", "GoBack".into(), true),
        ],
        "registration order, the context reaches every hook"
    );

    seen.borrow_mut().clear();
    backend.remove_key_interceptor(interceptor);
    backend.add_key_interceptor(hook("swallow", Disposition::Consumed, &seen));
    assert_eq!(backend.run_key_down(&key, || Some(nativeview_abi::KeyOutcome::Unconsumed)), Disposition::Consumed, "intercepted keys never reach default actions");
    assert!(backend.remove_key_default_action(first));
    assert!(!backend.remove_key_default_action(first));
    assert_eq!(seen.borrow().len(), 1, "only the swallowing interceptor ran");
}

#[test]
fn replay_events_carry_every_listener_fact() {
    let mut backend = WebBackend::new();
    /// key, code, key code, shift, repeat, composing, in text input, node, timestamp.
    type Seen = (String, String, u32, bool, bool, bool, bool, NodeId, u64);
    let facts = Rc::new(RefCell::new(None));
    struct Facts(Rc<RefCell<Option<Seen>>>);
    impl InputInterceptor<WebKeyContext> for Facts {
        fn intercept(&mut self, ev: &ValidatedEvent<'_>, _: &mut WebKeyContext) -> Disposition {
            *self.0.borrow_mut() = Some((
                ev.key().into(), ev.code().into(), ev.key_code(), ev.shift(), ev.repeat(),
                ev.is_composing(), ev.in_text_input(), ev.node(), ev.timestamp().0,
            ));
            Disposition::Consumed
        }
    }
    backend.add_key_interceptor(Facts(Rc::clone(&facts)));
    let key = WebKeyDown {
        modifiers: nativeview_abi::EventFlags::MOD_SHIFT,
        repeat: true,
        is_composing: true,
        in_text_input: true,
        target_node: Some(NodeId::new(7, 1)),
        timestamp_us: 42,
        ..WebKeyDown::new("Enter", "NumpadEnter", 13)
    };
    assert!(backend.run_key_down(&key, || Some(nativeview_abi::KeyOutcome::Unconsumed)).is_consumed());
    assert_eq!(
        facts.borrow_mut().take(),
        Some(("Enter".into(), "NumpadEnter".into(), 13, true, true, true, true, NodeId::new(7, 1), 42))
    );
    backend.run_key_down(&WebKeyDown::new("a", "", 65), || Some(nativeview_abi::KeyOutcome::Unconsumed));
    let untargeted = facts.borrow_mut().take().expect("ran");
    assert_eq!((untargeted.3, untargeted.4, untargeted.7), (false, false, NodeId::NULL));
    assert_eq!(WebKeyDown::new("a", "", 65).cx.owned_arrows, ArrowAxes::NONE);
}

#[test]
fn prevent_default_flag_is_preserved_across_consumed_interceptor_and_default_action() {
    struct PreventDefaultPass;
    impl InputInterceptor<WebKeyContext> for PreventDefaultPass {
        fn intercept(&mut self, _: &ValidatedEvent<'_>, cx: &mut WebKeyContext) -> Disposition {
            cx.prevent_default = true;
            Disposition::PassThrough
        }
    }

    // 1. Pass-through interceptor sets `cx.prevent_default = true`, downstream interceptor returns
    //    `Disposition::Consumed` -> outcome must upgrade to `ConsumedPreventDefault`.
    let mut backend = WebBackend::new();
    let seen = Seen::default();
    backend.add_key_interceptor(PreventDefaultPass);
    let swallower = backend.add_key_interceptor(hook("swallow", Disposition::Consumed, &seen));
    let key = WebKeyDown::new("k", "KeyK", 75);
    assert_eq!(
        backend.run_key_down(&key, || Some(nativeview_abi::KeyOutcome::Unconsumed)),
        Disposition::ConsumedPreventDefault,
        "downstream Consumed interceptor must preserve cx.prevent_default"
    );

    // 2. Pass-through interceptor sets `cx.prevent_default = true`, app leaves unconsumed,
    //    default action returns `Disposition::Consumed` -> outcome upgrades to `ConsumedPreventDefault`.
    backend.remove_key_interceptor(swallower);
    let def_id = backend.add_key_default_action(hook("default-consumed", Disposition::Consumed, &seen));
    assert_eq!(
        backend.run_key_down(&key, || Some(nativeview_abi::KeyOutcome::Unconsumed)),
        Disposition::ConsumedPreventDefault,
        "Consumed default action must preserve cx.prevent_default"
    );

    // 3. Pass-through interceptor sets `cx.prevent_default = true`, no consuming default action
    //    -> outcome upgrades to `ConsumedPreventDefault`.
    backend.remove_key_default_action(def_id);
    assert_eq!(
        backend.run_key_down(&key, || Some(nativeview_abi::KeyOutcome::Unconsumed)),
        Disposition::ConsumedPreventDefault,
        "PassThrough default action must preserve cx.prevent_default"
    );
}
