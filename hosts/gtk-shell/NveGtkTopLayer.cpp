// Top layer of `NveGtkHost` over the shared `host::TopLayerPolicy` (no host-side copy of it):
// - open overlays are reparented into `top_layer_fixed_` back to front; a closed overlay's view is
//   detached, its subtree kept alive (`RetainedTree` keep-alive);
// - a pooled scrim sits behind every modal / `BACKDROP_SCRIM` overlay: it blocks pointer and wheel
//   input below and paints the item's `backdrop_color` when `BACKDROP_SCRIM` is set;
// - light-dismiss runs on primary pointer DOWN from a capture-phase gesture on the host widget
//   (`host::top_layer_press`): a non-modal light-dismiss lets the press through, a modal swallows it;
// - modal inertness: the content (and overlays below the topmost modal) is non-targetable,
//   non-focusable and hidden from accessibility, never insensitive; focus is trapped in the modal
//   and restored to its opener when it closes (`host::ModalFocusRestore`).
#include "NveGtkInternal.hpp"

#include <nve/host/top_layer_scene.hpp>

#include <algorithm>
#include <memory>

namespace nve::gtk {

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

void on_host_pressed(GtkGestureClick* gesture, gint, gdouble x, gdouble y, gpointer data) {
  auto* host = static_cast<NveGtkHost*>(data);
  if (host->press_top_layer(static_cast<float>(x), static_cast<float>(y))) {
    gtk_gesture_set_state(GTK_GESTURE(gesture), GTK_EVENT_SEQUENCE_CLAIMED);
  }
}

/// Inert content: no pointer target, no focus, hidden from assistive technologies; never
/// insensitive (no disabled styling, no "dimmed" announcement).
void set_widget_inert(GtkWidget* w, bool inert, bool a11y_hidden) {
  gtk_widget_set_can_target(w, inert ? FALSE : TRUE);
  gtk_widget_set_can_focus(w, inert ? FALSE : TRUE);
  gtk_accessible_update_state(GTK_ACCESSIBLE(w), GTK_ACCESSIBLE_STATE_HIDDEN, (inert || a11y_hidden) ? TRUE : FALSE, -1);
}

}  // namespace

void NveGtkHost::install_top_layer_press() {
  press_gesture_ = GTK_EVENT_CONTROLLER(gtk_gesture_click_new());
  gtk_gesture_single_set_button(GTK_GESTURE_SINGLE(press_gesture_), GDK_BUTTON_PRIMARY);
  gtk_event_controller_set_propagation_phase(press_gesture_, GTK_PHASE_CAPTURE);
  g_signal_connect(press_gesture_, "pressed", gtk_detail::to_gcallback(&on_host_pressed), this);
  gtk_widget_add_controller(overlay_wrapper_, press_gesture_);
}

bool NveGtkHost::press_top_layer(float x, float y) {
  if (syncing_ || tree_.top_layer().empty()) return false;
  const GtkNodeView* hit =
      gtk_internal::view_at_or_above(gtk_widget_pick(overlay_wrapper_, x, y, GTK_PICK_DEFAULT));
  const host::PressResult r = host::top_layer_press(session_->runtime(), tables_, x, y, hit != nullptr ? hit->id : 0u);
  const auto alive = alive_;
  if (r.outcome == host::PressOutcome::LightDismiss) (void)dispatch_custom(r.target, "close", NVE_EVENT_FLAG_NO_BUBBLE);
  return alive->load(std::memory_order_acquire) && r.modal_barrier;
}

GtkScrimSlot& NveGtkHost::scrim_slot(size_t index) {
  if (index == scrim_pool_.size()) {
    auto slot = std::make_unique<GtkScrimSlot>();
    slot->widget = gtk_drawing_area_new();
    g_object_ref_sink(slot->widget);
    gtk_drawing_area_set_draw_func(GTK_DRAWING_AREA(slot->widget), &on_scrim_draw, slot.get(), nullptr);
    gtk_accessible_update_state(GTK_ACCESSIBLE(slot->widget), GTK_ACCESSIBLE_STATE_HIDDEN, TRUE, -1);
    slot->scroll = gtk_event_controller_scroll_new(GTK_EVENT_CONTROLLER_SCROLL_BOTH_AXES);
    gtk_event_controller_set_propagation_phase(slot->scroll, GTK_PHASE_CAPTURE);
    g_signal_connect(slot->scroll, "scroll", gtk_detail::to_gcallback(&on_scrim_scroll), nullptr);
    gtk_widget_add_controller(slot->widget, slot->scroll);
    scrim_pool_.push_back(std::move(slot));
  }
  return *scrim_pool_[index];
}

void NveGtkHost::Adapter::set_top_layers(std::span<const host::TopLayerEntry<Handle>> entries) {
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
    const NveOverlayItem& ov = entries[i].item;
    if (host::overlay_blocks_input(ov)) {
      GtkScrimSlot& slot = host->scrim_slot(scrims++);
      const host::ScrimColor color = host::ScrimColor::of(ov);
      const bool paint = host::overlay_has_scrim(ov);
      const bool repaint = slot.paint != paint || slot.color != color;
      slot.paint = paint;
      slot.color = color;
      gtk_widget_set_size_request(slot.widget, vw, vh);
      place(slot.widget);
      gtk_fixed_move(GTK_FIXED(layer), slot.widget, 0.0, 0.0);
      if (repaint) gtk_widget_queue_draw(slot.widget);
    }
    place(v->widget);
    gtk_widget_set_size_request(v->widget, px(ov.width) > 0 ? px(ov.width) : -1, px(ov.height) > 0 ? px(ov.height) : -1);
    gtk_fixed_move(GTK_FIXED(layer), v->widget, static_cast<double>(ov.x), static_cast<double>(ov.y));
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

void NveGtkHost::set_overlay_inert(GtkNodeView& v, bool inert) {
  if (v.inert == inert) return;
  v.inert = inert;
  set_widget_inert(v.widget, inert, v.sem.hidden);
}

void NveGtkHost::set_background_inert(bool inert) {
  if (background_inert_ == inert) return;
  background_inert_ = inert;
  set_widget_inert(viewport_widget_, inert, false);
}

bool NveGtkHost::focus_in_active_layer() const noexcept {
  const host::TopLayerPolicy policy = tree_.top_layer();
  const size_t modal = policy.topmost_modal_index();
  GtkWidget* focused = widget_for_node_id(focused_node_id_);
  if (focused == nullptr) return false;
  for (size_t i = modal; i < policy.overlays().size(); ++i) {
    GtkWidget* ov = widget_for_node_id(policy.overlays()[i].node_id);
    if (ov != nullptr && (focused == ov || gtk_widget_is_ancestor(focused, ov))) return true;
  }
  return false;
}

void NveGtkHost::settle_modal_focus(uint32_t restore) {
  // The focus moves below dispatch blur / focus and sync again: settle once, at the outermost sync.
  if (settling_focus_) return;
  settling_focus_ = true;
  const auto alive = alive_;
  if (restore != 0u && widget_for_node_id(restore) != nullptr) {
    (void)set_focused_node(restore);
  } else if (tree_.top_layer().topmost_modal() != 0u && !focus_in_active_layer()) {
    (void)step_tab_focus(false);  // into the modal (Tab order), or stays put when it has none
    if (alive->load(std::memory_order_acquire) && focused_node_id_ != 0u && !focus_in_active_layer()) {
      (void)set_focused_node(0u);
    }
  }
  if (alive->load(std::memory_order_acquire)) settling_focus_ = false;
}

void NveGtkHost::clear_top_layer_scrims() {
  for (auto& slot : scrim_pool_) {
    gtk_drawing_area_set_draw_func(GTK_DRAWING_AREA(slot->widget), nullptr, nullptr, nullptr);
    gtk_widget_remove_controller(slot->widget, slot->scroll);
    gtk_internal::detach_from_parent(slot->widget);
    g_object_unref(slot->widget);
  }
  scrim_pool_.clear();
  active_scrim_count_ = 0u;
}

std::optional<host::ScrimColor> NveGtkHost::scrim_color(size_t index) const noexcept {
  if (index >= active_scrim_count_ || !scrim_pool_[index]->paint) return std::nullopt;
  return scrim_pool_[index]->color;
}

void NveGtkHost::resize_active_scrims() {
  const int vw = std::max(1, px(config_.width));
  const int vh = std::max(1, px(config_.height));
  for (size_t i = 0u; i < active_scrim_count_; ++i) gtk_widget_set_size_request(scrim_pool_[i]->widget, vw, vh);
}

}  // namespace nve::gtk
