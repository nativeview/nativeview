//! A signal-owned page has just two roles. It uses the same keyed slide, style
//! and release clock as a retained outlet without manufacturing history entries.
use std::borrow::Cow;

use nativeview_reactive::{
    Callback, CopyProp, LocalSignal, ScopeActivity, StoredValue, create_child_scope,
    create_effect, create_effect_with_payload, current_scope_id, in_scope, on_deactivate,
    provide_context, set_scope_activity, untrack,
};
use nativeview_view::{
    AnyView, AriaProps, ChildTarget, MountCx, Node, OptTextProp, Show, View, with_mount_cx,
};

use super::slide::{Motion, Slide};
use super::style::{SlotDisplayMode, card_peek_strip_view, slot_style, underlay_scrim};
use crate::view_ui::back::Preview;
use crate::view_ui::contact::Recognizer;
use crate::{BackGestureState, RoutePresentation, RouteTransition};

#[derive(Clone, Copy, PartialEq, Eq)]
enum Page {
    Current,
    Previous,
}

struct Background {
    slide: Slide<Page>,
    keep_visible: CopyProp<bool>,
    view: AnyView,
}

impl View for Background {
    fn mount(self, cx: &mut MountCx<'_>, target: &mut ChildTarget<'_>) {
        let Some(scope) = create_child_scope(current_scope_id()) else { return };
        // Parking the region also takes its global shortcuts out of the
        // connected tree. Suspending the scope pauses its effects and clocks.
        let (switch, [_, visible]) = target.push_switch(cx, 0);
        let mut branch = ChildTarget::region(visible, target.token_palette());
        in_scope(scope, || {
            provide_context(Preview);
            self.view.mount(cx, &mut branch);
        });
        set_scope_activity(scope, ScopeActivity::Suspended);
        create_effect_with_payload(move |payload| {
            let shown = self.slide.has_layers() || self.keep_visible.get();
            let activity = if shown { ScopeActivity::Active } else { ScopeActivity::Suspended };
            set_scope_activity(scope, activity);
            let _ = with_mount_cx(payload, |cx| {
                cx.regions_mut().set_switch_active(switch, u8::from(shown));
            });
        });
    }
}

/// Keep the clock and its completion together so a cancellation can synchronously
/// stop an exit even while the owner is being suspended.
#[derive(Clone, Copy)]
pub(in crate::view_ui) struct PageMotion {
    motion: StoredValue<Motion<Page>>,
    presentation: RoutePresentation,
    exiting: LocalSignal<bool>,
    can_go_back: CopyProp<bool>,
    on_back: Callback<()>,
    has_preview: bool,
}

impl PageMotion {
    fn update(self, active: Page) -> bool {
        self.motion.with_mut(|motion| {
            motion.update(
                Some(Page::Current), active, Some(Page::Previous),
                self.presentation, None, RouteTransition::Default, false,
            ).0.is_some()
        })
    }

    /// The decision is made on release. Only an explicit withdrawal of
    /// can_go_back can revoke it. Take the decision before running user code.
    fn finish_exit(self) {
        if self.exiting.set_if_changed(false) && self.can_go_back.get() {
            let gesture = self.motion.with(|m| m.slide.gesture);
            gesture.dispatch_back(|| self.on_back.try_render(()).is_some());
        }
    }

    fn stop(self) {
        self.motion.with_mut(Motion::stop);
        self.finish_exit();
    }

    pub(in crate::view_ui) fn available(self) -> bool {
        self.can_go_back.get() && !self.exiting.peek()
    }

    pub(in crate::view_ui) fn commit(self, interactive: bool) -> bool {
        if self.exiting.peek() {
            return true;
        }
        if !self.can_go_back.get() {
            return false;
        }
        let gesture = self.motion.with(|m| m.slide.gesture);
        let config = gesture.config.peek();
        // A key press or a replacement with no underlay changes the foreground
        // immediately. Never play the old drag's return spring over that page.
        if !interactive || !self.has_preview || config.reduced_motion {
            self.stop();
            return self.on_back.try_render(()).is_some();
        }
        if !self.update(Page::Previous) {
            return self.on_back.try_render(()).is_some();
        }
        self.exiting.set(true);
        self.motion.with_mut(|motion| motion.set_on_settle(move |interrupted| {
            // stop() completes interruptions after releasing the motion borrow.
            if !interrupted {
                self.finish_exit();
            }
        }));
        true
    }
}

pub(in crate::view_ui) fn preview(
    gesture: BackGestureState,
    presentation: RoutePresentation,
    previous: Option<AnyView>,
    child: AnyView,
    can_go_back: CopyProp<bool>,
    on_back: Callback<()>,
) -> (PageMotion, AnyView) {
    let motion = Motion::new(gesture);
    let slide = motion.slide;
    let has_preview = previous.is_some();
    let pages = PageMotion {
        motion: StoredValue::new(motion),
        presentation,
        exiting: LocalSignal::new(false),
        can_go_back,
        on_back,
        has_preview,
    };
    if pages.has_preview {
        gesture.before_preview(move || {
            if pages.exiting.peek() {
                pages.stop();
            }
        });
    }
    on_deactivate(move || pages.stop());
    let last = std::cell::Cell::new(gesture.config.peek());
    create_effect(move || {
        let _ = gesture.is_active();
        let config = gesture.config.get();
        let enabled = can_go_back.get();
        untrack(|| {
            if !enabled {
                gesture.cancel_contact();
            }
            if last.replace(config) != config || !enabled {
                pages.stop();
            }
            if enabled && !pages.exiting.peek() {
                pages.update(Page::Current);
            }
        });
    });

    let card_stack_geometry = match presentation {
        RoutePresentation::CardStack { peek_px, radius_px } if has_preview => {
            Some((peek_px, radius_px))
        }
        _ => None,
    };
    let card_stack_active = CopyProp::from_derived(move || {
        card_stack_geometry.is_some() && can_go_back.get()
    });
    let bg_mode = move || {
        if let Some((peek_px, radius_px)) = card_stack_geometry
            && can_go_back.get()
        {
            SlotDisplayMode::CardUnderlay { peek_px, radius_px }
        } else if slide.has_layers() {
            SlotDisplayMode::SwipeUnderlay
        } else {
            SlotDisplayMode::Suspended
        }
    };

    let peek_strip = Show::new(
        move || card_stack_active.get(),
        move || {
            card_peek_strip_view(
                move || card_stack_geometry.map_or(10, |(peek_px, _)| peek_px),
                OptTextProp::Static(Some(Cow::Borrowed("Back"))),
                move || { pages.commit(false); },
            )
        },
    );

    let background = Node::new()
        .inert(true)
        .aria(AriaProps::new().hidden(true))
        .style(move || slot_style(bg_mode(), false, Page::Previous, slide))
        .child(previous.map(|view| Background {
            slide,
            keep_visible: card_stack_active,
            view,
        }))
        .child(Node::new().style(move || {
            let m = bg_mode();
            underlay_scrim(slide.scrim(Page::Previous, m), false)
        }));
    let front = Node::new()
        .style(move || {
            let mode = if pages.exiting.get() {
                SlotDisplayMode::Departing
            } else if let Some((peek_px, radius_px)) = card_stack_geometry
                && can_go_back.get()
            {
                SlotDisplayMode::CardActive { peek_px, radius_px }
            } else {
                SlotDisplayMode::Active
            };
            slot_style(mode, false, Page::Current, slide)
        })
        .child(child);
    (pages, AnyView::new((background, peek_strip, front)))
}
