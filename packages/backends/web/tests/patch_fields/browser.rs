//! Pages in Chrome and what it computes for their nodes.

use nativeview_backend_web::WebBackend;
use nativeview_engine::StoreBackend;
use nativeview_store::{ChangeSet, NodeId, NodeStore};
use wasm_bindgen::{JsCast, JsValue};

use super::NotInRules;

/// What computes to something else and is right, or is not about rules.
pub const DIFFERS: &[NotInRules] = &[
    NotInRules {
        fields: &[
            ("nv.interaction", "capture_mode"),
            ("nv.interaction", "disabled"),
            ("nv.interaction", "inert"),
            ("nv.layout", "direction"),
            ("nv.scroll", "virtual_total_height"),
            ("nv.scroll", "virtual_total_width"),
        ],
        properties: &[
            "cursor",
            "user-select",
            "touch-action",
            "interactivity",
            "unicode-bidi",
            "contain",
        ],
        why: "comes from an attribute or a class of the element, which only the node has",
    },
    NotInRules {
        fields: &[
            ("nv.layout", "display"),
            ("nv.layout", "min_width"),
            ("nv.layout", "min_height"),
            ("nv.layout", "max_width"),
        ],
        properties: &["display", "min-", "max-"],
        why: "the default of the node is that of its element (`inline`, `0`, `100%` for text), which a \
              rule cannot name. It says `flex`, `auto` and `none`",
    },
    NotInRules {
        fields: &[("nv.layout", "position")],
        properties: &["top", "bottom", "inset"],
        why: "the browser computes the place in the page, and every box has another",
    },
    NotInRules {
        fields: &[
            ("nv.interaction", "hit_outset_top"),
            ("nv.interaction", "hit_outset_right"),
            ("nv.interaction", "hit_outset_bottom"),
            ("nv.interaction", "hit_outset_left"),
        ],
        properties: &[""],
        why: "without outsets the ring around the hit area stays, as large as the node",
    },
    NotInRules {
        fields: &[("nv.scroll", "fading_edge_length")],
        properties: &["-webkit-mask", "mask", "animation", "scrollbar-width"],
        why: "the class of a fade stays, and its animation runs without a mask to change",
    },
    NotInRules {
        fields: &[("nv.visual", "mask_image")],
        properties: &[
            "-webkit-mask-position",
            "mask-composite",
            "mask-mode",
            "mask-position",
            "mask-repeat",
            "mask-size",
        ],
        why: "a rule sets what the mask it replaces may have set, to values that look the same",
    },
    NotInRules {
        fields: &[
            ("nv.scroll", "scroll_padding_top"),
            ("nv.scroll", "scroll_padding_right"),
            ("nv.scroll", "scroll_padding_bottom"),
            ("nv.scroll", "scroll_padding_left"),
        ],
        properties: &["scroll-padding"],
        why: "`0` and `auto` are the same",
    },
    NotInRules {
        fields: &[
            ("nv.transform", "perspective_origin_x"),
            ("nv.transform", "perspective_origin_y"),
        ],
        properties: &["perspective-origin"],
        why: "a node without perspective leaves it out",
    },
    NotInRules {
        fields: &[("nv.visual", "overflow_x"), ("nv.visual", "overflow_y")],
        properties: &["overflow"],
        why: "a scroller ignores its own overflow for its axes. A rule is how it stops to scroll",
    },
    NotInRules {
        fields: &[("nv.typography", "max_lines")],
        properties: &["-webkit-box-orient", "text-overflow"],
        why: "only count for `-webkit-box` and where the overflow is hidden",
    },
    NotInRules {
        fields: &[
            ("nv.visual", "corner_curve"),
            ("nv.visual", "corner_shape"),
            ("nv.visual", "corner_radius_mode"),
        ],
        properties: &["top", "right", "bottom", "left", "inset"],
        why: "`position: relative` of the drawn border stays",
    },
];

pub fn document() -> web_sys::Document {
    web_sys::window()
        .expect("window")
        .document()
        .expect("document")
}

/// Lets the browser answer the test runner, which waits 30 seconds for that.
pub async fn breathe() {
    let later = js_sys::Promise::new(&mut |resolve, _| {
        let window = web_sys::window().expect("window");
        window
            .set_timeout_with_callback_and_timeout_and_arguments_0(&resolve, 0)
            .expect("a timer");
    });
    wasm_bindgen_futures::JsFuture::from(later)
        .await
        .expect("a timer");
}

/// The nodes on a page: live in this one, or the HTML of the server in a frame. The script of a live
/// page writes concentric corners inline, so only the other one shows what the CSS says.
pub struct Page {
    pub root: web_sys::Element,
    frame: Option<web_sys::Element>,
    _web: WebBackend,
}

impl Page {
    pub fn live(store: &NodeStore, changes: &ChangeSet) -> Self {
        let root = append("div");
        let mut web = WebBackend::mount_into(root.clone());
        web.commit(store, changes).expect("commit");
        Self {
            root,
            frame: None,
            _web: web,
        }
    }

    /// `reset` are declarations for every node in the base layer, as a module has them.
    pub fn from_server(store: &NodeStore, changes: &ChangeSet, reset: &str) -> Self {
        let mut web = WebBackend::new();
        web.commit(store, changes).expect("commit");
        let mut html = web.render_ssr_document(store, &Default::default());
        if !reset.is_empty() {
            html += &format!("<style>@layer nv-base{{[data-nv-id]{{{reset}}}}}</style>");
        }
        Self::from_html(&html, web)
    }

    /// A document in a frame of its own, 1000 pixels wide.
    pub fn from_html(html: &str, web: WebBackend) -> Self {
        let frame = append("iframe");
        let root = js_sys::Function::new_with_args(
            "frame,html",
            "frame.style.cssText = 'border:0;width:1000px;height:800px';
             const doc = frame.contentDocument;
             doc.open(); doc.write(html); doc.close();
             return doc.documentElement;",
        );
        let root = root
            .call2(&JsValue::NULL, &frame, &html.into())
            .expect("a page");
        Self {
            root: root.unchecked_into(),
            frame: Some(frame),
            _web: web,
        }
    }

    /// The width of the viewport of the page in the frame.
    pub fn resize(&self, width: u32) {
        let frame = self.frame.as_ref().expect("a page in a frame");
        let style = format!("border:0;width:{width}px;height:800px");
        frame.set_attribute("style", &style).expect("a width");
    }

    pub fn element(&self, id: NodeId) -> web_sys::Element {
        let of = format!("[data-nv-id=\"{}\"]", id.raw());
        self.root
            .query_selector(&of)
            .expect("a selector")
            .expect("the element")
    }
}

impl Drop for Page {
    fn drop(&mut self) {
        self.frame.as_ref().unwrap_or(&self.root).remove();
    }
}

pub fn append(tag: &str) -> web_sys::Element {
    let element = document().create_element(tag).expect("an element");
    document()
        .body()
        .expect("body")
        .append_child(&element)
        .expect("an element");
    element
}

/// `property: value of a / value of b`, a line per property that is not the same. The parts of a
/// line, of an image and of a corner that neither of the two draws do not count.
pub fn differences(parts: &[&str], a: &web_sys::Element, b: &web_sys::Element) -> Vec<String> {
    let compare = js_sys::Function::new_with_args(
        "a,b,parts",
        "const out = [];
         for (const part of parts.split(' ')) {
           const [x, y] = [a, b].map((e) => getComputedStyle(e, part || null));
           const drawn = (s, line) => parseFloat(s.getPropertyValue(`${line}-width`)) > 0
             && !['none', 'hidden'].includes(s.getPropertyValue(`${line}-style`));
           for (const name of x) {
             const line = name.match(/^(outline|border-(?:block-start|block-end|inline-start|inline-end|top|right|bottom|left))-(?:style|color|width)$/)?.[1];
             if (line && !drawn(x, line) && !drawn(y, line)) continue;
             const corner = name.match(/^corner-(.*)-shape$/)?.[1];
             if (corner && [x, y].every((s) => s.getPropertyValue(`border-${corner}-radius`) === '0px')) continue;
             if (name === 'background-origin' && [x, y].every((s) => s.backgroundImage === 'none')) continue;
             const [v, w] = [x.getPropertyValue(name), y.getPropertyValue(name)];
             if (v !== w) out.push(`${name}${part}: ${v} / ${w}`);
           }
         }
         return out.join('\\n');",
    );
    let out = compare
        .call3(&JsValue::NULL, a, b, &parts.join(" ").into())
        .expect("computed styles")
        .as_string()
        .expect("text");
    out.lines().map(str::to_owned).collect()
}
