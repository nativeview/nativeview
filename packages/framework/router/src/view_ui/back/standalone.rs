//! Back navigation for a screen whose destination is held in application state.
use nativeview_reactive::{
    Callback, CopyProp, LocalSignal, create_child_scope, create_effect, current_scope_id, in_scope,
    on_deactivate, provide_context,
};
use nativeview_view::{AnyView, ChildTarget, IntoProp, MountCx, View};

use super::{BackGestureState, SystemBackBridge, container};
use crate::EdgeSwipeConfig;
use crate::view_ui::retention::preview;

/// Gives a signal-driven screen the stack's interactive back gesture and system Back action.
///
/// Pass a bool, signal, [`CopyProp`] or derived closure to [`Self::new`]. When false, the
/// enclosing screen may handle Back instead. Build descendants that read
/// [`crate::use_back_gesture`] inside [`nativeview_view::LazyChildren`].
///
/// With a [`Self::previous`] view, a successful swipe slides the current page offscreen
/// before calling `on_back`, so switching a signal cannot replace it under the finger.
/// A plain Back key and reduced-motion navigation commit immediately.
pub struct EdgeSwipeBack {
    can_go_back: CopyProp<bool>,
    on_back: Callback<()>,
    config: EdgeSwipeConfig,
    system: bool,
    previous: Option<AnyView>,
    child: AnyView,
}

impl EdgeSwipeBack {
    /// Wrap a page whose Back action is available while `can_go_back` is true.
    pub fn new<M>(can_go_back: impl IntoProp<bool, M>, on_back: impl Into<Callback<()>>) -> Self {
        Self {
            can_go_back: can_go_back.into_prop().into_copy(),
            on_back: on_back.into(),
            config: EdgeSwipeConfig::default(),
            system: true,
            previous: None,
            child: AnyView::empty(),
        }
    }

    /// Set thresholds and presentation. The leading edge follows the locale unless
    /// [`EdgeSwipeConfig::rtl`] explicitly selects one.
    pub fn config(mut self, config: EdgeSwipeConfig) -> Self {
        self.config = config;
        self
    }

    /// Participate in system Back and predictive previews (enabled by default).
    pub fn handle_system_back(mut self, enabled: bool) -> Self {
        self.system = enabled;
        self
    }

    /// The non-interactive page revealed underneath the current one during a swipe.
    pub fn previous(mut self, page: impl View + 'static) -> Self {
        self.previous = Some(AnyView::new(page));
        self
    }

    /// The interactive foreground page.
    pub fn child(mut self, page: impl View + 'static) -> Self {
        self.child = AnyView::new(page);
        self
    }
}

impl View for EdgeSwipeBack {
    fn mount(self, cx: &mut MountCx<'_>, target: &mut ChildTarget<'_>) {
        let Some(scope) = create_child_scope(current_scope_id()) else { return };
        in_scope(scope, || {
            let gesture = BackGestureState::standalone(scope, self.config, true);
            gesture.follow_config(scope, self.config);
            provide_context(gesture);
            let can_go_back = self.can_go_back;
            let on_back = self.on_back;
            let committing = LocalSignal::new(false);
            let available = move || can_go_back.get() && !committing.peek();
            create_effect(move || {
                if !can_go_back.get() {
                    committing.set_if_changed(false);
                    gesture.reset();
                }
            });
            on_deactivate(move || {
                committing.set_if_changed(false);
                gesture.reset();
            });
            let commit = move |interactive: bool| {
                if committing.peek() {
                    return true;
                }
                if !can_go_back.get() {
                    return false;
                }
                if interactive {
                    committing.set(true);
                    true
                } else {
                    on_back.try_call(()).is_some()
                }
            };
            SystemBackBridge::new(gesture, self.system, move || can_go_back.get(), commit)
                .mount(cx, target);
            let pages = preview(gesture, self.previous, self.child, committing, on_back);
            container(gesture, available, move || { commit(true); }, pages).mount(cx, target);
        });
    }
}
