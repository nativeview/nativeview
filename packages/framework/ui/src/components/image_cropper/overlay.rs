//! Scrim masks, rule-of-thirds selection frame, 8 sibling resize handles, pinch tracking, and
//! live `ViewBox` preview builders for [`crate::ImageCropper`].

use nativeview_abi::{Dimension, FlexAlign, FlexJustify, InteractionEvent};
use nativeview_image::{Image as ImageTable, ImageFit, ImageSrc};
use nativeview_reactive::{CopyProp, StoredValue, untrack};
use nativeview_store::Length;
use nativeview_style::{BoxShape, DimCoord, ShapeCmd, TypedStyle};
use nativeview_tables::tables::{AriaRole, CursorKind, Layout, PointerEvents};
use nativeview_view::{AriaProps, ModifierList, Node, Prop, Show, Text, table_effect};

use crate::components::image_cropper::geometry::{CropHandle, CropRegion};
use crate::components::image_cropper::state::ImageCropperHandle;
use crate::components::interactive::InteractionProps;
use nativeview_primitives::pan::{PanNodeExt, PanPhase};
use crate::components::primitives::Image;
use crate::theme::use_theme;

const HANDLE_HIT_PX: f32 = 16.0;
const CIRCLE_KAPPA: f32 = 0.552_284_8;
/// Oversize factor for the static `EvenOdd` circular cutout box: even at minimum crop size
/// `0.02`, the scrim extends `50 * 0.02 = 1.0` beyond the circle on all four sides (100% stage
/// coverage at every position/size) while rebuilding zero `BoxShape`/`TypedStyle` on drag ticks!
pub const CIRCLE_SCRIM_MULT: f32 = 101.0;

#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub enum GestureOwner {
    #[default]
    Idle,
    Move(u32),
    Resize(CropHandle, u32),
    Pinch,
}

#[derive(Clone, Copy, Default)]
pub struct StageMetrics {
    pub origin_x: f32,
    pub origin_y: f32,
    pub width: f32,
    pub height: f32,
}

#[derive(Clone, Copy, Default)]
pub struct PinchContacts {
    p0: Option<(u32, f32, f32)>,
    p1: Option<(u32, f32, f32)>,
    last_dist: f32,
}

impl PinchContacts {
    pub fn down(&mut self, id: u32, x: f32, y: f32) -> bool {
        if self.p0.is_none() {
            self.p0 = Some((id, x, y));
            false
        } else if self.p1.is_none() && self.p0.is_some_and(|p| p.0 != id) {
            self.p1 = Some((id, x, y));
            self.last_dist = self.distance();
            true
        } else {
            false
        }
    }
    pub fn update_pos(&mut self, id: u32, x: f32, y: f32) -> bool {
        if let Some(p0) = &mut self.p0
            && p0.0 == id
        {
            p0.1 = x;
            p0.2 = y;
            true
        } else if let Some(p1) = &mut self.p1
            && p1.0 == id
        {
            p1.1 = x;
            p1.2 = y;
            true
        } else {
            false
        }
    }
    pub fn pinch_step(&mut self, id: u32, x: f32, y: f32) -> Option<(f32, f32, f32)> {
        if !self.update_pos(id, x, y) {
            return None;
        }
        if let (Some(a), Some(b)) = (self.p0, self.p1) {
            let (d, prev) = (self.distance(), self.last_dist);
            self.last_dist = d;
            if prev > 4.0 && d > 4.0 {
                return Some((
                    (d / prev).clamp(0.5, 2.0),
                    (a.1 + b.1) * 0.5,
                    (a.2 + b.2) * 0.5,
                ));
            }
        }
        None
    }
    pub fn up(&mut self, id: u32) -> bool {
        let was_pinching = self.p0.is_some() && self.p1.is_some();
        let matched = if self.p0.is_some_and(|p| p.0 == id) {
            self.p0 = self.p1.take();
            self.last_dist = 0.0;
            true
        } else if self.p1.is_some_and(|p| p.0 == id) {
            self.p1 = None;
            self.last_dist = 0.0;
            true
        } else {
            false
        };
        was_pinching && matched
    }
    pub fn clear(&mut self) {
        self.p0 = None;
        self.p1 = None;
        self.last_dist = 0.0;
    }
    fn distance(&self) -> f32 {
        match (self.p0, self.p1) {
            (Some(a), Some(b)) => (a.1 - b.1).hypot(a.2 - b.2).max(0.0),
            _ => 0.0,
        }
    }
}

/// Static `EvenOdd` [`BoxShape::path`] built ONCE at mount: full outer rect `[0, 1]^2` with a
/// centered circular hole of diameter `1 / CIRCLE_SCRIM_MULT`. Dragging/resizing only writes 4
/// flat `Length::percent` words via `table_effect` (strictly 0 heap allocations).
pub fn static_circular_scrim_shape() -> BoxShape {
    let f = DimCoord::frac;
    let r = 0.5 / CIRCLE_SCRIM_MULT;
    let k = r * CIRCLE_KAPPA;
    let (cx, cy) = (0.5f32, 0.5f32);
    BoxShape::path(vec![
        ShapeCmd::MoveTo(DimCoord::ZERO, DimCoord::ZERO),
        ShapeCmd::LineTo(DimCoord::FULL, DimCoord::ZERO),
        ShapeCmd::LineTo(DimCoord::FULL, DimCoord::FULL),
        ShapeCmd::LineTo(DimCoord::ZERO, DimCoord::FULL),
        ShapeCmd::Close,
        ShapeCmd::MoveTo(f(cx), f(cy - r)),
        ShapeCmd::CubicTo {
            c1x: f(cx + k),
            c1y: f(cy - r),
            c2x: f(cx + r),
            c2y: f(cy - k),
            x: f(cx + r),
            y: f(cy),
        },
        ShapeCmd::CubicTo {
            c1x: f(cx + r),
            c1y: f(cy + k),
            c2x: f(cx + k),
            c2y: f(cy + r),
            x: f(cx),
            y: f(cy + r),
        },
        ShapeCmd::CubicTo {
            c1x: f(cx - k),
            c1y: f(cy + r),
            c2x: f(cx - r),
            c2y: f(cy + k),
            x: f(cx - r),
            y: f(cy),
        },
        ShapeCmd::CubicTo {
            c1x: f(cx - r),
            c1y: f(cy - k),
            c2x: f(cx - k),
            c2y: f(cy - r),
            x: f(cx),
            y: f(cy - r),
        },
        ShapeCmd::Close,
    ])
}

#[inline]
pub fn apply_region_layout(
    tx: &mut nativeview_store::TxCore<'_>,
    node: nativeview_abi::NodeId,
    x: f32,
    y: f32,
    w: f32,
    h: f32,
) {
    tx.edit::<Layout>(node)
        .inset_left(Length::percent(x))
        .inset_top(Length::percent(y))
        .width(Length::percent(w))
        .height(Length::percent(h));
}

pub fn scrim_band(
    ctrl: ImageCropperHandle,
    slot: &'static str,
    rect_fn: fn(CropRegion) -> (f32, f32, f32, f32),
) -> Node {
    Node::new()
        .data_slot(slot)
        .style(move || {
            TypedStyle::new()
                .position_absolute()
                .bg(use_theme().scrim)
                .pointer_events(PointerEvents::None)
        })
        .with(table_effect(
            Prop::Derived(Box::new(move || rect_fn(ctrl.region()))),
            |tx, node, &(x, y, w, h): &(f32, f32, f32, f32)| {
                apply_region_layout(
                    tx,
                    node,
                    (x * 100.0).clamp(0.0, 100.0),
                    (y * 100.0).clamp(0.0, 100.0),
                    (w * 100.0).clamp(0.0, 100.0),
                    (h * 100.0).clamp(0.0, 100.0),
                );
            },
        ))
}

fn grid_line(vertical: bool, pct: f32) -> Node {
    Node::new().style(move || {
        let base = TypedStyle::new()
            .position_absolute()
            .bg(use_theme().border.strong)
            .pointer_events(PointerEvents::None);
        if vertical {
            base.inset_left(Dimension::Percent(pct))
                .inset_top(Dimension::Percent(0.0))
                .width_px(1.0)
                .height_pct(100.0)
        } else {
            base.inset_left(Dimension::Percent(0.0))
                .inset_top(Dimension::Percent(pct))
                .width_pct(100.0)
                .height_px(1.0)
        }
    })
}

pub fn build_crop_frame(
    ctrl: ImageCropperHandle,
    show_grid_copy: CopyProp<bool>,
    disabled_copy: CopyProp<bool>,
    gesture_owner: StoredValue<GestureOwner>,
    content_dims: impl Fn() -> (f32, f32) + Copy + 'static,
    emit_change: impl Fn(CropRegion) + Copy + 'static,
    emit_commit: impl Fn(CropRegion) + Copy + 'static,
) -> Node {
    let move_start = StoredValue::new(CropRegion::default());
    let grid_visible = move || show_grid_copy.get() || ctrl.is_dragging();

    Node::new()
        .test_id("image-cropper-selection")
        .data_slot("image-cropper-selection")
        // Chrome depends only on theme / mode / active handle — NEVER `ctrl.region()`!
        .style(move || {
            let theme = use_theme();
            let is_circle = ctrl.constraints().aspect.is_circle();
            let cursor = if disabled_copy.get() {
                CursorKind::NotAllowed
            } else if ctrl.active_handle() == Some(CropHandle::Move) {
                CursorKind::Grabbing
            } else {
                CursorKind::Grab
            };
            TypedStyle::new()
                .position_absolute()
                .border(2.0, crate::components::roles::accent_indicator(&theme))
                .radius(if is_circle { 9999.0 } else { theme.radius.sm })
                .overflow_clip()
                .cursor(cursor)
                .capture_on_primary_down()
        })
        .with(table_effect(
            Prop::Derived(Box::new(move || ctrl.region())),
            |tx, node, &r: &CropRegion| {
                apply_region_layout(
                    tx,
                    node,
                    (r.x * 100.0).clamp(0.0, 100.0),
                    (r.y * 100.0).clamp(0.0, 100.0),
                    (r.width * 100.0).clamp(0.0, 100.0),
                    (r.height * 100.0).clamp(0.0, 100.0),
                );
            },
        ))
        .on_pan(move |ev| {
            if untrack(|| disabled_copy.get()) {
                return;
            }
            let (sw, sh) = content_dims();
            match ev.phase {
                PanPhase::Start => {
                    if gesture_owner.get() != GestureOwner::Idle {
                        return;
                    }
                    gesture_owner.set(GestureOwner::Move(ev.pointer_id));
                    move_start.set(ctrl.region_untracked());
                    ctrl.set_active_handle(Some(CropHandle::Move));
                }
                PanPhase::Move => {
                    if gesture_owner.get() != GestureOwner::Move(ev.pointer_id) {
                        return;
                    }
                    emit_change(ctrl.resize_from(
                        move_start.get(),
                        CropHandle::Move,
                        ev.total_dx / sw.max(1.0),
                        ev.total_dy / sh.max(1.0),
                    ));
                }
                PanPhase::End => {
                    if gesture_owner.get() != GestureOwner::Move(ev.pointer_id) {
                        return;
                    }
                    let next = ctrl.resize_from(
                        move_start.get(),
                        CropHandle::Move,
                        ev.total_dx / sw.max(1.0),
                        ev.total_dy / sh.max(1.0),
                    );
                    gesture_owner.set(GestureOwner::Idle);
                    ctrl.set_active_handle(None);
                    emit_change(next);
                    emit_commit(next);
                }
                PanPhase::Cancel => {
                    if gesture_owner.get() == GestureOwner::Move(ev.pointer_id) {
                        gesture_owner.set(GestureOwner::Idle);
                        ctrl.set_active_handle(None);
                    }
                }
            }
        })
        .child(Show::new(grid_visible, || grid_line(true, 33.333)))
        .child(Show::new(grid_visible, || grid_line(true, 66.666)))
        .child(Show::new(grid_visible, || grid_line(false, 33.333)))
        .child(Show::new(grid_visible, || grid_line(false, 66.666)))
}

pub fn build_sibling_handles(
    ctrl: ImageCropperHandle,
    disabled_copy: CopyProp<bool>,
    gesture_owner: StoredValue<GestureOwner>,
    content_dims: impl Fn() -> (f32, f32) + Copy + 'static,
    emit_change: impl Fn(CropRegion) + Copy + 'static,
    emit_commit: impl Fn(CropRegion) + Copy + 'static,
) -> Vec<Node> {
    const HANDLES: [(CropHandle, &str, f32, f32, CursorKind); 8] = [
        (CropHandle::NorthWest, "nw", 0.0, 0.0, CursorKind::Move),
        (CropHandle::North, "n", 0.5, 0.0, CursorKind::RowResize),
        (CropHandle::NorthEast, "ne", 1.0, 0.0, CursorKind::Move),
        (CropHandle::East, "e", 1.0, 0.5, CursorKind::ColResize),
        (CropHandle::SouthEast, "se", 1.0, 1.0, CursorKind::Move),
        (CropHandle::South, "s", 0.5, 1.0, CursorKind::RowResize),
        (CropHandle::SouthWest, "sw", 0.0, 1.0, CursorKind::Move),
        (CropHandle::West, "w", 0.0, 0.5, CursorKind::ColResize),
    ];
    HANDLES
        .into_iter()
        .map(|(handle, slug, fx, fy, cursor)| {
            let start_reg = StoredValue::new(CropRegion::default());
            Node::new()
                .test_id(format!("image-cropper-handle-{slug}"))
                .data_slot("image-cropper-handle")
                .aria(
                    AriaProps::new()
                        .role(AriaRole::Slider)
                        .label(format!("Resize crop {slug}"))
                        .value_min(0.0)
                        .value_max(100.0)
                        .value_now(move || {
                            let r = ctrl.region();
                            let v = match handle {
                                CropHandle::North | CropHandle::South => r.height,
                                _ => r.width,
                            };
                            (v * 100.0).round()
                        }),
                )
                .with(
                    InteractionProps::new()
                        .focusable(move || !disabled_copy.get())
                        .disabled(disabled_copy),
                )
                .style(move || {
                    let theme = use_theme();
                    TypedStyle::new()
                        .position_absolute()
                        .width_px(HANDLE_HIT_PX)
                        .min_height_px(HANDLE_HIT_PX)
                        .aspect_ratio(1.0)
                        .radius(999.0)
                        .bg(theme.surface.base)
                        .border(2.0, crate::components::roles::accent_indicator(&theme))
                        .translate(-HANDLE_HIT_PX * 0.5, -HANDLE_HIT_PX * 0.5)
                        .cursor(if disabled_copy.get() {
                            CursorKind::NotAllowed
                        } else {
                            cursor
                        })
                        .capture_on_primary_down()
                        .on_focus_visible_with(|p| p.ring(2.0, theme.border.focus))
                })
                .with(table_effect(
                    Prop::Derived(Box::new(move || {
                        let r = ctrl.region();
                        (
                            ((r.x + r.width * fx) * 100.0).clamp(0.0, 100.0),
                            ((r.y + r.height * fy) * 100.0).clamp(0.0, 100.0),
                        )
                    })),
                    |tx, node, &(lx, ty): &(f32, f32)| {
                        tx.edit::<Layout>(node)
                            .inset_left(Length::percent(lx))
                            .inset_top(Length::percent(ty));
                    },
                ))
                .on_custom("setnumericvalue", move |cx| {
                    if !untrack(|| disabled_copy.get())
                        && let Some(v) = crate::parts::custom_event_f64(cx.event())
                    {
                        let cur = ctrl.region_untracked();
                        let (dx, dy) =
                            crate::components::image_cropper::geometry::crop_handle_numeric_delta(
                                cur, handle, v,
                            );
                        let next = ctrl.resize_from(cur, handle, dx, dy);
                        emit_change(next);
                        emit_commit(next);
                    }
                })
                .on_pan(move |ev| {
                    if untrack(|| disabled_copy.get()) {
                        return;
                    }
                    let (sw, sh) = content_dims();
                    match ev.phase {
                        PanPhase::Start => {
                            if gesture_owner.get() != GestureOwner::Idle {
                                return;
                            }
                            gesture_owner.set(GestureOwner::Resize(handle, ev.pointer_id));
                            start_reg.set(ctrl.region_untracked());
                            ctrl.set_active_handle(Some(handle));
                        }
                        PanPhase::Move => {
                            if gesture_owner.get() != GestureOwner::Resize(handle, ev.pointer_id) {
                                return;
                            }
                            emit_change(ctrl.resize_from(
                                start_reg.get(),
                                handle,
                                ev.total_dx / sw.max(1.0),
                                ev.total_dy / sh.max(1.0),
                            ));
                        }
                        PanPhase::End => {
                            if gesture_owner.get() != GestureOwner::Resize(handle, ev.pointer_id) {
                                return;
                            }
                            let next = ctrl.resize_from(
                                start_reg.get(),
                                handle,
                                ev.total_dx / sw.max(1.0),
                                ev.total_dy / sh.max(1.0),
                            );
                            gesture_owner.set(GestureOwner::Idle);
                            ctrl.set_active_handle(None);
                            emit_change(next);
                            emit_commit(next);
                        }
                        PanPhase::Cancel => {
                            if gesture_owner.get() == GestureOwner::Resize(handle, ev.pointer_id) {
                                gesture_owner.set(GestureOwner::Idle);
                                ctrl.set_active_handle(None);
                            }
                        }
                    }
                })
                .on_key(InteractionEvent::KeyDown, move |cx| {
                    let ev = cx.event();
                    if untrack(|| disabled_copy.get())
                        || ev.is_composing()
                        || ev.meta()
                        || ev.ctrl()
                        || ev.alt()
                    {
                        return;
                    }
                    // Physical deltas: handles sit on the never-mirrored photographic stage.
                    let step = if ev.shift() { 0.06 } else { 0.02 };
                    let (dx, dy) = match ev.key() {
                        "ArrowLeft" => (-step, 0.0),
                        "ArrowRight" => (step, 0.0),
                        "ArrowUp" => (0.0, -step),
                        "ArrowDown" => (0.0, step),
                        _ => return,
                    };
                    cx.prevent_default();
                    cx.stop_propagation();
                    let cur = ctrl.region_untracked();
                    let next = ctrl.resize_from(cur, handle, dx, dy);
                    if next != cur {
                        emit_change(next);
                        emit_commit(next);
                    }
                })
        })
        .collect()
}

pub fn build_live_preview(src_copy: CopyProp<ImageSrc>, ctrl: ImageCropperHandle) -> Node {
    let preview_src = Prop::Derived(Box::new(move || src_copy.get()));
    let preview_img = Image::new(preview_src)
        .fit(ImageFit::Cover)
        .nv_style(TypedStyle::new().width_pct(100.0).height_pct(100.0))
        .with(ModifierList::new().with(table_effect(
            Prop::Derived(Box::new(move || ctrl.region())),
            |tx, node, &r: &CropRegion| {
                tx.edit::<ImageTable>(node)
                    .view_x(r.x)
                    .view_y(r.y)
                    .view_w(r.width)
                    .view_h(r.height);
            },
        )));
    Node::new()
        .test_id("image-cropper-preview")
        .data_slot("image-cropper-preview")
        .style(move || {
            TypedStyle::new()
                .flex_col()
                .align_items(FlexAlign::Center)
                .justify_content(FlexJustify::FlexStart)
                .gap(use_theme().spacing.xs)
        })
        .child(
            Node::new()
                .style(move || {
                    let theme = use_theme();
                    TypedStyle::new()
                        .width_px(96.0)
                        .overflow_clip()
                        .bg(theme.surface.subtle)
                        .border(1.0, theme.border.subtle)
                        .radius(if ctrl.constraints().aspect.is_circle() {
                            9999.0
                        } else {
                            theme.radius.sm
                        })
                })
                .with(table_effect(
                    Prop::Derived(Box::new(move || {
                        let r = ctrl.region();
                        ((r.width * ctrl.image_aspect()) / r.height.max(1e-4)).clamp(0.25, 4.0)
                    })),
                    |tx, node, &ar: &f32| {
                        tx.edit::<Layout>(node)
                            .min_height(Length::points((96.0 / ar).clamp(24.0, 144.0)))
                            .aspect_ratio(Some(ar));
                    },
                ))
                .child(preview_img),
        )
        .child(Text("Preview").style(move || {
            let theme = use_theme();
            TypedStyle::new()
                .font_size(theme.typography.caption.size)
                .color(theme.text.secondary)
        }))
}
