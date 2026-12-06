//! Unit tests for `Inner::dispatch_action_with` covering overlay Back precedence, default
//! `RemoteAction::Exit` platform fallback, and all `SelectActivation` outcomes via a mock
//! `ActivationTarget`.

use std::cell::Cell;
use std::rc::Rc;

use nativeview_engine::ext::input::Disposition;
use nativeview_tv::{NodeId, RemoteAction, WebTvPlatform};

use crate::rules::BackOverlayOutcome;
use crate::{ActivationTarget, SelectActivation, WebTvConfig, WebTvController};

struct MockTarget {
    activation: SelectActivation,
    clicks: Cell<usize>,
    picker_result: bool,
    picker_calls: Cell<usize>,
}

impl MockTarget {
    fn new(activation: SelectActivation) -> Self {
        Self {
            activation,
            clicks: Cell::new(0),
            picker_result: true,
            picker_calls: Cell::new(0),
        }
    }
}

impl ActivationTarget for &MockTarget {
    fn activation(&self, _key: &str) -> SelectActivation {
        self.activation
    }

    fn click(&self) {
        self.clicks.set(self.clicks.get() + 1);
    }

    fn show_picker(&self) -> bool {
        self.picker_calls.set(self.picker_calls.get() + 1);
        self.picker_result
    }

    fn focus_and_reveal(&self) -> bool {
        true
    }
}

#[test]
fn select_activation_dispositions_match_contract() {
    let tv = WebTvController::new(WebTvConfig::for_platform(WebTvPlatform::Standard));
    let focus = Some(NodeId::new(1, 0));

    let native = MockTarget::new(SelectActivation::Native);
    assert_eq!(
        tv.inner.dispatch_action_with(
            RemoteAction::Select,
            focus,
            "Enter",
            Some(&native),
            |_| BackOverlayOutcome::NoOverlay,
            |_| false,
        ),
        Disposition::Consumed
    );
    assert_eq!(native.clicks.get(), 0, "native button relies on browser click");

    let expanded = MockTarget::new(SelectActivation::PassThrough);
    assert_eq!(
        tv.inner.dispatch_action_with(
            RemoteAction::Select,
            focus,
            "Enter",
            Some(&expanded),
            |_| BackOverlayOutcome::NoOverlay,
            |_| false,
        ),
        Disposition::PassThrough
    );
    assert_eq!(expanded.clicks.get(), 0);

    let synthetic = MockTarget::new(SelectActivation::SyntheticClick);
    assert_eq!(
        tv.inner.dispatch_action_with(
            RemoteAction::Select,
            focus,
            "",
            Some(&synthetic),
            |_| BackOverlayOutcome::NoOverlay,
            |_| false,
        ),
        Disposition::ConsumedPreventDefault
    );
    assert_eq!(synthetic.clicks.get(), 1);

    let picker_ok = MockTarget::new(SelectActivation::ShowPicker);
    assert_eq!(
        tv.inner.dispatch_action_with(
            RemoteAction::Select,
            focus,
            "Enter",
            Some(&picker_ok),
            |_| BackOverlayOutcome::NoOverlay,
            |_| false,
        ),
        Disposition::ConsumedPreventDefault
    );
    assert_eq!(picker_ok.picker_calls.get(), 1);

    let picker_fail = MockTarget {
        picker_result: false,
        ..MockTarget::new(SelectActivation::ShowPicker)
    };
    assert_eq!(
        tv.inner.dispatch_action_with(
            RemoteAction::Select,
            focus,
            "Enter",
            Some(&picker_fail),
            |_| BackOverlayOutcome::NoOverlay,
            |_| false,
        ),
        Disposition::PassThrough
    );
    assert_eq!(picker_fail.picker_calls.get(), 1);

    // Nothing holds DOM focus: Select only re-focuses; the handler never sees it.
    let handled = Rc::new(Cell::new(0usize));
    let seen = Rc::clone(&handled);
    tv.set_action_handler(move |_, _| {
        seen.set(seen.get() + 1);
        true
    });
    let refocus = MockTarget::new(SelectActivation::Refocus);
    assert_eq!(
        tv.inner.dispatch_action_with(
            RemoteAction::Select,
            focus,
            "Enter",
            Some(&refocus),
            |_| BackOverlayOutcome::NoOverlay,
            |_| false,
        ),
        Disposition::ConsumedPreventDefault
    );
    assert_eq!((refocus.clicks.get(), handled.get()), (0, 0));
    tv.clear_action_handler();
}

#[test]
fn back_overlay_precedence_runs_before_the_action_handler() {
    let tv = WebTvController::new(WebTvConfig::for_platform(WebTvPlatform::Tizen));
    let handler_calls = Rc::new(Cell::new(0usize));
    let calls = Rc::clone(&handler_calls);
    tv.set_action_handler(move |_, _| {
        calls.set(calls.get() + 1);
        true
    });

    assert_eq!(
        tv.inner.dispatch_action_with::<&MockTarget>(
            RemoteAction::Back,
            None,
            "Unidentified",
            None,
            |_| BackOverlayOutcome::Dismissed,
            |_| false,
        ),
        Disposition::ConsumedPreventDefault
    );
    assert_eq!(handler_calls.get(), 0, "dismissed overlay skips app Back");

    assert_eq!(
        tv.inner.dispatch_action_with::<&MockTarget>(
            RemoteAction::Back,
            None,
            "Escape",
            None,
            |_| BackOverlayOutcome::DeferNativeEscape,
            |_| false,
        ),
        Disposition::PassThrough
    );
    assert_eq!(handler_calls.get(), 0, "native Escape overlay skips app Back");

    // Non-dismissible modal (`closedby="none"`): blocks TV/gamepad Back AND skips app Back.
    assert_eq!(
        tv.inner.dispatch_action_with::<&MockTarget>(
            RemoteAction::Back,
            None,
            "Unidentified",
            None,
            |_| BackOverlayOutcome::BlockedByModal,
            |_| false,
        ),
        Disposition::ConsumedPreventDefault
    );
    assert_eq!(
        tv.inner.dispatch_action_with::<&MockTarget>(
            RemoteAction::Back,
            None,
            "Escape",
            None,
            |_| BackOverlayOutcome::BlockedByModal,
            |_| false,
        ),
        Disposition::PassThrough
    );
    assert_eq!(handler_calls.get(), 0, "blocked modal never pops app routes");

    // No open overlay: routes Back to the app handler.
    assert_eq!(
        tv.inner.dispatch_action_with::<&MockTarget>(
            RemoteAction::Back,
            None,
            "Unidentified",
            None,
            |_| BackOverlayOutcome::NoOverlay,
            |_| false,
        ),
        Disposition::ConsumedPreventDefault
    );
    assert_eq!(handler_calls.get(), 1);
}

#[test]
fn unhandled_exit_falls_back_to_platform_exit() {
    let tv = WebTvController::new(WebTvConfig::for_platform(WebTvPlatform::Tizen));
    let exited_platform = Cell::new(None);
    assert_eq!(
        tv.inner.dispatch_action_with::<&MockTarget>(
            RemoteAction::Exit,
            None,
            "Unidentified",
            None,
            |_| BackOverlayOutcome::NoOverlay,
            |p| {
                exited_platform.set(Some(p));
                true
            },
        ),
        Disposition::ConsumedPreventDefault
    );
    assert_eq!(exited_platform.get(), Some(WebTvPlatform::Tizen));

    // When the platform has no exit hook (e.g. desktop), Exit passes through cleanly.
    assert_eq!(
        tv.inner.dispatch_action_with::<&MockTarget>(
            RemoteAction::Exit,
            None,
            "Exit",
            None,
            |_| BackOverlayOutcome::NoOverlay,
            |_| false,
        ),
        Disposition::PassThrough
    );

    // An app Exit handler wins over the platform fallback.
    let app_handled = Rc::new(Cell::new(false));
    let flag = Rc::clone(&app_handled);
    tv.set_action_handler(move |action, _| {
        if action == RemoteAction::Exit {
            flag.set(true);
            return true;
        }
        false
    });
    let fallback_called = Cell::new(false);
    assert_eq!(
        tv.inner.dispatch_action_with::<&MockTarget>(
            RemoteAction::Exit,
            None,
            "Unidentified",
            None,
            |_| BackOverlayOutcome::NoOverlay,
            |_| {
                fallback_called.set(true);
                true
            },
        ),
        Disposition::ConsumedPreventDefault
    );
    assert!(app_handled.get());
    assert!(!fallback_called.get());
}
