//! Hosts announce where a scroll goes next, and a list shows those cells early. They go when nothing scrolls.

use crate::scrollport::{Ctrl, Fx, KINDS, Kind};
use nativeview_abi::{EventBatchBuf, EventFlags, InteractionEvent, PointerEventInput, SurfaceId, TimestampUs};
use nativeview_style::TypedStyle;
use nativeview_virtual_list::{Axis, UserScrollState};

impl Fx {
    /// How many cells the list shows.
    fn shown(&self) -> usize {
        let ctrl = self.ctrl;
        self.host.surface.in_root_scope(|| match ctrl {
            Ctrl::List(list) => list.visible_range().get().len(),
            Ctrl::Grid(grid) => grid.visible_rows().get().len() * grid.visible_cols().get().len(),
            Ctrl::Sliver(slivers) => slivers.visible_items().len(),
        })
    }

    /// Three screens from `at` on, along the axis of the list.
    fn announce(&mut self, at: f32) {
        let node = self.host.find("scroller");
        let rect = if self.is_horizontal() { [at, 0.0, 1_200.0, 400.0] } else { [0.0, at, 400.0, 1_200.0] };
        self.host.announce(node, rect);
    }

    fn scroll(&mut self, at: f32) {
        let node = self.host.find("scroller");
        let (x, y) = if self.is_horizontal() { (at, 0.0) } else { (0.0, at) };
        self.host.scroll(node, x, y);
    }

    fn press(&mut self, event: InteractionEvent) {
        let (node, buttons) = (self.host.find("scroller"), u32::from(event == InteractionEvent::PointerDown));
        let mut batch = EventBatchBuf::new();
        batch.push_pointer(PointerEventInput {
            surface: SurfaceId::ROOT, node, timestamp: TimestampUs(crate::support::now_us()), event,
            x: 10.0, y: 10.0, pointer_id: 1, flags: EventFlags::EMPTY, buttons: buttons as _, pointer_type: 0,
            primary: true, norm: None,
        });
        let _ = self.host.surface.dispatch_events(batch.as_validated());
        self.host.commit();
    }

    fn is_horizontal(&self) -> bool {
        self.kind == Kind::List(Axis::Horizontal)
    }
}

#[test]
fn cells_ahead_go_when_the_scroll_they_were_for_is_over() {
    for kind in KINDS {
        let mut fx = Fx::new(kind, Some(400.0), TypedStyle::new);
        for at in [0.0, 800.0] {
            fx.scroll(at);
            fx.host.rest();
            let at_rest = fx.shown();

            // Together with the scroll.
            fx.announce(at);
            fx.scroll(at + 40.0);
            assert!(fx.shown() > at_rest, "{kind:?}");
            fx.scroll(at);
            fx.host.rest();
            assert_eq!(fx.shown(), at_rest, "{kind:?}");

            // On a busy thread it comes after the end of the scroll, and no other scroll follows.
            fx.announce(at);
            assert!(fx.shown() > at_rest, "{kind:?}");
            fx.host.rest();
            assert_eq!(fx.shown(), at_rest, "{kind:?}");
        }
    }
}

#[test]
fn cells_ahead_go_whoever_announces_them() {
    for kind in KINDS {
        let mut fx = Fx::new(kind, Some(400.0), TypedStyle::new);
        fx.host.rest();
        let (ctrl, at_rest) = (fx.ctrl, fx.shown());
        let [width, height] = if fx.is_horizontal() { [1_200.0, 400.0] } else { [400.0, 1_200.0] };
        fx.host.surface.in_root_scope(|| match ctrl {
            Ctrl::List(list) => list.on_prepare_rect(0.0, 0.0, width, height, 0),
            Ctrl::Grid(grid) => grid.on_prepare_rect(0.0, 0.0, width, height, 0),
            Ctrl::Sliver(slivers) => slivers.on_prepare_rect(0.0, 0.0, width, height, 0),
        });
        assert!(fx.shown() > at_rest, "{kind:?}");
        fx.host.rest();
        assert_eq!(fx.shown(), at_rest, "{kind:?}");
    }
}

#[test]
fn cells_ahead_go_after_a_finger_held_the_list() {
    for kind in KINDS {
        let mut fx = Fx::new(kind, Some(400.0), TypedStyle::new);
        fx.scroll(800.0);
        fx.host.rest();
        let at_rest = fx.shown();
        fx.press(InteractionEvent::PointerDown);
        fx.scroll(840.0);
        fx.scroll(800.0);
        fx.announce(800.0);
        fx.host.tick_for(400_000);
        assert!(fx.shown() > at_rest, "{kind:?}: it has not let go");
        // No scroll follows.
        fx.press(InteractionEvent::PointerUp);
        fx.host.rest();
        assert_eq!(fx.shown(), at_rest, "{kind:?}");
    }
}

#[test]
fn cells_ahead_go_when_a_held_drag_or_scrub_turns_into_a_fling() {
    for held in [UserScrollState::Dragging, UserScrollState::Scrubbing] {
        for kind in KINDS {
            let mut fx = Fx::new(kind, Some(400.0), TypedStyle::new);
            fx.scroll(800.0);
            fx.host.rest();
            let (ctrl, at_rest) = (fx.ctrl, fx.shown());
            let set_state = |host: &crate::support::Host, state: UserScrollState| {
                host.surface.in_root_scope(|| match ctrl {
                    Ctrl::List(list) => list.set_user_scroll_state(state),
                    Ctrl::Grid(grid) => grid.set_user_scroll_state(state),
                    Ctrl::Sliver(slivers) => slivers.set_user_scroll_state(state),
                });
            };

            set_state(&fx.host, held);
            fx.announce(800.0);
            // Hold past SETTLE_MS so the first timer firing sees the held state, and stop just
            // before a periodic re-arm boundary (~310 ms) to verify the fling is not cut short.
            fx.host.tick_for(288_000);
            assert!(fx.shown() > at_rest, "{kind:?} ({held:?}): still held");

            set_state(&fx.host, UserScrollState::Flinging);
            fx.host.tick_for(32_000);
            assert!(
                fx.shown() > at_rest,
                "{kind:?} ({held:?}): fling must not settle before a full settle window",
            );

            fx.host.rest();
            assert_eq!(
                fx.shown(),
                at_rest,
                "{kind:?} ({held:?}): prepared cells must clear once the fling rests",
            );
        }
    }
}

#[test]
fn cells_ahead_stay_while_they_are_announced_again() {
    for kind in KINDS {
        let mut fx = Fx::new(kind, Some(400.0), TypedStyle::new);
        fx.scroll(800.0);
        fx.host.rest();
        let at_rest = fx.shown();
        for _ in 0..4 {
            fx.announce(800.0);
            fx.host.tick_for(100_000);
            assert!(fx.shown() > at_rest, "{kind:?}");
        }
        fx.host.rest();
        assert_eq!(fx.shown(), at_rest, "{kind:?}");
    }
}
