//! Infinite pan/zoom 2D canvas viewport ([`InfiniteCanvas`]), reactive camera controller
//! ([`InfiniteCanvasHandle`], [`use_infinite_canvas`]), and zero-allocation spatial culling
//! ([`CanvasCamera`], [`CanvasRect`], [`CanvasPoint`], [`CanvasItem`]).
//!
//! Camera pan and zoom updates drive a single compositor-only
//! `Transform2D::translate(pan_x, pan_y).with_scale(zoom).with_origin(0.0, 0.0)` fast lane on the
//! world layer (zero layout thrashing), while frustum culling mounts only items intersecting the
//! visible viewport plus `cull_margin`.

pub mod state;

pub use state::{
    CanvasCamera, CanvasItem, CanvasKeyAction, CanvasPoint, CanvasRect, HasCanvasBounds,
    InfiniteCanvasState, DEFAULT_KEYBOARD_PAN_STEP, DEFAULT_KEYBOARD_ZOOM_FACTOR, DEFAULT_MAX_ZOOM,
    DEFAULT_MIN_ZOOM, DEFAULT_WHEEL_ZOOM_SENSITIVITY,
};

use std::borrow::Cow;
use std::collections::HashMap;
use std::hash::Hash;
use std::rc::Rc;

use nativeview_abi::InteractionEvent;
use nativeview_reactive::{create_effect, untrack, Callback, LocalSignal, Memo, Signal, StoredValue};
use nativeview_style::TypedStyle;
use nativeview_tables::tables::{AriaRole, CursorKind, Overflow};
use nativeview_view::{
    component, AnyView, AriaProps, ForKeyed, ModifierList, Node, OptProp, OptTextProp, Prop,
    TextProp, View,
};

use crate::components::interactive::{use_instance_id, InteractionProps};
use nativeview_primitives::pan::{PanNodeExt, PanPhase};
use crate::surface::{SurfaceStyleExt, TypedSurfaceStyle};
use crate::theme::use_theme;

/// Callback rendering a single visible [`CanvasItem<K>`] inside [`InfiniteCanvas`].
pub type CanvasItemRenderer<K> = Callback<CanvasItem<K>, AnyView>;

/// Mouse-wheel / trackpad gesture mapping for [`InfiniteCanvas`].
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum CanvasWheelBehavior {
    /// Any wheel or trackpad pinch event zooms smoothly around the cursor focal point.
    #[default]
    Zoom,
    /// Plain wheel scrolls pan the canvas; `Ctrl`/`Meta` + wheel (trackpad pinch) zooms around cursor.
    PanAndPinchZoom,
}

/// Copyable reactive controller owning a [`CanvasCamera`] signal and active-panning state.
#[derive(Clone, Copy)]
pub struct InfiniteCanvasHandle {
    camera: LocalSignal<CanvasCamera>,
    is_panning: Signal<bool>,
}

/// Allocates a scope-owned [`InfiniteCanvasHandle`] initialized with `initial`.
pub fn use_infinite_canvas(initial: CanvasCamera) -> InfiniteCanvasHandle {
    InfiniteCanvasHandle {
        camera: LocalSignal::new(initial),
        is_panning: Signal::new(false),
    }
}

impl InfiniteCanvasHandle {
    /// Returns the current [`CanvasCamera`] reactively (subscribing the current tracking scope).
    #[inline]
    pub fn camera(&self) -> CanvasCamera {
        self.camera.get()
    }

    /// Returns the current [`CanvasCamera`] without subscribing to reactive updates.
    #[inline]
    pub fn camera_untracked(&self) -> CanvasCamera {
        self.camera.with_untracked(|c| *c)
    }

    /// Underlying reactive [`LocalSignal<CanvasCamera>`].
    #[inline]
    pub fn camera_signal(&self) -> LocalSignal<CanvasCamera> {
        self.camera
    }

    /// Returns `true` while a pointer pan gesture is actively dragging the canvas.
    #[inline]
    pub fn is_panning(&self) -> bool {
        self.is_panning.get()
    }

    /// Underlying reactive [`Signal<bool>`] tracking active pointer pan state.
    #[inline]
    pub fn is_panning_signal(&self) -> Signal<bool> {
        self.is_panning
    }

    /// Replaces the camera state if it differs from the current snapshot.
    #[inline]
    pub fn set_camera(&self, next: CanvasCamera) -> bool {
        let cur = self.camera.with_untracked(|c| *c);
        if cur == next {
            return false;
        }
        self.camera.set(next);
        true
    }

    #[inline]
    fn update_camera(&self, f: impl FnOnce(&mut CanvasCamera) -> bool) -> bool {
        let mut next = self.camera.with_untracked(|c| *c);
        if f(&mut next) {
            self.camera.set(next);
            true
        } else {
            false
        }
    }

    /// Updates viewport dimensions in logical pixels.
    #[inline]
    pub fn set_viewport(&self, width: f32, height: f32) -> bool {
        self.update_camera(|c| c.set_viewport(width, height))
    }

    /// Pans the camera by screen-space delta `(dx, dy)`.
    #[inline]
    pub fn pan_by(&self, dx: f32, dy: f32) -> bool {
        self.update_camera(|c| c.pan_by(dx, dy))
    }

    /// Zooms by `factor` keeping the world point beneath viewport pixel `(screen_x, screen_y)` pinned.
    #[inline]
    pub fn zoom_at(&self, screen_x: f32, screen_y: f32, factor: f32) -> bool {
        self.update_camera(|c| c.zoom_at(screen_x, screen_y, factor))
    }

    /// Zooms by `factor` around the center of the viewport.
    #[inline]
    pub fn zoom_around_center(&self, factor: f32) -> bool {
        self.update_camera(|c| c.zoom_around_center(factor))
    }

    /// Fits `world_rect` inside the viewport with `padding` logical pixels on every side.
    #[inline]
    pub fn fit_bounds(&self, world_rect: CanvasRect, padding: f32) -> bool {
        self.update_camera(|c| c.fit_bounds(world_rect, padding))
    }

    /// Resets pan to `(0.0, 0.0)` and zoom to `1.0`.
    #[inline]
    pub fn reset(&self) -> bool {
        self.update_camera(CanvasCamera::reset)
    }

    /// Returns the world-space rectangle currently visible inside the viewport.
    #[inline]
    pub fn visible_world_bounds(&self) -> CanvasRect {
        self.camera().visible_world_bounds()
    }

    /// Returns the normalized `[0.0, 1.0]` minimap viewport rectangle relative to `world_bounds`.
    #[inline]
    pub fn minimap_viewport(&self, world_bounds: CanvasRect) -> CanvasRect {
        self.camera().minimap_viewport(world_bounds)
    }

    /// Converts a world-space point into viewport-local screen coordinates.
    #[inline]
    pub fn world_to_screen(&self, point: CanvasPoint) -> CanvasPoint {
        self.camera().world_to_screen(point)
    }

    /// Converts a viewport-local screen point into world coordinates.
    #[inline]
    pub fn screen_to_world(&self, point: CanvasPoint) -> CanvasPoint {
        self.camera().screen_to_world(point)
    }
}

use state::finite_or;

const DEFAULT_VIEWPORT_WIDTH: f32 = 800.0;
const DEFAULT_VIEWPORT_HEIGHT: f32 = 600.0;

#[inline]
fn resolve_viewport_point(
    cam: CanvasCamera,
    norm_x: Option<f32>,
    norm_y: Option<f32>,
    fallback: CanvasPoint,
) -> CanvasPoint {
    match (norm_x, norm_y) {
        (Some(nx), Some(ny)) if nx.is_finite() && ny.is_finite() => {
            CanvasPoint::new(nx * cam.viewport_width, ny * cam.viewport_height)
        }
        _ => fallback,
    }
}

#[inline]
fn surface_to_viewport(origin: CanvasPoint, x: f32, y: f32) -> CanvasPoint {
    CanvasPoint::new(x - origin.x, y - origin.y)
}

/// Pointer-equality wrapper around `Rc<Vec<K>>` so `visible_keys` skips downstream `ForKeyed`
/// reconciliation and `Vec<K>` cloning whenever the visible key slice is unchanged across frames.
struct VisibleKeyList<K>(Rc<Vec<K>>);

impl<K> Clone for VisibleKeyList<K> {
    #[inline]
    fn clone(&self) -> Self {
        Self(Rc::clone(&self.0))
    }
}

impl<K> PartialEq for VisibleKeyList<K> {
    #[inline]
    fn eq(&self, other: &Self) -> bool {
        Rc::ptr_eq(&self.0, &other.0)
    }
}

/// Interactive infinite pan/zoom 2D canvas viewport with compositor-only camera transforms and
/// frustum spatial culling.
///
/// - **Zero layout thrash**: pan and zoom update only the world layer's `Transform2D` fast lane.
/// - **O(visible) DOM/store nodes**: items outside `visible_world_bounds().expanded(cull_margin)`
///   are never mounted; duplicate item keys are deduplicated (first occurrence wins).
/// - **Item bounds lifecycle**: `render_item` receives the item's mount-time [`CanvasItem::bounds`]
///   while the positioned item wrapper reactively tracks subsequent `bounds` updates.
/// - **Input parity**: pointer-captured drag panning ([`PanNodeExt::on_pan`]), wheel/pinch zoom
///   pinned to the live viewport-local cursor focal point, and keyboard navigation (`+`/`-`/`0`/`Arrow*`).
#[component]
#[allow(clippy::too_many_arguments)]
pub fn InfiniteCanvas<K: Clone + Eq + Hash + 'static>(
    items: Prop<Vec<CanvasItem<K>>>,
    #[prop(into)] render_item: CanvasItemRenderer<K>,
    #[prop(optional, strip_option)] controller: Option<InfiniteCanvasHandle>,
    #[prop(default)] viewport_width: OptProp<f32>,
    #[prop(default)] viewport_height: OptProp<f32>,
    #[prop(default = 64.0f32)] cull_margin: Prop<f32>,
    #[prop(default = CanvasWheelBehavior::Zoom)] wheel_behavior: CanvasWheelBehavior,
    #[prop(default = DEFAULT_WHEEL_ZOOM_SENSITIVITY)] wheel_zoom_sensitivity: f32,
    #[prop(optional, strip_option, into)] on_camera_change: Option<Callback<CanvasCamera>>,
    #[prop(default)] test_id: OptTextProp,
    #[prop(default = "Infinite canvas")] accessibility_label: TextProp,
    #[prop(default)] nv_style: OptProp<TypedStyle>,
    #[prop(default)] with: ModifierList,
) -> impl View {
    let items_copy = items.into_copy();
    let vp_w = viewport_width.into_copy();
    let vp_h = viewport_height.into_copy();
    let cull_margin = cull_margin.into_copy();
    let a11y_label = accessibility_label.into_copy();
    let nv_style = nv_style.into_copy();

    let tid_init = untrack(|| test_id.get()).map(Cow::into_owned);
    let base_id: Rc<str> = use_instance_id("nv-infinite-canvas", tid_init.as_deref()).into();
    let world_id = format!("{base_id}-world");

    let handle = match controller {
        Some(existing) => existing,
        None => use_infinite_canvas(untrack(|| {
            let w = vp_w
                .get()
                .map_or(DEFAULT_VIEWPORT_WIDTH, |v| finite_or(v, DEFAULT_VIEWPORT_WIDTH))
                .max(1.0);
            let h = vp_h
                .get()
                .map_or(DEFAULT_VIEWPORT_HEIGHT, |v| finite_or(v, DEFAULT_VIEWPORT_HEIGHT))
                .max(1.0);
            CanvasCamera::new(w, h)
        })),
    };
    let initial_vp = untrack(|| {
        let cam = handle.camera_untracked();
        (
            finite_or(cam.viewport_width, DEFAULT_VIEWPORT_WIDTH).max(1.0),
            finite_or(cam.viewport_height, DEFAULT_VIEWPORT_HEIGHT).max(1.0),
        )
    });

    // Keep camera viewport dimensions synchronized only when explicit viewport props are provided,
    // so an external `controller` retains its configured viewport size when props are omitted.
    create_effect(move || {
        let w_opt = vp_w.get();
        let h_opt = vp_h.get();
        if w_opt.is_some() || h_opt.is_some() {
            let cur = handle.camera_untracked();
            let w = w_opt.map_or(cur.viewport_width, |v| finite_or(v, cur.viewport_width).max(1.0));
            let h = h_opt.map_or(cur.viewport_height, |v| finite_or(v, cur.viewport_height).max(1.0));
            handle.set_viewport(w, h);
        }
    });

    // Build an O(1) key -> canonical first index map only when `items` changes (never on pan/zoom).
    let item_index = Memo::new(move || {
        items_copy.with(|list| {
            let mut map = HashMap::with_capacity(list.len());
            for (idx, item) in list.iter().enumerate() {
                map.entry(item.key.clone()).or_insert(idx);
            }
            Rc::new(map)
        })
    });

    // Reused scratch buffer + previous visible key slice for zero-churn culling during pan/zoom.
    let scratch_indices = StoredValue::new(Vec::<usize>::new());
    let prev_visible: StoredValue<Rc<Vec<K>>> = StoredValue::new(Rc::new(Vec::new()));
    let visible_keys = Memo::new(move || {
        let cam = handle.camera();
        let margin = cull_margin.get();
        let idx_map = item_index.get();
        items_copy.with(|list| {
            scratch_indices.with_mut(|buf| {
                cam.cull_visible_indices(list, margin, buf);
                // Deduplicate duplicate keys so every key maps to its canonical first item.
                buf.retain(|&idx| {
                    list.get(idx)
                        .is_some_and(|item| idx_map.get(&item.key).copied() == Some(idx))
                });
                let unchanged = prev_visible.with(|prev| {
                    prev.len() == buf.len()
                        && prev
                            .iter()
                            .zip(buf.iter())
                            .all(|(k, &idx)| list.get(idx).is_some_and(|item| &item.key == k))
                });
                if unchanged {
                    return VisibleKeyList(prev_visible.with(Rc::clone));
                }
                let mut next = Vec::with_capacity(buf.len());
                for &idx in buf.iter() {
                    if let Some(item) = list.get(idx) {
                        next.push(item.key.clone());
                    }
                }
                let rc = Rc::new(next);
                prev_visible.set(Rc::clone(&rc));
                VisibleKeyList(rc)
            })
        })
    });

    let canvas_origin = StoredValue::new(CanvasPoint::new(0.0, 0.0));
    let last_pointer = StoredValue::new(Option::<CanvasPoint>::None);
    let emit_camera = move |cam: CanvasCamera| {
        if let Some(cb) = on_camera_change {
            let _ = cb.try_call(cam);
        }
    };

    let visible_nodes = ForKeyed::new(
        move || (*visible_keys.get().0).clone(),
        move |key: K| {
            let key_for_bounds = key.clone();
            let bounds_memo = Memo::new(move || {
                let idx_map = item_index.get();
                let maybe_idx = idx_map.get(&key_for_bounds).copied();
                maybe_idx.and_then(|idx| items_copy.with(|list| list.get(idx).map(|i| i.bounds)))
            });

            let initial_item = untrack(|| {
                let b = bounds_memo.get().unwrap_or_default();
                CanvasItem::new(key, b)
            });
            let body = render_item.render(initial_item);

            Node::new()
                .style(move || {
                    let b = bounds_memo.get().unwrap_or_default();
                    TypedStyle::new()
                        .position_absolute()
                        .inset_left_px(b.x)
                        .inset_top_px(b.y)
                        .width_px(b.width)
                        .height_px(b.height)
                })
                .child(body)
        },
    );

    let world_layer = Node::new()
        .test_id(world_id)
        .style(
            TypedStyle::new()
                .position_absolute()
                .inset_left_px(0.0)
                .inset_top_px(0.0),
        )
        .transform(move || handle.camera().transform())
        .child(visible_nodes);

    Node::new()
        .debug_id(base_id.to_string())
        .test_id(base_id.to_string())
        .with(InteractionProps::new().tab_index(Some(0i16)))
        .aria(
            AriaProps::new()
                .role(AriaRole::Region)
                .label(OptTextProp::Derived(Box::new(move || Some(a11y_label.get()))))
                .hint("Drag to pan, scroll to zoom, arrow keys to pan, + or - to zoom, 0 to reset")
                .value_text(OptTextProp::Derived(Box::new(move || {
                    let cam = handle.camera();
                    let pct = (cam.zoom * 100.0).round() as i32;
                    Some(Cow::Owned(format!(
                        "Zoom {pct}%, position ({}, {})",
                        cam.pan_x.round() as i32,
                        cam.pan_y.round() as i32,
                    )))
                }))),
        )
        .with(with)
        .style(move || {
            let theme = use_theme();
            let w = vp_w
                .get()
                .map_or(initial_vp.0, |v| finite_or(v, initial_vp.0))
                .max(1.0);
            let h = vp_h
                .get()
                .map_or(initial_vp.1, |v| finite_or(v, initial_vp.1))
                .max(1.0);
            let panning = handle.is_panning();
            let base = TypedStyle::new()
                .position_relative()
                .width_px(w)
                .height_px(h)
                .overflow(Overflow::Hidden)
                .capture_on_primary_down()
                .cursor(if panning {
                    CursorKind::Grabbing
                } else {
                    CursorKind::Grab
                })
                .surface(TypedSurfaceStyle {
                    background: theme.surface.canvas,
                    border_width: 1.0,
                    border_color: theme.border.default,
                    border_radius: theme.radius.md,
                    opacity: 1.0,
                    box_shadow: None,
                });
            nv_style.with(|extra| base.merge_opt(extra.as_ref()))
        })
        .on_layout(move |cx| {
            let ev = cx.event();
            let ox = ev.x();
            let oy = ev.y();
            if ox.is_finite() && oy.is_finite() {
                canvas_origin.set(CanvasPoint::new(ox, oy));
            }
            let w = ev.width();
            let h = ev.height();
            if w.is_finite() && h.is_finite() && w > 0.0 && h > 0.0 {
                handle.set_viewport(w, h);
            }
        })
        .on_pointer(InteractionEvent::PointerMove, move |cx| {
            let ev = cx.event();
            let cam = handle.camera_untracked();
            let fallback = surface_to_viewport(canvas_origin.get(), ev.x(), ev.y());
            let pt = resolve_viewport_point(cam, ev.target_norm_x(), ev.target_norm_y(), fallback);
            last_pointer.set(Some(pt));
        })
        .on_pan(move |ev| match ev.phase {
            PanPhase::Start => {
                let cam = handle.camera_untracked();
                let fallback = surface_to_viewport(canvas_origin.get(), ev.x, ev.y);
                let pt = resolve_viewport_point(cam, ev.norm_x, ev.norm_y, fallback);
                last_pointer.set(Some(pt));
                handle.is_panning.set(true);
            }
            PanPhase::Move => {
                if handle.pan_by(ev.dx, ev.dy) {
                    emit_camera(handle.camera_untracked());
                }
            }
            PanPhase::End => {
                let moved = handle.pan_by(ev.dx, ev.dy);
                handle.is_panning.set(false);
                if moved {
                    emit_camera(handle.camera_untracked());
                }
            }
            PanPhase::Cancel => {
                handle.is_panning.set(false);
            }
        })
        .on_pointer(InteractionEvent::Wheel, move |cx| {
            let ev = cx.event();
            let dx = ev.delta_x();
            let dy = ev.delta_y();
            let cam = handle.camera_untracked();
            let should_zoom = match wheel_behavior {
                CanvasWheelBehavior::Zoom => true,
                CanvasWheelBehavior::PanAndPinchZoom => ev.ctrl() || ev.meta(),
            };
            let changed = if should_zoom {
                let fallback = last_pointer.get().unwrap_or_else(|| {
                    CanvasPoint::new(cam.viewport_width * 0.5, cam.viewport_height * 0.5)
                });
                let focal =
                    resolve_viewport_point(cam, ev.target_norm_x(), ev.target_norm_y(), fallback);
                handle.update_camera(|c| {
                    c.zoom_by_wheel(focal.x, focal.y, dy, wheel_zoom_sensitivity)
                })
            } else {
                handle.pan_by(-dx, -dy)
            };
            if changed {
                cx.stop_propagation();
                emit_camera(handle.camera_untracked());
            }
        })
        .on_key(InteractionEvent::KeyDown, move |cx| {
            let ev = cx.event();
            if ev.is_composing() {
                return;
            }
            let key = ev.key();
            let shift = ev.shift();
            let ctrl_or_meta = ev.ctrl() || ev.meta();
            let alt = ev.alt();
            let mut next = handle.camera_untracked();
            let action = next.handle_key(key, shift, ctrl_or_meta, alt);
            if action != CanvasKeyAction::None {
                cx.stop_propagation();
                handle.set_camera(next);
                emit_camera(next);
            }
        })
        .child(world_layer)
}
