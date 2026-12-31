//! Layout, styling, and content subviews for [`super::IslandToastViewport`].

use std::rc::Rc;

use nativeview_abi::{ColorRgba, FlexAlign, FlexJustify, InteractionEvent};
use nativeview_primitives::toast as prim_toast;
use nativeview_primitives::toast::island::IslandToastAnchor;
use nativeview_reactive::LocalSignal;
use nativeview_style::TypedStyle;
use nativeview_tables::tables::{CursorKind, Interaction};
use nativeview_view::{AnyView, ModifierList, Node, OptProp, Show, Text, TypedEventModifier, View};

use crate::components::toast::{ToastAction, ToastController, ToastItem, ToastVariant};
use crate::theme::use_theme;

/// Returns `true` when an island toast anchored to `anchor` renders with the solid obsidian
/// surface rather than translucent glass or the active light/dark theme surface.
#[inline]
#[must_use]
pub fn is_obsidian_anchor(anchor: IslandToastAnchor, glass: bool) -> bool {
    !glass
        && matches!(
            anchor,
            IslandToastAnchor::DynamicIsland | IslandToastAnchor::TopNotch
        )
}

/// Returns a modifier that stops [`InteractionEvent::Press`] propagation so nested toast
/// controls do not trigger outer tap-to-dismiss.
#[inline]
#[must_use]
pub fn stop_press_modifier() -> ModifierList {
    ModifierList::new().with(TypedEventModifier::<Interaction> {
        event: InteractionEvent::Press,
        listener: Rc::new(|cx| cx.stop_propagation()),
    })
}

/// Resolves target `(width, height)` for an Island Toast item before cutout anchoring.
#[inline]
#[must_use]
pub fn target_toast_size(item: &ToastItem) -> (f32, f32) {
    let has_desc = item.description.as_ref().is_some_and(|d| !d.is_empty());
    let has_action = item.meta.action.is_some() || item.meta.cancel.is_some();
    let has_both = item.meta.action.is_some() && item.meta.cancel.is_some();
    let width = match (has_both, has_desc, has_action) {
        (true, _, _) => 388.0,
        (_, true, true) => 360.0,
        (_, true, false) | (_, false, true) => 344.0,
        _ => (108.0 + (item.title.chars().count() as f32) * 7.2).clamp(228.0, 340.0),
    };
    let height = match (has_desc, has_action) {
        (true, true) => 82.0,
        (true, false) => 74.0,
        _ => 52.0,
    };
    (width, height)
}

#[inline]
fn severity_dot_color(variant: ToastVariant, theme: crate::theme::Theme) -> ColorRgba {
    match variant {
        ToastVariant::Info | ToastVariant::Loading => theme.status.info.text,
        ToastVariant::Success => theme.status.success.text,
        ToastVariant::Warning => theme.status.warning.text,
        ToastVariant::Danger => theme.status.danger.text,
    }
}

fn island_action_button(
    display_item: LocalSignal<Option<ToastItem>>,
    ctrl: ToastController,
    tid: String,
    primary: bool,
    fg_fn: impl Fn() -> ColorRgba + Copy + 'static,
    get_action: impl Fn(&ToastItem) -> Option<&ToastAction> + Copy + 'static,
) -> impl View {
    Show::new(
        move || display_item.with(|d| d.as_ref().is_some_and(|it| get_action(it).is_some())),
        move || {
            prim_toast::Action::builder()
                .dismiss_on_press(false)
                .test_id(tid.clone())
                .with(stop_press_modifier())
                .nv_style(OptProp::Derived(Box::new(move || {
                    let theme = use_theme();
                    let px = if primary { 10.0 } else { 8.0 };
                    Some(
                        TypedStyle::new()
                            .padding_xy(px, 5.0)
                            .border_radius(999.0)
                            .flex_shrink(0.0)
                            .cursor(CursorKind::Pointer)
                            .bg(if primary {
                                theme.status.accent.solid
                            } else {
                                theme.state.hover
                            }),
                    )
                })))
                .on_action(move |()| {
                    let act = display_item.with_untracked(|d| {
                        d.as_ref().and_then(|it| {
                            get_action(it)
                                .map(|a| (it.id, it.revision, a.on_action, a.dismiss_on_press))
                        })
                    });
                    if let Some((id, rev, cb, dismiss_on_press)) = act {
                        let _ = cb.try_call(());
                        if dismiss_on_press {
                            let _ = ctrl.dismiss_if_revision(id, rev);
                        }
                    }
                })
                .children(AnyView::new(
                    Text(move || {
                        display_item
                            .with(|d| d.as_ref().and_then(|it| get_action(it).map(|a| a.label.clone())))
                            .unwrap_or_default()
                    })
                    .style(move || {
                        TypedStyle::new()
                            .font_size(11.5)
                            .font_weight(600)
                            .text_color(fg_fn())
                    }),
                ))
                .build()
        },
    )
}

/// Test IDs for the inner content slots of an [`super::IslandToastViewport`].
pub struct IslandRowIds {
    /// Test ID for the title text node.
    pub title: String,
    /// Test ID for the optional description text node.
    pub desc: String,
    /// Test ID for the optional primary action button.
    pub action: String,
    /// Test ID for the optional cancel action button.
    pub cancel: String,
    /// Test ID for the dismiss close button.
    pub dismiss: String,
}

/// Builds the inner horizontal content row (severity dot, title/description, queue badge,
/// action/cancel buttons, and dismiss button) for [`super::IslandToastViewport`].
pub fn build_island_inner_row(
    display_item: LocalSignal<Option<ToastItem>>,
    queue_extra: LocalSignal<usize>,
    ctrl: ToastController,
    ids: IslandRowIds,
    content_opacity_mod: impl nativeview_view::Modifier + 'static,
    text_fg: impl Fn() -> ColorRgba + Copy + 'static,
    muted_fg: impl Fn() -> ColorRgba + Copy + 'static,
) -> impl View {
    let dot = Node::new().data_slot("island-toast-dot").style(move || {
        let variant = display_item
            .with(|d| d.as_ref().map(|it| it.meta.variant))
            .unwrap_or(ToastVariant::Info);
        TypedStyle::new()
            .width_px(9.0)
            .min_height_px(9.0)
            .border_radius(4.5)
            .flex_shrink(0.0)
            .bg(severity_dot_color(variant, use_theme()))
    });

    let desc_tid = ids.desc;
    let text_col = Node::new()
        .data_slot("island-toast-body")
        .style(
            TypedStyle::new()
                .flex_col()
                .flex_grow(1.0)
                .flex_shrink(1.0)
                .min_width_px(0.0)
                .gap(2.0),
        )
        .child(
            Text(move || {
                display_item
                    .with(|d| d.as_ref().map(|it| it.title.clone()))
                    .unwrap_or_default()
            })
            .test_id(ids.title)
            .data_slot("island-toast-title")
            .style(move || {
                TypedStyle::new()
                    .font_size(13.0)
                    .font_weight(600)
                    .text_color(text_fg())
            }),
        )
        .child(Show::new(
            move || {
                display_item.with(|d| {
                    d.as_ref()
                        .and_then(|it| it.description.as_ref())
                        .is_some_and(|s| !s.is_empty())
                })
            },
            move || {
                Text(move || {
                    display_item
                        .with(|d| d.as_ref().and_then(|it| it.description.clone()))
                        .unwrap_or_default()
                })
                .test_id(desc_tid.clone())
                .data_slot("island-toast-description")
                .style(move || TypedStyle::new().font_size(11.5).text_color(muted_fg()))
            },
        ));

    let queue_badge = Show::new(
        move || queue_extra.get() > 0,
        move || {
            Node::new()
                .data_slot("island-toast-queue-badge")
                .style(move || {
                    TypedStyle::new()
                        .padding_xy(6.0, 2.0)
                        .border_radius(999.0)
                        .flex_shrink(0.0)
                        .bg(use_theme().state.active)
                })
                .child(
                    Text(move || format!("+{}", queue_extra.get())).style(move || {
                        TypedStyle::new()
                            .font_size(10.5)
                            .font_weight(600)
                            .text_color(text_fg())
                    }),
                )
        },
    );

    let action_btn = island_action_button(
        display_item,
        ctrl,
        ids.action,
        true,
        move || use_theme().status.accent.on_solid,
        |it| it.meta.action.as_ref(),
    );
    let cancel_btn = island_action_button(
        display_item,
        ctrl,
        ids.cancel,
        false,
        text_fg,
        |it| it.meta.cancel.as_ref(),
    );

    let dismiss_btn = prim_toast::Close::builder()
        .toast_id(0)
        .test_id(ids.dismiss)
        .accessibility_label("Dismiss notification")
        .with(stop_press_modifier())
        .nv_style(OptProp::Derived(Box::new(move || {
            let theme = use_theme();
            let dim = theme.scaled_control_px(22.0);
            Some(
                TypedStyle::new()
                    .min_width_px(dim)
                    .min_height_px(dim)
                    .border_radius(theme.radius.full)
                    .flex_shrink(0.0)
                    .align_items(FlexAlign::Center)
                    .justify_content(FlexJustify::Center)
                    .cursor(CursorKind::Pointer)
                    .bg(theme.state.hover),
            )
        })))
        .on_dismiss(move |_| {
            if let Some((id, rev)) =
                display_item.with_untracked(|d| d.as_ref().map(|it| (it.id, it.revision)))
            {
                let _ = ctrl.dismiss_if_revision(id, rev);
            }
        })
        .children(AnyView::new(Text("×").style(move || {
            TypedStyle::new()
                .font_size(13.0)
                .font_weight(700)
                .text_color(text_fg())
        })))
        .build();

    Node::new()
        .data_slot("island-toast-row")
        .with(content_opacity_mod)
        .style(
            TypedStyle::new()
                .flex_row()
                .align_items(FlexAlign::Center)
                .gap(10.0)
                .width_pct(100.0)
                .min_width_px(0.0),
        )
        .child(dot)
        .child(text_col)
        .child(queue_badge)
        .child(action_btn)
        .child(cancel_btn)
        .child(dismiss_btn)
}
