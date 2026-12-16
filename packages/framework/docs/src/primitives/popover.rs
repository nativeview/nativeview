//! [`Popover`]: a toggle button opening an anchored panel (`role="dialog"`) that a second press,
//! Escape, or a press outside closes.

use std::rc::Rc;

use nativeview_abi::InteractionEvent;
use nativeview_reactive::LocalSignal;
use nativeview_style::TypedStyle;
use nativeview_tables::tables::{
    AriaRole, AriaTriState, Overflow, Overlay, OverlayFlags, OverlayLayer, OverlayPlacement,
    OverlayPresentation,
};
use nativeview_ui::{
    use_presentation_mode, use_safe_area_insets, use_theme, PresentationCaps, PresentationMode,
    PresentationPolicy,
};
use nativeview_view::{table_effect, AnyModifier, AnyView, AriaProps, ModifierList, Node, Prop, Show, View};

use crate::hooks::try_use_docs_state;
use crate::render::focusable_mod;
use crate::tokens::card_radius;

/// Where the panel opens relative to its trigger.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum PopoverPlacement {
    /// Below the trigger, right edges aligned (navbar controls at the end of a row).
    #[default]
    BelowEnd,
    /// Below the trigger, left edges aligned.
    BelowStart,
    /// Above the trigger, right edges aligned (footer controls).
    AboveEnd,
}

impl PopoverPlacement {
    const fn overlay(self) -> OverlayPlacement {
        match self {
            Self::BelowEnd => OverlayPlacement::BottomEnd,
            Self::BelowStart => OverlayPlacement::BottomStart,
            Self::AboveEnd => OverlayPlacement::TopEnd,
        }
    }
}

/// Gap between the trigger and the panel, and the panel's minimum distance to the viewport edge.
const GAP_PX: f32 = 8.0;
const VIEWPORT_MARGIN_PX: f32 = 16.0;

/// A toggle button plus an anchored top-layer overlay panel. `id` names the test ids (`{id}`,
/// `{id}-toggle`, `{id}-panel`); `label` is the trigger's and panel's accessible name.
pub struct Popover {
    id: String,
    label: String,
    trigger_label: Option<Rc<dyn Fn() -> Option<String>>>,
    open: LocalSignal<bool>,
    placement: PopoverPlacement,
    width: Rc<dyn Fn() -> f32>,
    presentation: Option<PresentationPolicy>,
}

impl Popover {
    /// A closed popover with a 320 px panel opening [`PopoverPlacement::BelowEnd`].
    pub fn new(id: impl Into<String>, label: impl Into<String>) -> Self {
        Self {
            id: id.into(),
            label: label.into(),
            trigger_label: None,
            open: LocalSignal::new(false),
            placement: PopoverPlacement::default(),
            width: Rc::new(|| 320.0),
            presentation: None,
        }
    }

    /// Overrides the trigger button's accessible name reactively (e.g. to include dynamic visible
    /// text while keeping `label` on the dialog panel).
    #[must_use]
    pub fn trigger_label(mut self, label: impl Fn() -> Option<String> + 'static) -> Self {
        self.trigger_label = Some(Rc::new(label));
        self
    }

    /// The open flag (e.g. to close the panel after a choice).
    #[must_use]
    pub fn open_signal(&self) -> LocalSignal<bool> {
        self.open
    }

    /// Where the panel opens.
    #[must_use]
    pub fn placement(mut self, placement: PopoverPlacement) -> Self {
        self.placement = placement;
        self
    }

    /// Panel width in px, re-read reactively and clamped to the viewport.
    #[must_use]
    pub fn width(mut self, width: impl Fn() -> f32 + 'static) -> Self {
        self.width = Rc::new(width);
        self
    }

    /// Overrides the presentation policy for this popover (`Custom` vs `NativePopup`).
    #[must_use]
    pub fn presentation(mut self, policy: PresentationPolicy) -> Self {
        self.presentation = Some(policy);
        self
    }

    /// The popover: `trigger` (styled by the caller; this adds the button semantics and the
    /// toggle) and, while open, `panel()` hoisted in `nv.overlay` (`OverlayLayer::Popover`).
    ///
    /// When `PresentationMode::NativePopup` is active (macOS/iOS default), the overlay requests
    /// `OverlayPresentation::Native` (`NSPopover` / `UIPopoverPresentationController`) and omits
    /// custom opaque card chrome so the OS vibrancy and arrow aren't double-framed.
    pub fn build<V: View + 'static>(self, trigger: Node, panel: impl Fn() -> V + 'static) -> Node {
        let Self {
            id,
            label,
            trigger_label,
            open,
            placement,
            width,
            presentation,
        } = self;
        let panel = Rc::new(panel);
        let anchor = format!("{id}-anchor");
        let trigger_aria = {
            let base = AriaProps::new()
                .role(AriaRole::Button)
                .expanded(move || Some(if open.get() { AriaTriState::True } else { AriaTriState::False }));
            match trigger_label {
                Some(label_fn) => base.label(move || label_fn()),
                None => base.label(label.clone()),
            }
        };
        let trigger = trigger
            .test_id(format!("{id}-toggle"))
            .anchor_name(anchor.clone())
            .aria(trigger_aria)
            .with(focusable_mod())
            .on_press(move |_| open.set(!open.get()));
        let panel_id = format!("{id}-panel");
        let overlay_placement = placement.overlay();
        Node::new()
            .test_id(id)
            .style(TypedStyle::new().position_relative().flex_row())
            // Escape closes from the trigger as well as from inside the panel.
            .on_key(InteractionEvent::KeyDown, move |cx| {
                if open.peek() && matches!(cx.event().key(), "Escape" | "Esc") {
                    cx.stop_propagation();
                    open.set(false);
                }
            })
            .child(trigger)
            .child(Show::new(
                move || open.get(),
                move || {
                    let panel = Rc::clone(&panel);
                    let width = Rc::clone(&width);
                    let anchor_for_ov = anchor.clone();
                    let overlay_pres = Prop::Derived(Box::new(move || {
                        let mode = use_presentation_mode(
                            presentation,
                            PresentationCaps::CUSTOM_AND_POPUP,
                        );
                        let is_native =
                            matches!(mode, PresentationMode::NativePopup | PresentationMode::Native);
                        let pres = if is_native {
                            OverlayPresentation::Native
                        } else {
                            OverlayPresentation::Inline
                        };
                        (open.get(), pres)
                    }));
                    let mut mods = ModifierList::new();
                    mods.push(AnyModifier::new(table_effect(
                        overlay_pres,
                        move |tx, node, (is_open, pres)| {
                            let mut flags = OverlayFlags::FLIP
                                | OverlayFlags::SHIFT
                                | OverlayFlags::LIGHT_DISMISS
                                | OverlayFlags::CLOSE_ON_ESCAPE;
                            if *is_open {
                                flags |= OverlayFlags::OPEN;
                            }
                            tx.edit::<Overlay>(node)
                                .layer(OverlayLayer::Popover)
                                .anchor_id(&anchor_for_ov)
                                .placement(overlay_placement)
                                .offset_px(GAP_PX)
                                .viewport_padding_px(VIEWPORT_MARGIN_PX)
                                .options(flags)
                                .presentation(*pres);
                        },
                    )));
                    Node::new()
                        .test_id(panel_id.clone())
                        .aria(AriaProps::new().role(AriaRole::Dialog).label(label.clone()))
                        .with(mods)
                        .on_custom("close", move |_| {
                            if open.peek() {
                                open.set(false);
                            }
                        })
                        .style(move || {
                            let mode = use_presentation_mode(
                                presentation,
                                PresentationCaps::CUSTOM_AND_POPUP,
                            );
                            let is_native = matches!(
                                mode,
                                PresentationMode::NativePopup | PresentationMode::Native
                            );
                            panel_style(width(), is_native)
                        })
                        .child(AnyView::new(panel()))
                },
            ))
    }
}

fn panel_style(width: f32, is_native: bool) -> TypedStyle {
    let theme = use_theme();
    let safe = use_safe_area_insets();
    let viewport = try_use_docs_state().map(|s| s.viewport());
    let max_width = viewport.map_or(width, |v| v.width - 2.0 * VIEWPORT_MARGIN_PX);
    let mut st = TypedStyle::new()
        .width_px(width.min(max_width).max(0.0))
        .overflow_y(Overflow::Auto)
        .flex_col()
        .gap(14.0)
        .padding(14.0);
    if !is_native {
        st = st
            .radius(card_radius(&theme))
            .bg(theme.surface.overlay)
            .border(1.0, theme.border.default);
    }
    st = match viewport {
        // At large text sizes the content scrolls instead of running off screen.
        Some(v) => st.max_height_px((v.height - safe.top - safe.bottom - 96.0).max(120.0)),
        None => st,
    };
    if is_native {
        return st;
    }
    match theme.elevation.overlay {
        Some(shadow) => st.box_shadows([shadow]),
        None => st,
    }
}
