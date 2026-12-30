//! A signal-owned page has just two roles. It uses the same keyed slide, style
//! and release clock as a retained outlet without manufacturing history entries.
use nativeview_reactive::{
    Callback, LocalSignal, create_child_scope, create_effect_with_payload, current_scope_id, in_scope,
    provide_context, untrack,
};
use nativeview_view::{AnyView, AriaProps, ChildTarget, MountCx, Node, View};

use super::slide::Motion;
use super::style::{SlotDisplayMode, slot_style, underlay_scrim};
use crate::view_ui::back::Preview;
use crate::{BackGestureState, RoutePresentation, RouteTransition};

#[derive(Clone, Copy, PartialEq, Eq)]
enum Page {
    Current,
    Previous,
}

struct Background(AnyView);

impl View for Background {
    fn mount(self, cx: &mut MountCx<'_>, target: &mut ChildTarget<'_>) {
        if let Some(scope) = create_child_scope(current_scope_id()) {
            in_scope(scope, || {
                provide_context(Preview);
                self.0.mount(cx, target);
            });
        }
    }
}

pub(in crate::view_ui) fn preview(
    gesture: BackGestureState,
    previous: Option<AnyView>,
    child: AnyView,
    committing: LocalSignal<bool>,
    on_back: Callback<()>,
) -> AnyView {
    let mut motion = Motion::new(gesture);
    let slide = motion.slide;
    let has_preview = previous.is_some();
    create_effect_with_payload(move |_| {
        let finishing = committing.get();
        let _ = gesture.is_active();
        let reduced = gesture.config.get().reduced_motion;
        untrack(|| {
            let complete = move |_interrupted| {
                if committing.peek() {
                    committing.set(false);
                    let _ = on_back.try_call(());
                }
            };
            // Without a preview the callback replaces the foreground itself.
            // Never run the cancellation spring on that replacement page.
            if finishing && (!has_preview || reduced) {
                motion.stop();
                complete(false);
                return;
            }
            let active = if finishing { Page::Previous } else { Page::Current };
            let (pair, _) = motion.update(
                Some(Page::Current), active, Some(Page::Previous),
                RoutePresentation::Push, None, RouteTransition::Default, false,
            );
            if finishing {
                if pair.is_some() {
                    motion.set_on_settle(complete);
                } else {
                    complete(false);
                }
            }
        });
    });
    let hidden = AriaProps::new().hidden(true);
    let background = Node::new()
        .aria(hidden)
        .style(move || {
            let mode = if slide.has_layers() {
                SlotDisplayMode::SwipeUnderlay
            } else {
                SlotDisplayMode::Suspended
            };
            slot_style(mode, false, Page::Previous, slide)
        })
        .child(previous.map(Background))
        .child(Node::new().style(move || {
            underlay_scrim(slide.scrim(Page::Previous, SlotDisplayMode::SwipeUnderlay), false)
        }));
    let front = Node::new()
        .style(move || {
            let mode = if committing.get() {
                SlotDisplayMode::Departing
            } else {
                SlotDisplayMode::Active
            };
            slot_style(mode, false, Page::Current, slide)
        })
        .child(child);
    AnyView::new((background, front))
}
