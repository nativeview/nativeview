//! Interactive [`ImageCropper`] overlay over `nv.image` with aspect-locked / freeform / circular
//! framing, static zero-alloc `EvenOdd` circular exclusion cutout, 8 sibling drag/resize handles
//! with exclusive gesture arbitration, focal-point wheel & 2-finger pinch zoom, keyboard
//! nudge/resize, measured-bounds normalization, 0-alloc steady-state drags, and live `ViewBox`
//! preview.

use std::borrow::Cow;

use nativeview_abi::{FlexAlign, InteractionEvent};
use nativeview_image::{ImageFit, ImageSrc};
use nativeview_reactive::{Callback, StoredValue, create_effect, untrack};
use nativeview_style::TypedStyle;
use nativeview_tables::LayoutDirection;
use nativeview_tables::tables::{AriaRole, FlexWrap, PointerEvents};
use nativeview_view::{
    AriaProps, ModifierList, Node, OptProp, OptTextProp, Prop, Show, View, component, table_effect,
};

use crate::components::image_cropper::geometry::{
    CropAspect, CropRegion, apply_crop_key, format_crop_valuetext,
};
use crate::components::image_cropper::overlay::{
    CIRCLE_SCRIM_MULT, GestureOwner, PinchContacts, StageMetrics, apply_region_layout,
    build_crop_frame, build_live_preview, build_sibling_handles, scrim_band,
    static_circular_scrim_shape,
};
use crate::components::image_cropper::state::{ImageCropperHandle, use_image_cropper};
use crate::components::interactive::InteractionProps;
use crate::components::primitives::Image;
use crate::theme::use_theme;

const DEFAULT_STAGE_WIDTH_PX: f32 = 320.0;

/// Interactive image cropper over `nv.image` supporting freeform, aspect-locked, and circular
/// crops with 8 sibling resize handles, exclusive gesture arbitration, focal-point wheel &
/// 2-finger pinch zoom, keyboard nudge/resize, clamped bounds, rule-of-thirds guides, and an
/// optional zero-copy live `ViewBox` preview.
#[component]
#[allow(clippy::too_many_arguments)]
pub fn ImageCropper(
    /// Image source rendered inside the cropper stage (`asset://`, `data:`, URL, or inline bytes).
    src: Prop<ImageSrc>,
    /// Optional external [`ImageCropperHandle`] from [`use_image_cropper`].
    #[prop(optional, strip_option)]
    handle: Option<ImageCropperHandle>,
    /// Crop aspect mode (`Freeform`, `Locked(ratio)`, or `Circle`).
    #[prop(default = CropAspect::Freeform)]
    aspect: Prop<CropAspect>,
    /// Natural source image aspect ratio (`width / height`, default `1.0`).
    #[prop(default = 1.0f32)]
    image_aspect: Prop<f32>,
    /// Logical width of the interactive crop stage in pixels (default `320.0`).
    #[prop(default = DEFAULT_STAGE_WIDTH_PX)]
    stage_width_px: Prop<f32>,
    /// Always display rule-of-thirds guides (`false` shows guides only during active drags).
    #[prop(default = true)]
    show_grid: Prop<bool>,
    /// Show a zero-copy live aspect preview thumbnail alongside the cropper (default `false`).
    #[prop(default = false)]
    show_preview: Prop<bool>,
    /// Whether interaction is disabled.
    #[prop(default = false)]
    disabled: Prop<bool>,
    /// Optional layout direction override (`Ltr` / `Rtl`) for the stage + preview arrangement.
    /// The photographic stage itself is never mirrored, so arrow keys stay physical.
    #[prop(default)]
    direction: OptProp<LayoutDirection>,
    /// Accessible alternative text for the underlying image.
    #[prop(default)]
    alt: OptTextProp,
    /// Accessible label for the cropper interactive region (defaults to `"Image cropper"`).
    #[prop(default)]
    aria_label: OptTextProp,
    /// Invoked continuously as the crop region changes during drag/zoom/keyboard adjustments.
    #[prop(optional, strip_option, into)]
    on_change: Option<Callback<CropRegion>>,
    /// Invoked when a drag/resize/zoom/keyboard adjustment commits.
    #[prop(optional, strip_option, into)]
    on_commit: Option<Callback<CropRegion>>,
    /// Optional `test_id` for automated tests.
    #[prop(default)]
    test_id: OptTextProp,
    /// Optional inline style overrides for the outer container.
    #[prop(default)]
    nv_style: OptProp<TypedStyle>,
    /// Optional extra node modifiers.
    #[prop(default)]
    with: ModifierList,
) -> impl View {
    let src_copy = src.into_copy();
    let aspect_copy = aspect.into_copy();
    let img_aspect_copy = image_aspect.into_copy();
    let stage_w_copy = stage_width_px.into_copy();
    let show_grid_copy = show_grid.into_copy();
    let show_preview_copy = show_preview.into_copy();
    let disabled_copy = disabled.into_copy();
    let dir_copy = direction.into_copy();
    let alt_copy = alt.into_copy();
    let aria_label_copy = aria_label.into_copy();
    let nv_style_copy = nv_style.into_copy();

    let has_external = handle.is_some();
    let ctrl = handle
        .unwrap_or_else(|| untrack(|| use_image_cropper(aspect_copy.get(), img_aspect_copy.get())));

    let measured = StoredValue::new(StageMetrics::default());
    let last_norm = StoredValue::new((0.5f32, 0.5f32));
    let pinch = StoredValue::new(PinchContacts::default());
    let gesture_owner = StoredValue::new(GestureOwner::Idle);

    if aspect_copy.is_reactive() || !has_external {
        create_effect(move || {
            ctrl.set_aspect(aspect_copy.get());
        });
    }
    if img_aspect_copy.is_reactive() || !has_external {
        create_effect(move || {
            ctrl.set_image_aspect(img_aspect_copy.get());
        });
    }
    create_effect(move || {
        if disabled_copy.get() {
            ctrl.set_active_handle(None);
            ctrl.set_pinching(false);
            gesture_owner.set(GestureOwner::Idle);
            let mut p = pinch.get();
            p.clear();
            pinch.set(p);
        }
    });

    let emit_change = move |r: CropRegion| {
        if let Some(cb) = on_change {
            let _ = cb.try_call(r);
        }
    };
    let emit_commit = move |r: CropRegion| {
        if let Some(cb) = on_commit {
            let _ = cb.try_call(r);
        }
    };

    let stage_dims = move || {
        let w = stage_w_copy.get();
        let safe_w = if w.is_finite() && w > 32.0 {
            w
        } else {
            DEFAULT_STAGE_WIDTH_PX
        };
        let ia = ctrl.image_aspect();
        let safe_ia = if ia.is_finite() && ia > 0.05 {
            ia.clamp(0.1, 10.0)
        } else {
            1.0
        };
        (safe_w, (safe_w / safe_ia).max(32.0), safe_ia)
    };
    let active_content_dims = move || {
        let m = measured.get();
        if m.width > 4.0 && m.height > 4.0 {
            (m.width, m.height)
        } else {
            let (sw, sh, _) = untrack(stage_dims);
            (sw, sh)
        }
    };
    let resolve_focal_in_crop = move |stage_nx: f32, stage_ny: f32| -> (f32, f32) {
        let r = ctrl.region_untracked();
        (
            ((stage_nx - r.x) / r.width.max(1e-4)).clamp(0.0, 1.0),
            ((stage_ny - r.y) / r.height.max(1e-4)).clamp(0.0, 1.0),
        )
    };

    let region_label = OptTextProp::Derived(Box::new(move || {
        Some(
            aria_label_copy
                .get()
                .unwrap_or(Cow::Borrowed("Image cropper")),
        )
    }));
    let value_text = OptTextProp::Derived(Box::new(move || {
        Some(Cow::Owned(format_crop_valuetext(
            ctrl.settled_region(),
            ctrl.constraints().aspect,
        )))
    }));

    let clear_pinch = move || {
        let mut p = pinch.get();
        p.clear();
        pinch.set(p);
        if gesture_owner.get() == GestureOwner::Pinch {
            gesture_owner.set(GestureOwner::Idle);
            ctrl.set_pinching(false);
        }
    };
    let is_circle_mode = move || ctrl.constraints().aspect.is_circle();

    let mut stage = Node::new()
        .test_id("image-cropper-stage")
        .data_slot("image-cropper-stage")
        .aria(
            AriaProps::new()
                .role(AriaRole::Group)
                .label(region_label)
                .value_text(value_text),
        )
        .with(
            InteractionProps::new()
                .focusable(move || !disabled_copy.get())
                .disabled(disabled_copy),
        )
        .style(move || {
            let theme = use_theme();
            let (w, h, ar) = stage_dims();
            TypedStyle::new()
                .position_relative()
                .ltr()
                .width_px(w)
                .min_height_px(h)
                .aspect_ratio(ar)
                .bg(theme.surface.subtle)
                .border(1.0, theme.border.subtle)
                .radius(theme.radius.md)
                .overflow_clip()
                .on_focus_visible_with(|p| p.ring(2.0, theme.border.focus))
        })
        .on_layout(move |cx| {
            let ev = cx.event();
            let (ox, oy, w, h) = (ev.x(), ev.y(), ev.width(), ev.height());
            if w.is_finite() && h.is_finite() && w > 0.0 && h > 0.0 {
                measured.set(StageMetrics {
                    origin_x: if ox.is_finite() { ox } else { 0.0 },
                    origin_y: if oy.is_finite() { oy } else { 0.0 },
                    width: w,
                    height: h,
                });
            }
        })
        .on_pointer(InteractionEvent::PointerDown, move |cx| {
            if untrack(|| disabled_copy.get()) {
                return;
            }
            let ev = cx.event();
            let mut p = pinch.get();
            if p.down(ev.pointer_id(), ev.x(), ev.y()) {
                gesture_owner.set(GestureOwner::Pinch);
                ctrl.set_pinching(true);
                ctrl.set_active_handle(None);
            }
            pinch.set(p);
        })
        .on_pointer(InteractionEvent::PointerMove, move |cx| {
            if untrack(|| disabled_copy.get()) {
                return;
            }
            let ev = cx.event();
            let m = measured.get();
            let (cw, ch) = active_content_dims();
            let nx = ev.target_norm_x().unwrap_or_else(|| (ev.x() - m.origin_x) / cw.max(1.0));
            let ny = ev.target_norm_y().unwrap_or_else(|| (ev.y() - m.origin_y) / ch.max(1.0));
            last_norm.set((nx.clamp(0.0, 1.0), ny.clamp(0.0, 1.0)));
            let mut p = pinch.get();
            if gesture_owner.get() == GestureOwner::Pinch {
                if let Some((ratio, mid_x, mid_y)) = p.pinch_step(ev.pointer_id(), ev.x(), ev.y()) {
                    pinch.set(p);
                    // From the finger that moves: where the stage is on the surface also depends on what is scrolled.
                    let (fx, fy) = resolve_focal_in_crop(
                        (nx + (mid_x - ev.x()) / cw.max(1.0)).clamp(0.0, 1.0),
                        (ny + (mid_y - ev.y()) / ch.max(1.0)).clamp(0.0, 1.0),
                    );
                    emit_change(ctrl.zoom_by(ratio, fx, fy));
                    return;
                }
            } else {
                p.update_pos(ev.pointer_id(), ev.x(), ev.y());
            }
            pinch.set(p);
        })
        .on_pointer(InteractionEvent::PointerUp, move |cx| {
            let mut p = pinch.get();
            let ended_pinch = p.up(cx.event().pointer_id());
            pinch.set(p);
            if ended_pinch && gesture_owner.get() == GestureOwner::Pinch {
                gesture_owner.set(GestureOwner::Idle);
                ctrl.set_pinching(false);
                emit_commit(ctrl.region_untracked());
            }
        })
        .on_pointer(InteractionEvent::PointerCancel, move |_| {
            clear_pinch();
        })
        .on_pointer(InteractionEvent::LostPointerCapture, move |_| {
            clear_pinch();
        })
        .on_pointer(InteractionEvent::Wheel, move |cx| {
            if untrack(|| disabled_copy.get()) || gesture_owner.get() != GestureOwner::Idle {
                return;
            }
            let ev = cx.event();
            let dy = ev.delta_y();
            if !dy.is_finite() || dy.abs() < 1e-4 {
                return;
            }
            let (nx, ny) = (ev.target_norm_x(), ev.target_norm_y());
            cx.prevent_default();
            let (fb_nx, fb_ny) = last_norm.get();
            let (fx, fy) = resolve_focal_in_crop(nx.unwrap_or(fb_nx), ny.unwrap_or(fb_ny));
            let next = ctrl.zoom_by((-dy * 0.002).exp().clamp(0.75, 1.35), fx, fy);
            emit_change(next);
            emit_commit(next);
        })
        .on_key(InteractionEvent::KeyDown, move |cx| {
            let ev = cx.event();
            if untrack(|| disabled_copy.get()) || ev.is_composing() || ev.meta() || ev.ctrl() {
                return;
            }
            let out = apply_crop_key(
                ctrl.region_untracked(),
                ev.key(),
                ev.shift(),
                ev.alt(),
                ctrl.image_aspect_untracked(),
                ctrl.constraints_untracked(),
            );
            if out.handled {
                cx.prevent_default();
                if out.changed {
                    let applied = ctrl.set_region(out.region);
                    emit_change(applied);
                    emit_commit(applied);
                }
            }
        })
        .child(
            Image::new(Prop::Derived(Box::new(move || src_copy.get())))
                .alt(OptTextProp::Derived(Box::new(move || alt_copy.get())))
                .fit(ImageFit::Fill)
                .nv_style(TypedStyle::new().width_pct(100.0).height_pct(100.0)),
        )
        .child(Show::new(
            move || !is_circle_mode(),
            move || {
                Node::new()
                    .style(
                        TypedStyle::new()
                            .position_absolute()
                            .inset_left_px(0.0)
                            .inset_top_px(0.0)
                            .inset_right_px(0.0)
                            .inset_bottom_px(0.0)
                            .pointer_events(PointerEvents::None),
                    )
                    .child(scrim_band(ctrl, "image-cropper-scrim-top", |r| {
                        (0.0, 0.0, 1.0, r.y)
                    }))
                    .child(scrim_band(ctrl, "image-cropper-scrim-bottom", |r| {
                        (0.0, r.bottom(), 1.0, 1.0 - r.bottom())
                    }))
                    .child(scrim_band(ctrl, "image-cropper-scrim-left", |r| {
                        (0.0, r.y, r.x, r.height)
                    }))
                    .child(scrim_band(ctrl, "image-cropper-scrim-right", |r| {
                        (r.right(), r.y, 1.0 - r.right(), r.height)
                    }))
            },
        ))
        .child(Show::new(is_circle_mode, move || {
            let shape = static_circular_scrim_shape();
            Node::new()
                .data_slot("image-cropper-circle-scrim")
                .style(move || {
                    TypedStyle::new()
                        .position_absolute()
                        .bg(use_theme().scrim)
                        .clip_path(shape.clone())
                        .pointer_events(PointerEvents::None)
                })
                .with(table_effect(
                    Prop::Derived(Box::new(move || ctrl.region())),
                    |tx, node, &r: &CropRegion| {
                        let hp = (CIRCLE_SCRIM_MULT - 1.0) * 0.5;
                        apply_region_layout(
                            tx,
                            node,
                            (r.x - r.width * hp) * 100.0,
                            (r.y - r.height * hp) * 100.0,
                            r.width * CIRCLE_SCRIM_MULT * 100.0,
                            r.height * CIRCLE_SCRIM_MULT * 100.0,
                        );
                    },
                ))
        }))
        .child(build_crop_frame(
            ctrl,
            show_grid_copy,
            disabled_copy,
            gesture_owner,
            active_content_dims,
            emit_change,
            emit_commit,
        ));

    for handle_node in build_sibling_handles(
        ctrl,
        disabled_copy,
        gesture_owner,
        active_content_dims,
        emit_change,
        emit_commit,
    ) {
        stage = stage.child(handle_node);
    }

    let preview_panel = Show::new(
        move || show_preview_copy.get(),
        move || build_live_preview(src_copy, ctrl),
    );

    Node::new()
        .test_id(test_id)
        .data_slot("image-cropper")
        .style(move || {
            let theme = use_theme();
            let base = TypedStyle::new()
                .flex_row()
                .flex_wrap(FlexWrap::Wrap)
                .align_items(FlexAlign::FlexStart)
                .gap(theme.spacing.md);
            let base = if let Some(dir) = dir_copy.get() {
                base.direction(dir)
            } else {
                base
            };
            base.merge_opt(nv_style_copy.get().as_ref())
        })
        .with(with)
        .child(stage)
        .child(preview_panel)
}
