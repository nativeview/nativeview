//! Text that runs in the lines of a paragraph has no box of its own: `ResizeObserver` reports it as
//! 0 × 0 once and never again. Its place and its size are read here, whenever the block around it
//! changes its size, and after a commit that may have moved it inside of a block that did not.

use nativeview_abi::hash::HashMap;
use nativeview_abi::table::effect;
use nativeview_abi::{LayoutEvent, NodeId};
use nativeview_store::ChangeSet;
use wasm_bindgen::closure::Closure;
use wasm_bindgen::{JsCast, JsValue};
use web_sys::Element;

use super::origins::ContentOrigins;
use super::{ActiveResizeObserver, ResizeBatchScratch};
use crate::events::layout_tracker::LayoutObservationMap;
use crate::wasm::scroll_dom::read_scroll_xy_f64;

/// The observed nodes without a box of their own, and what is around them.
#[derive(Default)]
pub(super) struct InlineNodes {
    nodes: HashMap<NodeId, Element>,
    /// The blocks around [`Self::nodes`], as of the last reading.
    blocks: js_sys::Set,
    watch: Option<Watch>,
}

/// Observes the mount root, which [`InlineNodes::read_again`] uses, and the blocks.
struct Watch {
    observer: ActiveResizeObserver,
    blocks: js_sys::Set,
}

/// The block that has a line of text in it, and how to get from the window to its content.
struct Block {
    el: Element,
    origin: (f32, f32),
    shown: (f64, f64),
    scale: (f64, f64),
    scroll: (f64, f64),
}

/// The nearest element around `el` with a box. An inline one has no client size.
fn block_around(el: &Element) -> Option<Element> {
    let mut cur = el.parent_element();
    while let Some(around) = cur {
        if around.client_width() > 0 || around.client_height() > 0 {
            return Some(around);
        }
        cur = around.parent_element();
    }
    None
}

impl Block {
    fn new(el: Element, origins: &ContentOrigins) -> Self {
        let rect = el.get_bounding_client_rect();
        // What a transform around the text makes of it does not count.
        let scale = el.dyn_ref::<web_sys::HtmlElement>().map_or((1.0, 1.0), |html| {
            let of = |shown: f64, size: i32| if size > 0 && shown > 0.0 { shown / f64::from(size) } else { 1.0 };
            (of(rect.width(), html.offset_width()), of(rect.height(), html.offset_height()))
        });
        let (x, y) = read_scroll_xy_f64(&el);
        Self { origin: origins.of(&el), shown: (rect.left(), rect.top()), scale, scroll: (x, y), el }
    }

    /// Place and size of the box around all lines of `rect`, which is in this block.
    fn place(&self, rect: &web_sys::DomRect) -> ((f32, f32), (f32, f32)) {
        let x = (rect.left() - self.shown.0) / self.scale.0 + self.scroll.0;
        let y = (rect.top() - self.shown.1) / self.scale.1 + self.scroll.1;
        let size = (rect.width() / self.scale.0, rect.height() / self.scale.1);
        ((self.origin.0 + x as f32, self.origin.1 + y as f32), (size.0 as f32, size.1 as f32))
    }
}

impl InlineNodes {
    pub(super) fn is_empty(&self) -> bool {
        self.nodes.is_empty()
    }

    pub(super) fn contains(&self, id: NodeId) -> bool {
        self.nodes.contains_key(&id)
    }

    /// Takes `el` if the observer has measured nothing where the page shows something.
    pub(super) fn takes(&mut self, id: NodeId, el: &Element, measured: (f32, f32)) -> bool {
        let inline = measured == (0.0, 0.0) && {
            let rect = el.get_bounding_client_rect();
            rect.width() > 0.0 || rect.height() > 0.0
        };
        if inline {
            self.nodes.insert(id, el.clone());
        } else {
            self.nodes.remove(&id);
        }
        inline
    }

    /// Reads every node into `out`. Returns whether other blocks than before are around them.
    pub(super) fn read(
        &mut self,
        map: &mut LayoutObservationMap<Element>,
        origins: &ContentOrigins,
        out: &mut ResizeBatchScratch,
    ) -> bool {
        let blocks = js_sys::Set::new(&JsValue::UNDEFINED);
        let mut last: Option<Block> = None;
        self.nodes.retain(|&id, el| {
            let Some(observed) = map.get(id).filter(|o| o.el.is_same_node(Some(el)) && el.is_connected()) else {
                return false;
            };
            let listeners = observed.listeners;
            let rect = el.get_bounding_client_rect();
            let hidden = rect.width() == 0.0 && rect.height() == 0.0;
            let around = block_around(el).filter(|_| !hidden);
            let (origin, size) = around.map_or_else(Default::default, |around| {
                blocks.add(&around);
                let block = match last.take().filter(|b| b.el.is_same_node(Some(&around))) {
                    Some(block) => block,
                    None => Block::new(around, origins),
                };
                last.insert(block).place(&rect)
            });
            let (layout, resize) = (listeners.contains(LayoutEvent::Layout), listeners.contains(LayoutEvent::Resize));
            if let Some((w, h)) = map.record_measurement(id, size.0, size.1) {
                out.resized.insert(id, (w, h, layout, resize));
            }
            if layout {
                out.measured.push((id, origin, size));
            }
            true
        });
        let mut changed = blocks.size() != self.blocks.size();
        blocks.for_each(&mut |block, _, _| changed |= !self.blocks.has(&block));
        self.blocks = blocks;
        changed || (self.watch.is_none() && !self.nodes.is_empty())
    }

    /// Observes the blocks of the last reading. Not for the callback of an observer: what it begins
    /// to observe there, the browser reports as an error of the page.
    pub(super) fn watch_blocks(&mut self, mount_root: &Element, on_resize: impl FnOnce() -> Closure<dyn Fn(js_sys::Array)>) {
        if self.nodes.is_empty() {
            self.watch = None;
            return;
        }
        if self.watch.is_none() {
            let cb = on_resize();
            let Ok(observer) = web_sys::ResizeObserver::new(cb.as_ref().unchecked_ref()) else { return };
            observer.observe(mount_root);
            let blocks = js_sys::Set::new(&JsValue::UNDEFINED);
            self.watch = Some(Watch { observer: ActiveResizeObserver { observer, _cb: cb }, blocks });
        }
        let Some(Watch { observer, blocks }) = self.watch.as_mut() else { return };
        let (observer, root): (_, &JsValue) = (&observer.observer, mount_root.as_ref());
        self.blocks.for_each(&mut |block, _, _| {
            if !blocks.has(&block) && block != *root {
                observer.observe(block.unchecked_ref());
            }
        });
        blocks.for_each(&mut |block, _, _| {
            if !self.blocks.has(&block) && block != *root {
                observer.unobserve(block.unchecked_ref());
            }
        });
        *blocks = self.blocks.clone();
    }

    /// Reads the nodes again in the next frame if `changes` may have moved them. An observer that
    /// begins to observe an element reports it once, when the browser has laid out the page anyway.
    pub(super) fn read_again(&self, mount_root: Option<&Element>, changes: &ChangeSet) {
        let (Some(root), Some(watch)) = (mount_root, self.watch.as_ref()) else { return };
        let moves = |effects: &u8| effects & (effect::LAYOUT | effect::MEASURE) != 0;
        if !changes.removed.is_empty() || !changes.children.is_empty() || changes.effects.iter().any(moves) {
            watch.observer.observer.unobserve(root);
            watch.observer.observer.observe(root);
        }
    }
}
