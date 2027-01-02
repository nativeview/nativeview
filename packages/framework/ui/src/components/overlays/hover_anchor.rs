//! The content of a [`crate::Tooltip`] or a [`crate::HoverCard`] ([`HoverContent`]), and where it floats ([`HoverAnchor`]):
//! beside its trigger or another element, in the top layer.

use std::borrow::Cow;

use nativeview_interop::traits::{ContainerSize, use_trait};
use nativeview_primitives::hover_intent::HoverIntentController;
use nativeview_reactive::{CopyProp, LocalSignal, ReadSignal};
use nativeview_style::TypedStyle;
use nativeview_tables::tables::OverlayLayer;
use nativeview_view::{AnyView, AriaProps, Node, Portal, PortalKey, Prop, Show, View, table_effect};

use super::arrow::lookup_popover_anchor_rect;
use super::helpers::{anchored_position_data, apply_anchored_viewport_bounds, resolve_anchored_position};
use crate::parts::{
    OverlayGeometry, OverlayMotionHandle, OverlaySpec, html_popover_mod, provide_overlay_placement, use_is_rtl,
};
use crate::positioning::{ComputedPosition, Placement, PositionOptions, Rect, Size, Viewport};
use crate::theme::use_theme;

/// The inputs of the position. `Copy`: every closure of the component takes one.
#[derive(Clone, Copy)]
pub struct HoverAnchor {
    /// Opens and closes the content, and knows where the trigger is.
    pub intent: HoverIntentController,
    /// The element to stand beside, in place of the trigger.
    pub anchor_id: CopyProp<Option<Cow<'static, str>>>,
    /// Where that element is, for a caller that knows it.
    pub anchor_rect: CopyProp<Option<Rect>>,
    /// The size of the content, for a caller that knows it.
    pub overlay_size: CopyProp<Option<Size>>,
    /// What the content has to stay inside of.
    pub viewport: CopyProp<Option<Viewport>>,
    /// The side, the alignment and the distances.
    pub options: CopyProp<PositionOptions>,
    /// The size that counts until the content is measured, at a text scale of 1, and the largest scale it grows by.
    pub estimate: (Size, f32),
}

impl HoverAnchor {
    /// The `id` of the element that the content stands beside.
    pub fn id(self, trigger_id: &str) -> String {
        self.anchor_id.get().filter(|id| !id.is_empty()).map_or_else(|| trigger_id.to_owned(), Cow::into_owned)
    }

    /// Where that element is, as far as it is known here.
    pub fn rect(self) -> Option<Rect> {
        self.anchor_rect.get().or_else(|| match self.anchor_id.get().filter(|id| !id.is_empty()) {
            // Not the trigger: the host finds the element by its id, also when this does not know where it is.
            Some(id) => lookup_popover_anchor_rect(&id),
            None => {
                let trigger = self.intent.trigger_layout_rect().filter(|r| r.width > 0.0 || r.height > 0.0);
                trigger.map(|r| Rect::new(r.x, r.y, r.width, r.height))
            }
        })
    }

    /// For the motion of the content.
    pub fn geometry(self) -> Option<OverlayGeometry> {
        OverlayGeometry::from_measured_rect(self.rect(), self.intent.content_layout_rect())
    }

    /// The position, if everything for it is known here. A host computes it anew from the options and the id.
    pub fn compute(self) -> (PositionOptions, Option<ComputedPosition>) {
        let options = self.options.get();
        let size = self.overlay_size.get().or_else(|| {
            let content = self.intent.content_layout_rect().filter(|r| r.width > 1.0 && r.height > 1.0);
            content.map(|r| Size::new(r.width, r.height))
        });
        let viewport = self.viewport.get().or_else(|| {
            let container = use_trait::<ContainerSize>();
            (container.width > 1.0 && container.height > 1.0).then(|| Viewport::new(container.width, container.height))
        });
        let (estimate, largest) = self.estimate;
        let scale = use_theme().text_scale.clamp(1.0, largest);
        let estimate = Size::new(estimate.width * scale, estimate.height * scale);
        let computed = resolve_anchored_position(self.rect(), size, viewport, Some(options.clone()), estimate);
        (options, computed)
    }

    /// The side that the content is on.
    pub fn side(self) -> Placement {
        let (options, computed) = self.compute();
        computed.map_or(options.placement, |position| position.placement)
    }

    /// The `data-*` pairs of the content.
    pub fn data(self) -> Vec<(String, String)> {
        let (options, computed) = self.compute();
        let mut data = anchored_position_data(options.placement, computed);
        if self.intent.is_instant() {
            data.push(("instant".to_owned(), "true".to_owned()));
        }
        data
    }

    /// Tells an arrow inside of the content where to point, while the content floats.
    pub fn provide_placement(self, is_placed: ReadSignal<bool>) {
        provide_overlay_placement(
            CopyProp::from_derived(move || (!is_placed.get()).then(|| self.side())),
            CopyProp::from_derived(move || self.compute().1.map(|position| (position.arrow_x, position.arrow_y))),
        );
    }
}

/// The content of a [`crate::Tooltip`] or a [`crate::HoverCard`]: one node with one `id`, whose children are made once. It
/// floats beside an element, or stands at a [`nativeview_view::PortalTarget`]. It opens and closes in the same way in both.
#[derive(Clone)]
pub struct HoverContent {
    /// What opens and closes the content, and where it floats.
    pub anchor: HoverAnchor,
    /// Says how long the content is there.
    pub motion: OverlayMotionHandle,
    /// The place. Without a key, and while there is no such place, the content floats.
    pub portal: Option<PortalKey>,
    /// The `id` of the trigger.
    pub trigger_id: String,
    /// The `id` that the trigger refers to.
    pub id: String,
    /// The `data-slot` of the content.
    pub slot: &'static str,
    /// What applies wherever it stands.
    pub style: TypedStyle,
    /// The layer while it floats, on hosts without a top layer.
    pub z_index: i32,
    /// Whether the content is open. It is there for longer, until it has faded out.
    pub is_open: CopyProp<bool>,
    /// Whether `Escape` closes it, wherever the focus is.
    pub close_on_escape: CopyProp<bool>,
    /// Whether a press outside of it closes it.
    pub close_on_press_outside: bool,
    /// Keeps the content in the tree while it is closed. In a place it is only there while it is open: others share the place.
    pub keep_mounted: bool,
}

impl HoverContent {
    /// The content, where the component is declared. `fill` gets the node, and whether it stands at a place. There it should
    /// look like its surroundings.
    pub fn view(self, fill: impl Fn(Node, ReadSignal<bool>) -> Node + 'static) -> impl View {
        let Self { anchor, motion, portal, is_open, close_on_escape, close_on_press_outside, keep_mounted, .. } = self;
        let placed = LocalSignal::new(false);
        let is_placed = placed.read_only();
        let is_open_there = move || is_placed.get() && is_open.get();
        let trigger_id = self.trigger_id.clone();
        if portal.is_some() && close_on_press_outside {
            anchor.intent.close_on_press_outside(is_open_there);
        }
        let content = Show::new(
            Prop::Derived(Box::new(move || (keep_mounted && portal.is_none()) || motion.is_mounted())),
            move || {
                anchor.provide_placement(is_placed);
                let (style, z_index) = (self.style.clone(), self.z_index);
                let node = fill(self.node(is_placed), is_placed).style(move || {
                    let style = style.clone();
                    if is_placed.get() {
                        return style;
                    }
                    apply_anchored_viewport_bounds(style.z_index(z_index), anchor.compute().1)
                });
                match portal {
                    None => AnyView::new(node),
                    Some(key) => AnyView::new(Portal::new(key, node).or_here().is_placed(placed)),
                }
            },
        );
        let listens = portal.is_some();
        let escape = Show::new(
            Prop::Derived(Box::new(move || listens && is_open_there() && close_on_escape.get())),
            move || close_request(&trigger_id, anchor.intent),
        );
        (content, escape)
    }

    fn node(&self, is_placed: ReadSignal<bool>) -> Node {
        let Self { anchor, motion, is_open, close_on_escape, close_on_press_outside, .. } = *self;
        let trigger_id = self.trigger_id.clone();
        let overlay = html_popover_mod(move || {
            (!is_placed.get()).then(|| {
                let is_mounted = motion.is_mounted();
                let is_exiting = is_mounted && !is_open.get();
                let (options, _) = anchor.compute();
                let spec = OverlaySpec::anchored(OverlayLayer::Hint, anchor.id(&trigger_id), is_mounted, options)
                    .with_close_on_escape(!is_exiting && close_on_escape.get())
                    .with_light_dismiss(!is_exiting && close_on_press_outside)
                    .with_manual(is_exiting);
                (is_mounted, spec, anchor.data())
            })
        });
        let side = move || (!is_placed.get()).then(|| anchor.side());
        anchor
            .intent
            .bind_content(Node::new())
            .debug_id(self.id.clone())
            .test_id(self.id.clone())
            .data_slot(self.slot)
            .with(overlay)
            .with(motion.modifier_or_fade(side, || use_is_rtl(None)))
    }
}

/// An empty overlay that takes the close request for content that is no overlay itself, in the order in which overlays close.
fn close_request(trigger_id: &str, intent: HoverIntentController) -> Node {
    let spec = OverlaySpec::anchored(OverlayLayer::Hint, trigger_id.to_owned(), true, PositionOptions::default());
    Node::new()
        .aria(AriaProps::new().hidden(true))
        .style(TypedStyle::new().width_px(0.0).height_px(0.0))
        .with(table_effect(Prop::Static(spec), |tx, node, spec: &OverlaySpec| spec.apply(tx, node)))
        .on_custom("close", move |_| intent.dismiss())
}
