//! Cross-platform 4-panel spotlight cutout overlay and accessible keyboard-driven callout card
//! for [`WalkthroughHandle`].

use nativeview_abi::{FlexAlign, FlexJustify, InteractionEvent};
use nativeview_reactive::{LocalSignal, create_effect, on_cleanup, try_use_context};
use nativeview_style::TypedStyle;
use nativeview_tables::tables::{AriaRole, CursorKind, Overflow, PointerEvents};
use nativeview_ui::{SafeAreaInsets, use_focus_scope, use_safe_area_insets, use_theme};
use nativeview_view::{AnyView, AriaProps, Match, Node, Show, Text, View, component};

use crate::hooks::navigate_to;
use crate::render::focusable_mod;
use crate::state::DocsState;
use crate::tokens::{card_radius, control, control_radius, surface, text};
use crate::walkthrough::{SpotlightPlacement, SpotlightRect, WalkthroughDriver, WalkthroughHandle};

const CARD_WIDTH_PT: f32 = 320.0;
const CARD_ESTIMATED_HEIGHT_PT: f32 = 168.0;
const CARD_GAP_PT: f32 = 14.0;
const VIEWPORT_MARGIN_PT: f32 = 16.0;

/// Computes `(left, top, max_width, max_height)` of the walkthrough callout card for a target
/// cutout `hole` within a `(viewport_w, viewport_h)` viewport respecting `safe` insets and
/// measured `card_height`, flipping automatically to avoid clipping.
#[must_use]
pub(crate) fn compute_card_origin(
    hole: Option<SpotlightRect>,
    placement: SpotlightPlacement,
    viewport_w: f32,
    viewport_h: f32,
    safe: SafeAreaInsets,
    card_height: f32,
) -> (f32, f32, f32, f32) {
    let min_x = VIEWPORT_MARGIN_PT + safe.left.max(0.0);
    let min_y = VIEWPORT_MARGIN_PT + safe.top.max(0.0);
    let right_pad = VIEWPORT_MARGIN_PT + safe.right.max(0.0);
    let bottom_pad = VIEWPORT_MARGIN_PT + safe.bottom.max(0.0);
    let avail_w = (viewport_w - min_x - right_pad).max(120.0);
    let avail_h = (viewport_h - min_y - bottom_pad).max(96.0);
    let eff_w = CARD_WIDTH_PT.min(avail_w);
    let eff_h = card_height.max(64.0).min(avail_h);
    let max_x = (viewport_w - eff_w - right_pad).max(min_x);
    let max_y = (viewport_h - eff_h - bottom_pad).max(min_y);

    let Some(h) = hole else {
        return (
            ((viewport_w - eff_w) * 0.5).clamp(min_x, max_x),
            ((viewport_h - eff_h) * 0.42).clamp(min_y, max_y),
            eff_w,
            avail_h,
        );
    };

    let space_below = viewport_h - bottom_pad - (h.y + h.height);
    let space_above = h.y - min_y;
    let space_right = viewport_w - right_pad - (h.x + h.width);
    let space_left = h.x - min_x;

    let chosen = match placement {
        SpotlightPlacement::Auto => {
            if space_below >= eff_h + CARD_GAP_PT {
                SpotlightPlacement::Bottom
            } else if space_above >= eff_h + CARD_GAP_PT {
                SpotlightPlacement::Top
            } else if space_right >= eff_w + CARD_GAP_PT {
                SpotlightPlacement::Right
            } else if space_left >= eff_w + CARD_GAP_PT {
                SpotlightPlacement::Left
            } else {
                SpotlightPlacement::Bottom
            }
        }
        other => other,
    };

    let (raw_x, raw_y) = match chosen {
        SpotlightPlacement::Bottom | SpotlightPlacement::Auto => {
            (h.x, h.y + h.height + CARD_GAP_PT)
        }
        SpotlightPlacement::Top => (h.x, h.y - eff_h - CARD_GAP_PT),
        SpotlightPlacement::Right => (h.x + h.width + CARD_GAP_PT, h.y),
        SpotlightPlacement::Left => (h.x - eff_w - CARD_GAP_PT, h.y),
    };

    (raw_x.clamp(min_x, max_x), raw_y.clamp(min_y, max_y), eff_w, avail_h)
}

fn scrim_strip(
    test_id: &'static str,
    x: f32,
    y: f32,
    w: f32,
    h: f32,
    dismiss: impl Fn() + 'static,
) -> AnyView {
    if w <= 0.0 || h <= 0.0 {
        return AnyView::empty();
    }
    AnyView::new(
        Node::new()
            .test_id(test_id)
            .style(move || {
                let theme = use_theme();
                TypedStyle::new()
                    .position_absolute()
                    .inset_left_px(x)
                    .inset_top_px(y)
                    .width_px(w)
                    .height_px(h)
                    .bg(theme.scrim)
                    .pointer_events(PointerEvents::Auto)
                    .transition_colors()
                    .duration_ms(u32::from(theme.motion.fast_ms))
            })
            .on_press(move |_| dismiss()),
    )
}

/// Spotlight walkthrough overlay driven by [`WalkthroughHandle`].
///
/// Renders a 4-panel spotlight cutout scrim around the active step's measured target rect (or a
/// centered fallback callout when the target is absent), an animated highlight ring honoring
/// `Theme::motion` reduced-motion tokens, automatic docs route navigation for route-scoped steps,
/// focus acquisition/restoration on the step card, safe-area inset clearance, and accessible
/// keyboard navigation (`ArrowRight`/`Enter`, `ArrowLeft`, `Escape`, `Home`, `End`).
#[component]
pub fn WalkthroughOverlay(
    /// Reactive handle controlling the scripted tour.
    handle: WalkthroughHandle,
    /// Fallback logical viewport width in points before `on_layout` reports measured bounds.
    #[prop(default = 1280.0)]
    viewport_width: f32,
    /// Fallback logical viewport height in points before `on_layout` reports measured bounds.
    #[prop(default = 800.0)]
    viewport_height: f32,
) -> impl View {
    let measured_viewport = LocalSignal::new((viewport_width, viewport_height));
    let measured_card_height = LocalSignal::new(CARD_ESTIMATED_HEIGHT_PT);
    let docs_state = try_use_context::<DocsState>();
    let focus_scope = use_focus_scope();

    // Keep driver route synced and navigate to any step-associated route without self-invalidation.
    create_effect(move || {
        if let Some(ds) = docs_state {
            let current = ds.active_route();
            handle.set_active_route(Some(current.clone()));
            let snap = handle.snapshot();
            if let Some(step) = snap.current_step()
                && let Some(route) = &step.route
                && current != *route
            {
                navigate_to(ds, route.clone());
            }
        }
    });

    // Acquire focus on the walkthrough dialog when opening and unregister + restore when dismissed.
    let saved_focus: LocalSignal<Option<String>> = LocalSignal::new(None);
    let was_active = LocalSignal::new(false);
    create_effect(move || {
        let active = handle.is_active();
        let prev = was_active.get();
        if active && !prev {
            was_active.set(true);
            if let Some(fs) = focus_scope {
                let prev_id = fs.with(|s| s.active().map(str::to_owned));
                saved_focus.set(prev_id);
                fs.with_mut(|s| {
                    s.register("docs-walkthrough-card");
                    let _ = s.focus("docs-walkthrough-card");
                });
            }
        } else if !active && prev {
            was_active.set(false);
            if let Some(fs) = focus_scope {
                let prev_id = saved_focus.get();
                fs.with_mut(|s| {
                    s.unregister("docs-walkthrough-card");
                    if let Some(id) = prev_id.as_deref() {
                        let _ = s.focus(id);
                    } else {
                        s.blur();
                    }
                });
            }
            saved_focus.set(None);
        }
    });
    on_cleanup(move || {
        if was_active.get()
            && let Some(fs) = focus_scope
        {
            let prev_id = saved_focus.get();
            fs.with_mut(|s| {
                s.unregister("docs-walkthrough-card");
                if let Some(id) = prev_id.as_deref() {
                    let _ = s.focus(id);
                } else {
                    s.blur();
                }
            });
        }
    });

    Show::new(
        move || handle.is_active(),
        move || {
            Match::new(
                move || (handle.snapshot(), measured_viewport.get(), measured_card_height.get()),
                move |(snap, (vw, vh), card_h): &(WalkthroughDriver, (f32, f32), f32)| {
                    let Some(step) = snap.current_step().cloned() else {
                        return AnyView::empty();
                    };
                    let vw = *vw;
                    let vh = *vh;
                    let step_idx = snap.step_index();
                    let total = snap.step_count();
                    let is_first = step_idx == 0;
                    let is_last = step_idx + 1 >= total;
                    let safe = use_safe_area_insets();
                    let hole = snap
                        .active_target_rect()
                        .map(|r| r.padded_clamped(step.padding, vw, vh));
                    let (card_x, card_y, card_w, card_max_h) =
                        compute_card_origin(hole, step.placement, vw, vh, safe, *card_h);

                    let backdrop: AnyView = if let Some(h) = hole {
                        let top = scrim_strip(
                            "docs-walkthrough-scrim-top",
                            0.0,
                            0.0,
                            vw,
                            h.y,
                            move || handle.stop(),
                        );
                        let bottom = scrim_strip(
                            "docs-walkthrough-scrim-bottom",
                            0.0,
                            h.y + h.height,
                            vw,
                            (vh - (h.y + h.height)).max(0.0),
                            move || handle.stop(),
                        );
                        let left = scrim_strip(
                            "docs-walkthrough-scrim-left",
                            0.0,
                            h.y,
                            h.x,
                            h.height,
                            move || handle.stop(),
                        );
                        let right = scrim_strip(
                            "docs-walkthrough-scrim-right",
                            h.x + h.width,
                            h.y,
                            (vw - (h.x + h.width)).max(0.0),
                            h.height,
                            move || handle.stop(),
                        );
                        let ring_radius = step.radius;
                        let allow_click = step.allow_target_interaction;
                        let ring = Node::new()
                            .test_id("docs-walkthrough-spotlight")
                            .style(move || {
                                let theme = use_theme();
                                TypedStyle::new()
                                    .position_absolute()
                                    .inset_left_px(h.x)
                                    .inset_top_px(h.y)
                                    .width_px(h.width)
                                    .height_px(h.height)
                                    .radius(ring_radius)
                                    .border(2.0, theme.border.focus)
                                    .pointer_events(if allow_click {
                                        PointerEvents::None
                                    } else {
                                        PointerEvents::Auto
                                    })
                                    .transition_colors()
                                    .duration_ms(u32::from(theme.motion.base_ms))
                            });
                        AnyView::new((top, bottom, left, right, ring))
                    } else {
                        scrim_strip("docs-walkthrough-scrim-full", 0.0, 0.0, vw, vh, move || {
                            handle.stop()
                        })
                    };

                    let progress_label = format!("Step {} of {}", step_idx + 1, total);
                    let next_label = if is_last { "Done" } else { "Next" };

                    let card = Node::new()
                        .test_id("docs-walkthrough-card")
                        .on_layout(move |cx| {
                            let h = cx.event().height();
                            if h > 0.0 && (h - measured_card_height.get()).abs() > 1.0 {
                                measured_card_height.set(h);
                            }
                        })
                        .aria(
                            AriaProps::new()
                                .role(AriaRole::Dialog)
                                .label(format!("Walkthrough: {}", step.title)),
                        )
                        .with(focusable_mod())
                        .style(move || {
                            let theme = use_theme();
                            TypedStyle::new()
                                .position_absolute()
                                .inset_left_px(card_x)
                                .inset_top_px(card_y)
                                .width_px(card_w)
                                .max_width_pct(92.0)
                                .max_height_px(card_max_h)
                                .overflow_y(Overflow::Auto)
                                .flex_col()
                                .gap(10.0)
                                .padding(16.0)
                                .radius(card_radius(&theme))
                                .bg(surface::elevated(&theme))
                                .border(1.0, theme.border.default)
                                .pointer_events(PointerEvents::Auto)
                                .z_index(120)
                                .transition_colors()
                                .duration_ms(u32::from(theme.motion.base_ms))
                        })
                        .on_key(InteractionEvent::KeyDown, move |cx| match cx.event().key() {
                            "ArrowRight" | "Enter" => {
                                cx.stop_propagation();
                                handle.next();
                            }
                            "ArrowLeft" => {
                                cx.stop_propagation();
                                handle.prev();
                            }
                            "Escape" | "Esc" => {
                                cx.stop_propagation();
                                handle.stop();
                            }
                            "Home" => {
                                cx.stop_propagation();
                                handle.go_to(0);
                            }
                            "End" => {
                                cx.stop_propagation();
                                if total > 0 {
                                    handle.go_to(total - 1);
                                }
                            }
                            _ => {}
                        })
                        .child(
                            Node::new()
                                .style(
                                    TypedStyle::new()
                                        .width_pct(100.0)
                                        .flex_row()
                                        .justify_content(FlexJustify::SpaceBetween)
                                        .align_items(FlexAlign::Center),
                                )
                                .child(
                                    Text(progress_label)
                                        .test_id("docs-walkthrough-progress")
                                        .style(move || {
                                            let theme = use_theme();
                                            text(
                                                theme.typography.caption.size,
                                                600,
                                                theme.text.secondary,
                                            )
                                        }),
                                )
                                .child(
                                    Node::new()
                                        .test_id("docs-walkthrough-skip")
                                        .aria(
                                            AriaProps::new()
                                                .role(AriaRole::Button)
                                                .label("Skip walkthrough"),
                                        )
                                        .with(focusable_mod())
                                        .style(move || {
                                            TypedStyle::new()
                                                .padding_xy(6.0, 2.0)
                                                .radius(control_radius(&use_theme()))
                                                .cursor(CursorKind::Pointer)
                                        })
                                        .on_press(move |_| handle.stop())
                                        .child(Text("Skip").style(move || {
                                            let theme = use_theme();
                                            text(
                                                theme.typography.caption.size,
                                                500,
                                                theme.text.secondary,
                                            )
                                        })),
                                ),
                        )
                        .child(
                            Text(step.title)
                                .test_id("docs-walkthrough-title")
                                .style(move || {
                                    let theme = use_theme();
                                    text(theme.typography.body.size, 600, theme.text.primary)
                                }),
                        )
                        .child(
                            Text(step.body)
                                .test_id("docs-walkthrough-body")
                                .style(move || {
                                    let theme = use_theme();
                                    text(theme.typography.label.size, 400, theme.text.secondary)
                                        .line_height_ratio(1.5)
                                }),
                        )
                        .child(
                            Node::new()
                                .style(
                                    TypedStyle::new()
                                        .width_pct(100.0)
                                        .flex_row()
                                        .justify_content(FlexJustify::SpaceBetween)
                                        .align_items(FlexAlign::Center)
                                        .padding_top(4.0),
                                )
                                .child((!is_first).then(|| {
                                    Node::new()
                                        .test_id("docs-walkthrough-prev")
                                        .aria(
                                            AriaProps::new()
                                                .role(AriaRole::Button)
                                                .label("Previous walkthrough step"),
                                        )
                                        .with(focusable_mod())
                                        .style(move || {
                                            let theme = use_theme();
                                            control(&theme, surface::sidebar(&theme))
                                                .padding_xy(10.0, 5.0)
                                        })
                                        .on_press(move |_| handle.prev())
                                        .child(Text("Back").style(move || {
                                            let theme = use_theme();
                                            text(
                                                theme.typography.label.size,
                                                500,
                                                theme.text.primary,
                                            )
                                        }))
                                }))
                                .child(
                                    Node::new()
                                        .test_id("docs-walkthrough-next")
                                        .aria(
                                            AriaProps::new()
                                                .role(AriaRole::Button)
                                                .label(next_label),
                                        )
                                        .with(focusable_mod())
                                        .style(move || {
                                            let theme = use_theme();
                                            control(&theme, theme.status.accent.subtle)
                                                .border(1.0, theme.status.accent.border)
                                                .padding_xy(12.0, 5.0)
                                        })
                                        .on_press(move |_| handle.next())
                                        .child(Text(next_label).style(move || {
                                            let theme = use_theme();
                                            text(
                                                theme.typography.label.size,
                                                600,
                                                theme.text.primary,
                                            )
                                        })),
                                ),
                        );

                    AnyView::new(
                        Node::new()
                            .test_id("docs-walkthrough-overlay")
                            .on_layout(move |cx| {
                                let ev = cx.event();
                                if ev.width() > 0.0 && ev.height() > 0.0 {
                                    measured_viewport.set_if_changed((ev.width(), ev.height()));
                                }
                            })
                            .style(
                                TypedStyle::new()
                                    .position_absolute()
                                    .inset_top_px(0.0)
                                    .inset_right_px(0.0)
                                    .inset_bottom_px(0.0)
                                    .inset_left_px(0.0)
                                    .width_pct(100.0)
                                    .height_pct(100.0)
                                    .pointer_events(PointerEvents::None)
                                    .z_index(110),
                            )
                            .child(backdrop)
                            .child(card),
                    )
                },
            )
        },
    )
}
