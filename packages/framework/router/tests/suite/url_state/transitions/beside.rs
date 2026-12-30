//! A list that stays beside the details people open from it.

use nativeview_store::Length;
use nativeview_tables::tables::Layout;

use super::*;

/// A list, and details that lead to each other. A detail can also have the whole window.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Place {
    List,
    Detail(u32),
    Whole(u32),
}

impl Routable for Place {
    fn parse_path(path: &str, _query: &QueryParams) -> Option<Self> {
        let (kind, id) = path.trim_start_matches('/').split_once('/').unwrap_or((path, ""));
        match kind {
            "/" => Some(Self::List),
            "detail" => Some(Self::Detail(id.parse().ok()?)),
            "whole" => Some(Self::Whole(id.parse().ok()?)),
            _ => None,
        }
    }

    fn to_path(&self) -> String {
        match self {
            Self::List => "/".into(),
            Self::Detail(id) => format!("/detail/{id}"),
            Self::Whole(id) => format!("/whole/{id}"),
        }
    }

    fn presentation(&self) -> RoutePresentation {
        match self {
            Self::Detail(_) => RoutePresentation::Split,
            Self::List | Self::Whole(_) => RoutePresentation::Push,
        }
    }
}

/// The pages people see, and how much of the width each has.
fn shown(surface: &ReactiveSurface) -> Vec<(String, f32)> {
    let store = surface.store();
    let paths = ["/", "/detail/1", "/detail/2", "/detail/3", "/whole/2"];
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
}
