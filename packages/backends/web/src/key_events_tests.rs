//! `key_events` internals: body-key routing, raw node ids.

use std::cell::Cell;
use std::rc::Rc;

use nve_store::NodeId;

use crate::key_events::*;

#[test]
fn text_like_input_types_and_raw_node_ids() {
    for t in [
        "text", "search", "EMAIL", "password", "number", "range", "date", "",
    ] {
        assert!(is_text_like_input_type(t), "{t}");
    }
    for t in [
        "checkbox", "Radio", "submit", "button", "file", "color", "hidden",
    ] {
        assert!(!is_text_like_input_type(t), "{t}");
    }
    let id = NodeId::new(0x12_3456, 7);
    assert_eq!(NodeId::from_raw(id.raw()), Some(id));
    assert_eq!(NodeId::from_raw(0), None, "the null node is never a target");
    assert_eq!(parse_dom_node_id(&id.raw().to_string()), Some(id));
    assert_eq!(parse_dom_node_id("1"), Some(NodeId::ROOT));
    for bad in ["0", "", "-3", "x1", "4294967296"] {
        assert_eq!(parse_dom_node_id(bad), None, "{bad}");
    }
}

#[test]
fn body_keys_route_to_the_last_focused_or_first_mounted_live_surface() {
    let attached = |s: &Cell<bool>| s.get();
    let mut route = BodyKeyRoute::new();
    let first = Rc::new(Cell::new(true));
    let second = Rc::new(Cell::new(true));
    assert!(route.accepts(&first, attached), "first mounted claims");
    assert!(!route.accepts(&second, attached));
    assert!(route.accepts(&first, attached));
    route.focus_entered(&second);
    assert!(route.accepts(&second, attached), "focus moves ownership");
    assert!(!route.accepts(&first, attached));
    second.set(false);
    assert!(
        route.accepts(&first, attached),
        "detached owner is replaced"
    );
    drop(first);
    let third = Rc::new(Cell::new(true));
    assert!(
        route.accepts(&third, attached),
        "unmounted owner is replaced"
    );
}
