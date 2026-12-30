//! Morphing top-layer [`DragOverlay`] component composing `nativeview_primitives::dnd::Overlay`.
//!
//! Renders the lifted preview in `OverlayLayer::Hint` with 1:1 pointer tracking, subtle OKLCH
//! theme elevation shadow and velocity-coupled tilt, and spring fly-back vs fade drop settlement
//! honoring OS reduced motion.

use nativeview_style::{StyleSpec, TypedStyle};
use nativeview_view::{ChildrenFn, OptProp, OptTextProp, Prop, View, component};

use crate::theme::use_theme;

/// Themed top-layer morphing drag overlay (`OverlayLayer::Hint`, `PointerEvents::None`).
#[component]
#[allow(clippy::too_many_arguments)]
pub fn DragOverlay(
    /// Optional `test_id` for automated tests.
    #[prop(default)]
    test_id: OptTextProp,
    /// Optional utility class overrides.
    #[prop(default)]
    class: Prop<StyleSpec>,
    /// Optional inline style overrides.
    #[prop(default)]
    nv_style: OptProp<TypedStyle>,
    /// Whether the preview makes room for a target that it would cover, as a name that is smaller than what people
    /// drop on it: it is small then, and below the pointer.
    #[prop(default)]
    is_aside: Prop<bool>,
    /// Preview renderer invoked while an item is lifted or settling on drop.
    children: ChildrenFn,
) -> impl View {
    let nv_copy = nv_style.into_copy();
    let themed_style = OptProp::Derived(Box::new(move || {
        let theme = use_theme();
        let mut st = TypedStyle::new()
            .bg(theme.surface.raised)
            .border(1.0, theme.border.focus)
            .radius(theme.radius.lg);
        if let Some(shadow) = theme.elevation.modal.or(theme.elevation.overlay) {
            st = st.box_shadows([shadow]);
        }
        Some(st.merge_opt(nv_copy.get().as_ref()))
    }));

    nativeview_primitives::dnd::Overlay::builder()
        .test_id(test_id)
        .data_slot("ui-drag-overlay")
        .class(class)
        .nv_style(themed_style)
        .is_aside(is_aside)
        .children(children)
        .build()
}
