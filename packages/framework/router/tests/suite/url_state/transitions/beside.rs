//! A list that stays beside the details people open from it.

use nativeview_store::Length;
use nativeview_tables::tables::Layout;

use super::*;

/// A list, and details that lead to each other. A detail can also have the whole window, and another page can cover all.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Place {
    List,
    Detail(u32),
    Full(u32),
    Whole(u32),
}

impl Routable for Place {
    fn parse_path(path: &str, _query: &QueryParams) -> Option<Self> {
        let (kind, id) = path.trim_start_matches('/').split_once('/').unwrap_or((path, ""));
        match kind {
            "/" => Some(Self::List),
            "detail" => Some(Self::Detail(id.parse().ok()?)),
            "full" => Some(Self::Full(id.parse().ok()?)),
            "whole" => Some(Self::Whole(id.parse().ok()?)),
            _ => None,
        }
    }

    fn to_path(&self) -> String {
        match self {
            Self::List => "/".into(),
            Self::Detail(id) => format!("/detail/{id}"),
            Self::Full(id) => format!("/full/{id}"),
            Self::Whole(id) => format!("/whole/{id}"),
        }
    }

    fn detail_width(&self) -> Option<f32> {
        matches!(self, Self::Full(_)).then_some(1.0)
    }

    fn presentation(&self) -> RoutePresentation {
        match self {
            Self::Detail(_) | Self::Full(_) => RoutePresentation::Split,
            Self::List | Self::Whole(_) => RoutePresentation::Push,
        }
    }
}

/// The pages people see, and how much of the width each has.
fn shown(surface: &ReactiveSurface) -> Vec<(String, f32)> {
    let store = surface.store();
    let paths = ["/", "/detail/1", "/detail/2", "/detail/3", "/full/2", "/full/3", "/whole/2"];
    let pages = paths.into_iter().filter_map(|path| {
        let page = store.find_by_test_id(path)?;
        let slot = std::iter::successors(Some(page), |node| store.parent(*node))
            .find(|node| store.try_row::<Accessibility>(*node).is_some_and(|row| row.hidden()));
        let wide = |share: u8| Length::percent(f32::from(share));
        let width = std::iter::successors(store.parent(page), |node| store.parent(*node)).find_map(|node| {
            let width = store.try_row::<Layout>(node)?.width();
            (1..100).find(|share| width == wide(*share)).map(f32::from)
        });
        slot.is_none().then(|| (path.to_owned(), width.unwrap_or(100.0)))
    });
    pages.collect()
}

fn pages(expected: &[(&str, f32)]) -> Vec<(String, f32)> {
    expected.iter().map(|(path, width)| ((*path).to_owned(), *width)).collect()
}

#[test]
fn the_list_stays_while_people_go_from_one_detail_to_the_next() {
    for (share, detail) in [(None, 65.0), (Some(0.4), 40.0), (Some(7.0), 80.0), (Some(0.0), 20.0), (Some(f32::NAN), 65.0)] {
        let handle = Rc::new(Cell::new(None));
        let out = handle.clone();
        let mut surface = ReactiveSurface::new(SID, move || {
            let out = out.clone();
            let router = RouterProvider::new(Place::List, move |route: &Place| {
                out.set(Some((use_router::<Place>(), use_back_gesture_state())));
                Node::new().test_id(route.to_path())
            });
            match share {
                Some(share) => router.detail_width(share),
                None => router,
            }
        });
        let frames = Cell::new(1);
        let frame = |surface: &mut ReactiveSurface| {
            frames.set(frames.get() + 1);
            surface.reconcile(FrameId(frames.get()));
        };
        frame(&mut surface);
        let (nav, gesture) = handle.get().unwrap();
        let go = |surface: &mut ReactiveSurface, to: Option<Place>| {
            surface.run_in_runtime(|| match to {
                Some(place) => drop(nav.push(place).unwrap()),
                None => drop(nav.pop().unwrap()),
            });
            frame(surface);
        };
        surface.run_in_runtime(|| gesture.set_viewport_bounds(0.0, 1_024.0));
        let beside = |path: &'static str| pages(&[("/", 100.0 - detail), (path, detail)]);
        go(&mut surface, Some(Place::Detail(1)));
        assert_eq!(shown(&surface), beside("/detail/1"), "{share:?}");
        let list = surface.store().find_by_test_id("/");
        go(&mut surface, Some(Place::Detail(2)));
        go(&mut surface, Some(Place::Detail(3)));
        assert_eq!(shown(&surface), beside("/detail/3"));
        assert_eq!(surface.store().find_by_test_id("/"), list, "the same list all the time");
        // Back goes through the details, and then leaves the list alone.
        go(&mut surface, None);
        assert_eq!(shown(&surface), beside("/detail/2"));
        go(&mut surface, Some(Place::Whole(2)));
        for step in 0..60 {
            surface.tick(frames.get() * 16 + step);
            frame(&mut surface);
        }
        assert_eq!(shown(&surface), pages(&[("/whole/2", 100.0)]));
        go(&mut surface, None);
        for _ in 0..60 {
            surface.tick(frames.get() * 16);
            frame(&mut surface);
        }
        assert_eq!(shown(&surface), beside("/detail/2"));
        go(&mut surface, None);
        go(&mut surface, None);
        assert_eq!(shown(&surface), pages(&[("/", 100.0)]));
        assert_eq!(surface.store().find_by_test_id("/"), list);
    }
}

/// People can come to a detail from outside, and go on from there. No list has been there.
#[test]
fn details_without_a_list_have_the_whole_window() {
    let handle = Rc::new(Cell::new(None));
    let out = handle.clone();
    let mut surface = ReactiveSurface::new(SID, move || {
        let out = out.clone();
        RouterProvider::new(Place::Detail(1), move |route: &Place| {
            out.set(Some((use_router::<Place>(), use_back_gesture_state())));
            Node::new().test_id(route.to_path())
        })
    });
    surface.reconcile(FrameId(1));
    let (nav, gesture) = handle.get().unwrap();
    surface.run_in_runtime(|| gesture.set_viewport_bounds(0.0, 1_024.0));
    surface.run_in_runtime(|| nav.push(Place::Detail(2)).unwrap());
    surface.reconcile(FrameId(2));
    assert_eq!(x(&surface, "/detail/2"), 1_024.0, "it slides in like any other page");
    for frame in 3..70 {
        surface.tick(frame * 16);
        surface.reconcile(FrameId(frame));
    }
    assert_eq!((x(&surface, "/detail/2"), shown(&surface)), (0.0, pages(&[("/detail/2", 100.0)])));
    assert_eq!(surface.run_in_runtime(|| nav.primary_route()), None);
}

/// The same pages in the frame of an app, which has the history.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Frame(Place);

impl Routable for Frame {
    fn parse_path(path: &str, query: &QueryParams) -> Option<Self> {
        Place::parse_path(path, query).map(Self)
    }

    fn to_path(&self) -> String {
        self.0.to_path()
    }

    fn view_paths(&self) -> Vec<String> {
        vec!["/".into(), self.0.to_path()]
    }
}

fn place_in(frame: &mut Frame) -> Option<&mut Place> {
    Some(&mut frame.0)
}

/// Runs frames until nothing slides any more.
fn settle(surface: &mut ReactiveSurface, frame: &mut u64) {
    for _ in 0..70 {
        *frame += 1;
        surface.tick(*frame * 16);
        surface.reconcile(FrameId(*frame));
    }
}

#[test]
fn a_list_in_a_frame_stays_beside_every_detail() {
    let handle = Rc::new(Cell::new(None));
    let out = handle.clone();
    let mut surface = ReactiveSurface::new(SID, move || {
        let out = out.clone();
        RouterProvider::new(Frame(Place::List), move |_| {
            let (nav, out) = (use_router::<Frame>(), out.clone());
            Node::new().child(Outlet::nested(place_in, move |place: &Place| {
                // The width that counts is that of the outlet in the frame.
                out.set(Some((nav, use_back_gesture_state())));
                Node::new().test_id(place.to_path())
            }))
        })
    });
    surface.reconcile(FrameId(1));
    let (nav, gesture) = handle.get().unwrap();
    surface.run_in_runtime(|| gesture.set_viewport_bounds(0.0, 1_024.0));
    let mut frame = 1;
    settle(&mut surface, &mut frame);
    let beside = |path: &'static str| pages(&[("/", 35.0), (path, 65.0)]);
    for id in 1..=3 {
        surface.run_in_runtime(|| nav.push(Frame(Place::Detail(id))).unwrap());
        settle(&mut surface, &mut frame);
        assert_eq!(shown(&surface), beside(["", "/detail/1", "/detail/2", "/detail/3"][id as usize]));
    }
    surface.run_in_runtime(|| nav.pop().unwrap());
    settle(&mut surface, &mut frame);
    assert_eq!(shown(&surface), beside("/detail/2"));
}

/// A detail that has the whole window is no list for the next one. The list comes back as soon as there is room for it.
#[test]
fn a_detail_with_the_whole_window_stays_a_detail() {
    let handle = Rc::new(Cell::new(None));
    let out = handle.clone();
    let mut surface = ReactiveSurface::new(SID, move || {
        let out = out.clone();
        RouterProvider::new(Place::List, move |route: &Place| {
            out.set(Some((use_router::<Place>(), use_back_gesture_state())));
            Node::new().test_id(route.to_path())
        })
    });
    surface.reconcile(FrameId(1));
    let (nav, gesture) = handle.get().unwrap();
    surface.run_in_runtime(|| gesture.set_viewport_bounds(0.0, 1_024.0));
    let mut frame = 1;
    let mut go = |go: &dyn Fn()| {
        surface.run_in_runtime(go);
        settle(&mut surface, &mut frame);
        shown(&surface)
    };
    go(&|| assert_eq!(nav.primary_route(), None, "nothing stands beside a list"));
    assert_eq!(go(&|| drop(nav.push(Place::Detail(1)).unwrap())), pages(&[("/", 35.0), ("/detail/1", 65.0)]));
    assert_eq!(go(&|| drop(nav.push(Place::Full(2)).unwrap())), pages(&[("/full/2", 100.0)]));
    go(&|| assert_eq!(nav.primary_route(), Some(Place::List)));
    assert_eq!(go(&|| drop(nav.push(Place::Full(3)).unwrap())), pages(&[("/full/3", 100.0)]));
    assert_eq!(go(&|| drop(nav.replace(Place::Detail(3)).unwrap())), pages(&[("/", 35.0), ("/detail/3", 65.0)]));
    assert_eq!(go(&|| drop(nav.pop().unwrap())), pages(&[("/full/2", 100.0)]));
    assert_eq!(go(&|| drop(nav.pop().unwrap())), pages(&[("/", 35.0), ("/detail/1", 65.0)]));
    // Without room for two, there is no difference.
    let narrow = &|| gesture.set_viewport_bounds(0.0, 500.0);
    assert_eq!(go(narrow), pages(&[("/detail/1", 100.0)]));
}

#[test]
fn a_screen_knows_what_stands_beside_it() {
    let handle = Rc::new(Cell::new(None));
    let places = Rc::new(RefCell::new(BTreeMap::new()));
    let (out, log) = (handle.clone(), Rc::clone(&places));
    let mut surface = ReactiveSurface::new(SID, move || {
        let (out, log) = (out.clone(), Rc::clone(&log));
        RouterProvider::new(Place::List, move |route: &Place| {
            out.set(Some((use_router::<Place>(), use_back_gesture_state())));
            let (place, path, log) = (use_screen_place(), route.to_path(), Rc::clone(&log));
            nativeview_reactive::create_effect(move || {
                log.borrow_mut().insert(path.clone(), place.get());
            });
            Node::new().test_id(route.to_path())
        })
        .with_edge_swipe_back(EdgeSwipeConfig::new())
    });
    let mut frame = 1;
    surface.reconcile(FrameId(1));
    let (nav, gesture) = handle.get().unwrap();
    let mut at = |width: f32, go: Option<Option<Place>>| {
        surface.run_in_runtime(|| {
            gesture.set_viewport_bounds(0.0, width);
            match go {
                Some(Some(place)) => drop(nav.push(place).unwrap()),
                Some(None) => drop(nav.pop().unwrap()),
                None => {}
            }
        });
        settle(&mut surface, &mut frame);
        let places = places.borrow();
        ["/", "/detail/1", "/whole/2"].map(|path| places.get(path).copied())
    };
    let (alone, compact) = (Some(ScreenPlace::Alone), Some(ScreenPlace::Compact));
    let (list, detail) = (Some(ScreenPlace::Primary), Some(ScreenPlace::Detail));
    assert_eq!(at(1_024.0, None), [alone, None, None]);
    assert_eq!(at(1_024.0, Some(Some(Place::Detail(1)))), [list, detail, None]);
    // The window gets too small for two, and large again.
    assert_eq!(at(500.0, None)[1], compact);
    assert_eq!(at(1_024.0, None), [list, detail, None]);
    // What people do not see stays as they left it.
    assert_eq!(at(1_024.0, Some(Some(Place::Whole(2)))), [list, detail, alone]);
    assert_eq!(at(500.0, None), [list, detail, compact]);
    assert_eq!(at(500.0, Some(None))[1], compact);
    assert_eq!(at(1_024.0, None)[..2], [list, detail]);
    assert_eq!(at(1_024.0, Some(None))[0], alone);
}

/// Beside each other, a list and its details each have one side of the window. Alone, a screen has both.
#[test]
fn a_screen_leaves_a_side_to_the_one_beside_it() {
    use nativeview_interop::traits::{Locale, SafeAreaInsets, TraitOverrides};
    use nativeview_tables::tables::TextContent;
    use nativeview_view::{IntoAnyView, Text, TraitScope, use_safe_area_insets};
    for (language, list, detail) in [("en", (4.0, 0.0), (0.0, 2.0)), ("ar", (0.0, 2.0), (4.0, 0.0))] {
        let handle = Rc::new(Cell::new(None));
        let out = handle.clone();
        let mut surface = ReactiveSurface::new(SID, move || {
            let out = out.clone();
            let router = RouterProvider::new(Place::List, move |route: &Place| {
                out.set(Some((use_router::<Place>(), use_back_gesture_state())));
                Text(|| {
                    let left = use_safe_area_insets();
                    format!("{:?}", (left.left, left.right, left.top, left.bottom))
                })
                .test_id(route.to_path())
            });
            let traits = TraitOverrides::new()
                .with::<Locale>(Locale::new(language))
                .with::<SafeAreaInsets>(SafeAreaInsets::new(1.0, 2.0, 3.0, 4.0));
            TraitScope::new(traits, router.into_any_view())
        });
        let frames = Cell::new(1);
        let frame = |surface: &mut ReactiveSurface| {
            frames.set(frames.get() + 1);
            surface.reconcile(FrameId(frames.get()));
        };
        frame(&mut surface);
        let (nav, gesture) = handle.get().unwrap();
        surface.run_in_runtime(|| gesture.set_viewport_bounds(0.0, 1_024.0));
        let has = |surface: &ReactiveSurface, path: &str, sides: (f32, f32)| {
            let store = surface.store();
            let page = store.find_by_test_id(path).expect(path);
            let expected = format!("{:?}", (sides.0, sides.1, 1.0_f32, 3.0_f32));
            assert_eq!(store.row::<TextContent>(page).text(), expected, "{language} {path}");
        };
        has(&surface, "/", (4.0, 2.0));
        surface.run_in_runtime(|| drop(nav.push(Place::Detail(1)).unwrap()));
        frame(&mut surface);
        has(&surface, "/", list);
        has(&surface, "/detail/1", detail);
        surface.run_in_runtime(|| drop(nav.push(Place::Full(2)).unwrap()));
        frame(&mut surface);
        has(&surface, "/full/2", (4.0, 2.0));
        surface.run_in_runtime(|| drop(nav.pop_to_root().unwrap()));
        frame(&mut surface);
        has(&surface, "/", (4.0, 2.0));
        // Without room for two, the details cover the list.
        surface.run_in_runtime(|| {
            gesture.set_viewport_bounds(0.0, 400.0);
            drop(nav.push(Place::Detail(3)).unwrap());
        });
        frame(&mut surface);
        has(&surface, "/detail/3", (4.0, 2.0));
    }
}
