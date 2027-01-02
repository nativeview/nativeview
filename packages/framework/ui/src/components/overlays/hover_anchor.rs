//! Where the content of a [`crate::Tooltip`] or a [`crate::HoverCard`] stands: beside its trigger or another element, in the
//! top layer.

use std::borrow::Cow;

use nativeview_interop::traits::{ContainerSize, use_trait};
use nativeview_primitives::hover_intent::HoverIntentController;
use nativeview_abi::InteractionEvent;
use nativeview_reactive::CopyProp;
use nativeview_tables::tables::AriaRole;
use nativeview_view::{AnyView, AriaProps, Node, Portal, PortalKey, View};

use super::arrow::lookup_popover_anchor_rect;
use super::helpers::{anchored_position_data, resolve_anchored_position};
use crate::parts::{OverlayGeometry, provide_overlay_placement};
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
    fn rect(self) -> Option<Rect> {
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

    /// Tells an arrow inside of the content where to point.
    pub fn provide_placement(self) {
        provide_overlay_placement(
            CopyProp::from_derived(move || self.side()),
            CopyProp::from_derived(move || self.compute().1.map(|position| (position.arrow_x, position.arrow_y))),
        );
    }
}

/// The content at a [`nativeview_view::PortalTarget`], with the same hover, focus and `Escape` as the floating one.
pub struct PlacedContent {
    /// The place, or `None` for content beside its trigger.
    pub portal: Option<PortalKey>,
    /// Opens and closes the content.
    pub intent: HoverIntentController,
    /// The `id` that the trigger refers to.
    pub id: String,
    /// What the content is for a screen reader.
    pub role: AriaRole,
    /// The `data-slot` of the content.
    pub slot: &'static str,
}

impl PlacedContent {
    /// Shows `content` in the place, or `floating` beside the trigger without a key and while there is no such place.
    pub fn or_floating<V: View + 'static>(
        self,
        content: impl Fn() -> AnyView + 'static,
        floating: impl Fn() -> V + Clone + 'static,
    ) -> impl Fn() -> AnyView {
        let Self { portal, intent, id, role, slot } = self;
        move || {
            let Some(key) = portal else { return AnyView::new(floating()) };
            let content = intent
                .bind_content(Node::new())
                .debug_id(id.clone())
                .test_id(id.clone())
                .data_slot(slot)
                .aria(AriaProps::new().role(role))
                .on_key(InteractionEvent::KeyDown, move |cx| {
                    intent.escape_key(cx);
                })
                .child(content());
            AnyView::new(Portal::new(key, content).otherwise(floating.clone()))
        }
    }
}
