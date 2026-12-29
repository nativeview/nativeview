//! Tests of the flight search.

use nativeview_abi::{FrameId, SurfaceId};
use nativeview_style::StyleEnv;
use nativeview_tables::shape::BoxShapeRes;
use nativeview_tables::tables::{Visual, register_core_tables};
use nativeview_view::{LazyChildren, ReactiveSurface, ScopedTheme};

use super::*;

#[test]
fn substring_matching_and_prefix_alignment() {
    assert_eq!((find_match_offset("New York", "or"), find_match_offset("Orlando", "OR"), find_match_offset("Casablanca", "or")), (Some(5), Some(0), None));
    assert_eq!((city_match_prefix("New York", "or"), city_match_prefix("Orlando", "or"), city_match_prefix("Toronto", "or")), ("New Y", "", "T"));
    let names: Vec<&str> = matching_indices("or").iter().map(|&i| CITIES[i].name).collect();
    assert_eq!(names, vec!["New York", "Orlando", "Singapore", "Toronto", "Porto", "Florence", "Portland", "Cork", "Bordeaux"]);
    assert_eq!((matching_indices("").len(), matching_indices("zzz").len()), (15, 0));
    assert!(estimate_text_width("New Y", 19.0) > estimate_text_width("T", 19.0));
    assert_eq!(measured_or_estimated_width("", None, 19.0), 0.0);
    assert_eq!((header_count_label("", 15).as_str(), header_count_label("cork", 1).as_str(), header_count_label("or", 9).as_str()), ("15 cities", "1 match", "9 matches"));
}

#[test]
fn fare_curves_and_cheapest_day_match_spec() {
    assert_eq!(CITIES.len(), 15);
    for c in &CITIES {
        assert_eq!(c.fares.iter().copied().min(), Some(c.min_fare), "min fare mismatch for {}", c.name);
        let cheap = cheapest_day_index(c);
        assert_eq!(c.fares[cheap], c.min_fare);
        assert!(format_day_label(c, cheap).starts_with("Cheapest day, "));
        assert!((0.20..=1.0).contains(&bar_height_ratio(c, cheap)));
    }
    let casa = CITIES.iter().find(|c| c.name == "Casablanca").expect("Casablanca");
    assert_eq!((casa.fares[0], casa.fares[1], casa.fares[3], casa.fares[6], casa.fares[8], casa.fares[9]), (165, 131, 160, 165, 161, 84));
    assert_eq!((format_day_label(casa, 9).as_str(), format_day_label(casa, 3).as_str()), ("Cheapest day, 20 January", "14 January"));
}

#[test]
fn keyboard_navigation_scrubbing_and_detail_transitions() {
    assert_eq!((scrub_day_index(10.0, 10.0, 280.0), scrub_day_index(150.0, 10.0, 280.0), scrub_day_index(290.0, 10.0, 280.0)), (0, 7, 13));
    assert_eq!(scrub_from_event(0.0, Some(0.5), None), Some(7));
    let _store = ReactiveSurface::render_to_store(|| {
        let state = FlightState::new();
        assert_eq!((state.query.peek().as_str(), state.selected_city.peek()), ("or", None));
        assert!(state.handle_key("ArrowDown") && CITIES[state.active_city.peek()].name == "Orlando");
        assert!(state.handle_key("ArrowUp") && CITIES[state.active_city.peek()].name == "New York");
        assert!(state.handle_key("Enter") && state.selected_city.peek() == Some(1));
        let d0 = state.selected_day.peek();
        assert!(state.handle_key("ArrowRight") && state.selected_day.peek() == (d0 + 1).min(DAY_COUNT - 1));
        assert!(state.handle_key("ArrowLeft") && state.selected_day.peek() == d0);
        state.toggle_booking();
        assert_eq!(state.booked_day.peek(), Some((1, d0)));
        state.toggle_booking();
        assert_eq!(state.booked_day.peek(), None);
        assert!(state.handle_key("Escape") && state.selected_city.peek().is_none() && state.query.peek() == "or");
        assert!(state.handle_key("Escape") && state.query.peek().is_empty());
        Node::new()
    });
}

#[test]
fn back_opens_no_keyboard_on_a_touch_screen() {
    for (coarse_pointer, by_key, expected) in [(true, false, false), (true, true, true), (false, false, true)] {
        let env = StyleEnv { coarse_pointer, ..StyleEnv::default() };
        let _store = ReactiveSurface::render_to_store(move || {
            ScopedTheme::builder().env(env).child(LazyChildren(move || {
                let state = FlightState::new();
                state.open_city(1);
                assert!(!state.focus_request.peek());
                state.close_detail(by_key);
                assert_eq!((state.selected_city.peek(), state.focus_request.peek()), (None, expected), "{coarse_pointer} {by_key}");
                Node::new()
            }))
        });
    }
}

#[test]
fn preview_and_view_mount_cleanly_with_clip_portal() {
    register_core_tables();
    let mut p = ReactiveSurface::new(SurfaceId::from_raw_or_null(101), preview);
    p.reconcile(FrameId(1));
    assert!(p.store().live_nodes().count() > 5);
    let mut live = ReactiveSurface::new(SurfaceId::from_raw_or_null(102), view);
    live.reconcile(FrameId(1));
    assert!(live.store().live_nodes().count() > 30);
    assert!(live.store().live_nodes().any(|id| {
        live.store().try_row::<Visual>(id).is_some_and(|v| {
            let h = v.clip_path();
            !h.is_none() && live.store().resources().get::<BoxShapeRes>(h).is_some()
        })
    }));
}
