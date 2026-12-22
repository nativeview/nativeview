// Per-kind bindings of `NvGtkHost` views: press / focus controllers, geometry and scroll extents,
// and scroll views.
#include <nv/gtk/internal.hpp>

#include <algorithm>
#include <cmath>
#include <string>
#include <utility>

namespace nv::gtk {

using gtk_internal::px;

namespace gtk_internal {

/// Disconnects every handler bound to `v` before dropping the widget's controller: a controller
/// mid-emission (or still referenced by GTK) must never call back into a freed view.
void remove_controller(GtkNodeView& v, GtkEventController* controller) {
  g_signal_handlers_disconnect_by_data(controller, &v);
  gtk_widget_remove_controller(v.widget, controller);
}

void on_focus_enter(GtkEventControllerFocus*, gpointer data) {
  auto* v = static_cast<GtkNodeView*>(data);
  v->host->on_widget_focus_change(*v, true);
}

void on_focus_leave(GtkEventControllerFocus*, gpointer data) {
  auto* v = static_cast<GtkNodeView*>(data);
  v->host->on_widget_focus_change(*v, false);
}

}  // namespace gtk_internal

namespace {

using gtk_internal::remove_controller;

void on_click_released(GtkGestureClick*, gint, gdouble x, gdouble y, gpointer data) {
  auto* v = static_cast<GtkNodeView*>(data);
  if (v == nullptr || v->sem.disabled) return;
  if (!gtk_internal::view_contains_point(v, v->widget, x, y)) return;
  if (v->wants_press && !v->host->consume_raw_pointer_release()) {
    (void)v->host->simulate_press(v->id, static_cast<float>(x), static_cast<float>(y));
  }
}

}  // namespace

void NvGtkHost::update_press(GtkNodeView& v, const host::NodeData& node) {
  v.wants_press = node.wants(NV_INTERACTION_EVENT_PRESS);
  v.wants_key_down = node.wants(NV_INTERACTION_EVENT_KEY_DOWN);
  v.wants_key_up = node.wants(NV_INTERACTION_EVENT_KEY_UP);
  v.tab_index = node.interaction.tab_index;
  const bool native_owns_press =
      v.kind == WidgetKind::NativeComponent && components_.owns_press(v.primary_slot, v.widget);
  const bool needs = !node.interaction.disabled && !node.pointer_events_none && v.wants_press && !native_owns_press;
  if (!v.inert) {
    const bool leaf_block = node.pointer_events_none && node.children.empty();
    if (v.kind == WidgetKind::Label) gtk_widget_set_can_target(v.widget, (needs && !node.pointer_events_none) ? TRUE : FALSE);
    else gtk_widget_set_can_target(v.widget, leaf_block ? FALSE : TRUE);
  }
  if (needs && v.click == nullptr) {
    v.click = gtk_gesture_click_new();
    gtk_gesture_single_set_button(GTK_GESTURE_SINGLE(v.click), GDK_BUTTON_PRIMARY);
    g_signal_connect(v.click, "released", host::to_gcallback(&on_click_released), &v);
    gtk_widget_add_controller(v.widget, GTK_EVENT_CONTROLLER(v.click));
  } else if (!needs && v.click != nullptr) {
    remove_controller(v, GTK_EVENT_CONTROLLER(v.click));
    v.click = nullptr;
  }
  v.captures_text_keys = node.interaction.captures_text_keys;
  const bool scene_focusable = scene_ != nullptr && scene_->reader().facts().focusable_at(node.index) != 0u;
  v.focusable = !node.interaction.disabled &&
                (scene_focusable || node.interaction.focusable ||
                 (v.kind == WidgetKind::NativeComponent && components_.captures_text_keys(v.primary_slot, v.widget)) ||
                 (v.tab_index.has_value() && *v.tab_index >= 0) ||
                 v.wants_press);
  gtk_widget_set_focusable(v.widget, v.focusable ? TRUE : FALSE);
  // `Interaction.keep_focus_on_press`: Tab focus only, so pressing it leaves an editor focused.
  gtk_widget_set_focus_on_click(v.widget, node.interaction.keep_focus_on_press ? FALSE : TRUE);
  if (v.focusable && v.focus == nullptr) {
    v.focus = gtk_event_controller_focus_new();
    g_signal_connect(v.focus, "enter", host::to_gcallback(&gtk_internal::on_focus_enter), &v);
    g_signal_connect(v.focus, "leave", host::to_gcallback(&gtk_internal::on_focus_leave), &v);
    gtk_widget_add_controller(v.widget, v.focus);
  } else if (!v.focusable && v.kind != WidgetKind::NativeComponent && v.focus != nullptr) {
    remove_controller(v, v.focus);
    v.focus = nullptr;
  }
  const bool lost_focus = !v.focusable && focused_node_id_ == v.id;
  if (lost_focus) {
    focused_node_id_ = 0u;
    pending_blur_id_ = v.id;
    if (v.kind == WidgetKind::NativeComponent) {
      GtkNativeSyncContext ctx{root_widget_, this};
      components_.blur_native(v.primary_slot, ctx, v.widget);
    }
  }
}


void NvGtkHost::apply_geometry(GtkNodeView& v, const host::NodeGeometry& node) {
  GtkWidget* w = v.widget;
  v.local = node.local;
  v.transform = node.transform;
  const NvLayoutRect next_content{
      std::max(0.0f, node.content.x - v.css_border_side(3u)),
      std::max(0.0f, node.content.y - v.css_border_side(0u)),
      std::max(0.0f, node.content.width),
      std::max(0.0f, node.content.height),
  };
  const bool content_changed =
      next_content.x != v.content_box.x || next_content.y != v.content_box.y ||
      next_content.width != v.content_box.width || next_content.height != v.content_box.height;
  v.content_box = next_content;
  if (content_changed && v.active_paint.any() && w != nullptr) gtk_widget_queue_draw(w);
  {
    host::ScopedBoolFlag guard(v.scrolling_programmatically,
                               v.kind == WidgetKind::Scrolled || v.scrolling_programmatically);
    gtk_widget_set_size_request(w, px(node.rect.width) > 0 ? px(node.rect.width) : -1,
                                px(node.rect.height) > 0 ? px(node.rect.height) : -1);
  }
  GtkWidget* parent = gtk_widget_get_parent(w);
  if (parent != nullptr && parent == top_layer_fixed_) {
    // An open overlay root sits at its viewport-space top-layer origin; `set_top_layers` only
    // re-runs when the overlay list changes, so a transform-only change re-places it here.
    if (const NvOverlayItem* ov = tree_.top_layer().find(v.id)) place_in_fixed(parent, v, ov->x, ov->y);
  } else if (parent != nullptr) {
    if (GTK_IS_FIXED(parent)) {
      place_in_fixed(parent, v, node.local.x, node.local.y);
    } else if (gtk_internal::is_paint_fixed(parent)) {
      gtk_widget_queue_allocate(parent);
    }
  }
  mark_scroll_extents(parent);
}

void NvGtkHost::mark_scroll_extents(GtkWidget* container) {
  if (container == nullptr) return;
  if (auto* owner = static_cast<GtkNodeView*>(g_object_get_data(G_OBJECT(container), kScrollOwnerKey))) {
    if (!owner->extents_dirty) {
      owner->extents_dirty = true;
      dirty_scroll_extents_.push_back(owner);
    }
  }
}

void NvGtkHost::invalidate_node_paint(uint32_t node_id) noexcept {
  GtkNodeView* const* found = tree_.find(node_id);
  if (found == nullptr || *found == nullptr) return;
  GtkNodeView& v = **found;
  ++v.redraw_count;
  if (v.widget != nullptr) gtk_widget_queue_draw(v.widget);
}

void NvGtkHost::update_scroll(GtkNodeView& v, const host::NodeData& node) {
  GtkScrolledWindow* sw = GTK_SCROLLED_WINDOW(v.widget);
  const uint8_t axes = (node.has_scroll || node.kind == host::NodeKind::Scroll) ? node.scroll.axes
                       : (host::is_scrollable_overflow(node.visual.overflow_x) &&
                          host::is_scrollable_overflow(node.visual.overflow_y))
                           ? NV_SCROLL_AXES_BOTH
                       : host::is_scrollable_overflow(node.visual.overflow_x) ? NV_SCROLL_AXES_HORIZONTAL
                                                                              : NV_SCROLL_AXES_VERTICAL;
  const GtkPolicyType shown = node.scroll.scrollbars == NV_SCROLLBARS_ALWAYS  ? GTK_POLICY_ALWAYS
                              : node.scroll.scrollbars == NV_SCROLLBARS_NEVER ? GTK_POLICY_EXTERNAL
                                                                               : GTK_POLICY_AUTOMATIC;
  const bool h = axes == NV_SCROLL_AXES_HORIZONTAL || axes == NV_SCROLL_AXES_BOTH;
  const bool vert = axes == NV_SCROLL_AXES_VERTICAL || axes == NV_SCROLL_AXES_BOTH;
  {
    host::ScopedBoolFlag guard(v.scrolling_programmatically);
    gtk_scrolled_window_set_policy(sw, h ? shown : GTK_POLICY_NEVER, vert ? shown : GTK_POLICY_NEVER);
  }
  // Keep kinetic scrolling strictly bound to `bounce` (never conflate with `overscroll-behavior`).
  gtk_scrolled_window_set_kinetic_scrolling(sw, node.scroll.bounce ? TRUE : FALSE);
  v.scroll_axes = axes;
  v.overscroll_behavior_x = node.scroll.overscroll_behavior_x;
  v.overscroll_behavior_y = node.scroll.overscroll_behavior_y;
  v.scroll_paging = node.scroll.paging;
  v.scroll_snap_axis = node.scroll.scroll_snap_axis;
  v.wants_scroll_snap = node.wants(NV_SCROLL_EVENT_SNAP);
  v.wants_scroll_prepare = node.wants(NV_SCROLL_EVENT_PREPARE);
  if (!v.has_scroll_snap()) gtk_internal::cancel_scroll_settle(v);
  if (v.fading_edge_length != node.scroll.fading_edge_length) {
    v.fading_edge_length = node.scroll.fading_edge_length;
    if (v.fade_bin != nullptr) gtk_widget_queue_draw(v.fade_bin);
  }
  // Canonical sequence-gated programmatic scroll (`requested_scroll_seq`).
  if (node.scroll.requested_seq == 0u) {
    v.last_requested_seq = 0u;
  } else if (node.scroll.requested_seq != v.last_requested_seq) {
    v.last_requested_seq = node.scroll.requested_seq;
    v.pending_requested_x = node.scroll.requested_x;
    v.pending_requested_y = node.scroll.requested_y;
    pending_scrolls_.erase(v.id);
    gtk_internal::cancel_scroll_settle(v);
    if (!v.request_pending) {
      v.request_pending = true;
      pending_scroll_requests_.push_back(&v);
    }
  }
}

void NvGtkHost::update_scroll_extents() {
  // Content extent = union of the children's layout rects (our own record: GTK 4.24's
  // `gtk_fixed_get_child_position` reports 0,0, see docs/UPSTREAM.md). Only scroll views whose
  // children were placed, moved, resized or removed since the last sync are re-measured.
  for (GtkNodeView* v : dirty_scroll_extents_) {
    v->extents_dirty = false;
    float w = 0.0f;
    float h = 0.0f;
    for (GtkWidget* c = gtk_widget_get_first_child(v->content); c != nullptr; c = gtk_widget_get_next_sibling(c)) {
      if (const auto* child = static_cast<const GtkNodeView*>(g_object_get_data(G_OBJECT(c), kViewKey))) {
        w = std::max(w, child->local.x + child->local.width);
        h = std::max(h, child->local.y + child->local.height);
      }
    }
    host::ScopedBoolFlag guard(v->scrolling_programmatically);
    gtk_widget_set_size_request(v->content, px(w), px(h));
  }
  dirty_scroll_extents_.clear();
}

bool NvGtkHost::paint_node_to_cairo(uint32_t node_id, cairo_t* cr, double width, double height,
                                     host::PaintLayer layer) const {
  if (cr == nullptr || !std::isfinite(width) || !std::isfinite(height) || width <= 0.0 || height <= 0.0) {
    return false;
  }
  GtkNodeView* const* found = const_cast<host::RetainedTree<Adapter>&>(tree_).find(node_id);
  if (found == nullptr || *found == nullptr) return false;
  const GtkNodeView& v = **found;
  GtkPaintContext ctx{cr};
  const NvLayoutRect rect{0.0f, 0.0f, static_cast<float>(width), static_cast<float>(height)};
  return components_.paint_node(ctx, v.id, v.primary_slot, v.active_paint, layer, rect);
}

uint64_t NvGtkHost::component_redraw_count_for_node_id(uint32_t node_id) const noexcept {
  GtkNodeView* const* v = const_cast<host::RetainedTree<Adapter>&>(tree_).find(node_id);
  return v != nullptr && *v != nullptr ? (*v)->redraw_count : 0u;
}

}  // namespace nv::gtk
