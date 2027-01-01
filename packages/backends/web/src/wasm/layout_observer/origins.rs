//! Where an observed element is in its surface, as native hosts report it (`listener_rect`): its
//! layout box before transforms and scrolling. An open overlay is where it is shown, because the
//! top layer does not scroll with the pane or the page, and what is in it counts from there.

use wasm_bindgen::JsCast;
use web_sys::{Element, HtmlElement};

use crate::wasm::scroll_dom::read_scroll_xy_f64;

/// Reads places relative to one mount root.
pub(super) struct ContentOrigins {
    /// The outermost box around the mount root, and the place of the root in it.
    page: (Element, (f32, f32)),
    /// The mount root in the viewport.
    shown: (f32, f32),
}

fn viewport_origin(el: &Element) -> (f32, f32) {
    let rect = el.get_bounding_client_rect();
    (rect.left() as f32, rect.top() as f32)
}

/// The outermost box that `el` is laid out in, and the place of `el` in it.
///
/// `offsetLeft` and `offsetTop` ignore transforms and scrolling. A `position: fixed` box, which
/// every open overlay is, has no offset parent, so the walk ends there. SVG has no offsets: its
/// place is measured in its parent.
fn outermost_box(el: &Element) -> (Element, (f32, f32)) {
    let (mut cur, mut place) = (el.clone(), (0.0f32, 0.0f32));
    for _ in 0..256 {
        let step = if let Some(html) = cur.dyn_ref::<HtmlElement>() {
            html.offset_parent().map(|parent| {
                let x = html.offset_left() + parent.client_left();
                let y = html.offset_top() + parent.client_top();
                (parent, (x as f32, y as f32))
            })
        } else {
            cur.parent_element().map(|parent| {
                let ((x, y), (px, py)) = (viewport_origin(&cur), viewport_origin(&parent));
                let (sx, sy) = read_scroll_xy_f64(&parent);
                (parent, (x - px + sx as f32, y - py + sy as f32))
            })
        };
        let Some((parent, (x, y))) = step else { break };
        place = (place.0 + x, place.1 + y);
        cur = parent;
    }
    (cur, place)
}

impl ContentOrigins {
    pub(super) fn new(mount_root: &Element) -> Self {
        Self { page: outermost_box(mount_root), shown: viewport_origin(mount_root) }
    }

    pub(super) fn of(&self, el: &Element) -> (f32, f32) {
        let (outermost, (x, y)) = outermost_box(el);
        let (page, root) = &self.page;
        if outermost.is_same_node(Some(page)) {
            return (x - root.0, y - root.1);
        }
        let overlay = viewport_origin(&outermost);
        (overlay.0 - self.shown.0 + x, overlay.1 - self.shown.1 + y)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use wasm_bindgen_test::wasm_bindgen_test;

    #[wasm_bindgen_test]
    fn svg_counts_from_the_content_of_a_pane_and_from_an_overlay() {
        let document = web_sys::window().expect("window").document().expect("document");
        let root = document.create_element("div").expect("root");
        root.set_attribute("style", "position:relative;margin:40px 0 0 30px;width:300px;height:200px").expect("style");
        root.set_inner_html(
            r#"<div id="pane" style="overflow:auto;height:100px;border:2px solid">
                <div style="height:60px"></div>
                <svg id="in-pane" style="display:block;margin-left:7px;width:20px;height:20px"></svg>
                <div style="height:500px"></div>
                <div style="position:fixed;left:90px;top:80px;width:50px;height:50px;padding:5px;transform:translate(3px, 4px)">
                    <svg id="in-overlay" style="display:block;width:20px;height:20px"></svg>
                </div>
            </div>"#,
        );
        document.body().expect("body").append_child(&root).expect("append");
        let get = |id: &str| document.get_element_by_id(id).expect("element");
        get("pane").set_scroll_top(45);
        let origins = ContentOrigins::new(&root);
        let near = |(x, y): (f32, f32), (ex, ey): (f32, f32)| (x - ex).abs() <= 1.0 && (y - ey).abs() <= 1.0;
        let in_pane = origins.of(&get("in-pane"));
        assert!(near(in_pane, (9.0, 62.0)), "{in_pane:?}");
        let (at, surface) = (viewport_origin(&get("in-overlay")), viewport_origin(&root));
        let in_overlay = origins.of(&get("in-overlay"));
        assert!(near(in_overlay, (at.0 - surface.0, at.1 - surface.1)), "{in_overlay:?} {at:?} {surface:?}");
        root.remove();
    }
}
