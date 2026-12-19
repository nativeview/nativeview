//! Interactive Display Cutout readout & Island Toast showcase card inside Kitchen Sink's
//! Overlays & Feedback section.
//!
//! Displays live OS hardware cutout geometry (`use_window_display_cutout`,
//! `use_window_safe_area_insets`), provides a simulated cutout switcher (Live OS / Dynamic Island /
//! iPhone Notch / MacBook Notch / Android Punch-Hole / None) with an accurate simulated hardware
//! silhouette overlay, and exercises Info, Success, Error (`aria-live="assertive"`), Action button,
//! rapid mid-flight spring retargeting, Liquid Glass (`ToastSurface::Glass`), swipe-up / tap
//! dismiss, and `ReducedMotion` cross-fade.

use nativeview_abi::{ColorRgba, DisplayCutout, FlexAlign, FlexJustify};
use nativeview_interop::traits::{use_trait, ContainerSize, ReducedMotion};
use nativeview_reactive::LocalSignal;
use nativeview_style::TypedStyle;
use nativeview_tables::tables::{FlexWrap, Position};
use nativeview_ui::{
    use_display_cutout, use_toast, use_window_display_cutout, use_window_safe_area_insets, Badge,
    BadgeVariant, Button, ButtonSize, ButtonVariant, IslandToastViewport, Layer, ToastOptions,
    ToastProvider, ToastSurface, ToastVariant,
};
use nativeview_view::{component, view, Prop, Show, TraitValueScope, View};

use crate::i18n_copy::copy;
use crate::sections::{tv_focus_group, DemoStage};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
enum CutoutSimMode {
    #[default]
    LiveOs,
    DynamicIsland,
    IphoneNotch,
    MacbookNotch,
    PunchHole,
    None,
}

impl CutoutSimMode {
    const fn label(self) -> &'static str {
        match self {
            Self::LiveOs => "Live OS",
            Self::DynamicIsland => "Dynamic Island",
            Self::IphoneNotch => "iPhone Notch",
            Self::MacbookNotch => "MacBook Notch",
            Self::PunchHole => "Punch-Hole",
            Self::None => "None",
        }
    }

    fn resolve(self, live: DisplayCutout, viewport_width: f32) -> DisplayCutout {
        match self {
            Self::LiveOs => live,
            Self::DynamicIsland => DisplayCutout::dynamic_island(viewport_width).as_simulated(),
            Self::IphoneNotch => DisplayCutout::iphone_notch(viewport_width).as_simulated(),
            Self::MacbookNotch => DisplayCutout::macbook_notch(viewport_width).as_simulated(),
            Self::PunchHole => DisplayCutout::android_punch_hole(viewport_width).as_simulated(),
            Self::None => DisplayCutout::NONE.as_simulated(),
        }
    }
}

fn format_cutout_summary(cutout: DisplayCutout) -> String {
    if let Some(r) = cutout.rects().first() {
        format!(
            "{} · ({:.0}, {:.0}) {:.0}×{:.0}pt r={:.1} · safe=({:.0},{:.0},{:.0},{:.0})",
            cutout.kind.label(),
            r.x,
            r.y,
            r.width,
            r.height,
            r.corner_radius,
            cutout.safe_top,
            cutout.safe_right,
            cutout.safe_bottom,
            cutout.safe_left,
        )
    } else {
        format!(
            "{} · 0 rects · safe=({:.0},{:.0},{:.0},{:.0})",
            cutout.kind.label(),
            cutout.safe_top,
            cutout.safe_right,
            cutout.safe_bottom,
            cutout.safe_left,
        )
    }
}

#[component]
pub fn IslandToastShowcaseCard(pseudo: Prop<bool>) -> impl View {
    let pseudo = pseudo.into_copy();
    let sim_mode = LocalSignal::new(CutoutSimMode::LiveOs);
    let glass_mode = LocalSignal::new(false);
    let local_reduced_motion = LocalSignal::new(false);
    let action_hits = LocalSignal::new(0u32);

    let effective_cutout = move || {
        let live = use_window_display_cutout();
        let vw = use_trait::<ContainerSize>().width;
        let vw = if vw > 0.0 { vw } else { 393.0 };
        sim_mode.get().resolve(live, vw)
    };
    let effective_reduced = move || use_trait::<ReducedMotion>() || local_reduced_motion.get();

    TraitValueScope::<DisplayCutout, _>::new(
        effective_cutout,
        TraitValueScope::<ReducedMotion, _>::new(
            effective_reduced,
            ToastProvider::builder()
                .max_visible(4)
                .render_viewport(false)
                .children(nativeview_view::AnyView::new(
                    IslandToastShowcaseInner::builder()
                        .pseudo(pseudo)
                        .sim_mode(sim_mode)
                        .glass_mode(glass_mode)
                        .local_reduced_motion(local_reduced_motion)
                        .action_hits(action_hits)
                        .build(),
                ))
                .build(),
        ),
    )
}

#[component]
fn IslandToastShowcaseInner(
    pseudo: Prop<bool>,
    sim_mode: LocalSignal<CutoutSimMode>,
    glass_mode: LocalSignal<bool>,
    local_reduced_motion: LocalSignal<bool>,
    action_hits: LocalSignal<u32>,
) -> impl View {
    let pseudo = pseudo.into_copy();
    let toast = use_toast();

    let surface_prop = move || {
        if glass_mode.get() {
            ToastSurface::Glass
        } else {
            ToastSurface::Auto
        }
    };

    // Simulated hardware silhouette so desktop/web previews visually show the pill/notch/punch-hole
    // the Island Toast morphs out of or avoids.
    let sim_cutout_overlay = Show::new(
        move || {
            let c = use_display_cutout();
            c.is_simulated() && !c.rects().is_empty()
        },
        move || {
            view! {
                Node(
                    test_id: "ks-simulated-cutout-silhouette",
                    style: move || {
                        let c = use_display_cutout();
                        if let Some(r) = c.rects().first() {
                            TypedStyle::new()
                                .position(Position::Fixed)
                                .inset_left_px(r.x)
                                .inset_top_px(r.y)
                                .width_px(r.width)
                                .height_px(r.height)
                                .border_radius(r.corner_radius)
                                .bg(ColorRgba::rgba(8, 8, 12, 245))
                                .border(1.0, ColorRgba::rgba(255, 255, 255, 36))
                                .z_index(Layer::Toast.z() - 1)
                        } else {
                            TypedStyle::new()
                        }
                    },
                )
            }
        },
    );

    view! {
        Node(style: TypedStyle::new().width_pct(100.0).flex_col()) {
            DemoStage(
                test_id: "ks-island-toasts-card",
                title: move || Some(copy("Display Cutout & Island Toasts", pseudo.get())),
            ) {
                // Live hardware + active cutout telemetry row
                Node(
                    style: TypedStyle::new()
                        .flex_row()
                        .flex_wrap(FlexWrap::Wrap)
                        .align_items(FlexAlign::Center)
                        .justify_content(FlexJustify::SpaceBetween)
                        .gap(8.0),
                ) {
                    Node(style: TypedStyle::new().flex_col().gap(3.0)) {
                        Text(
                            move || format!("OS Hardware: {}", format_cutout_summary(use_window_display_cutout())),
                            test_id: "ks-cutout-os-readout",
                            class: "text-xs font-medium text-foreground",
                        )
                        Text(
                            move || {
                                let sa = use_window_safe_area_insets();
                                format!(
                                    "Active Target: {} · Window SafeArea=({:.0},{:.0},{:.0},{:.0})",
                                    format_cutout_summary(use_display_cutout()),
                                    sa.top,
                                    sa.right,
                                    sa.bottom,
                                    sa.left,
                                )
                            },
                            test_id: "ks-cutout-active-readout",
                            class: "text-xs text-muted-foreground",
                        )
                    }
                    Node(style: TypedStyle::new().flex_row().flex_wrap(FlexWrap::Wrap).gap(6.0)) {
                        Badge(
                            test_id: "ks-island-active-count",
                            label: move || format!("Island Queue: {}", toast.len()),
                            variant: BadgeVariant::Accent,
                        )
                        Badge(
                            test_id: "ks-island-action-hits",
                            label: move || format!("Action Hits: {}", action_hits.get()),
                            variant: BadgeVariant::Neutral,
                        )
                    }
                }

                // Simulated cutout switcher
                Node(
                    with: tv_focus_group("ks-cutout-switcher"),
                    style: TypedStyle::new().flex_row().flex_wrap(FlexWrap::Wrap).gap(6.0),
                ) {
                    Button(
                        test_id: "ks-cutout-mode-live",
                        variant: move || if sim_mode.get() == CutoutSimMode::LiveOs { ButtonVariant::Primary } else { ButtonVariant::Outline },
                        size: ButtonSize::Sm,
                        on_press: move |()| sim_mode.set(CutoutSimMode::LiveOs),
                    ) { Text(CutoutSimMode::LiveOs.label()) }
                    Button(
                        test_id: "ks-cutout-mode-dynamic-island",
                        variant: move || if sim_mode.get() == CutoutSimMode::DynamicIsland { ButtonVariant::Primary } else { ButtonVariant::Outline },
                        size: ButtonSize::Sm,
                        on_press: move |()| sim_mode.set(CutoutSimMode::DynamicIsland),
                    ) { Text(CutoutSimMode::DynamicIsland.label()) }
                    Button(
                        test_id: "ks-cutout-mode-iphone-notch",
                        variant: move || if sim_mode.get() == CutoutSimMode::IphoneNotch { ButtonVariant::Primary } else { ButtonVariant::Outline },
                        size: ButtonSize::Sm,
                        on_press: move |()| sim_mode.set(CutoutSimMode::IphoneNotch),
                    ) { Text(CutoutSimMode::IphoneNotch.label()) }
                    Button(
                        test_id: "ks-cutout-mode-macbook-notch",
                        variant: move || if sim_mode.get() == CutoutSimMode::MacbookNotch { ButtonVariant::Primary } else { ButtonVariant::Outline },
                        size: ButtonSize::Sm,
                        on_press: move |()| sim_mode.set(CutoutSimMode::MacbookNotch),
                    ) { Text(CutoutSimMode::MacbookNotch.label()) }
                    Button(
                        test_id: "ks-cutout-mode-punch-hole",
                        variant: move || if sim_mode.get() == CutoutSimMode::PunchHole { ButtonVariant::Primary } else { ButtonVariant::Outline },
                        size: ButtonSize::Sm,
                        on_press: move |()| sim_mode.set(CutoutSimMode::PunchHole),
                    ) { Text(CutoutSimMode::PunchHole.label()) }
                    Button(
                        test_id: "ks-cutout-mode-none",
                        variant: move || if sim_mode.get() == CutoutSimMode::None { ButtonVariant::Primary } else { ButtonVariant::Outline },
                        size: ButtonSize::Sm,
                        on_press: move |()| sim_mode.set(CutoutSimMode::None),
                    ) { Text(CutoutSimMode::None.label()) }
                }

                // Island Toast triggers
                Node(
                    with: tv_focus_group("ks-island-toast-triggers"),
                    style: TypedStyle::new().flex_row().flex_wrap(FlexWrap::Wrap).gap(8.0),
                ) {
                    Button(
                        test_id: "ks-island-toast-info",
                        variant: ButtonVariant::Secondary,
                        size: ButtonSize::Sm,
                        on_press: move |()| {
                            toast.push(
                                ToastOptions::new("AirDrop Connected")
                                    .with_description("Receiving 2 assets at 120 MB/s.")
                                    .with_variant(ToastVariant::Info)
                                    .with_surface(surface_prop()),
                            );
                        },
                    ) { Text("Island Info") }

                    Button(
                        test_id: "ks-island-toast-success",
                        variant: ButtonVariant::Primary,
                        size: ButtonSize::Sm,
                        on_press: move |()| {
                            toast.push(
                                ToastOptions::new("Synced to Device")
                                    .with_description("Cutout-anchored spring settled cleanly.")
                                    .with_variant(ToastVariant::Success)
                                    .with_surface(surface_prop()),
                            );
                        },
                    ) { Text("Island Success") }

                    Button(
                        test_id: "ks-island-toast-error",
                        variant: ButtonVariant::Destructive,
                        size: ButtonSize::Sm,
                        on_press: move |()| {
                            toast.push(
                                ToastOptions::new("Camera Permission Denied")
                                    .with_description("Enable access in Settings to scan.")
                                    .with_variant(ToastVariant::Danger)
                                    .with_surface(surface_prop()),
                            );
                        },
                    ) { Text("Island Error") }

                    Button(
                        test_id: "ks-island-toast-action",
                        variant: ButtonVariant::Outline,
                        size: ButtonSize::Sm,
                        on_press: move |()| {
                            toast.push(
                                ToastOptions::new("Message Archived")
                                    .with_description("Moved thread out of inbox.")
                                    .with_variant(ToastVariant::Info)
                                    .with_surface(surface_prop())
                                    .with_action("Undo", move |()| {
                                        action_hits.with_mut(|n| *n += 1);
                                    }),
                            );
                        },
                    ) { Text("With Action") }

                    Button(
                        test_id: "ks-island-toast-retarget",
                        variant: ButtonVariant::Secondary,
                        size: ButtonSize::Sm,
                        on_press: move |()| {
                            let surf = surface_prop();
                            toast.push(
                                ToastOptions::new("Uploading Snapshot…")
                                    .with_variant(ToastVariant::Info)
                                    .with_surface(surf),
                            );
                            toast.push_after_ms(
                                140,
                                ToastOptions::new("Upload Complete")
                                    .with_description("Mid-flight spring retargeted smoothly.")
                                    .with_variant(ToastVariant::Success)
                                    .with_surface(surf),
                            );
                        },
                    ) { Text("Rapid Retarget") }

                    Button(
                        test_id: "ks-island-toast-glass",
                        variant: move || if glass_mode.get() { ButtonVariant::Primary } else { ButtonVariant::Outline },
                        size: ButtonSize::Sm,
                        on_press: move |()| glass_mode.with_mut(|g| *g = !*g),
                    ) {
                        Text(move || if glass_mode.get() { "Glass: ON" } else { "Glass: OFF" })
                    }

                    Button(
                        test_id: "ks-island-toast-reduced-motion",
                        variant: move || if local_reduced_motion.get() { ButtonVariant::Primary } else { ButtonVariant::Outline },
                        size: ButtonSize::Sm,
                        on_press: move |()| local_reduced_motion.with_mut(|r| *r = !*r),
                    ) {
                        Text(move || if local_reduced_motion.get() { "Reduced Motion: ON" } else { "Reduced Motion: OFF" })
                    }

                    Button(
                        test_id: "ks-island-toast-clear",
                        variant: ButtonVariant::Ghost,
                        size: ButtonSize::Sm,
                        on_press: move |()| toast.clear(),
                    ) { Text("Dismiss Island") }
                }

                Text(
                    "Swipe up or tap the island capsule to dismiss; hover or hold to pause auto-dismiss.",
                    class: "text-xs text-muted-foreground",
                )
            }

            {sim_cutout_overlay}

            IslandToastViewport(
                test_id: "ks-island-toast-viewport",
                surface: surface_prop,
            )
        }
    }
}
