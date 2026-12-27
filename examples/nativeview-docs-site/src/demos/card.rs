//! Hybrid hover-to-wake demo gallery card and standalone full-application cards for `/demos`.

use nativeview_abi::{FlexAlign, FlexJustify, InteractionEvent};
use nativeview_demos::{DemoSpec, build_demo_preview};
use nativeview_docs::tokens::{card_radius, press_ms, quiet_row, surface};
use nativeview_docs::{DocsRoute, focusable_mod, navigate_to, use_docs_state};
use nativeview_reactive::{LocalSignal, StoredValue, Task, create_effect, on_cleanup, on_deactivate};
use nativeview_style::TypedStyle;
use nativeview_tables::StylePatchExt;
use nativeview_tables::tables::{AriaRole, Overflow, WhiteSpace};
use nativeview_ui::{Separator, link_href_modifier, use_theme};
use nativeview_view::{AnyView, AriaProps, Match, Node, Text, View, component};

use crate::demos::lazy_live_demo_view;
use crate::landing::{hard_nav_link_mod, resolve_example_app_href, typo};

/// Hover-intent delay before swapping a gallery card from static preview to live mini-stage.
const HOVER_INTENT_MS: u32 = 120;

pub(super) struct FullAppLink {
    pub id: &'static str,
    pub route: &'static str,
    pub title: &'static str,
    pub tagline: &'static str,
    pub aria_label: &'static str,
}

pub(super) const FULL_APP_LINKS: &[FullAppLink] = &[
    FullAppLink {
        id: "studio",
        route: "/examples/studio",
        title: "Workspace",
        tagline: "Multi-pane issue tracker, docs workbench, virtualized list, and offline sync.",
        aria_label: "Open Workspace full application",
    },
    FullAppLink {
        id: "kitchen-sink",
        route: "/examples/kitchen-sink",
        title: "Component gallery",
        tagline: "Interactive showcase of UI components with theme, density, locale, overlays, canvas, and error recovery.",
        aria_label: "Open Component gallery full application",
    },
];

/// Interactive demo gallery card with hybrid hover-to-wake staging.
///
/// Rests on `build_demo_preview` (zero animation timers, zero split WASM chunks loaded). Pointer
/// hover arms a 120ms hover-intent timer before mounting `lazy_live_demo_view`; keyboard focus or
/// direct press on the stage wakes immediately. Leaving pointer and focus returns to rest preview.
#[component]
pub(super) fn DemoGalleryCard(spec: &'static DemoSpec) -> impl View {
    let state = use_docs_state();
    let href = state.config().resolve_href(spec.route);
    let target_route = DocsRoute::new(spec.route);

    let pointer_inside = LocalSignal::new(false);
    let hover_woke = LocalSignal::new(false);
    let focus_woke = LocalSignal::new(false);
    let pending_timer: StoredValue<Option<Task>> = StoredValue::new(None);

    let cancel_timer = move || {
        if let Some(prev) = pending_timer.with_mut(Option::take) {
            prev.cancel();
        }
    };

    let reset_wake = move || {
        cancel_timer();
        pointer_inside.set(false);
        hover_woke.set(false);
        focus_woke.set(false);
    };

    // Reset wake state when navigating away (including KeepAliveSwitch deactivation).
    create_effect(move || {
        if state.active_route().as_str() != "/demos" {
            reset_wake();
        }
    });

    on_deactivate(reset_wake);
    on_cleanup(move || {
        cancel_timer();
    });

    let is_live = move || hover_woke.get() || focus_woke.get();
    let slug = spec.slug;
    let title = spec.title;
    let tagline = spec.tagline;
    let cat_label = spec.category.label();
    let open_aria = format!("Open {title} studio");
    let stage_aria = format!("{title} interactive preview");

    Node::new()
        .test_id(format!("demo-card-{slug}"))
        .style(move || {
            let theme = use_theme();
            let strong = theme.border.strong;
            TypedStyle::new()
                .width_pct(100.0)
                .min_width_px(0.0)
                .flex_col()
                .radius(card_radius(&theme))
                .border(1.0, theme.border.default)
                .bg(surface::elevated(&theme))
                .overflow_mode(Overflow::Hidden)
                .transition_colors()
                .duration_ms(press_ms(&theme))
                .ease_out()
                .on_hover_with(|p| p.border_color(strong))
        })
        .on_pointer(InteractionEvent::PointerEnter, move |_| {
            pointer_inside.set(true);
            if hover_woke.peek() {
                return;
            }
            cancel_timer();
            let task = nativeview_reactive::spawn(async move {
                nativeview_timer::sleep_ms(HOVER_INTENT_MS).await;
                let _ = pending_timer.try_write(|slot| {
                    slot.take();
                });
                if pointer_inside.peek() {
                    hover_woke.set(true);
                }
            });
            pending_timer.with_mut(|slot| *slot = task);
        })
        .on_pointer(InteractionEvent::PointerLeave, move |cx| {
            pointer_inside.set(false);
            cancel_timer();
            // Do not tear down the live mini-stage mid-drag while a pointer button is held.
            if cx.event().pointer_buttons() == 0 {
                hover_woke.set(false);
            }
        })
        .child(
            Node::new()
                .test_id(format!("demo-card-stage-{slug}"))
                .aria(AriaProps::new().role(AriaRole::Region).label(stage_aria))
                .with(focusable_mod())
                .on_focus(move |_| {
                    cancel_timer();
                    focus_woke.set(true);
                })
                .on_press(move |_| {
                    if !is_live() {
                        cancel_timer();
                        hover_woke.set(true);
                    }
                })
                .style(move || {
                    let theme = use_theme();
                    let stage_bg = if theme.is_dark() {
                        theme.surface.canvas
                    } else {
                        theme.surface.subtle
                    };
                    let focus = theme.border.focus;
                    TypedStyle::new()
                        .position_relative()
                        .width_pct(100.0)
                        .min_width_px(0.0)
                        .height_px(316.0)
                        .flex_col()
                        .justify_content(FlexJustify::Center)
                        .align_items(FlexAlign::Center)
                        .padding(0.0)
                        .bg(stage_bg)
                        .overflow_mode(Overflow::Hidden)
                        .on_focus_visible_with(|p| p.outline(2.0, focus).outline_offset(-2.0))
                })
                .child(Match::new(is_live, move |live: &bool| {
                    if *live {
                        lazy_live_demo_view(slug)
                    } else {
                        build_demo_preview(slug).unwrap_or_else(AnyView::empty)
                    }
                })),
        )
        .child(Separator::new())
        .child(
            Node::new()
                .style(
                    TypedStyle::new()
                        .width_pct(100.0)
                        .min_width_px(0.0)
                        .flex_col()
                        .gap(12.0)
                        .padding(16.0),
                )
                .child(
                    Node::new()
                        .style(TypedStyle::new().flex_col().gap(4.0))
                        .child(
                            Node::new()
                                .style(
                                    TypedStyle::new()
                                        .width_pct(100.0)
                                        .flex_row()
                                        .justify_content(FlexJustify::SpaceBetween)
                                        .align_items(FlexAlign::Center)
                                        .gap(8.0),
                                )
                                .child(Text(title).style(move || {
                                    let theme = use_theme();
                                    typo::body(&theme)
                                        .font_weight(600)
                                        .color(theme.text.primary)
                                }))
                                .child(Text(cat_label).style(move || {
                                    let theme = use_theme();
                                    TypedStyle::new()
                                        .font_size(theme.typography.caption.size)
                                        .font_weight(400)
                                        .color(theme.text.tertiary)
                                        .white_space(WhiteSpace::NoWrap)
                                        .flex_shrink(0.0)
                                })),
                        )
                        .child(Text(tagline).style(move || typo::small(&use_theme()))),
                )
                .child(
                    Node::new()
                        .style(
                            TypedStyle::new()
                                .width_pct(100.0)
                                .flex_row()
                                .justify_content(FlexJustify::SpaceBetween)
                                .align_items(FlexAlign::Center)
                                .gap(8.0),
                        )
                        .child(
                            Text(move || {
                                if is_live() {
                                    "Interactive"
                                } else {
                                    "Hover or focus to try"
                                }
                            })
                            .test_id(format!("demo-card-mode-{slug}"))
                            .style(move || {
                                let theme = use_theme();
                                TypedStyle::new()
                                    .font_size(theme.typography.caption.size)
                                    .font_weight(400)
                                    .color(if is_live() {
                                        theme.text.primary
                                    } else {
                                        theme.text.tertiary
                                    })
                            }),
                        )
                        .child(
                            Node::new()
                                .test_id(format!("demo-open-{slug}"))
                                .aria(AriaProps::new().role(AriaRole::Link).label(open_aria))
                                .with(focusable_mod())
                                .with(link_href_modifier(href))
                                .style(move || quiet_row(&use_theme()).padding_xy(6.0, 3.0))
                                .on_press(move |_| {
                                    navigate_to(state, target_route.clone());
                                })
                                .child(Text("Open studio →").style(move || {
                                    let theme = use_theme();
                                    typo::small(&theme)
                                        .font_weight(500)
                                        .color(theme.text.link)
                                        .white_space(WhiteSpace::NoWrap)
                                })),
                        ),
                ),
        )
}

pub(super) fn full_app_card(base_path: &str, app: &'static FullAppLink) -> AnyView {
    let href = resolve_example_app_href(base_path, app.route);
    AnyView::new(
        Node::new()
            .test_id(format!("demo-full-app-{}", app.id))
            .style(move || {
                let theme = use_theme();
                let strong = theme.border.strong;
                TypedStyle::new()
                    .width_pct(100.0)
                    .min_width_px(0.0)
                    .flex_col()
                    .justify_content(FlexJustify::SpaceBetween)
                    .gap(16.0)
                    .padding(20.0)
                    .radius(card_radius(&theme))
                    .border(1.0, theme.border.default)
                    .bg(surface::elevated(&theme))
                    .transition_colors()
                    .duration_ms(press_ms(&theme))
                    .ease_out()
                    .on_hover_with(|p| p.border_color(strong))
            })
            .child(
                Node::new()
                    .style(TypedStyle::new().flex_col().gap(6.0))
                    .child(
                        Node::new()
                            .style(
                                TypedStyle::new()
                                    .width_pct(100.0)
                                    .flex_row()
                                    .justify_content(FlexJustify::SpaceBetween)
                                    .align_items(FlexAlign::Center)
                                    .gap(8.0),
                            )
                            .child(Text(app.title).style(move || {
                                let theme = use_theme();
                                typo::body(&theme)
                                    .font_weight(600)
                                    .color(theme.text.primary)
                            }))
                            .child(Text("Full App").style(move || {
                                let theme = use_theme();
                                TypedStyle::new()
                                    .font_size(theme.typography.caption.size)
                                    .color(theme.text.tertiary)
                                    .white_space(WhiteSpace::NoWrap)
                            })),
                    )
                    .child(Text(app.tagline).style(move || typo::small(&use_theme()))),
            )
            .child(
                Node::new()
                    .style(TypedStyle::new().flex_row().align_items(FlexAlign::Center))
                    .child(
                        Node::new()
                            .test_id(format!("demo-full-app-open-{}", app.id))
                            .aria(AriaProps::new().role(AriaRole::Link).label(app.aria_label))
                            .with(focusable_mod())
                            .with(hard_nav_link_mod(href))
                            .style(move || quiet_row(&use_theme()).padding_xy(4.0, 2.0))
                            .child(Text("Open app →").style(move || {
                                let theme = use_theme();
                                typo::small(&theme)
                                    .font_weight(500)
                                    .color(theme.text.link)
                            })),
                    ),
            ),
    )
}
