//! `/demos/<slug>` interactive demo studio: framed live canvas (`Auto` / `Phone` / `Square` /
//! `Wide`), slow-motion playback control (`MotionValues::global().set_time_scale`), reduced-motion
//! toggle, state reset, syntax-highlighted Rust source panel with copy, Companion QR handoff,
//! primitive documentation pills, and previous/next demo navigation.

use nativeview_abi::{FlexAlign, FlexJustify};
use nativeview_demos::{DEMOS, DemoFrame, DemoSpec, build_demo_live, demo_by_slug};
use nativeview_docs::shell::icons;
use nativeview_docs::tokens::{card_radius, control, icon, quiet_row, surface, text};
use nativeview_docs::{DocsRoute, focusable_mod, navigate_to, use_docs_state};
use nativeview_motion::{MotionPreference, MotionValues};
use nativeview_reactive::{LocalSignal, create_effect, on_activate, on_cleanup, on_deactivate};
use nativeview_style::TypedStyle;
use nativeview_tables::media::MediaQuery;
use nativeview_tables::tables::{AriaCurrent, AriaRole, FlexWrap, WhiteSpace};
use nativeview_tables::{RowPatch, StylePatchExt};
use nativeview_ui::{Separator, link_href_modifier, use_theme};
use nativeview_view::{AnyView, AriaProps, KeyedRemount, Node, Show, Text, View, component};

use crate::demos::studio_panels::{
    demo_handoff_popover, demo_source_panel, frame_container_style, neighbor_link,
    segment_btn_style, segmented_control_shell, studio_toggle_button,
};
use crate::landing::{SiteFooter, typo};

const SPEED_OPTIONS: &[(&str, f32)] = &[("1×", 1.0), ("0.5×", 0.5), ("0.25×", 0.25)];

fn demo_neighbors(slug: &str) -> (Option<&'static DemoSpec>, Option<&'static DemoSpec>) {
    let Some(idx) = DEMOS.iter().position(|d| d.slug == slug) else {
        return (None, None);
    };
    let prev = idx.checked_sub(1).and_then(|i| DEMOS.get(i));
    let next = DEMOS.get(idx + 1);
    (prev, next)
}

/// Interactive Demo Studio page rendered at `/demos/<slug>`.
#[component]
pub fn DemoStagePage(slug: &'static str) -> impl View {
    let state = use_docs_state();
    let Some(spec) = demo_by_slug(slug) else {
        let back_href = state.config().resolve_href("/demos");
        return AnyView::new(
            Node::new()
                .test_id("demo-stage-missing")
                .style(move || {
                    let theme = use_theme();
                    TypedStyle::new()
                        .width_pct(100.0)
                        .padding(48.0)
                        .flex_col()
                        .align_items(FlexAlign::Center)
                        .gap(16.0)
                        .bg(theme.surface.canvas)
                })
                .child(
                    Text(format!("Demo '{slug}' was not found."))
                        .style(move || typo::h2(&use_theme())),
                )
                .child(
                    Node::new()
                        .aria(AriaProps::new().role(AriaRole::Link).label("Back to Demos"))
                        .with(focusable_mod())
                        .with(link_href_modifier(back_href))
                        .on_press(move |_| navigate_to(state, DocsRoute::new("/demos")))
                        .style(move || quiet_row(&use_theme()).padding_xy(10.0, 6.0))
                        .child(Text("← Back to Demos").style(move || {
                            let theme = use_theme();
                            typo::small(&theme).color(theme.text.link)
                        })),
                ),
        );
    };

    let active_frame = LocalSignal::new(spec.default_frame);
    let time_scale = LocalSignal::new(1.0f32);
    let reduced_motion = LocalSignal::new(false);
    let reset_gen = LocalSignal::new(0u64);
    let show_code = LocalSignal::new(false);
    let prior_pref = MotionValues::global().with_arena_ref(|a| a.preference());

    let apply_studio_motion = move || {
        let motion = MotionValues::global();
        motion.set_time_scale(time_scale.peek());
        motion.set_preference(if reduced_motion.peek() {
            MotionPreference::Reduce
        } else {
            prior_pref
        });
    };
    let restore_motion = move || {
        let motion = MotionValues::global();
        motion.set_time_scale(1.0);
        motion.set_preference(prior_pref);
    };

    // Sync global motion settings while this studio route is active, and restore immediately on
    // route change, KeepAliveSwitch deactivation, and unmount cleanup.
    let expected_route = spec.route;
    create_effect(move || {
        let on_stage = state.active_route().as_str() == expected_route;
        let _scale = time_scale.get();
        let _reduce = reduced_motion.get();
        if on_stage {
            apply_studio_motion();
        } else {
            restore_motion();
        }
    });

    on_activate(apply_studio_motion);
    on_deactivate(restore_motion);
    on_cleanup(restore_motion);

    let back_href = state.config().resolve_href("/demos");
    let (prev_demo, next_demo) = demo_neighbors(spec.slug);

    let frame_buttons: Vec<AnyView> = DemoFrame::ALL
        .iter()
        .copied()
        .map(|frame| {
            let is_active = move || active_frame.get() == frame;
            AnyView::new(
                Node::new()
                    .test_id(format!("demo-frame-{}", frame.slug()))
                    .aria(
                        AriaProps::new()
                            .role(AriaRole::Button)
                            .label(format!("{} viewport", frame.label()))
                            .current(move || is_active().then_some(AriaCurrent::True)),
                    )
                    .with(focusable_mod())
                    .on_press(move |_| active_frame.set(frame))
                    .style(move || segment_btn_style(is_active()))
                    .child(Text(frame.label()).style(move || {
                        let theme = use_theme();
                        text(
                            theme.typography.caption.size,
                            if is_active() { 600 } else { 400 },
                            if is_active() {
                                theme.text.primary
                            } else {
                                theme.text.secondary
                            },
                        )
                        .white_space(WhiteSpace::NoWrap)
                    })),
            )
        })
        .collect();

    let speed_buttons: Vec<AnyView> = SPEED_OPTIONS
        .iter()
        .copied()
        .map(|(label, scale)| {
            let is_active = move || (time_scale.get() - scale).abs() < 0.01;
            AnyView::new(
                Node::new()
                    .test_id(format!("demo-speed-{}", label.replace(['×', '.'], "")))
                    .aria(
                        AriaProps::new()
                            .role(AriaRole::Button)
                            .label(format!("Playback speed {label}"))
                            .current(move || is_active().then_some(AriaCurrent::True)),
                    )
                    .with(focusable_mod())
                    .on_press(move |_| {
                        time_scale.set(scale);
                        MotionValues::global().set_time_scale(scale);
                    })
                    .style(move || segment_btn_style(is_active()))
                    .child(Text(label).style(move || {
                        let theme = use_theme();
                        text(
                            theme.typography.caption.size,
                            if is_active() { 600 } else { 400 },
                            if is_active() {
                                theme.text.primary
                            } else {
                                theme.text.secondary
                            },
                        )
                        .font_family(theme.typography.code.family.css())
                        .white_space(WhiteSpace::NoWrap)
                    })),
            )
        })
        .collect();

    let primitive_pills: Vec<AnyView> = spec
        .primitives
        .iter()
        .map(|pref| {
            let href = state.config().resolve_href(pref.docs_route);
            let route = DocsRoute::new(pref.docs_route);
            let aria = format!("Read {} documentation", pref.label);
            AnyView::new(
                Node::new()
                    .test_id(format!(
                        "demo-primitive-{}",
                        pref.label
                            .chars()
                            .map(|c| if matches!(c, ' ' | ':' | '&') { '-' } else { c.to_ascii_lowercase() })
                            .collect::<String>()
                    ))
                    .aria(AriaProps::new().role(AriaRole::Link).label(aria))
                    .with(focusable_mod())
                    .with(link_href_modifier(href))
                    .on_press(move |_| navigate_to(state, route.clone()))
                    .style(move || {
                        let theme = use_theme();
                        control(&theme, surface::elevated(&theme))
                            .padding_xy(10.0, 4.0)
                            .radius(999.0)
                    })
                    .child(Text(pref.label).style(move || {
                        let theme = use_theme();
                        text(theme.typography.caption.size, 500, theme.text.secondary)
                            .white_space(WhiteSpace::NoWrap)
                    })),
            )
        })
        .collect();

    let studio_bar = Node::new()
        .test_id("demo-studio-bar")
        .style(move || {
            let theme = use_theme();
            TypedStyle::new()
                .width_pct(100.0)
                .flex_row()
                .justify_content(FlexJustify::SpaceBetween)
                .align_items(FlexAlign::Center)
                .flex_wrap(FlexWrap::Wrap)
                .gap(12.0)
                .padding_xy(24.0, 12.0)
                .bg(surface::elevated(&theme))
                .at(
                    MediaQuery::max_width(959),
                    RowPatch::new().padding_xy(16.0, 10.0),
                )
        })
        .child(
            Node::new()
                .style(
                    TypedStyle::new()
                        .flex_row()
                        .align_items(FlexAlign::Center)
                        .flex_wrap(FlexWrap::Wrap)
                        .gap(10.0),
                )
                .child(
                    Node::new()
                        .test_id("demo-back-link")
                        .aria(AriaProps::new().role(AriaRole::Link).label("Back to Demos"))
                        .with(focusable_mod())
                        .with(link_href_modifier(back_href))
                        .on_press(move |_| navigate_to(state, DocsRoute::new("/demos")))
                        .style(move || quiet_row(&use_theme()).padding_xy(8.0, 4.0).gap(5.0))
                        .child(icon(icons::ARROW_LEFT, 14.0, |t| t.text.secondary))
                        .child(Text("Demos").style(move || {
                            let theme = use_theme();
                            text(theme.typography.label.size, 500, theme.text.secondary)
                                .white_space(WhiteSpace::NoWrap)
                        })),
                )
                .child(Node::new().style(move || {
                    let theme = use_theme();
                    TypedStyle::new()
                        .width_px(1.0)
                        .height_px(16.0)
                        .bg(theme.border.default)
                }))
                .child(
                    Node::new()
                        .test_id("demo-stage-title")
                        .aria(AriaProps::new().role(AriaRole::Heading).level(1))
                        .child(Text(spec.title).style(move || {
                            let theme = use_theme();
                            text(15.0 * theme.text_scale, 600, theme.text.primary)
                        })),
                )
                .child(Text(spec.category.label()).style(move || {
                    let theme = use_theme();
                    text(theme.typography.caption.size, 400, theme.text.tertiary)
                        .white_space(WhiteSpace::NoWrap)
                })),
        )
        .child(
            Node::new()
                .test_id("demo-studio-controls")
                .style(
                    TypedStyle::new()
                        .flex_row()
                        .align_items(FlexAlign::Center)
                        .flex_wrap(FlexWrap::Wrap)
                        .gap(8.0),
                )
                .child(
                    Node::new()
                        .test_id("demo-frame-switcher")
                        .aria(AriaProps::new().role(AriaRole::Group).label("Viewport frame"))
                        .style(move || segmented_control_shell(&use_theme()))
                        .children(frame_buttons),
                )
                .child(
                    Node::new()
                        .test_id("demo-speed-switcher")
                        .aria(AriaProps::new().role(AriaRole::Group).label("Playback speed"))
                        .style(move || segmented_control_shell(&use_theme()))
                        .children(speed_buttons),
                )
                .child(studio_toggle_button(
                    "demo-reduced-motion-toggle".to_owned(),
                    "Reduce Motion",
                    "Toggle reduced motion",
                    move || reduced_motion.get(),
                    move || {
                        let next = !reduced_motion.peek();
                        reduced_motion.set(next);
                        MotionValues::global().set_preference(if next {
                            MotionPreference::Reduce
                        } else {
                            MotionPreference::Full
                        });
                    },
                ))
                .child(
                    Node::new()
                        .test_id("demo-reset-btn")
                        .aria(AriaProps::new().role(AriaRole::Button).label("Reset demo state"))
                        .with(focusable_mod())
                        .on_press(move |_| {
                            reset_gen.set(reset_gen.peek().wrapping_add(1));
                        })
                        .style(move || {
                            let theme = use_theme();
                            control(&theme, surface::elevated(&theme))
                                .padding_xy(10.0, 5.0)
                                .flex_shrink(0.0)
                        })
                        .child(Text("Reset").style(move || {
                            let theme = use_theme();
                            text(theme.typography.label.size, 500, theme.text.secondary)
                                .white_space(WhiteSpace::NoWrap)
                        })),
                )
                .child(studio_toggle_button(
                    "demo-code-toggle".to_owned(),
                    "Code",
                    "Toggle Rust source code",
                    move || show_code.get(),
                    move || show_code.set(!show_code.peek()),
                ))
                .child(demo_handoff_popover(state, spec)),
        );

    let stage_slug = spec.slug;
    let stage_workspace = Node::new()
        .test_id("demo-stage-workspace")
        .style(
            TypedStyle::new()
                .width_pct(100.0)
                .min_width_px(0.0)
                .flex_row()
                .align_items(FlexAlign::FlexStart)
                .gap(20.0)
                .at(MediaQuery::max_width(1079), RowPatch::new().flex_col()),
        )
        .child(
            Node::new()
                .test_id("demo-stage-canvas")
                .aria(
                    AriaProps::new()
                        .role(AriaRole::Region)
                        .label(format!("{} interactive stage", spec.title)),
                )
                .style(move || {
                    let theme = use_theme();
                    let bg = if theme.is_dark() {
                        theme.surface.sunken
                    } else {
                        theme.surface.subtle
                    };
                    TypedStyle::new()
                        .flex_grow(1.0)
                        .min_width_px(0.0)
                        .width_pct(100.0)
                        .min_height_px(560.0)
                        .flex_col()
                        .align_items(FlexAlign::Center)
                        .justify_content(FlexJustify::Center)
                        .padding(24.0)
                        .radius(card_radius(&theme))
                        .border(1.0, theme.border.default)
                        .bg(bg)
                        .at(
                            MediaQuery::max_width(767),
                            RowPatch::new().padding(12.0).min_height_px(420.0),
                        )
                })
                .child(
                    Node::new()
                        .test_id("demo-stage-frame")
                        .style(move || frame_container_style(active_frame.get()))
                        .child(KeyedRemount::new(
                            move || reset_gen.get(),
                            move |_: &u64| build_demo_live(stage_slug).unwrap_or_else(AnyView::empty),
                        )),
                ),
        )
        .child(Show::new(
            move || show_code.get(),
            move || demo_source_panel(state, spec),
        ));

    let metadata_strip = Node::new()
        .test_id("demo-metadata-strip")
        .style(TypedStyle::new().width_pct(100.0).flex_col().gap(20.0))
        .child(
            Node::new()
                .style(
                    TypedStyle::new()
                        .width_pct(100.0)
                        .flex_row()
                        .justify_content(FlexJustify::SpaceBetween)
                        .align_items(FlexAlign::Center)
                        .flex_wrap(FlexWrap::Wrap)
                        .gap(16.0),
                )
                .child(
                    Node::new()
                        .style(
                            TypedStyle::new()
                                .flex_row()
                                .align_items(FlexAlign::Center)
                                .flex_wrap(FlexWrap::Wrap)
                                .gap(8.0),
                        )
                        .child(Text("Built with").style(move || {
                            let theme = use_theme();
                            typo::small(&theme)
                                .font_weight(500)
                                .color(theme.text.primary)
                        }))
                        .children(primitive_pills),
                )
                .child(Text(spec.tagline).style(move || typo::small(&use_theme()))),
        )
        .child(Separator::new())
        .child(
            Node::new()
                .test_id("demo-prev-next")
                .style(
                    TypedStyle::new()
                        .width_pct(100.0)
                        .flex_row()
                        .justify_content(FlexJustify::SpaceBetween)
                        .align_items(FlexAlign::Center)
                        .flex_wrap(FlexWrap::Wrap)
                        .gap(12.0),
                )
                .child(
                    Node::new()
                        .style(TypedStyle::new().flex_row())
                        .child(prev_demo.map(|p| neighbor_link(state, "Previous", p, false))),
                )
                .child(
                    Node::new()
                        .style(TypedStyle::new().flex_row())
                        .child(next_demo.map(|n| neighbor_link(state, "Next", n, true))),
                ),
        );

    AnyView::new(
        Node::new()
            .test_id("demo-stage-page")
            .style(move || {
                let theme = use_theme();
                TypedStyle::new()
                    .width_pct(100.0)
                    .flex_col()
                    .align_items(FlexAlign::Center)
                    .bg(theme.surface.canvas)
                    .color(theme.text.primary)
            })
            .child(studio_bar)
            .child(Separator::new())
            .child(
                Node::new()
                    .style(
                        TypedStyle::new()
                            .width_pct(100.0)
                            .max_width_px(1360.0)
                            .flex_col()
                            .padding_xy(24.0, 24.0)
                            .gap(28.0)
                            .at(
                                MediaQuery::max_width(959),
                                RowPatch::new().padding_xy(16.0, 16.0).gap(20.0),
                            ),
                    )
                    .child(stage_workspace)
                    .child(metadata_strip)
                    .child(SiteFooter::new()),
            ),
    )
}
