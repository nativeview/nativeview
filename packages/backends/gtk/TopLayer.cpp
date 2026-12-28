// Top layer of `NvGtkHost` over the shared `host::TopLayerPolicy` (no host-side copy of it):
// - open overlays are reparented into `top_layer_fixed_` back to front; a closed (or un-hoisted)
//   overlay's view nests back under its scene parent, hidden by its `NONE` box kind, its subtree
//   kept alive (`RetainedTree` keep-alive);
// - a pooled scrim sits behind every modal / `BACKDROP_SCRIM` overlay: it blocks pointer and wheel
//   input below and paints the item's `backdrop_color` when `BACKDROP_SCRIM` is set;
// - light-dismiss runs on primary pointer DOWN from a capture-phase gesture on the host widget
//   (`host::top_layer_press`): a non-modal light-dismiss lets the press through, a modal swallows it;
// - modal inertness: the content (and overlays below the topmost modal) is non-targetable,
//   non-focusable and hidden from accessibility, never insensitive; focus is trapped in the modal
//   and restored to its opener when it closes (`host::OverlayFocusRestore`).
#include <nv/gtk/internal.hpp>

#include <nv/host/top_layer_scene.hpp>

#include <algorithm>
#include <cmath>
#include <memory>
#include <unordered_map>

namespace nv::gtk {

using gtk_internal::px;

namespace gtk_internal {

GtkNodeView* view_at_or_above(GtkWidget* widget) noexcept {
  for (GtkWidget* w = widget; w != nullptr; w = gtk_widget_get_parent(w)) {
    if (auto* v = static_cast<GtkNodeView*>(g_object_get_data(G_OBJECT(w), kViewKey))) return v;
  }
  return nullptr;
}

}  // namespace gtk_internal

namespace {

void on_scrim_draw(GtkDrawingArea*, cairo_t* cr, int width, int height, gpointer data) {
  const auto* slot = static_cast<const GtkScrimSlot*>(data);
  if (slot == nullptr || !slot->paint || slot->color.a == 0u || width <= 0 || height <= 0) return;
  cairo_set_source_rgba(cr, slot->color.r / 255.0, slot->color.g / 255.0, slot->color.b / 255.0, slot->color.a / 255.0);
  cairo_rectangle(cr, 0.0, 0.0, static_cast<double>(width), static_cast<double>(height));
  cairo_fill(cr);
}

gboolean on_scrim_scroll(GtkEventControllerScroll*, gdouble, gdouble, gpointer) { return TRUE; }

uint16_t buttons_from_gdk_state(GdkModifierType state) noexcept {
  uint16_t b = 0u;
  if ((state & GDK_BUTTON1_MASK) != 0) b |= 1u;
  if ((state & GDK_BUTTON3_MASK) != 0) b |= 2u;
  if ((state & GDK_BUTTON2_MASK) != 0) b |= 4u;
  return b;
}

uint8_t button_from_gdk(guint btn) noexcept {
  switch (btn) {
    case GDK_BUTTON_PRIMARY: return 0u;
    case GDK_BUTTON_MIDDLE: return 1u;
    case GDK_BUTTON_SECONDARY: return 2u;
    default: return static_cast<uint8_t>(std::min<guint>(btn > 0u ? btn - 1u : 0u, 7u));
  }
}

struct GtkReleaseClearCtx {
  std::weak_ptr<std::atomic<bool>> alive;
  NvGtkHost* host;
  uint64_t gen;
};

gboolean clear_gtk_raw_release_idle(gpointer data) {
  std::unique_ptr<GtkReleaseClearCtx> ctx(static_cast<GtkReleaseClearCtx*>(data));
  if (const auto a = ctx->alive.lock(); a && a->load(std::memory_order_acquire)) {
    ctx->host->clear_raw_pointer_release_if(ctx->gen);
  }
  return G_SOURCE_REMOVE;
}

/// `ev`'s position in the coordinates of `ctrl`'s widget (the host widget).
graphene_point_t widget_point(GtkEventControllerLegacy* ctrl, GdkEvent* ev) {
  double sx = 0.0, sy = 0.0;
  (void)gdk_event_get_position(ev, &sx, &sy);
  graphene_point_t out = GRAPHENE_POINT_INIT(static_cast<float>(sx), static_cast<float>(sy));
  if (GtkWidget* w = gtk_event_controller_get_widget(GTK_EVENT_CONTROLLER(ctrl)); w != nullptr) {
    if (GtkNative* native = gtk_widget_get_native(w); native != nullptr) {
      double nx = 0.0, ny = 0.0;
      gtk_native_get_surface_transform(native, &nx, &ny);
      graphene_point_t src = GRAPHENE_POINT_INIT(static_cast<float>(sx - nx), static_cast<float>(sy - ny));
      graphene_point_t dst = GRAPHENE_POINT_INIT_ZERO;
      if (gtk_widget_compute_point(GTK_WIDGET(native), w, &src, &dst)) out = dst;
    }
  }
  return out;
}

constexpr uint32_t kClaim = NV_POINTER_OUTCOME_MODAL_BARRIER | NV_POINTER_OUTCOME_CLAIMED | NV_POINTER_OUTCOME_CONSUMED;

gboolean on_host_legacy_event(GtkEventControllerLegacy* ctrl, GdkEvent* ev, gpointer data) {
  auto* host = static_cast<NvGtkHost*>(data);
  if (host == nullptr || ev == nullptr) return FALSE;
  const GdkEventType type = gdk_event_get_event_type(ev);
  if (type == GDK_TOUCHPAD_PINCH) {
    const graphene_point_t p = widget_point(ctrl, ev);
    return (host->dispatch_touchpad_pinch(ev, p.x, p.y) & kClaim) != 0u ? TRUE : FALSE;
  }
  NvInteractionEvent kind = NV_INTERACTION_EVENT_POINTER_MOVE;
  uint8_t pointer_type = NV_POINTER_TYPE_MOUSE;
  uint8_t button = 0u;
  uint16_t buttons = buttons_from_gdk_state(gdk_event_get_modifier_state(ev));
  uint32_t pointer_id = 1u;
  bool remove_touch = false;

  switch (type) {
    case GDK_BUTTON_PRESS:
      kind = NV_INTERACTION_EVENT_POINTER_DOWN;
      button = button_from_gdk(gdk_button_event_get_button(ev));
      buttons |= nv::host::w3c_button_bit(button);
      break;
    case GDK_BUTTON_RELEASE:
      kind = NV_INTERACTION_EVENT_POINTER_UP;
      button = button_from_gdk(gdk_button_event_get_button(ev));
      buttons &= static_cast<uint16_t>(~nv::host::w3c_button_bit(button));
      break;
    case GDK_MOTION_NOTIFY:
      kind = NV_INTERACTION_EVENT_POINTER_MOVE;
      break;
    case GDK_LEAVE_NOTIFY:
      kind = NV_INTERACTION_EVENT_POINTER_LEAVE;
      break;
    case GDK_TOUCH_BEGIN:
      kind = NV_INTERACTION_EVENT_POINTER_DOWN;
      pointer_type = NV_POINTER_TYPE_TOUCH;
      pointer_id = host->touch_id_for(gdk_event_get_event_sequence(ev), true);
      buttons = 1u;
      break;
    case GDK_TOUCH_UPDATE:
      kind = NV_INTERACTION_EVENT_POINTER_MOVE;
      pointer_type = NV_POINTER_TYPE_TOUCH;
      pointer_id = host->touch_id_for(gdk_event_get_event_sequence(ev), false);
      buttons = 1u;
      break;
    case GDK_TOUCH_END:
      kind = NV_INTERACTION_EVENT_POINTER_UP;
      pointer_type = NV_POINTER_TYPE_TOUCH;
      pointer_id = host->touch_id_for(gdk_event_get_event_sequence(ev), false);
      buttons = 0u;
      remove_touch = true;
      break;
    case GDK_TOUCH_CANCEL:
      kind = NV_INTERACTION_EVENT_POINTER_CANCEL;
      pointer_type = NV_POINTER_TYPE_TOUCH;
      pointer_id = host->touch_id_for(gdk_event_get_event_sequence(ev), false);
      buttons = 0u;
      remove_touch = true;
      break;
    default:
      return FALSE;
  }
  if (pointer_id == 0u) return FALSE;

  const graphene_point_t p = widget_point(ctrl, ev);
  const float x = p.x, y = p.y;
  NvPointerExt ext{};
  const NvPointerExt* ext_ptr = nullptr;
  if (GdkDeviceTool* tool = gdk_event_get_device_tool(ev); tool != nullptr) {
    const GdkDeviceToolType tt = gdk_device_tool_get_tool_type(tool);
    if (tt == GDK_DEVICE_TOOL_TYPE_PEN || tt == GDK_DEVICE_TOOL_TYPE_ERASER) pointer_type = NV_POINTER_TYPE_PEN;
  }
  double pressure = 0.0;
  if (gdk_event_get_axis(ev, GDK_AXIS_PRESSURE, &pressure) && pressure > 0.0) {
    ext.pressure = std::clamp(static_cast<float>(pressure), 0.0f, 1.0f);
    ext_ptr = &ext;
  }
  const uint64_t ts_us = static_cast<uint64_t>(gdk_event_get_time(ev)) * 1000ULL;
  if (remove_touch) host->erase_touch_id(gdk_event_get_event_sequence(ev));
  const uint32_t outcome = host->dispatch_raw_pointer(kind, x, y, pointer_id, pointer_type, button, buttons, ext_ptr, ts_us);
  return (outcome & kClaim) != 0u ? TRUE : FALSE;
}

/// Inert content: no pointer target, no focus, hidden from assistive technologies; never
/// insensitive (no disabled styling, no "dimmed" announcement).
void set_widget_inert(GtkWidget* w, bool inert, bool a11y_hidden) {
  gtk_widget_set_can_target(w, inert ? FALSE : TRUE);
  gtk_widget_set_can_focus(w, inert ? FALSE : TRUE);
  gtk_accessible_update_state(GTK_ACCESSIBLE(w), GTK_ACCESSIBLE_STATE_HIDDEN, (inert || a11y_hidden) ? TRUE : FALSE, -1);
}

}  // namespace

void NvGtkHost::report_gesture_settings() {
  if (!session_) return;
  GtkSettings* settings = gtk_settings_get_default();
  if (settings == nullptr) return;
  gint drag_px = 0, dbl_ms = 0, lp_ms = 0;
  gboolean enable_anim = TRUE;
  g_object_get(settings, "gtk-dnd-drag-threshold", &drag_px, "gtk-double-click-time", &dbl_ms,
               "gtk-enable-animations", &enable_anim, nullptr);
  if (g_object_class_find_property(G_OBJECT_GET_CLASS(settings), "gtk-long-press-time") != nullptr) {
    g_object_get(settings, "gtk-long-press-time", &lp_ms, nullptr);
  }
  NvGestureSettings gs{};
  if (drag_px > 0) gs.mouse_drag_slop_px = static_cast<float>(drag_px);
  if (dbl_ms > 0) gs.double_tap_ms = static_cast<NvDurationMs>(dbl_ms);
  if (lp_ms > 0) gs.long_press_ms = static_cast<NvDurationMs>(lp_ms);
  (void)session_->set_gesture_settings(&gs);
  components_.set_reduced_motion(enable_anim == FALSE);
  update_live_paint_timer();
  (void)session_->set_reduced_motion(enable_anim == FALSE);
}

void NvGtkHost::install_top_layer_press() {
  press_gesture_ = gtk_event_controller_legacy_new();
  gtk_event_controller_set_propagation_phase(press_gesture_, GTK_PHASE_CAPTURE);
  g_signal_connect(press_gesture_, "event", host::to_gcallback(&on_host_legacy_event), this);
  gtk_widget_add_controller(overlay_wrapper_, press_gesture_);
  report_gesture_settings();
  if (GtkSettings* settings = gtk_settings_get_default(); settings != nullptr) {
    const auto on_changed = +[](GObject*, GParamSpec*, gpointer data) {
      static_cast<NvGtkHost*>(data)->report_gesture_settings();
    };
    g_signal_connect(settings, "notify::gtk-dnd-drag-threshold", host::to_gcallback(on_changed), this);
    g_signal_connect(settings, "notify::gtk-double-click-time", host::to_gcallback(on_changed), this);
    g_signal_connect(settings, "notify::gtk-enable-animations", host::to_gcallback(on_changed), this);
  }
}

uint32_t NvGtkHost::touch_id_for(GdkEventSequence* seq, bool create) {
  if (seq == nullptr) return 1u;
  if (const auto it = touch_ids_.find(seq); it != touch_ids_.end()) return it->second;
  if (!create) return 0u;
  const uint32_t id = next_touch_id_++;
  if (next_touch_id_ < 2u) next_touch_id_ = 2u;
  touch_ids_.emplace(seq, id);
  return id;
}

void NvGtkHost::erase_touch_id(GdkEventSequence* seq) {
  if (seq != nullptr) touch_ids_.erase(seq);
}

void NvGtkHost::clear_raw_pointer_release_if(uint64_t gen) noexcept {
  if (raw_release_gen_ == gen) raw_pointer_handled_release_ = false;
}

bool NvGtkHost::owns_native_pointer_at(float x, float y) const noexcept {
  const auto check_chain = [&](GtkWidget* start) noexcept -> bool {
    for (GtkWidget* w = start; w != nullptr; w = gtk_widget_get_parent(w)) {
      if (const auto* v = static_cast<const GtkNodeView*>(g_object_get_data(G_OBJECT(w), kViewKey))) {
        if (v->kind == WidgetKind::NativeComponent && components_.owns_native_pointer(v->primary_slot, v->id, v->widget)) {
          return true;
        }
      }
    }
    return false;
  };
  GtkWidget* picked = overlay_wrapper_ != nullptr ? gtk_widget_pick(overlay_wrapper_, x, y, GTK_PICK_DEFAULT) : nullptr;
  if (picked != nullptr) {
    if (check_chain(picked)) return true;
    if (gtk_internal::view_at_or_above(picked) != nullptr) return false;
    if (top_layer_fixed_ != nullptr &&
        (picked == top_layer_fixed_ || gtk_widget_is_ancestor(picked, top_layer_fixed_))) {
      return false;
    }
  }
  uint32_t hit_id = 0u;
  if (session_ && session_->runtime().hit_test_painted(x, y, &hit_id) == NV_RUNTIME_OK && hit_id != 0u) {
    GtkNodeView* const* found = const_cast<host::RetainedTree<Adapter>&>(tree_).find(hit_id);
    if (found != nullptr && *found != nullptr && check_chain((*found)->widget)) return true;
  }
  return false;
}

uint32_t NvGtkHost::dispatch_raw_pointer(NvInteractionEvent kind, float x, float y, uint32_t pointer_id,
                                         uint8_t pointer_type, uint8_t button, uint16_t buttons,
                                         const NvPointerExt* ext, uint64_t timestamp_us) {
  if (syncing_ || !session_ || !session_->has_app()) return 0u;
  if (kind == NV_INTERACTION_EVENT_POINTER_DOWN && button == 0u) {
    yielded_native_pointers_.erase(pointer_id);
    if (owns_native_pointer_at(x, y)) {
      raw_pointer_handled_release_ = false;
      const auto alive = alive_;
      if (!tree_.top_layer().empty()) {
        const bool blocked = press_top_layer(x, y);
        if (!alive->load(std::memory_order_acquire)) return blocked ? NV_POINTER_OUTCOME_MODAL_BARRIER : 0u;
        if (blocked) return NV_POINTER_OUTCOME_MODAL_BARRIER;
      }
      yielded_native_pointers_.insert(pointer_id);
      return 0u;
    }
  } else if (kind == NV_INTERACTION_EVENT_POINTER_MOVE && yielded_native_pointers_.contains(pointer_id)) {
    if (pointer_type == NV_POINTER_TYPE_MOUSE && (buttons & 1u) == 0u) {
      yielded_native_pointers_.erase(pointer_id);
    } else {
      raw_pointer_handled_release_ = false;
      return 0u;
    }
  } else if ((kind == NV_INTERACTION_EVENT_POINTER_CANCEL ||
              (kind == NV_INTERACTION_EVENT_POINTER_UP && button == 0u)) &&
             yielded_native_pointers_.erase(pointer_id) > 0u) {
    raw_pointer_handled_release_ = false;
    return 0u;
  }
  const auto alive = alive_;
  const uint32_t outcome =
      session_->dispatch_pointer_raw(kind, x, y, pointer_id, pointer_type, button, buttons, ext, timestamp_us);
  if (!alive->load(std::memory_order_acquire)) return outcome;
  if (kind == NV_INTERACTION_EVENT_POINTER_UP && button == 0u &&
      (outcome & NV_POINTER_OUTCOME_TARGETED) != 0u && (outcome & kClaim) == 0u) {
    raw_pointer_handled_release_ = true;
    const uint64_t gen = ++raw_release_gen_;
    auto* ctx = new GtkReleaseClearCtx{alive_, this, gen};
    g_idle_add_full(G_PRIORITY_HIGH, &clear_gtk_raw_release_idle, ctx, nullptr);
  } else {
    raw_pointer_handled_release_ = false;
  }
  sync_views();
  return outcome;
}

uint32_t NvGtkHost::dispatch_touchpad_pinch(GdkEvent* ev, float x, float y) {
  const GdkTouchpadGesturePhase phase = gdk_touchpad_event_get_gesture_phase(ev);
  if (syncing_ || !session_ || !session_->has_app()) {
    if (phase != GDK_TOUCHPAD_GESTURE_PHASE_UPDATE) touchpad_pinch_.begin();  // never strand a stream
    return 0u;
  }
  // GDK reports the scale since the gesture began and a clockwise per-event angle delta in radians
  // (Wayland `zwp_pointer_gesture_pinch_v1` / XI2.4 degrees, converted by GDK).
  const uint32_t flags = gtk_internal::gdk_modifier_flags(gdk_event_get_modifier_state(ev));
  const uint64_t ts = static_cast<uint64_t>(gdk_event_get_time(ev)) * 1000ULL;
  if (phase == GDK_TOUCHPAD_GESTURE_PHASE_BEGIN) {
    const uint32_t stale = cancel_touchpad_pinch();  // a stream whose end never arrived
    touchpad_pinch_.begin();
    return stale;
  }
  const auto alive = alive_;
  const auto is_alive = [&alive] { return alive->load(std::memory_order_acquire); };
  uint32_t outcome = 0u;
  if (phase == GDK_TOUCHPAD_GESTURE_PHASE_UPDATE) {
    outcome = touchpad_pinch_.magnify_cumulative(*session_, x, y, gdk_touchpad_event_get_pinch_scale(ev), flags, ts);
    if (!alive->load(std::memory_order_acquire)) return outcome;
    outcome |= touchpad_pinch_.rotate(*session_, x, y, static_cast<float>(gdk_touchpad_event_get_pinch_angle_delta(ev)),
                                      flags, ts);
  } else {
    outcome = touchpad_pinch_.end_at(*session_, x, y, phase == GDK_TOUCHPAD_GESTURE_PHASE_CANCEL, flags, ts, is_alive);
  }
  if (is_alive()) sync_views();
  return outcome;
}

uint32_t NvGtkHost::cancel_touchpad_pinch() {
  if (!touchpad_pinch_.active()) return 0u;
  if (syncing_ || !session_ || !session_->has_app()) {
    touchpad_pinch_.begin();
    return 0u;
  }
  const auto alive = alive_;
  const auto is_alive = [&alive] { return alive->load(std::memory_order_acquire); };
  const uint32_t outcome = touchpad_pinch_.end(*session_, true, 0u, 0u, is_alive);
  if (is_alive()) sync_views();
  return outcome;
}

bool NvGtkHost::consume_raw_pointer_release() noexcept {
  const bool handled = raw_pointer_handled_release_;
  raw_pointer_handled_release_ = false;
  return handled;
}

bool NvGtkHost::press_top_layer(float x, float y) {
  if (syncing_ || tree_.top_layer().empty()) return false;
  GtkWidget* picked = overlay_wrapper_ != nullptr ? gtk_widget_pick(overlay_wrapper_, x, y, GTK_PICK_DEFAULT) : nullptr;
  uint32_t hit_id = 0u;
  if (const GtkNodeView* hit = gtk_internal::view_at_or_above(picked); hit != nullptr) {
    hit_id = hit->id;
  } else if (session_ && (picked == nullptr || top_layer_fixed_ == nullptr ||
                          (picked != top_layer_fixed_ && !gtk_widget_is_ancestor(picked, top_layer_fixed_)))) {
    (void)session_->runtime().hit_test_painted(x, y, &hit_id);
  }
  const auto alive = alive_;
  const host::PressResult r = session_->press_top_layer(x, y, hit_id);
  if (!alive->load(std::memory_order_acquire)) return r.modal_barrier;
  if (r.outcome == host::PressOutcome::LightDismiss) sync_views();
  return r.modal_barrier;
}

GtkScrimSlot& NvGtkHost::scrim_slot(size_t index) {
  if (index == scrim_pool_.size()) {
    auto slot = std::make_unique<GtkScrimSlot>();
    slot->widget = gtk_drawing_area_new();
    g_object_ref_sink(slot->widget);
    gtk_drawing_area_set_draw_func(GTK_DRAWING_AREA(slot->widget), &on_scrim_draw, slot.get(), nullptr);
    gtk_accessible_update_state(GTK_ACCESSIBLE(slot->widget), GTK_ACCESSIBLE_STATE_HIDDEN, TRUE, -1);
    slot->scroll = gtk_event_controller_scroll_new(GTK_EVENT_CONTROLLER_SCROLL_BOTH_AXES);
    gtk_event_controller_set_propagation_phase(slot->scroll, GTK_PHASE_CAPTURE);
    g_signal_connect(slot->scroll, "scroll", host::to_gcallback(&on_scrim_scroll), nullptr);
    gtk_widget_add_controller(slot->widget, slot->scroll);
    scrim_pool_.push_back(std::move(slot));
  }
  return *scrim_pool_[index];
}

void NvGtkHost::Adapter::set_top_layers(std::span<const host::TopLayerEntry<Handle>> entries) {
  const host::TopLayerPolicy policy = host->tree_.top_layer();
  GtkWidget* const layer = host->top_layer_fixed_;
  const int vw = std::max(1, px(host->config_.width));
  const int vh = std::max(1, px(host->config_.height));
  size_t scrims = 0u;
  GtkWidget* prev = nullptr;
  const auto place = [&](GtkWidget* w) {
    const bool moved = gtk_widget_get_parent(w) != layer;
    if (moved) {
      host->mark_scroll_extents(gtk_widget_get_parent(w));
      gtk_internal::detach_from_parent(w);
    }
    if (moved || gtk_widget_get_prev_sibling(w) != prev) gtk_widget_insert_after(w, layer, prev);
    prev = w;
  };
  for (size_t i = 0u; i < entries.size(); ++i) {
    GtkNodeView* v = entries[i].handle != nullptr ? *entries[i].handle : nullptr;
    if (v == nullptr) continue;
    const NvOverlayItem& ov = entries[i].item;
    if (host::overlay_blocks_input(ov)) {
      GtkScrimSlot& slot = host->scrim_slot(scrims++);
      const host::ScrimColor color = host::ScrimColor::of(ov);
      const bool paint = color.painted();
      const bool repaint = slot.paint != paint || slot.color != color;
      slot.paint = paint;
      slot.color = color;
      gtk_widget_set_size_request(slot.widget, vw, vh);
      place(slot.widget);
      gtk_fixed_move(GTK_FIXED(layer), slot.widget, 0.0, 0.0);
      if (repaint) gtk_widget_queue_draw(slot.widget);
    }
    place(v->widget);
    {
      host::ScopedBoolFlag guard(v->scrolling_programmatically,
                                 v->kind == WidgetKind::Scrolled || v->scrolling_programmatically);
      gtk_widget_set_size_request(v->widget, px(ov.width) > 0 ? px(ov.width) : -1, px(ov.height) > 0 ? px(ov.height) : -1);
    }
    place_in_fixed(layer, *v, ov.x, ov.y);
    host->set_overlay_inert(*v, policy.is_inert(i));
  }
  host->active_scrim_count_ = scrims;
  // Closed overlays (and unused scrims): detached; their views stay alive and interactive for reopening.
  while (GtkWidget* extra = prev != nullptr ? gtk_widget_get_next_sibling(prev) : gtk_widget_get_first_child(layer)) {
    gtk_fixed_remove(GTK_FIXED(layer), extra);
    if (auto* v = static_cast<GtkNodeView*>(g_object_get_data(G_OBJECT(extra), kViewKey))) host->set_overlay_inert(*v, false);
  }
  gtk_widget_set_visible(layer, prev != nullptr ? TRUE : FALSE);
  host->set_background_inert(policy.topmost_modal() != 0u);
}

void NvGtkHost::set_overlay_inert(GtkNodeView& v, bool inert) {
  if (v.inert == inert) return;
  v.inert = inert;
  set_widget_inert(v.widget, inert, v.sem.hidden);
}

void NvGtkHost::set_background_inert(bool inert) {
  if (background_inert_ == inert) return;
  background_inert_ = inert;
  set_widget_inert(viewport_widget_, inert, false);
}

void NvGtkHost::settle_overlay_focus() {
  // The focus moves below dispatch blur / focus and sync again: settle once, at the outermost sync.
  if (settling_focus_) return;
  settling_focus_ = true;
  const auto alive = alive_;
  const auto live = [&] { return alive->load(std::memory_order_acquire); };
  host::settle_overlay_focus(
      session_->runtime(), modal_focus_, [&] { return focused_node_id_; },
      [&](uint32_t node) { (void)set_focused_node(node); return live(); },
      [&] { (void)step_tab_focus(false); return live(); });
  if (live()) settling_focus_ = false;
}

void NvGtkHost::clear_top_layer_scrims() {
  if (GtkSettings* s = gtk_settings_get_default()) g_signal_handlers_disconnect_by_data(s, this);
  for (auto& slot : scrim_pool_) {
    gtk_drawing_area_set_draw_func(GTK_DRAWING_AREA(slot->widget), nullptr, nullptr, nullptr);
    gtk_widget_remove_controller(slot->widget, slot->scroll);
    gtk_internal::detach_from_parent(slot->widget);
    g_object_unref(slot->widget);
  }
  scrim_pool_.clear(); active_scrim_count_ = 0u; touch_ids_.clear();
  raw_pointer_handled_release_ = false; ++raw_release_gen_;
}

std::optional<host::ScrimColor> NvGtkHost::scrim_color(size_t index) const noexcept {
  return (index < active_scrim_count_ && scrim_pool_[index]->paint) ? std::optional(scrim_pool_[index]->color) : std::nullopt;
}

void NvGtkHost::resize_active_scrims() {
  const int vw = std::max(1, px(config_.width)), vh = std::max(1, px(config_.height));
  for (size_t i = 0u; i < active_scrim_count_; ++i) gtk_widget_set_size_request(scrim_pool_[i]->widget, vw, vh);
}

uint32_t NvGtkHost::node_id_for_widget(GtkWidget* widget) const noexcept {
  for (GtkWidget* cur = widget; cur != nullptr && cur != overlay_wrapper_; cur = gtk_widget_get_parent(cur)) {
    if (auto* v = static_cast<GtkNodeView*>(g_object_get_data(G_OBJECT(cur), kViewKey)); v != nullptr && v->id != 0u) return v->id;
  }
  return 0u;
}

uint32_t NvGtkHost::dispatch_pointer_scrub(NvInteractionEvent kind, float x, float y, uint32_t pointer_id,
                                           uint8_t pointer_type, uint32_t node) {
  if (syncing_ || !session_) return 0u;
  const auto alive = alive_;
  const uint32_t outcome = session_->dispatch_pointer_scrub(kind, x, y, pointer_id, pointer_type, node);
  if (alive->load(std::memory_order_acquire)) sync_views();
  return outcome;
}

bool NvGtkHost::push_keyboard_insets(float height_px, uint16_t animation_duration_ms, uint16_t flags) {
  if (!session_) return false;
  const auto alive = alive_;
  const float h = (std::isfinite(height_px) && height_px > 0.0f) ? height_px : 0.0f;
  uint16_t clean_flags = static_cast<uint16_t>(flags & 0x0007u);
  if (h <= 0.0f) clean_flags = static_cast<uint16_t>(clean_flags & ~static_cast<uint16_t>(NV_KEYBOARD_INSET_FLAG_VISIBLE));
  if (has_keyboard_insets_ && last_keyboard_height_ == h && last_keyboard_flags_ == clean_flags &&
      last_keyboard_duration_ == animation_duration_ms) return false;
  NvKeyboardInsets rec{h, animation_duration_ms, clean_flags};
  if (session_->push_host_event(NV_SERVICE_WINDOW, NV_EVENT_WINDOW_KEYBOARD_INSETS,
                                std::span<const uint8_t>(reinterpret_cast<const uint8_t*>(&rec), sizeof(rec))) != NV_RUNTIME_OK) return false;
  if (!alive->load(std::memory_order_acquire)) return true;
  has_keyboard_insets_ = true; last_keyboard_height_ = h; last_keyboard_duration_ = animation_duration_ms; last_keyboard_flags_ = clean_flags;
  if (!syncing_) (void)pump();
  if (!alive->load(std::memory_order_acquire)) return true;
  const bool visible = (clean_flags & NV_KEYBOARD_INSET_FLAG_VISIBLE) != 0u && h > 0.5f;
  if (visible) (void)reveal_focused_above_keyboard();
  else restore_keyboard_scroll_reveals();
  return true;
}

namespace {

std::pair<float, float> gtk_view_vertical_span(const NvGtkHost& host, const GtkNodeView& v,
                                               const std::function<const GtkNodeView*(const GtkNodeView*)>& parent_fn) {
  graphene_rect_t bounds{};
  if (v.widget != nullptr && gtk_widget_get_height(v.widget) > 0 && gtk_widget_compute_bounds(v.widget, host.host_widget(), &bounds)) {
    return {bounds.origin.y, bounds.origin.y + bounds.size.height};
  }
  float y = 0.0f;
  for (const GtkNodeView* cur = &v; cur != nullptr; cur = parent_fn(cur)) {
    y += cur->effective_local().y + cur->sticky_dy;
    if (const GtkNodeView* p = parent_fn(cur); p != nullptr && p->kind == WidgetKind::Scrolled && p->widget != nullptr) {
      if (GtkAdjustment* va = gtk_scrolled_window_get_vadjustment(GTK_SCROLLED_WINDOW(p->widget))) y -= static_cast<float>(gtk_adjustment_get_value(va));
    }
  }
  return {y, y + v.effective_local().height};
}

double gtk_scroller_max_y(const GtkNodeView& sc, GtkAdjustment* vadj) noexcept {
  const double lower = gtk_adjustment_get_lower(vadj), upper = gtk_adjustment_get_upper(vadj);
  const double adj_max = std::max(lower, upper - gtk_adjustment_get_page_size(vadj));
  const double lay_max = std::max(0.0, static_cast<double>(sc.content_height() - sc.effective_local().height));
  return upper > lower + 0.5 ? adj_max : lay_max;
}

void gtk_apply_scroller_y(NvGtkHost& host, GtkNodeView& sc, GtkScrolledWindow* sw, GtkAdjustment* vadj, double target_y) {
  { host::ScopedBoolFlag guard(sc.scrolling_programmatically); gtk_adjustment_set_value(vadj, target_y); }
  GtkAdjustment* hadj = gtk_scrolled_window_get_hadjustment(sw);
  const float max_x = hadj ? static_cast<float>(std::max(0.0, gtk_adjustment_get_upper(hadj) - gtk_adjustment_get_page_size(hadj))) : 0.0f;
  const float cx = host::native_scroll_x_to_core(hadj ? static_cast<float>(gtk_adjustment_get_value(hadj)) : 0.0f, max_x, sc.is_rtl);
  (void)host.dispatch_scroll(sc.id, cx, static_cast<float>(target_y), sc.content_width(), sc.content_height());
}

}  // namespace

void NvGtkHost::restore_keyboard_scroll_reveals() {
  if (saved_keyboard_scrolls_.empty()) return;
  const auto saved = std::exchange(saved_keyboard_scrolls_, {});
  const auto alive = alive_;
  for (const auto& rec : saved) {
    if (!alive->load(std::memory_order_acquire)) return;
    GtkNodeView* const* found = tree_.find(rec.scroller_id);
    if (found == nullptr || *found == nullptr || (*found)->kind != WidgetKind::Scrolled || (*found)->widget == nullptr) continue;
    GtkNodeView& sc = **found; GtkScrolledWindow* sw = GTK_SCROLLED_WINDOW(sc.widget);
    if (GtkAdjustment* va = gtk_scrolled_window_get_vadjustment(sw)) {
      const double cur_y = gtk_adjustment_get_value(va), lo = gtk_adjustment_get_lower(va), mx = gtk_scroller_max_y(sc, va);
      const double ty = (std::abs(cur_y - rec.last_revealed_y) <= 1.0) ? std::clamp(rec.saved_y, lo, mx) : std::clamp(cur_y, lo, mx);
      if (std::abs(ty - cur_y) > 0.5) gtk_apply_scroller_y(*this, sc, sw, va, ty);
    }
  }
}

bool NvGtkHost::reveal_focused_above_keyboard() {
  if (syncing_ || focused_node_id_ == 0u) return false;
  const bool visible = (last_keyboard_flags_ & NV_KEYBOARD_INSET_FLAG_VISIBLE) != 0u && last_keyboard_height_ > 0.5f;
  if (!visible) return false;
  const bool os_resize = (last_keyboard_flags_ & NV_KEYBOARD_INSET_FLAG_OS_ADJUSTS_RESIZE) != 0u;
  const float limit_y = keyboard_reveal_limit(config_.height, last_keyboard_height_, true, os_resize);
  GtkNodeView* const* f_ptr = std::isfinite(limit_y) ? tree_.find(focused_node_id_) : nullptr;
  if (f_ptr == nullptr || *f_ptr == nullptr) return false;

  const auto parent_fn = [this](const GtkNodeView* v) { return logical_parent_of(v); };
  auto [target_top, target_bottom] = gtk_view_vertical_span(*this, **f_ptr, parent_fn);
  std::vector<uint32_t> active_scrollers;
  for (const GtkNodeView* p = *f_ptr; p != nullptr;) {
    if (p->widget != nullptr && top_layer_fixed_ != nullptr && gtk_widget_get_parent(p->widget) == top_layer_fixed_) break;
    p = parent_fn(p);
    if (p != nullptr && p->kind == WidgetKind::Scrolled && p->scroll_axes != NV_SCROLL_AXES_HORIZONTAL) active_scrollers.push_back(p->id);
  }
  const auto alive = alive_;
  for (size_t i = saved_keyboard_scrolls_.size(); i-- > 0u;) {
    if (!alive->load(std::memory_order_acquire)) return false;
    const auto rec = saved_keyboard_scrolls_[i];
    if (std::find(active_scrollers.begin(), active_scrollers.end(), rec.scroller_id) != active_scrollers.end()) continue;
    saved_keyboard_scrolls_.erase(saved_keyboard_scrolls_.begin() + static_cast<ptrdiff_t>(i));
    GtkNodeView* const* sp = tree_.find(rec.scroller_id);
    if (sp == nullptr || *sp == nullptr || (*sp)->kind != WidgetKind::Scrolled || (*sp)->widget == nullptr) continue;
    GtkScrolledWindow* sw = GTK_SCROLLED_WINDOW((*sp)->widget);
    if (GtkAdjustment* va = gtk_scrolled_window_get_vadjustment(sw)) {
      const double cur_y = gtk_adjustment_get_value(va), lo = gtk_adjustment_get_lower(va), mx = gtk_scroller_max_y(**sp, va);
      const double ty = (std::abs(cur_y - rec.last_revealed_y) <= 1.0) ? std::clamp(rec.saved_y, lo, mx) : std::clamp(cur_y, lo, mx);
      if (std::abs(ty - cur_y) > 0.5) gtk_apply_scroller_y(*this, **sp, sw, va, ty);
    }
  }
  bool scrolled_any = false;
  for (const uint32_t sc_id : active_scrollers) {
    if (!alive->load(std::memory_order_acquire)) return scrolled_any;
    GtkNodeView* const* sp = tree_.find(sc_id);
    if (sp == nullptr || *sp == nullptr || (*sp)->widget == nullptr) continue;
    GtkNodeView& sc = **sp; GtkScrolledWindow* sw = GTK_SCROLLED_WINDOW(sc.widget);
    GtkAdjustment* vadj = gtk_scrolled_window_get_vadjustment(sw);
    if (vadj == nullptr) continue;
    const auto [vp_top, vp_bottom] = gtk_view_vertical_span(*this, sc, parent_fn);
    const float eff_bottom = std::min(vp_bottom, limit_y);
    if (eff_bottom <= vp_top) continue;
    const float dy = reveal_delta(target_top, target_bottom, vp_top, eff_bottom);
    if (std::abs(dy) <= 0.5f) continue;
    const double cur_y = gtk_adjustment_get_value(vadj), lo = gtk_adjustment_get_lower(vadj), max_y = gtk_scroller_max_y(sc, vadj);
    if (gtk_adjustment_get_upper(vadj) <= lo + 0.5 && max_y > 0.0) {
      host::ScopedBoolFlag guard(sc.scrolling_programmatically);
      gtk_adjustment_configure(vadj, cur_y, 0.0, sc.content_height(), 1.0, sc.effective_local().height, sc.effective_local().height);
    }
    const double next_y = std::clamp(cur_y + static_cast<double>(dy), lo, max_y);
    if (std::abs(next_y - cur_y) <= 0.5) continue;
    auto it = std::find_if(saved_keyboard_scrolls_.begin(), saved_keyboard_scrolls_.end(), [sc_id](const SavedKeyboardScroll& r) { return r.scroller_id == sc_id; });
    if (it == saved_keyboard_scrolls_.end()) saved_keyboard_scrolls_.push_back({sc_id, cur_y, next_y}); else it->last_revealed_y = next_y;
    const float actual = static_cast<float>(next_y - cur_y);
    target_top -= actual; target_bottom -= actual; scrolled_any = true;
    gtk_apply_scroller_y(*this, sc, sw, vadj, next_y);
  }
  return scrolled_any;
}

}  // namespace nv::gtk
