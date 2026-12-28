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
  v.wants_paste = node.wants(NV_INTERACTION_EVENT_PASTE);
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
  const bool rect_changed = v.local.x != node.local.x || v.local.y != node.local.y ||
                            v.local.width != node.local.width || v.local.height != node.local.height;
  v.scene_parent_id = node.parent;
  v.local = node.local;
  v.transform = node.transform;
  if (rect_changed && !promoted_nodes_.empty()) any_stacking_dirty_in_sync_ = true;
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
      const NvLayoutRect& loc = v.effective_local();
      place_in_fixed(parent, v, loc.x + v.sticky_dx, loc.y + v.sticky_dy);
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
  for (GtkNodeView* v : dirty_scroll_extents_) {
    v->extents_dirty = false;
    float min_x = 0.0f, w = 0.0f, h = 0.0f;
    for (GtkWidget* c = gtk_widget_get_first_child(v->content); c != nullptr; c = gtk_widget_get_next_sibling(c)) {
      if (const auto* child = static_cast<const GtkNodeView*>(g_object_get_data(G_OBJECT(c), kViewKey))) {
        const NvLayoutRect& loc = child->effective_local();
        if (v->is_rtl) min_x = std::min(min_x, loc.x);
        w = std::max(w, loc.x + loc.width);
        h = std::max(h, loc.y + loc.height);
      }
    }
    const float shift = v->is_rtl ? std::max(0.0f, -min_x) : 0.0f;
    const float eff_w = std::max(w, v->local.width) + shift;
    { host::ScopedBoolFlag guard(v->scrolling_programmatically); gtk_widget_set_size_request(v->content, px(eff_w), px(h)); }
    if (std::abs(v->rtl_origin_shift - shift) > 0.5f) {
      v->rtl_origin_shift = shift;
      for (GtkWidget* c = gtk_widget_get_first_child(v->content); c != nullptr; c = gtk_widget_get_next_sibling(c)) {
        if (const auto* child = static_cast<const GtkNodeView*>(g_object_get_data(G_OBJECT(c), kViewKey))) {
          const NvLayoutRect& loc = child->effective_local();
          place_in_fixed(v->content, *child, loc.x + child->sticky_dx, loc.y + child->sticky_dy);
        }
      }
    }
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

// --- Surface -----------------------------------------------------------------------------------

void NvGtkHost::set_surface_size(float width, float height, float scale_factor) {
  if (!std::isfinite(width) || !std::isfinite(height) || width <= 0.0f || height <= 0.0f) return;
  config_.width = width;
  config_.height = height;
  config_.scale_factor = gtk_internal::positive_or(scale_factor, config_.scale_factor);
  resize_active_scrims();
  (void)session_->runtime().set_viewport(config_.width, config_.height, config_.scale_factor);
  (void)pump();
}

double NvGtkHost::query_widget_scale(GtkWidget* widget) noexcept {
  if (widget == nullptr) return 1.0;
#if GTK_CHECK_VERSION(4, 12, 0)
  if (GtkNative* native = gtk_widget_get_native(widget); native != nullptr) {
    if (GdkSurface* surface = gtk_native_get_surface(native); surface != nullptr) {
      const double s = gdk_surface_get_scale(surface);
      if (std::isfinite(s) && s > 0.0) return s;
    }
  }
#endif
  return static_cast<double>(std::max(1, gtk_widget_get_scale_factor(widget)));
}

void NvGtkHost::attach_surface_scale() {
  detach_surface_scale();
  if (viewport_widget_ == nullptr) return;
  GtkNative* native = gtk_widget_get_native(viewport_widget_);
  if (native == nullptr) return;
  GdkSurface* surface = gtk_native_get_surface(native);
  if (surface == nullptr) return;
  observed_surface_ = GDK_SURFACE(g_object_ref(surface));
  surface_layout_handler_ = g_signal_connect(
      observed_surface_, "layout", host::to_gcallback(&NvGtkHost::on_surface_layout), this);
  if (GDK_IS_TOPLEVEL(observed_surface_)) {
    surface_state_handler_ = g_signal_connect(
        observed_surface_, "notify::state", host::to_gcallback(&NvGtkHost::on_window_state_notify), this);
  }
#if GTK_CHECK_VERSION(4, 12, 0)
  surface_scale_handler_ = g_signal_connect(
      observed_surface_, "notify::scale", host::to_gcallback(&NvGtkHost::on_scale_notify), this);
#endif
}

void NvGtkHost::detach_surface_scale() {
  if (observed_surface_ == nullptr) return;
  if (surface_scale_handler_ != 0u) { g_signal_handler_disconnect(observed_surface_, surface_scale_handler_); surface_scale_handler_ = 0u; }
  if (surface_layout_handler_ != 0u) { g_signal_handler_disconnect(observed_surface_, surface_layout_handler_); surface_layout_handler_ = 0u; }
  if (surface_state_handler_ != 0u) { g_signal_handler_disconnect(observed_surface_, surface_state_handler_); surface_state_handler_ = 0u; }
  g_object_unref(observed_surface_);
  observed_surface_ = nullptr;
}

void NvGtkHost::sync_surface_size_from_widget() {
  const int w = gtk_widget_get_width(overlay_wrapper_);
  const int h = gtk_widget_get_height(overlay_wrapper_);
  const double scale = query_widget_scale(overlay_wrapper_);
  if (w > 0 && h > 0 && (w != observed_w_ || h != observed_h_ || std::abs(scale - observed_scale_) > 1e-4)) {
    observed_w_ = w;
    observed_h_ = h;
    observed_scale_ = scale;
    set_surface_size(static_cast<float>(w), static_cast<float>(h), static_cast<float>(scale));
  }
  (void)sync_window_display_corners();
}

bool NvGtkHost::sync_window_display_corners() noexcept {
  constexpr NvDisplayCornerRadii kZero{0.0f, 0.0f, 0.0f, 0.0f, 0u};
  GtkRoot* root = root_widget_ != nullptr ? gtk_widget_get_root(root_widget_) : nullptr;
  GtkWindow* win = (root != nullptr && GTK_IS_WINDOW(root)) ? GTK_WINDOW(root) : window_binding_.window;
  if (win == nullptr || gtk_window_is_maximized(win) || gtk_window_is_fullscreen(win) ||
      !gtk_window_get_decorated(win) || !gtk_widget_has_css_class(GTK_WIDGET(win), "csd")) {
    return set_display_corners(kZero);
  }
  // GTK4 / Libadwaita floating CSD window default corner radius (12 logical px, circular).
  constexpr float kRadius = 12.0f;
  float tl = kRadius, tr = kRadius, br = kRadius, bl = kRadius;
  if (GdkSurface* surf = gtk_native_get_surface(GTK_NATIVE(win)); surf != nullptr && GDK_IS_TOPLEVEL(surf)) {
    const GdkToplevelState st = gdk_toplevel_get_state(GDK_TOPLEVEL(surf));
    const GdkToplevelState edge_tiled = static_cast<GdkToplevelState>(
        GDK_TOPLEVEL_STATE_TOP_TILED | GDK_TOPLEVEL_STATE_RIGHT_TILED |
        GDK_TOPLEVEL_STATE_BOTTOM_TILED | GDK_TOPLEVEL_STATE_LEFT_TILED);
    const bool unsplit_tiled = (st & GDK_TOPLEVEL_STATE_TILED) != 0 && (st & edge_tiled) == 0;
    if ((st & (GDK_TOPLEVEL_STATE_MAXIMIZED | GDK_TOPLEVEL_STATE_FULLSCREEN)) != 0 || unsplit_tiled) {
      return set_display_corners(kZero);
    }
    if ((st & GDK_TOPLEVEL_STATE_TOP_TILED) != 0) { tl = 0.0f; tr = 0.0f; }
    if ((st & GDK_TOPLEVEL_STATE_RIGHT_TILED) != 0) { tr = 0.0f; br = 0.0f; }
    if ((st & GDK_TOPLEVEL_STATE_BOTTOM_TILED) != 0) { br = 0.0f; bl = 0.0f; }
    if ((st & GDK_TOPLEVEL_STATE_LEFT_TILED) != 0) { tl = 0.0f; bl = 0.0f; }
    if (tl == 0.0f && tr == 0.0f && br == 0.0f && bl == 0.0f) return set_display_corners(kZero);
  }
  const NvDisplayCornerRadii win_corners{tl, tr, br, bl, 0u};
  const int win_w = gtk_widget_get_width(GTK_WIDGET(win));
  const int win_h = gtk_widget_get_height(GTK_WIDGET(win));
  GtkWidget* surface_widget = overlay_wrapper_ != nullptr ? overlay_wrapper_ : root_widget_;
  graphene_rect_t bounds{};
  if (win_w > 0 && win_h > 0 && surface_widget != nullptr &&
      gtk_widget_compute_bounds(surface_widget, GTK_WIDGET(win), &bounds)) {
    return set_display_corners(host::mask_display_corners_for_surface(
        win_corners, static_cast<float>(win_w), static_cast<float>(win_h),
        bounds.origin.x, bounds.origin.y, bounds.size.width, bounds.size.height));
  }
  // Before layout, decorated CSD windows still carry GTK's automatic header bar even when
  // `gtk_window_get_titlebar(win) == NULL`, so mask top corners until bounds prove flush-top.
  return set_display_corners(NvDisplayCornerRadii{0.0f, 0.0f, br, bl, 0u});
}

void NvGtkHost::attach_window_corner_signals(GtkWindow* window) {
  if (window == nullptr) return;
  window_binding_.window = window;
  const GCallback state_notify = host::to_gcallback(&NvGtkHost::on_window_state_notify);
  window_binding_.maximized_handler = g_signal_connect(window, "notify::maximized", state_notify, this);
  window_binding_.fullscreen_handler = g_signal_connect(window, "notify::fullscreened", state_notify, this);
  window_binding_.decorated_handler = g_signal_connect(window, "notify::decorated", state_notify, this);
  window_binding_.destroy_handler =
      g_signal_connect(window, "destroy", host::to_gcallback(&NvGtkHost::on_window_destroy), this);
}

void NvGtkHost::attach_window_resize(GtkWindow* window) {
  detach_window_resize();
  if (window == nullptr) return;
  attach_window_corner_signals(window);
  const GCallback notify = host::to_gcallback(&NvGtkHost::on_window_size_notify);
  window_binding_.width_handler = g_signal_connect(window, "notify::default-width", notify, this);
  window_binding_.height_handler = g_signal_connect(window, "notify::default-height", notify, this);
  (void)sync_window_display_corners();
}

void NvGtkHost::detach_window_resize() {
  if (window_binding_.window == nullptr) return;
  const auto disc = [w = window_binding_.window](gulong h) {
    if (h != 0u) g_signal_handler_disconnect(w, h);
  };
  disc(window_binding_.width_handler);
  disc(window_binding_.height_handler);
  disc(window_binding_.maximized_handler);
  disc(window_binding_.fullscreen_handler);
  disc(window_binding_.decorated_handler);
  disc(window_binding_.destroy_handler);
  window_binding_ = WindowBinding{};
}

GtkWidget* NvGtkHost::widget_for_node_id(uint32_t node_id) const noexcept {
  if (host::node_index(node_id) == host::kRootIndex) return root_widget_;
  GtkNodeView* const* v = const_cast<host::RetainedTree<Adapter>&>(tree_).find(node_id);
  return v != nullptr && *v != nullptr ? (*v)->widget : nullptr;
}

bool NvGtkHost::has_drop_target_for_node_id(uint32_t node_id) const noexcept {
  GtkNodeView* const* v = const_cast<host::RetainedTree<Adapter>&>(tree_).find(node_id);
  return v != nullptr && *v != nullptr && (*v)->drop_target != nullptr;
}

gboolean NvGtkHost::on_tick(GtkWidget*, GdkFrameClock*, gpointer user_data) {
  auto* host = static_cast<NvGtkHost*>(user_data);
  if (host == nullptr || !host->alive_->load(std::memory_order_acquire) || host->hibernated_) {
    if (host != nullptr) host->tick_id_ = 0u;
    return G_SOURCE_REMOVE;
  }
  const guint my_id = host->tick_id_;
  if (my_id == 0u) return G_SOURCE_REMOVE;
  const auto alive = host->alive_;
  host->in_frame_tick_ = true;
  host->sync_surface_size_from_widget();
  if (alive->load(std::memory_order_acquire)) (void)host->pump();
  if (!alive->load(std::memory_order_acquire)) return G_SOURCE_REMOVE;
  host->in_frame_tick_ = false;
  if (host->tick_id_ != my_id) return G_SOURCE_REMOVE;
  if (host->hibernated_ || host->session_->last_tick_outcome().demand != NV_TICK_DEMAND_NEXT_FRAME) {
    host->tick_id_ = 0u;
    return G_SOURCE_REMOVE;
  }
  return G_SOURCE_CONTINUE;
}

void NvGtkHost::on_surface_layout(GdkSurface*, int, int, gpointer u) {
  static_cast<NvGtkHost*>(u)->sync_surface_size_from_widget();
}

void NvGtkHost::on_viewport_realize(GtkWidget*, gpointer user_data) {
  auto* host = static_cast<NvGtkHost*>(user_data);
  if (host->window_binding_.window == nullptr && host->root_widget_ != nullptr) {
    if (GtkRoot* root = gtk_widget_get_root(host->root_widget_); root != nullptr && GTK_IS_WINDOW(root)) {
      host->attach_window_corner_signals(GTK_WINDOW(root));
    }
  }
  host->attach_surface_scale();
  host->sync_surface_size_from_widget();
}

void NvGtkHost::on_viewport_unrealize(GtkWidget*, gpointer u) {
  auto* host = static_cast<NvGtkHost*>(u);
  (void)host->cancel_touchpad_pinch();
  host->detach_surface_scale();
  if (host->window_binding_.window != nullptr && host->window_binding_.width_handler == 0u) {
    host->detach_window_resize();
  }
}

void NvGtkHost::on_scale_notify(GObject*, GParamSpec*, gpointer u) {
  static_cast<NvGtkHost*>(u)->sync_surface_size_from_widget();
}

void NvGtkHost::on_window_state_notify(GObject*, GParamSpec*, gpointer u) {
  (void)static_cast<NvGtkHost*>(u)->sync_window_display_corners();
}

void NvGtkHost::on_window_size_notify(GObject* object, GParamSpec*, gpointer user_data) {
  auto* host = static_cast<NvGtkHost*>(user_data);
  int w = 0, h = 0;
  gtk_window_get_default_size(GTK_WINDOW(object), &w, &h);
  if (w > 0 && h > 0) {
    const double scale =
        query_widget_scale(host->viewport_widget_ != nullptr ? host->viewport_widget_ : GTK_WIDGET(object));
    host->observed_w_ = w;
    host->observed_h_ = h;
    host->observed_scale_ = scale;
    host->set_surface_size(static_cast<float>(w), static_cast<float>(h), static_cast<float>(scale));
    (void)host->sync_window_display_corners();
  } else {
    host->sync_surface_size_from_widget();
  }
}

void NvGtkHost::on_window_destroy(GtkWidget*, gpointer u) { static_cast<NvGtkHost*>(u)->window_binding_ = {}; }

bool NvGtkHost::dispatch_paste_ex(uint32_t node_id, std::optional<std::string_view> text,
                                  std::optional<std::string_view> html, std::span<const host::PasteFileSpan> files,
                                  bool truncated, uint32_t flags, uint32_t* out_disposition) {
  if (syncing_ || node_id == 0u) {
    if (out_disposition != nullptr) *out_disposition = NV_INPUT_DISPOSITION_PASS_THROUGH;
    return false;
  }
  const auto alive = alive_;
  const bool changed = session_->dispatch_paste_ex(node_id, text, html, files, truncated, flags, out_disposition);
  if (!alive->load(std::memory_order_acquire)) return changed;
  sync_views();
  return changed;
}

bool NvGtkHost::handle_paste_shortcut(uint32_t flags) {
  const uint32_t modal = tree_.top_layer().topmost_modal();
  uint32_t target = 0u;
  bool has_listener = false;
  if (focused_node_id_ != 0u) {
    if (GtkNodeView* const* found = tree_.find(focused_node_id_); found != nullptr && *found != nullptr) {
      int depth = 0;
      for (const GtkNodeView* v = *found; v != nullptr && depth < 512; v = logical_parent_of(v), ++depth) {
        if (v->sem.disabled) return false;
        if (!has_listener && v->wants_paste) { target = v->id; has_listener = true; }
        if ((modal != 0u && v->id == modal) || tree_.top_layer().find(v->id) != nullptr) break;
      }
      if (target == 0u) target = (*found)->id;
    } else {
      target = focused_node_id_;
    }
  } else {
    target = modal != 0u ? modal : 1u;
    if (GtkNodeView* const* r = tree_.find(target); r != nullptr && *r != nullptr && (*r)->sem.disabled) {
      return false;
    }
  }
  if (!has_listener) {
    if (GtkNodeView* const* r = tree_.find(target); r != nullptr && *r != nullptr && (*r)->wants_paste) {
      has_listener = true;
    }
  }
  GdkClipboard* cb = root_widget_ != nullptr ? gtk_widget_get_clipboard(root_widget_) : nullptr;
  if (cb == nullptr) return false;
  if (GdkContentProvider* prov = gdk_clipboard_get_content(cb); prov != nullptr) {
    GValue val = G_VALUE_INIT;
    g_value_init(&val, G_TYPE_STRING);
    if (gdk_content_provider_get_value(prov, &val, nullptr)) {
      const char* s = g_value_get_string(&val);
      std::optional<std::string_view> opt_text = s != nullptr ? std::optional<std::string_view>(s) : std::nullopt;
      uint32_t disp = NV_INPUT_DISPOSITION_PASS_THROUGH;
      (void)dispatch_paste_ex(target, opt_text, std::nullopt, {}, false, flags, &disp);
      g_value_unset(&val);
      return host::key_default_prevented(disp);
    }
    g_value_unset(&val);
  }
  if (!has_listener) return false;
  struct AsyncPasteCtx {
    NvGtkHost* host;
    std::shared_ptr<std::atomic<bool>> alive;
    uint32_t target;
    uint32_t focused_at_key;
    uint32_t modal_at_key;
    uint32_t flags;
  };
  auto* ctx = new AsyncPasteCtx{this, alive_, target, focused_node_id_, modal, flags};
  gdk_clipboard_read_text_async(
      cb, nullptr,
      [](GObject* source, GAsyncResult* res, gpointer user_data) {
        std::unique_ptr<AsyncPasteCtx> c(static_cast<AsyncPasteCtx*>(user_data));
        gchar* raw = gdk_clipboard_read_text_finish(GDK_CLIPBOARD(source), res, nullptr);
        if (raw == nullptr) return;
        if (c->alive->load(std::memory_order_acquire)) {
          if (c->host->focused_node_id_ != c->focused_at_key ||
              c->host->tree_.top_layer().topmost_modal() != c->modal_at_key) {
            g_free(raw);
            return;
          }
          GtkNodeView* const* found = c->host->tree_.find(c->target);
          if (found != nullptr && *found != nullptr && !(*found)->sem.disabled) {
            uint32_t disp = NV_INPUT_DISPOSITION_PASS_THROUGH;
            (void)c->host->dispatch_paste_ex(c->target, std::string_view(raw), std::nullopt, {}, false, c->flags, &disp);
            if (c->alive->load(std::memory_order_acquire) && !host::key_default_prevented(disp) &&
                c->focused_at_key != 0u && c->host->focused_node_id_ == c->focused_at_key) {
              if (GtkNodeView* const* fv = c->host->tree_.find(c->focused_at_key);
                  fv != nullptr && *fv != nullptr && (*fv)->widget != nullptr) {
                if (GTK_IS_EDITABLE((*fv)->widget)) {
                  GtkEditable* ed = GTK_EDITABLE((*fv)->widget);
                  if (gtk_editable_get_editable(ed)) {
                    gtk_editable_delete_selection(ed);
                    int pos = gtk_editable_get_position(ed);
                    gtk_editable_insert_text(ed, raw, -1, &pos);
                    gtk_editable_set_position(ed, pos);
                  }
                } else if (GTK_IS_TEXT_VIEW((*fv)->widget)) {
                  GtkTextView* tv = GTK_TEXT_VIEW((*fv)->widget);
                  if (gtk_text_view_get_editable(tv)) {
                    GtkTextBuffer* tb = gtk_text_view_get_buffer(tv);
                    if (tb != nullptr) {
                      gtk_text_buffer_delete_selection(tb, TRUE, TRUE);
                      gtk_text_buffer_insert_at_cursor(tb, raw, -1);
                    }
                  }
                }
              }
            }
          }
        }
        g_free(raw);
      },
      ctx);
  return true;
}

bool NvGtkHost::dispatch_native_text_key(uint32_t node_id, bool pressed, guint keyval, guint keycode,
                                         GdkModifierType state, bool composing, GdkEvent* current_event) {
  if (current_event != nullptr && last_capture_key_.event == current_event &&
      last_capture_key_.time == gdk_event_get_time(current_event) && last_capture_key_.keyval == keyval &&
      last_capture_key_.keycode == keycode && last_capture_key_.state == state && last_capture_key_.pressed == pressed) {
    last_capture_key_ = {};
    return false;
  }
  last_capture_key_ = {};
  const gtk_internal::MappedKey mapped = gtk_internal::map_gdk_key(keyval, keycode, state);
  if (mapped.key.empty()) return false;
  const NvInteractionEvent kind = pressed ? NV_INTERACTION_EVENT_KEY_DOWN : NV_INTERACTION_EVENT_KEY_UP;
  const uint32_t flags = mapped.flags | NV_EVENT_FLAG_IN_TEXT_INPUT | (composing ? NV_EVENT_FLAG_COMPOSING : 0u);
  const uint32_t target = find_key_target(node_id, kind);
  if (target == 0u) return false;
  uint32_t disp = NV_INPUT_DISPOSITION_PASS_THROUGH;
  (void)dispatch_key_ex(target, kind, mapped.key, mapped.code, flags, mapped.key_code, &disp);
  return pressed && !composing && host::key_default_prevented(disp);
}

}  // namespace nv::gtk
