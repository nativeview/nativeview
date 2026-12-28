//! Interactive `view!` showcase UI exercising `nativeview-gpu-canvas` across Skia desktop
//! (`GpuSurfaceSkiaSystem` + `GpuCanvasRenderer`) and Web/WASM (`CanvasWebSystem`).

use std::cell::RefCell;
use std::rc::Rc;

use nativeview_abi::{ColorRgba, FlexAlign, FlexJustify};
use nativeview_reactive::{LocalSignal, Memo};
use nativeview_style::TypedStyle;
use nativeview_tables::tables::FlexWrap;
use nativeview_ui::{
    Skin, Appearance, Badge, BadgeVariant, Button, ButtonSize, ButtonVariant, ThemeConfig,
    ThemeProvider, use_theme,
};
use nativeview_view::{AnyView, AriaProps, View, component, view};

#[cfg(not(target_arch = "wasm32"))]
use nativeview_gpu_canvas_skia::GpuSurface;
#[cfg(not(target_arch = "wasm32"))]
use nativeview_view::table_effect;

#[cfg(all(target_arch = "wasm32", feature = "web"))]
use nativeview_canvas::{Canvas, DrawList};
#[cfg(all(target_arch = "wasm32", feature = "web"))]
use nativeview_view::{For, table_effect};

#[cfg(not(target_arch = "wasm32"))]
use crate::raster::{
    DesktopRenderMetrics, allocate_surface_id, publish_showcase_frame, unregister_surface,
};
#[cfg(all(target_arch = "wasm32", feature = "web"))]
use crate::state::PlacedLabelView;
use crate::state::{SceneController, ScenePreset, SceneTelemetry, VIEWPORT_HEIGHT, VIEWPORT_WIDTH};
#[cfg(all(target_arch = "wasm32", feature = "web"))]
use crate::web::project_scene_to_draw_list;

#[cfg(not(target_arch = "wasm32"))]
#[derive(Clone, Debug, PartialEq)]
struct FrameSnapshot {
    telemetry: SceneTelemetry,
    desktop: DesktopRenderMetrics,
}

#[cfg(all(target_arch = "wasm32", feature = "web"))]
#[derive(Clone, Debug, PartialEq)]
struct FrameSnapshot {
    telemetry: SceneTelemetry,
    draw_list: DrawList,
    labels: Vec<PlacedLabelView>,
    generation: u32,
}

#[cfg(all(target_arch = "wasm32", not(feature = "web")))]
#[derive(Clone, Debug, PartialEq)]
struct FrameSnapshot {
    telemetry: SceneTelemetry,
}

/// Root interactive `view!` component for the standalone GPU canvas showcase.
#[component]
pub fn ShowcaseApp() -> impl View {
    let controller = Rc::new(RefCell::new(SceneController::new()));
    let rev = LocalSignal::new(0u64);
    #[cfg(not(target_arch = "wasm32"))]
    let surface_id = {
        let id = allocate_surface_id();
        nativeview_reactive::on_cleanup(move || {
            let _ = unregister_surface(id);
        });
        id
    };

    let frame_memo = {
        let ctrl = Rc::clone(&controller);
        Memo::new(move || {
            let current_rev = rev.get();

            #[cfg(not(target_arch = "wasm32"))]
            {
                let _ = current_rev;
                let mut c = ctrl.borrow_mut();
                let desktop = publish_showcase_frame(surface_id, &mut c);
                let telemetry = c.telemetry();
                FrameSnapshot { telemetry, desktop }
            }

            #[cfg(all(target_arch = "wasm32", feature = "web"))]
            {
                let c = ctrl.borrow();
                let telemetry = c.telemetry();
                let draw_list = project_scene_to_draw_list(&c);
                let labels = c.placed_label_views();
                FrameSnapshot {
                    telemetry,
                    draw_list,
                    labels,
                    generation: (current_rev as u32).wrapping_add(1).max(1),
                }
            }

            #[cfg(all(target_arch = "wasm32", not(feature = "web")))]
            {
                let _ = current_rev;
                let c = ctrl.borrow();
                FrameSnapshot {
                    telemetry: c.telemetry(),
                }
            }
        })
    };

    let preset_buttons: Vec<AnyView> = ScenePreset::ALL
        .into_iter()
        .map(|item| {
            let ctrl = Rc::clone(&controller);
            AnyView::new(view! {
                Button(
                    test_id: item.test_id(),
                    size: ButtonSize::Sm,
                    variant: move || {
                        if frame_memo.with(|f| f.telemetry.preset) == item {
                            ButtonVariant::Primary
                        } else {
                            ButtonVariant::Secondary
                        }
                    },
                    on_press: move |()| {
                        ctrl.borrow_mut().load_preset(item);
                        rev.set(rev.peek().wrapping_add(1));
                    },
                ) {
                    Text(item.label())
                }
            })
        })
        .collect();

    let ctrl_pick_center = Rc::clone(&controller);
    let ctrl_pick_probe = Rc::clone(&controller);
    let ctrl_zoom_in = Rc::clone(&controller);
    let ctrl_zoom_out = Rc::clone(&controller);
    let ctrl_pan_left = Rc::clone(&controller);
    let ctrl_pan_right = Rc::clone(&controller);
    let ctrl_pan_up = Rc::clone(&controller);
    let ctrl_pan_down = Rc::clone(&controller);
    let ctrl_reset = Rc::clone(&controller);

    #[cfg(not(target_arch = "wasm32"))]
    let viewport_node = {
        let gpu_mod = table_effect(
            move || frame_memo.with(|f| f.desktop.frame_rev),
            move |tx, node, frame_rev| {
                tx.edit::<GpuSurface>(node)
                    .surface_id(nativeview_gpu_canvas::GpuSurfaceId(surface_id))
                    .frame_rev(*frame_rev);
            },
        );
        view! {
            Node(
                test_id: "showcase-viewport",
                aria: AriaProps::new().label("Retained 2D GPU canvas viewport"),
                with: gpu_mod,
                style: TypedStyle::new()
                    .width_px(VIEWPORT_WIDTH)
                    .height_px(VIEWPORT_HEIGHT),
            )
        }
    };

    #[cfg(all(target_arch = "wasm32", feature = "web"))]
    let viewport_node = {
        let canvas_mod = table_effect(
            move || frame_memo.with(|f| (f.draw_list.clone(), f.generation)),
            |tx, node, (draw_list, generation)| {
                tx.edit::<Canvas>(node)
                    .draw_list_ephemeral(draw_list)
                    .generation(*generation);
            },
        );
        let label_overlays = For::new(
            move || frame_memo.with(|f| f.labels.clone()),
            |item| item.key.clone(),
            move |item| {
                view! {
                    Node(
                        style: move || {
                            let l = item.get();
                            let border = if l.priority >= 280 {
                                ColorRgba::rgba(148, 163, 184, 160)
                            } else {
                                ColorRgba::rgba(71, 85, 105, 130)
                            };
                            TypedStyle::new()
                                .position_absolute()
                                .inset_left_px(l.x)
                                .inset_top_px(l.y)
                                .padding_xy(4.0, 1.0)
                                .radius(3.0)
                                .bg(ColorRgba::rgba(11, 17, 32, 210))
                                .border(1.0, border)
                        },
                    ) {
                        Text(
                            move || item.get().text,
                            style: move || {
                                let l = item.get();
                                let weight = if l.priority >= 280 { 700 } else { 500 };
                                TypedStyle::new()
                                    .font_size(l.font_size_px.clamp(9.0, 12.5))
                                    .font_weight(weight)
                                    .color(ColorRgba::rgba(
                                        (l.color[0] * 255.0) as u8,
                                        (l.color[1] * 255.0) as u8,
                                        (l.color[2] * 255.0) as u8,
                                        255,
                                    ))
                            },
                        )
                    }
                }
            },
        );
        view! {
            Node(
                style: TypedStyle::new()
                    .position_relative()
                    .width_px(VIEWPORT_WIDTH)
                    .height_px(VIEWPORT_HEIGHT),
            ) {
                Node(
                    test_id: "showcase-viewport",
                    aria: AriaProps::new().label("Retained 2D GPU canvas viewport"),
                    with: canvas_mod,
                    style: TypedStyle::new()
                        .width_px(VIEWPORT_WIDTH)
                        .height_px(VIEWPORT_HEIGHT),
                )
                Node(
                    test_id: "showcase-label-layer",
                    style: TypedStyle::new()
                        .position_absolute()
                        .inset_left_px(0.0)
                        .inset_top_px(0.0)
                        .width_px(VIEWPORT_WIDTH)
                        .height_px(VIEWPORT_HEIGHT)
                        .overflow_clip(),
                ) {
                    {label_overlays}
                }
            }
        }
    };

    #[cfg(all(target_arch = "wasm32", not(feature = "web")))]
    let viewport_node = view! {
        Node(
            test_id: "showcase-viewport",
            style: TypedStyle::new()
                .width_px(VIEWPORT_WIDTH)
                .height_px(VIEWPORT_HEIGHT),
        )
    };

    let theme = ThemeConfig::new(Skin::Precision).resolve(Appearance::DARK);

    view! {
        ThemeProvider(theme: theme) {
            Node(
                test_id: "showcase-root",
                style: move || {
                    let theme = use_theme();
                    TypedStyle::col()
                        .width_pct(100.0)
                        .height_pct(100.0)
                        .padding(16.0)
                        .gap(10.0)
                        .bg(theme.surface.base)
                },
            ) {
                // Header + live telemetry badges
                Node(
                    style: TypedStyle::row()
                        .width_pct(100.0)
                        .justify(FlexJustify::SpaceBetween)
                        .align(FlexAlign::Center)
                        .flex_wrap(FlexWrap::Wrap)
                        .gap(8.0),
                ) {
                    Node(style: TypedStyle::col().gap(2.0)) {
                        Text(
                            "NativeView GPU Canvas Showcase",
                            test_id: "showcase-title",
                            style: move || {
                                let theme = use_theme();
                                TypedStyle::new()
                                    .font_size(18.0)
                                    .font_weight(700)
                                    .color(theme.text.primary)
                            },
                        )
                        Text(
                            move || frame_memo.with(|f| f.telemetry.preset.description()),
                            test_id: "preset-description",
                            style: move || {
                                let theme = use_theme();
                                TypedStyle::new()
                                    .font_size(11.5)
                                    .color(theme.text.tertiary)
                            },
                        )
                    }
                    Node(
                        test_id: "telemetry-bar",
                        style: TypedStyle::row()
                            .flex_wrap(FlexWrap::Wrap)
                            .align(FlexAlign::Center)
                            .gap(6.0),
                    ) {
                        Badge(
                            test_id: "badge-prims",
                            variant: BadgeVariant::Accent,
                            label: move || {
                                frame_memo.with(|f| {
                                    let t = &f.telemetry;
                                    format!(
                                        "Prims: {} ({}C {}R {}E)",
                                        t.total_primitives, t.circles, t.rects, t.edges
                                    )
                                })
                            },
                        )
                        Badge(
                            test_id: "badge-visible",
                            variant: BadgeVariant::Success,
                            label: move || {
                                frame_memo.with(|f| {
                                    let t = &f.telemetry;
                                    format!("Visible: {}/{}", t.visible_total(), t.total_primitives)
                                })
                            },
                        )
                        Badge(
                            test_id: "badge-geo-gen",
                            variant: BadgeVariant::Neutral,
                            label: move || {
                                frame_memo.with(|f| {
                                    format!("GeoGen: {}", f.telemetry.geometry_generation)
                                })
                            },
                        )
                    }
                }

                // Row 1: Scene preset switcher (left) + SpatialGrid2D picking (right)
                Node(
                    style: TypedStyle::row()
                        .width_pct(100.0)
                        .justify(FlexJustify::SpaceBetween)
                        .align(FlexAlign::Center)
                        .flex_wrap(FlexWrap::Wrap)
                        .gap(8.0),
                ) {
                    Node(style: TypedStyle::row().flex_wrap(FlexWrap::Wrap).gap(6.0)) {
                        {preset_buttons}
                    }
                    Node(
                        style: TypedStyle::row()
                            .flex_wrap(FlexWrap::Wrap)
                            .align(FlexAlign::Center)
                            .gap(6.0),
                    ) {
                        Button(
                            test_id: "pick-center-btn",
                            size: ButtonSize::Sm,
                            variant: ButtonVariant::Outline,
                            on_press: move |()| {
                                let _ = ctrl_pick_center.borrow_mut().pick_center();
                                rev.set(rev.peek().wrapping_add(1));
                            },
                        ) {
                            Text("Pick Center")
                        }
                        Button(
                            test_id: "pick-probe-btn",
                            size: ButtonSize::Sm,
                            variant: ButtonVariant::Outline,
                            on_press: move |()| {
                                let _ = ctrl_pick_probe.borrow_mut().pick_next_probe();
                                rev.set(rev.peek().wrapping_add(1));
                            },
                        ) {
                            Text("Pick Probe")
                        }
                        Badge(
                            test_id: "badge-picked",
                            variant: BadgeVariant::Neutral,
                            label: move || {
                                frame_memo.with(|f| match &f.telemetry.picked {
                                    Some(p) => {
                                        format!("Pick: {} #{} ({})", p.kind_label(), p.id.0, p.name)
                                    }
                                    None => "Pick: none".to_owned(),
                                })
                            },
                        )
                    }
                }

                // Row 2: O(1) Camera2D pan/zoom/reset controls (left) + zoom & label badge (right)
                Node(
                    style: TypedStyle::row()
                        .width_pct(100.0)
                        .justify(FlexJustify::SpaceBetween)
                        .align(FlexAlign::Center)
                        .flex_wrap(FlexWrap::Wrap)
                        .gap(8.0),
                ) {
                    Node(style: TypedStyle::row().flex_wrap(FlexWrap::Wrap).gap(6.0)) {
                        Button(
                            test_id: "zoom-in-btn",
                            size: ButtonSize::Sm,
                            variant: ButtonVariant::Secondary,
                            on_press: move |()| {
                                ctrl_zoom_in.borrow_mut().zoom_center(1.35);
                                rev.set(rev.peek().wrapping_add(1));
                            },
                        ) {
                            Text("Zoom +")
                        }
                        Button(
                            test_id: "zoom-out-btn",
                            size: ButtonSize::Sm,
                            variant: ButtonVariant::Secondary,
                            on_press: move |()| {
                                ctrl_zoom_out.borrow_mut().zoom_center(1.0 / 1.35);
                                rev.set(rev.peek().wrapping_add(1));
                            },
                        ) {
                            Text("Zoom -")
                        }
                        Button(
                            test_id: "pan-left-btn",
                            size: ButtonSize::Sm,
                            variant: ButtonVariant::Outline,
                            on_press: move |()| {
                                ctrl_pan_left.borrow_mut().pan_screen([64.0, 0.0]);
                                rev.set(rev.peek().wrapping_add(1));
                            },
                        ) {
                            Text("Pan Left")
                        }
                        Button(
                            test_id: "pan-right-btn",
                            size: ButtonSize::Sm,
                            variant: ButtonVariant::Outline,
                            on_press: move |()| {
                                ctrl_pan_right.borrow_mut().pan_screen([-64.0, 0.0]);
                                rev.set(rev.peek().wrapping_add(1));
                            },
                        ) {
                            Text("Pan Right")
                        }
                        Button(
                            test_id: "pan-up-btn",
                            size: ButtonSize::Sm,
                            variant: ButtonVariant::Outline,
                            on_press: move |()| {
                                ctrl_pan_up.borrow_mut().pan_screen([0.0, 48.0]);
                                rev.set(rev.peek().wrapping_add(1));
                            },
                        ) {
                            Text("Pan Up")
                        }
                        Button(
                            test_id: "pan-down-btn",
                            size: ButtonSize::Sm,
                            variant: ButtonVariant::Outline,
                            on_press: move |()| {
                                ctrl_pan_down.borrow_mut().pan_screen([0.0, -48.0]);
                                rev.set(rev.peek().wrapping_add(1));
                            },
                        ) {
                            Text("Pan Down")
                        }
                        Button(
                            test_id: "reset-camera-btn",
                            size: ButtonSize::Sm,
                            variant: ButtonVariant::Outline,
                            on_press: move |()| {
                                ctrl_reset.borrow_mut().reset_camera();
                                rev.set(rev.peek().wrapping_add(1));
                            },
                        ) {
                            Text("Reset Cam")
                        }
                    }
                    Badge(
                        test_id: "badge-cam",
                        variant: BadgeVariant::Accent,
                        label: move || {
                            frame_memo.with(|f| {
                                let t = &f.telemetry;
                                format!(
                                    "Zoom: {:.2}x · Labels: {}/{}",
                                    t.zoom, t.placed_labels, t.total_labels
                                )
                            })
                        },
                    )
                }

                // Framed GPU canvas viewport
                Node(
                    test_id: "showcase-viewport-frame",
                    style: move || {
                        let theme = use_theme();
                        TypedStyle::new()
                            .position_relative()
                            .width_px(VIEWPORT_WIDTH + 10.0)
                            .height_px(VIEWPORT_HEIGHT + 10.0)
                            .padding(4.0)
                            .radius(10.0)
                            .border(1.0, theme.border.default)
                            .bg(ColorRgba::rgb(11, 17, 32))
                            .overflow_clip()
                    },
                ) {
                    {viewport_node}
                }

                // Bottom status strip: Camera / LOD / GlyphAtlas / Digest telemetry
                Node(
                    test_id: "status-strip",
                    style: TypedStyle::row()
                        .width_pct(100.0)
                        .justify(FlexJustify::SpaceBetween)
                        .align(FlexAlign::Center)
                        .flex_wrap(FlexWrap::Wrap)
                        .gap(8.0),
                ) {
                    Text(
                        move || {
                            frame_memo.with(|f| {
                                let t = &f.telemetry;
                                let lod_lbl = if t.lod_labels_active { "on" } else { "priority-only" };
                                #[cfg(not(target_arch = "wasm32"))]
                                {
                                    format!(
                                        "Backend: {} · CamGen: {} · LOD labels: {} · Atlas: {} glyphs · GPU geo uploads: {}/{}",
                                        f.desktop.renderer_kind,
                                        t.camera_generation,
                                        lod_lbl,
                                        t.atlas_glyphs,
                                        f.desktop.geometry_uploads,
                                        f.desktop.frames_rendered,
                                    )
                                }
                                #[cfg(target_arch = "wasm32")]
                                {
                                    format!(
                                        "CamGen: {} · Pan: ({:.0}, {:.0}) · LOD labels: {} · Atlas: {} glyphs · Digest: {:016x}",
                                        t.camera_generation,
                                        t.pan[0],
                                        t.pan[1],
                                        lod_lbl,
                                        t.atlas_glyphs,
                                        t.geometry_digest,
                                    )
                                }
                            })
                        },
                        test_id: "lod-summary",
                        style: move || {
                            let theme = use_theme();
                            TypedStyle::new()
                                .font_size(11.0)
                                .color(theme.text.secondary)
                        },
                    )
                    Text(
                        move || {
                            frame_memo.with(|f| match &f.telemetry.picked {
                                Some(p) => format!(
                                    "SpatialGrid2D: {} PrimitiveId({}) d={:.2}",
                                    p.kind_label(),
                                    p.id.0,
                                    p.distance,
                                ),
                                None => format!(
                                    "SpatialGrid2D: {} indexed · Digest {:08x}",
                                    f.telemetry.total_primitives,
                                    (f.telemetry.geometry_digest & 0xFFFF_FFFF) as u32,
                                ),
                            })
                        },
                        test_id: "pick-detail",
                        style: move || {
                            let has_pick = frame_memo.with(|f| f.telemetry.picked.is_some());
                            let col = if has_pick {
                                ColorRgba::rgb(251, 191, 36)
                            } else {
                                use_theme().text.tertiary
                            };
                            TypedStyle::new().font_size(11.0).color(col)
                        },
                    )
                }
            }
        }
    }
}
