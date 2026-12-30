//! The swipe back shares its contact with the screen below it like every other navigator: it hears
//! of a drag that starts on a card, and never stays armed on a contact that is gone.
mod children;

use super::*;
use nativeview_abi::NV_POINTER_ID_ALL;
use nativeview_router::{QueryParams, RoutePresentation, try_use_is_focused};
use nativeview_tables::tables::ScrollAxes;
use nativeview_view::ScrollProps;

const DEVICES: [u8; 3] = [NV_POINTER_TYPE_TOUCH, NV_POINTER_TYPE_PEN, NV_POINTER_TYPE_MOUSE];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Stack {
    Home,
    Over(RoutePresentation),
}

impl Routable for Stack {
    fn parse_path(path: &str, _query: &QueryParams) -> Option<Self> {
        (path == "/").then_some(Self::Home)
    }

    fn to_path(&self) -> String {
        match self {
            Self::Home => "/".into(),
            Self::Over(kind) => format!("/{kind:?}"),
        }
    }

    fn presentation(&self) -> RoutePresentation {
        match self {
            Self::Home => RoutePresentation::Push,
            Self::Over(kind) => *kind,
        }
    }
}

/// What fills the screen that `Home` pushes.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Screen {
    Card,
    /// A vertical list of cards.
    List,
    /// A slider-like control that captures its press.
    Control,
    /// A swipeable row: it claims the first move and keeps it to itself.
    Row,
}

struct Scene {
    hand: Hand,
    home: Rc<Cell<bool>>,
}

impl Scene {
    fn new(kind: RoutePresentation, screen: Screen, device: u8) -> Self {
        Self::with_page(kind, device, move || {
            let full = || TypedStyle::new().width_pct(100.).height_pct(100.);
            let card = Node::new().on_press(|_| {}).child(Text("Card"));
            AnyView::new(match screen {
                Screen::Card => card.style(full()),
                Screen::List => Node::new()
                    .style(full())
                    .with(ScrollProps::new().axes(ScrollAxes::Vertical))
                    .child(card.style(
                        TypedStyle::new().width_pct(100.).height_px(4000.).flex_shrink(0.),
                    )),
                Screen::Control => card.style(full()).on_pointer(PointerDown, |cx| {
                    cx.set_pointer_capture(cx.current_target());
                }),
                Screen::Row => card.style(full()).on_pointer(PointerMove, |cx| {
                    cx.set_pointer_capture(cx.current_target());
                    cx.stop_propagation();
                }),
            })
        })
    }

    fn with_page(kind: RoutePresentation, device: u8, page: impl Fn() -> AnyView + 'static) -> Self {
        let home = Rc::new(Cell::new(false));
        let out = home.clone();
        let surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
            let out = out.clone();
            RouterProvider::new(Stack::Home, move |route| {
                let full = || TypedStyle::new().width_pct(100.).height_pct(100.);
                if *route == Stack::Home {
                    let (router, out) = (use_router::<Stack>(), out.clone());
                    let focused = try_use_is_focused().expect("a routed screen");
                    create_effect(move || out.set(focused.get()));
                    return AnyView::new(
                        Node::new()
                            .style(full())
                            .on_press(move |_| {
                                router.push(Stack::Over(kind)).expect("push");
                            })
                            .child(Text("Home")),
                    );
                }
                page()
            })
            .with_edge_swipe_back(EdgeSwipeConfig::new())
        });
        let mut s = Self { hand: Hand::new(runtime(surface), device), home };
        assert!(s.home.get());
        s.hand.down((200., 300.));
        s.hand.up((200., 300.));
        s.hand.frames(60);
        assert!(!s.home.get(), "Home pushed the {kind:?} screen");
        s
    }

    fn swipe_back(&mut self, kind: RoutePresentation) {
        match kind {
            RoutePresentation::Sheet => {
                self.hand.down((200., 100.));
                self.hand.drag((200., 120.));
                self.hand.drag((200., 500.));
                self.hand.up((200., 500.));
                self.hand.frames(60);
            }
            RoutePresentation::Drawer => self.hand.swipe([350., 330., 50.], 300.),
            _ => self.hand.swipe([10., 30., 300.], 300.),
        }
    }
}

const AXES: [RoutePresentation; 3] =
    [RoutePresentation::Push, RoutePresentation::Sheet, RoutePresentation::Drawer];

#[test]
fn a_swipe_that_starts_on_a_card_goes_back() {
    for device in DEVICES {
        for kind in AXES {
            let mut s = Scene::new(kind, Screen::Card, device);
            s.swipe_back(kind);
            assert!(s.home.get(), "{kind:?}, device {device}");
        }
    }
}

#[test]
fn a_contact_that_ends_early_leaves_the_swipe_back_ready() {
    for device in DEVICES {
        for kind in AXES {
            for end in ["tap", "cancel", "blur"] {
                let mut s = Scene::new(kind, Screen::Card, device);
                s.hand.down((10., 300.));
                match end {
                    "tap" => s.hand.up((10., 300.)),
                    "cancel" => s.hand.send(s.hand.id, PointerCancel, (10., 300.)),
                    _ => s.hand.send(NV_POINTER_ID_ALL, PointerCancel, (0., 0.)),
                }
                assert!(!s.home.get());
                s.swipe_back(kind);
                assert!(s.home.get(), "{end}, {kind:?}, device {device}");
            }
        }
    }
}

#[test]
fn a_scroll_that_starts_in_the_edge_band_leaves_the_swipe_back_ready() {
    for device in [NV_POINTER_TYPE_TOUCH, NV_POINTER_TYPE_PEN] {
        for first in [370., 397.] {
            let kind = RoutePresentation::Push;
            let mut s = Scene::new(kind, Screen::List, device);
            s.hand.down((10., 400.));
            s.hand.drag((10., first));
            s.hand.drag((10., 300.));
            s.hand.up((10., 300.));
            assert!(!s.home.get());
            s.swipe_back(kind);
            assert!(s.home.get(), "first move to {first}, device {device}");
        }
    }
}

#[test]
fn a_control_that_owns_the_contact_keeps_it() {
    for device in DEVICES {
        for kind in AXES {
            for screen in [Screen::Control, Screen::Row] {
                let mut s = Scene::new(kind, screen, device);
                s.swipe_back(kind);
                assert!(!s.home.get(), "{screen:?}, {kind:?}, device {device}");
            }
        }
    }
}

#[test]
fn only_the_primary_button_goes_back() {
    for kind in AXES {
        let mut s = Scene::new(kind, Screen::Card, NV_POINTER_TYPE_MOUSE);
        let (from, to) = match kind {
            RoutePresentation::Sheet => ((200., 100.), (200., 500.)),
            RoutePresentation::Drawer => ((350., 300.), (50., 300.)),
            _ => ((10., 300.), (300., 300.)),
        };
        s.hand.secondary(PointerDown, from);
        s.hand.drag(to);
        s.hand.secondary(PointerUp, to);
        s.hand.frames(60);
        assert!(!s.home.get(), "{kind:?}: a right drag is no swipe");
        s.swipe_back(kind);
        assert!(s.home.get(), "{kind:?}");
    }
}

#[test]
fn coalesced_flicks_dismiss_a_sheet_or_drawer() {
    for kind in [RoutePresentation::Sheet, RoutePresentation::Drawer] {
        for group in [1u64, 2, 4, 16] {
            let mut s = Scene::new(kind, Screen::Card, NV_POINTER_TYPE_MOUSE);
            let mut sample = |event, i: u64| {
                let d = i as f32 * 1.5;
                let at = if kind == RoutePresentation::Sheet { (200., 100. + d) } else { (300. - d, 200.) };
                let us = 2_000_000 + i / group * group * 1_000;
                deliver(&mut s.hand.rt, (NV_POINTER_TYPE_MOUSE, 1), 0, event, at, us);
            };
            sample(PointerDown, 0);
            for i in 1..=32 {
                sample(PointerMove, i);
            }
            sample(PointerUp, 32);
            s.hand.frames(60);
            assert!(s.home.get(), "{kind:?} group={group}");
        }
    }
}
