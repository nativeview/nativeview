//! Interactive `view!` showcase UI driving `nativeview-scroll-physics` (`PlatformScrollPhysics`,
//! `ScrollPhysicsProfile`, `ComposedScrollBehavior`, `RubberBandBoundary`, `ClampBoundary`,
//! `PageSnap`, `FixedExtentSnap`, `DetentSnap`, `rubber_band_forward`, and `ScrollPhysics` table
//! overrides) across Skia desktop and Web WASM.

use nativeview_abi::{ColorRgba, FlexAlign, FlexJustify};
use nativeview_reactive::LocalSignal;
use nativeview_scroll_physics::ScrollPhysics;
use nativeview_store::{NodeId, Transaction};
use nativeview_style::TypedStyle;
use nativeview_tables::tables::{FlexWrap, OverscrollBehavior, ScrollAxes};
use nativeview_ui::{
    Skin, Appearance, Badge, BadgeVariant, Button, ButtonSize, ButtonVariant, ThemeConfig,
    ThemeProvider, use_theme,
};
use nativeview_view::{AnyView, ModifierList, ScrollProps, View, component, table_effect, view};

use crate::state::{
    DETENT_STOPS, MAX_OFFSET, ProfilePreset, ProfileShowcase, ROW_COUNT, ROW_HEIGHT, SimAction, SimulationSnapshot,
    SnapPreset, TRAJECTORY_BARS, VIEWPORT_HEIGHT, active_row_index, format_profile_telemetry,
    simulate_physics,
};

/// Dark chart backdrop contrasting cleanly with velocity bars and track indicators.
pub const CHART_WELL_BG: ColorRgba = ColorRgba::rgb(15, 23, 42);
const TILE_BG: ColorRgba = ColorRgba::rgb(17, 24, 39);
const CYAN_ACCENT: ColorRgba = ColorRgba::rgb(56, 189, 248);
const AMBER_ACCENT: ColorRgba = ColorRgba::rgb(251, 191, 36);
const ROSE_ACCENT: ColorRgba = ColorRgba::rgb(251, 113, 133);
const EMERALD_ACCENT: ColorRgba = ColorRgba::rgb(52, 211, 153);
const TRACK_BG: ColorRgba = ColorRgba::rgb(30, 41, 59);
const ROW_ACTIVE_BG: ColorRgba = ColorRgba::rgb(23, 37, 64);

fn sync_scroll_physics_table(
    tx: &mut Transaction<'_>,
    node: NodeId,
    profile: ProfilePreset,
    snap: SnapPreset,
) {
    let p = profile;
    tx.edit::<ScrollPhysics>(node)
        .boundary(profile.boundary_mode())
        .snap_mode(snap.table_snap_mode())
        .snap_extent(snap.table_snap_extent())
        .deceleration_per_ms(nativeview_scroll_physics::ScrollDecelerationPerMs(p.deceleration_per_ms()))
        .spring_omega(p.spring_omega())
        .wheel_smooth_tau(profile.wheel_tau_override());
}

fn bar_color(snap: &SimulationSnapshot) -> ColorRgba {
    if snap.is_rubber_band_curve {
        ROSE_ACCENT
    } else if snap.last_action == SimAction::WheelStep {
        EMERALD_ACCENT
    } else if snap.snap_target.is_some() {
        AMBER_ACCENT
    } else {
        CYAN_ACCENT
    }
}

fn metric_tile(
    title: &'static str,
    test_id: &'static str,
    accent: ColorRgba,
    value_fn: impl Fn() -> String + 'static,
    sub_fn: impl Fn() -> String + 'static,
) -> AnyView {
    AnyView::new(view! {
        Node(
            style: TypedStyle::new()
                .flex_col()
                .flex_grow(1.0)
                .gap(2.0)
                .padding(10.0)
                .radius(8.0)
                .bg(TILE_BG)
                .border(1.0, TRACK_BG),
        ) {
            Text(title, style: move || TypedStyle::new().font_size(11.0).color(use_theme().text.secondary))
            Text(value_fn, test_id: test_id, style: TypedStyle::new().font_size(16.0).font_weight(700).color(accent))
            Text(sub_fn, style: move || TypedStyle::new().font_size(10.0).color(use_theme().text.secondary))
        }
    })
}

fn row_label_style() -> TypedStyle {
    TypedStyle::new()
        .width_px(64.0)
        .font_size(12.0)
        .font_weight(600)
        .color(use_theme().text.secondary)
}

/// Root interactive `view!` component for the standalone `nativeview-scroll-physics` showcase.
#[component]
pub fn ShowcaseApp() -> impl View {
    let initial_profile = ProfilePreset::Apple;
    let initial_snap = SnapPreset::Detent;
    let initial_snapshot =
        simulate_physics(initial_profile, initial_snap, 0.0, SimAction::FlingDown);

    let profile = LocalSignal::new(initial_profile);
    let snap = LocalSignal::new(initial_snap);
    let snapshot = LocalSignal::new(initial_snapshot);

    let select_profile = move |next: ProfilePreset| {
        profile.set(next);
        let cur = snapshot.peek();
        let next_snap = snap.peek();
        let next_snapshot = if cur.last_action == SimAction::Reset {
            SimulationSnapshot::idle(next, next_snap)
        } else {
            simulate_physics(next, next_snap, 0.0, cur.last_action)
        };
        snapshot.set(next_snapshot);
    };

    let select_snap = move |next: SnapPreset| {
        snap.set(next);
        let cur = snapshot.peek();
        let cur_profile = profile.peek();
        let next_snapshot = if cur.last_action == SimAction::Reset {
            SimulationSnapshot::idle(cur_profile, next)
        } else {
            simulate_physics(cur_profile, next, 0.0, cur.last_action)
        };
        snapshot.set(next_snapshot);
    };

    let run_action = move |action: SimAction| {
        let cur_profile = profile.peek();
        let cur_snap = snap.peek();
        let start_offset = match action {
            SimAction::Reset | SimAction::OverscrollPull => 0.0,
            SimAction::FlingDown | SimAction::FlingUp | SimAction::WheelStep => snapshot.peek().offset,
        };
        snapshot.set(simulate_physics(cur_profile, cur_snap, start_offset, action));
    };

    let profile_buttons: Vec<AnyView> = ProfilePreset::ALL
        .into_iter()
        .map(|item| {
            AnyView::new(view! {
                Button(
                    test_id: item.test_id(),
                    size: ButtonSize::Sm,
                    variant: move || if profile.get() == item { ButtonVariant::Primary } else { ButtonVariant::Secondary },
                    on_press: move |()| select_profile(item),
                ) { Text(item.label()) }
            })
        })
        .collect();

    let snap_buttons: Vec<AnyView> = SnapPreset::ALL
        .into_iter()
        .map(|item| {
            AnyView::new(view! {
                Button(
                    test_id: item.test_id(),
                    size: ButtonSize::Sm,
                    variant: move || if snap.get() == item { ButtonVariant::Primary } else { ButtonVariant::Secondary },
                    on_press: move |()| select_snap(item),
                ) { Text(item.label()) }
            })
        })
        .collect();

    let metric_tiles: Vec<AnyView> = vec![
        metric_tile(
            "Scroll Offset",
            "telemetry-offset",
            CYAN_ACCENT,
            move || format!("{:.1} pt", snapshot.get().offset),
            || format!("/ {MAX_OFFSET:.0} pt max"),
        ),
        metric_tile(
            "Overscroll Stretch",
            "telemetry-overscroll",
            ROSE_ACCENT,
            move || format!("{:.1} pt", snapshot.get().overscroll_stretch),
            move || format!("RB(160)={:.1} pt", snapshot.get().rubber_band_ref),
        ),
        metric_tile(
            "Snap Target",
            "telemetry-snap",
            AMBER_ACCENT,
            move || match snapshot.get().snap_target {
                Some(t) => format!("{t:.1} pt"),
                None => "Free".to_owned(),
            },
            move || format!("proj {:.1} pt", snapshot.get().projected_offset),
        ),
        metric_tile(
            "Settle Steps",
            "telemetry-steps",
            EMERALD_ACCENT,
            move || format!("{} frames", snapshot.get().steps_to_settle),
            move || format!("v0 {:+.0} pt/s", snapshot.get().launch_velocity),
        ),
    ];

    let velocity_bar_views: Vec<AnyView> = (0..TRAJECTORY_BARS)
        .map(|idx| {
            AnyView::new(view! {
                Node(
                    style: move || {
                        let s = snapshot.get();
                        let mag = s.velocity_bars[idx];
                        TypedStyle::new()
                            .flex_grow(1.0)
                            .height_px(4.0 + mag * 74.0)
                            .radius(4.0)
                            .bg(if mag > 0.01 { bar_color(&s) } else { TRACK_BG })
                    },
                ) {}
            })
        })
        .collect();

    let scroll_rows: Vec<AnyView> = (0..ROW_COUNT)
        .map(|idx| {
            let row_offset = idx as f32 * ROW_HEIGHT;
            let row_num = idx + 1;
            let near_detent = DETENT_STOPS
                .iter()
                .copied()
                .find(|&stop| active_row_index(stop) == idx);
            let tag = match near_detent {
                Some(stop) if (stop - row_offset).abs() < 1.0 => format!("{row_offset:.0} pt · detent"),
                Some(stop) => format!("{row_offset:.0} pt · ≈{stop:.0}"),
                None => format!("{row_offset:.0} pt"),
            };
            AnyView::new(view! {
                Node(
                    style: move || {
                        let active = active_row_index(snapshot.get().offset) == idx;
                        let bg = if active { ROW_ACTIVE_BG } else if idx % 2 == 0 { CHART_WELL_BG } else { TILE_BG };
                        TypedStyle::new()
                            .flex_row()
                            .align_items(FlexAlign::Center)
                            .justify_content(FlexJustify::SpaceBetween)
                            .width_pct(100.0)
                            .height_px(ROW_HEIGHT)
                            .flex_shrink(0.0)
                            .padding_xy(18.0, 8.0)
                            .border(1.0, if active { CYAN_ACCENT } else { TRACK_BG })
                            .bg(bg)
                    },
                ) {
                    Node(style: TypedStyle::new().flex_row().align_items(FlexAlign::Center).gap(8.0)) {
                        Text(format!("#{row_num:02}"), style: TypedStyle::new().font_size(12.0).font_weight(700).color(CYAN_ACCENT))
                        Text(format!("Scroll Row {row_num:02}"), style: move || TypedStyle::new().font_size(13.0).font_weight(600).color(use_theme().text.primary))
                    }
                    Text(tag.clone(), style: move || TypedStyle::new().font_size(11.0).color(use_theme().text.secondary))
                }
            })
        })
        .collect();

    let mut scroll_modifiers = ModifierList::new();
    scroll_modifiers.push(
        ScrollProps::new()
            .axes(ScrollAxes::Vertical)
            .overscroll_behavior_y(OverscrollBehavior::Contain),
    );
    scroll_modifiers.push(table_effect(
        move || (profile.get(), snap.get()),
        move |tx, node, &(cur_profile, cur_snap)| sync_scroll_physics_table(tx, node, cur_profile, cur_snap),
    ));

    let theme = ThemeConfig::new(Skin::Precision).resolve(Appearance::DARK);

    view! {
        ThemeProvider(theme: theme) {
            Node(
                test_id: "scroll-physics-showcase-root",
                style: move || {
                    let t = use_theme();
                    TypedStyle::new()
                        .flex_col()
                        .width_pct(100.0)
                        .height_pct(100.0)
                        .padding(20.0)
                        .gap(12.0)
                        .bg(t.surface.canvas)
                        .color(t.text.primary)
                },
            ) {
                // Header
                Node(style: TypedStyle::new().flex_row().align_items(FlexAlign::Center).justify_content(FlexJustify::SpaceBetween).gap(12.0)) {
                    Node(style: TypedStyle::new().flex_col().gap(3.0)) {
                        Text("nativeview-scroll-physics Showcase", style: move || TypedStyle::new().font_size(20.0).font_weight(700).color(use_theme().text.primary))
                        Text("PlatformScrollPhysics profiles, ComposedScrollBehavior solvers, DetentSnap, and nv.scroll_physics overrides", style: move || TypedStyle::new().font_size(12.0).color(use_theme().text.secondary))
                    }
                    Badge(
                        test_id: "mode-badge",
                        variant: BadgeVariant::Accent,
                        label: move || format!("{} · {}", profile.get().label(), snap.get().short_label()),
                    )
                }

                // Controls card
                Node(
                    style: move || {
                        let t = use_theme();
                        TypedStyle::new().flex_col().gap(8.0).padding(14.0).radius(12.0).bg(t.surface.raised).border(1.0, t.border.default)
                    },
                ) {
                    Node(style: TypedStyle::new().flex_row().align_items(FlexAlign::Center).flex_wrap(FlexWrap::Wrap).gap(6.0)) {
                        Text("Profile", style: row_label_style)
                        Node(style: TypedStyle::new().flex_row().flex_wrap(FlexWrap::Wrap).gap(6.0)) { {profile_buttons} }
                        Text(move || profile.get().summary(), style: move || TypedStyle::new().font_size(11.0).color(use_theme().text.secondary))
                    }
                    Node(style: TypedStyle::new().flex_row().align_items(FlexAlign::Center).flex_wrap(FlexWrap::Wrap).gap(6.0)) {
                        Text("Snap", style: row_label_style)
                        Node(style: TypedStyle::new().flex_row().flex_wrap(FlexWrap::Wrap).gap(6.0)) { {snap_buttons} }
                    }
                    Node(style: TypedStyle::new().flex_row().align_items(FlexAlign::Center).flex_wrap(FlexWrap::Wrap).gap(6.0)) {
                        Text("Simulate", style: row_label_style)
                        Button(test_id: "action-fling-down", size: ButtonSize::Sm, variant: ButtonVariant::Primary, on_press: move |()| run_action(SimAction::FlingDown)) { Text("Fling Down +1200") }
                        Button(test_id: "action-fling-up", size: ButtonSize::Sm, variant: ButtonVariant::Secondary, on_press: move |()| run_action(SimAction::FlingUp)) { Text("Fling Up -1200") }
                        Button(test_id: "action-overscroll", size: ButtonSize::Sm, variant: ButtonVariant::Outline, on_press: move |()| run_action(SimAction::OverscrollPull)) { Text("Overscroll Pull +160") }
                        Button(test_id: "action-wheel", size: ButtonSize::Sm, variant: ButtonVariant::Outline, on_press: move |()| run_action(SimAction::WheelStep)) { Text("Wheel +3L") }
                        Button(test_id: "action-reset", size: ButtonSize::Sm, variant: ButtonVariant::Secondary, on_press: move |()| run_action(SimAction::Reset)) { Text("Reset") }
                    }
                }

                // Main two-column stage
                Node(style: TypedStyle::new().flex_row().flex_grow(1.0).gap(14.0)) {
                    // Left column: Solver telemetry + trajectory bars
                    Node(
                        test_id: "telemetry-panel",
                        style: move || {
                            let t = use_theme();
                            TypedStyle::new().flex_col().flex_grow(1.0).gap(10.0).padding(14.0).radius(12.0).bg(t.surface.raised).border(1.0, t.border.default)
                        },
                    ) {
                        Node(style: TypedStyle::new().flex_row().align_items(FlexAlign::Center).justify_content(FlexJustify::SpaceBetween)) {
                            Text("Solver Telemetry & Velocity Trajectory", style: move || TypedStyle::new().font_size(14.0).font_weight(700).color(use_theme().text.primary))
                            Text(move || format!("Last: {}", snapshot.get().last_action.label()), test_id: "telemetry-action", style: move || TypedStyle::new().font_size(11.0).color(use_theme().text.secondary))
                        }

                        Node(style: TypedStyle::new().flex_row().gap(8.0)) { {metric_tiles} }

                        // Offset progress bar
                        Node(style: TypedStyle::new().flex_col().gap(4.0)) {
                            Node(style: TypedStyle::new().flex_row().justify_content(FlexJustify::SpaceBetween)) {
                                Text("Scroll Offset Progress (0..664 pt)", style: move || TypedStyle::new().font_size(11.0).color(use_theme().text.secondary))
                                Text(
                                    move || {
                                        let s = snapshot.get();
                                        let pct = (s.offset / MAX_OFFSET * 100.0).clamp(0.0, 100.0);
                                        format!("{pct:.0}% · active row #{:02}", active_row_index(s.offset) + 1)
                                    },
                                    style: move || TypedStyle::new().font_size(11.0).color(use_theme().text.secondary),
                                )
                            }
                            Node(style: TypedStyle::new().flex_row().width_pct(100.0).height_px(12.0).radius(6.0).bg(TRACK_BG)) {
                                Node(
                                    style: move || {
                                        let s = snapshot.get();
                                        let pct = if s.is_rubber_band_curve && s.overscroll_stretch > 0.1 {
                                            (s.overscroll_stretch / 100.0 * 100.0).clamp(4.0, 100.0)
                                        } else {
                                            (s.offset / MAX_OFFSET * 100.0).clamp(0.0, 100.0)
                                        };
                                        TypedStyle::new().width_pct(pct).height_px(12.0).radius(6.0).bg(bar_color(&s))
                                    },
                                ) {}
                            }
                        }

                        // Velocity trajectory bar chart
                        Node(
                            test_id: "velocity-chart",
                            style: TypedStyle::new().flex_col().gap(6.0).padding(10.0).radius(8.0).bg(CHART_WELL_BG).border(1.0, TRACK_BG),
                        ) {
                            Text(
                                move || {
                                    if snapshot.get().is_rubber_band_curve {
                                        "Spring Return Overscroll Curve (12 samples · 60 Hz)"
                                    } else {
                                        "Velocity Trajectory Bars (12 samples · PooledScrollPhysics::step)"
                                    }
                                },
                                style: move || TypedStyle::new().font_size(11.0).color(use_theme().text.secondary),
                            )
                            Node(style: TypedStyle::new().flex_row().align_items(FlexAlign::FlexEnd).width_pct(100.0).height_px(82.0).gap(6.0)) {
                                {velocity_bar_views}
                            }
                        }

                        Text(
                            move || format_profile_telemetry(profile.get()),
                            test_id: "telemetry-profile",
                            style: move || TypedStyle::new().font_size(11.0).color(use_theme().text.secondary),
                        )
                    }

                    // Right column: Live 12-row Scroll container with `nv.scroll_physics` override
                    Node(
                        style: move || {
                            let t = use_theme();
                            TypedStyle::new().flex_col().width_px(310.0).flex_shrink(0.0).gap(8.0).padding(14.0).radius(12.0).bg(t.surface.raised).border(1.0, t.border.default)
                        },
                    ) {
                        Node(style: TypedStyle::new().flex_row().align_items(FlexAlign::Center).justify_content(FlexJustify::SpaceBetween)) {
                            Text("Live Scroll Card", style: move || TypedStyle::new().font_size(14.0).font_weight(700).color(use_theme().text.primary))
                            Text("nv.scroll_physics", style: TypedStyle::new().font_size(11.0).font_weight(600).color(CYAN_ACCENT))
                        }
                        Text(
                            move || {
                                let (p, s) = (profile.get(), snap.get());
                                format!("boundary={:?} · snap={:?} · decel={:.3}", p.boundary_mode(), s.table_snap_mode(), p.deceleration_per_ms())
                            },
                            test_id: "override-meta",
                            style: move || TypedStyle::new().font_size(11.0).color(use_theme().text.secondary),
                        )
                        Node(
                            test_id: "showcase-scroll",
                            with: scroll_modifiers,
                            style: TypedStyle::new().flex_col().width_pct(100.0).height_px(VIEWPORT_HEIGHT).radius(8.0).bg(CHART_WELL_BG).border(1.0, TRACK_BG),
                        ) { {scroll_rows} }
                        Text(
                            format!("{ROW_COUNT} rows × {ROW_HEIGHT:.0} pt = {:.0} pt · viewport {VIEWPORT_HEIGHT:.0} pt · max {MAX_OFFSET:.0} pt", ROW_COUNT as f32 * ROW_HEIGHT),
                            test_id: "scroll-hint",
                            style: move || TypedStyle::new().font_size(11.0).color(use_theme().text.secondary),
                        )
                        Node(
                            style: TypedStyle::new()
                                .flex_col()
                                .gap(4.0)
                                .padding(10.0)
                                .radius(8.0)
                                .bg(TILE_BG)
                                .border(1.0, TRACK_BG),
                        ) {
                            Text(
                                "Snap & Override Policy",
                                style: move || TypedStyle::new().font_size(11.0).font_weight(600).color(use_theme().text.primary),
                            )
                            Text(
                                move || format!("Active stop: {} · row #{:02}", snap.get().label(), active_row_index(snapshot.get().offset) + 1),
                                style: move || TypedStyle::new().font_size(11.0).color(use_theme().text.secondary),
                            )
                            Text(
                                "Wheel or drag inside the list to drive live PlatformScrollPhysics.",
                                style: move || TypedStyle::new().font_size(10.0).color(use_theme().text.secondary),
                            )
                        }
                    }
                }
            }
        }
    }
}
