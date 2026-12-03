// Per-kind bindings of `NveGtkHost` views: press / focus controllers, images, geometry and scroll
// extents, canvas draw lists, controlled text inputs, and scroll views.
#include "NveGtkInternal.hpp"

#include <algorithm>
#include <cmath>
#include <string>
#include <utility>

namespace nve::gtk {

using gtk_internal::px;

namespace gtk_internal {

std::string editable_text(const GtkNodeView& v) {
  if (v.kind == WidgetKind::TextView) {
    GtkTextBuffer* buf = gtk_text_view_get_buffer(GTK_TEXT_VIEW(v.widget));
    GtkTextIter start, end;
    gtk_text_buffer_get_bounds(buf, &start, &end);
    gchar* raw = gtk_text_buffer_get_text(buf, &start, &end, FALSE);
    std::string out = raw != nullptr ? raw : "";
    g_free(raw);
    return out;
  }
  const char* raw = gtk_editable_get_text(GTK_EDITABLE(v.widget));
  return raw != nullptr ? raw : "";
}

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

using gtk_internal::editable_text;
using gtk_internal::remove_controller;

/// Shows `text` in the field, inside the caller's `host_write` scope.
void write_editable_text(GtkNodeView& v, std::string_view text) {
  const std::string value(text);
  if (v.kind == WidgetKind::TextView) {
    gtk_text_buffer_set_text(gtk_text_view_get_buffer(GTK_TEXT_VIEW(v.widget)), value.c_str(), -1);
  } else {
    gtk_editable_set_text(GTK_EDITABLE(v.widget), value.c_str());
  }
}

void set_editable_text(GtkNodeView& v, const std::string& text) {
  const auto write = v.text.host_write();
  write_editable_text(v, text);
}

void on_click_released(GtkGestureClick*, gint, gdouble x, gdouble y, gpointer data) {
  auto* v = static_cast<GtkNodeView*>(data);
  if (v->wants_press) {
    (void)v->host->simulate_press(v->id, static_cast<float>(x), static_cast<float>(y));
    return;
  }
  if (host::openable_link(v->href)) {  // a link nobody intercepts: open it natively (http/https/mailto)
#if GTK_CHECK_VERSION(4, 10, 0)
    GtkUriLauncher* launcher = gtk_uri_launcher_new(v->href.c_str());
    GtkRoot* root = gtk_widget_get_root(v->widget);
    gtk_uri_launcher_launch(launcher, GTK_IS_WINDOW(root) ? GTK_WINDOW(root) : nullptr, nullptr, nullptr, nullptr);
    g_object_unref(launcher);
#endif
  }
}

#if GTK_CHECK_VERSION(4, 8, 0)
GtkContentFit content_fit(uint8_t fit) noexcept {
  switch (fit) {
    case NVE_IMAGE_FIT_CONTAIN: return GTK_CONTENT_FIT_CONTAIN;
    case NVE_IMAGE_FIT_FILL: return GTK_CONTENT_FIT_FILL;
    case NVE_IMAGE_FIT_NONE:
    case NVE_IMAGE_FIT_SCALE_DOWN: return GTK_CONTENT_FIT_SCALE_DOWN;
    default: return GTK_CONTENT_FIT_COVER;
  }
}
#endif

}  // namespace

void NveGtkHost::update_press(GtkNodeView& v, const host::NodeData& node) {
  v.wants_press = node.wants(NVE_INTERACTION_EVENT_PRESS);
  v.wants_key_down = node.wants(NVE_INTERACTION_EVENT_KEY_DOWN);
  v.wants_key_up = node.wants(NVE_INTERACTION_EVENT_KEY_UP);
  v.tab_index = node.interaction.tab_index;
  const bool needs = !node.interaction.disabled && (v.wants_press || !v.href.empty());
  if (v.kind == WidgetKind::Label) gtk_widget_set_can_target(v.widget, needs ? TRUE : FALSE);  // text buttons
  if (needs && v.click == nullptr) {
    v.click = gtk_gesture_click_new();
    gtk_gesture_single_set_button(GTK_GESTURE_SINGLE(v.click), GDK_BUTTON_PRIMARY);
    g_signal_connect(v.click, "released", os_modules::to_gcallback(&on_click_released), &v);
    gtk_widget_add_controller(v.widget, GTK_EVENT_CONTROLLER(v.click));
  } else if (!needs && v.click != nullptr) {
    remove_controller(v, GTK_EVENT_CONTROLLER(v.click));
    v.click = nullptr;
  }
  const bool is_input = v.kind == WidgetKind::Entry || v.kind == WidgetKind::TextView;
  v.focusable = !node.interaction.disabled &&
                (node.interaction.focusable || is_input ||
                 (v.tab_index.has_value() && *v.tab_index >= 0) ||
                 v.wants_press || host::openable_link(v.href));
  gtk_widget_set_focusable(v.widget, v.focusable ? TRUE : FALSE);
  if (v.focusable && v.focus == nullptr) {
    v.focus = gtk_event_controller_focus_new();
    g_signal_connect(v.focus, "enter", os_modules::to_gcallback(&gtk_internal::on_focus_enter), &v);
    g_signal_connect(v.focus, "leave", os_modules::to_gcallback(&gtk_internal::on_focus_leave), &v);
    gtk_widget_add_controller(v.widget, v.focus);
  } else if (!v.focusable && !is_input && v.focus != nullptr) {
    remove_controller(v, v.focus);
    v.focus = nullptr;
  }
  const bool lost_focus = !v.focusable && focused_node_id_ == v.id;
  if (lost_focus) {
    focused_node_id_ = 0u;
    pending_blur_id_ = v.id;
  }
  if (lost_focus || node.interaction.disabled || node.input.read_only) {
    if (std::exchange(v.composing, false) || std::exchange(v.preedit_ended_awaiting_commit, false)) {
      pending_compose_end_id_ = v.id;
    }
    v.pending_change_after_compose = false;
    v.preedit.clear();
  }
}


void NveGtkHost::update_image(GtkNodeView& v, const host::NodeData& node) {
#if GTK_CHECK_VERSION(4, 8, 0)
  gtk_picture_set_content_fit(GTK_PICTURE(v.widget), content_fit(node.image.fit));
#endif
  // Same id, incremental sync, bytes not redefined: the shown texture stays. Otherwise resolve
  // by content (the cache keys URL / encoded bytes). `GtkPicture` refs its paintable, so a later
  // cache eviction cannot free a shown texture.
  if (v.synced && tree_.resource_unchanged(scene_->reader(), node.image.src, v.image_src)) return;
  v.image_src = node.image.src;
  GdkTexture* tex = nullptr;
  if (const auto src = host::decode_image_src(scene_resource(node.image.src, host::kImageSrcKind))) {
    tex = textures_.get(*src);
  }
  GdkPaintable* paintable = tex != nullptr ? GDK_PAINTABLE(tex) : nullptr;
  if (gtk_picture_get_paintable(GTK_PICTURE(v.widget)) != paintable) {
    gtk_picture_set_paintable(GTK_PICTURE(v.widget), paintable);
  }
}

void NveGtkHost::apply_geometry(GtkNodeView& v, const host::NodeGeometry& node) {
  GtkWidget* w = v.widget;
  v.local = node.local;
  gtk_widget_set_size_request(w, px(node.rect.width) > 0 ? px(node.rect.width) : -1,
                              px(node.rect.height) > 0 ? px(node.rect.height) : -1);
  GtkWidget* parent = gtk_widget_get_parent(w);
  if (parent != nullptr && GTK_IS_FIXED(parent) && parent != top_layer_fixed_) {
    gtk_fixed_move(GTK_FIXED(parent), w, static_cast<double>(node.local.x), static_cast<double>(node.local.y));
  }
  mark_scroll_extents(parent);
  if (v.kind == WidgetKind::Canvas || v.kind == WidgetKind::Svg) {
    gtk_drawing_area_set_content_width(GTK_DRAWING_AREA(w), px(v.local.width));
    gtk_drawing_area_set_content_height(GTK_DRAWING_AREA(w), px(v.local.height));
  }
}

void NveGtkHost::mark_scroll_extents(GtkWidget* container) {
  if (container == nullptr) return;
  if (auto* owner = static_cast<GtkNodeView*>(g_object_get_data(G_OBJECT(container), kScrollOwnerKey))) {
    if (!owner->extents_dirty) {
      owner->extents_dirty = true;
      dirty_scroll_extents_.push_back(owner);
    }
  }
}

void NveGtkHost::update_canvas(GtkNodeView& v, uint32_t index) {
  const uint32_t id = canvas_.at(index).draw_list;
  if (v.synced && tree_.resource_unchanged(scene_->reader(), id, v.canvas_res)) return;
  v.canvas_res = id;
  // A new id (or redefined bytes) may still carry the shown draw list: redraw only on new bytes.
  const std::span<const uint8_t> bytes = scene_resource(id, canvas::kDrawListKind);
  if (v.synced && std::ranges::equal(bytes, v.draw_list)) return;
  v.draw_list.assign(bytes.begin(), bytes.end());  // drawn later, after the scene is released
  ++v.redraw_count;
  gtk_widget_queue_draw(v.widget);
}

WidgetKind NveGtkHost::module_kind(uint32_t index) const noexcept {
  if (canvas_.has(index)) return WidgetKind::Canvas;
  return svg_.has(index) ? WidgetKind::Svg : WidgetKind::Fixed;
}

void NveGtkHost::update_svg(GtkNodeView& v, uint32_t index) {
  const svg::SvgData row = svg_.at(index);
  const bool retint = v.svg_tint != row.tint;
  v.svg_tint = row.tint;
  if (v.synced && tree_.resource_unchanged(scene_->reader(), row.picture, v.svg_res) && !retint) return;
  v.svg_res = row.picture;
  const std::span<const uint8_t> bytes = scene_resource(row.picture, svg::kSvgPictureKind);
  if (v.synced && !retint && std::ranges::equal(bytes, v.svg_picture)) return;
  v.svg_picture.assign(bytes.begin(), bytes.end());  // drawn later, after the scene is released
  ++v.redraw_count;
  gtk_widget_queue_draw(v.widget);
}

void NveGtkHost::update_text_input(GtkNodeView& v, const host::NodeData& node) {
  if (v.kind == WidgetKind::Entry) {
    GtkEntry* e = GTK_ENTRY(v.widget);
    const std::string placeholder(node.input.placeholder);
    gtk_entry_set_placeholder_text(e, placeholder.empty() ? nullptr : placeholder.c_str());
    gtk_entry_set_visibility(e, gtk_internal::node_semantics(node).secure ? FALSE : TRUE);
    {
      // Shrinking the limit truncates the shown text and emits "changed": a host write, not an
      // edit. GTK accepts 0 (unlimited) ..= 65535.
      const auto write = v.text.host_write();
      gtk_entry_set_max_length(e, static_cast<int>(std::min<uint32_t>(node.input.max_length, GTK_ENTRY_BUFFER_MAX_SIZE)));
    }
    gtk_editable_set_editable(GTK_EDITABLE(e), node.input.read_only ? FALSE : TRUE);
  } else {
    gtk_text_view_set_editable(GTK_TEXT_VIEW(v.widget), node.input.read_only ? FALSE : TRUE);
  }
  // Controlled value: adopt the app's value unless it merely echoes what the user is typing
  // or the widget is actively in an IME preedit / preedit-end-to-commit handoff.
  if (v.composing || v.preedit_ended_awaiting_commit) return;
  const std::string value(node.input.value);
  if (v.text.app_published(value, editable_text(v))) set_editable_text(v, value);
}

void NveGtkHost::edit_text(GtkNodeView& view) {
  const std::string current = editable_text(view);
  const uint32_t id = view.id;
  const auto alive = alive_;  // the dispatch may destroy this host, not only the view
  (void)host::dispatch_controlled_edit<GtkNodeView>(
      view.text, current,
      [&](std::string_view sent) { return dispatch_text(id, NVE_TEXT_INPUT_EVENT_CHANGE, sent); },
      [&]() -> host::ControlledAnswer<GtkNodeView> {
        // Paired answers are asynchronous and arrive through `app_published`.
        if (!alive->load(std::memory_order_acquire) || is_paired()) return {};
        GtkNodeView* const* found = tree_.find(id);
        GtkNodeView* v = found != nullptr ? *found : nullptr;
        if (v == nullptr || (v->kind != WidgetKind::Entry && v->kind != WidgetKind::TextView)) return {};
        return {v, &v->text, v->text.app_value()};
      },
      write_editable_text);
}

void NveGtkHost::update_scroll(GtkNodeView& v, const host::NodeData& node) {
  GtkScrolledWindow* sw = GTK_SCROLLED_WINDOW(v.widget);
  const uint8_t axes = (node.has_scroll || node.kind == host::NodeKind::Scroll) ? node.scroll.axes
                       : (node.visual.overflow_x >= NVE_OVERFLOW_SCROLL && node.visual.overflow_y >= NVE_OVERFLOW_SCROLL)
                           ? NVE_SCROLL_AXES_BOTH
                       : node.visual.overflow_x >= NVE_OVERFLOW_SCROLL ? NVE_SCROLL_AXES_HORIZONTAL
                                                                       : NVE_SCROLL_AXES_VERTICAL;
  const GtkPolicyType shown = node.scroll.scrollbars == NVE_SCROLLBARS_ALWAYS  ? GTK_POLICY_ALWAYS
                              : node.scroll.scrollbars == NVE_SCROLLBARS_NEVER ? GTK_POLICY_EXTERNAL
                                                                               : GTK_POLICY_AUTOMATIC;
  const bool h = axes == NVE_SCROLL_AXES_HORIZONTAL || axes == NVE_SCROLL_AXES_BOTH;
  const bool vert = axes == NVE_SCROLL_AXES_VERTICAL || axes == NVE_SCROLL_AXES_BOTH;
  gtk_scrolled_window_set_policy(sw, h ? shown : GTK_POLICY_NEVER, vert ? shown : GTK_POLICY_NEVER);
  // Keep kinetic scrolling strictly bound to `bounce` (never conflate with `overscroll-behavior`).
  gtk_scrolled_window_set_kinetic_scrolling(sw, node.scroll.bounce ? TRUE : FALSE);
  v.scroll_axes = axes;
  v.overscroll_behavior_x = node.scroll.overscroll_behavior_x;
  v.overscroll_behavior_y = node.scroll.overscroll_behavior_y;
  // Canonical sequence-gated programmatic scroll (`requested_scroll_seq`).
  if (node.scroll.requested_seq == 0u) {
    v.last_requested_seq = 0u;
  } else if (node.scroll.requested_seq != v.last_requested_seq) {
    v.last_requested_seq = node.scroll.requested_seq;
    v.pending_requested_x = node.scroll.requested_x;
    v.pending_requested_y = node.scroll.requested_y;
    if (!v.request_pending) {
      v.request_pending = true;
      pending_scroll_requests_.push_back(&v);
    }
  }
}

void NveGtkHost::update_scroll_extents() {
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
    gtk_widget_set_size_request(v->content, px(w), px(h));
  }
  dirty_scroll_extents_.clear();
}

std::span<const uint8_t> NveGtkHost::canvas_draw_list_for_node_id(uint32_t node_id) const noexcept {
  GtkNodeView* const* v = const_cast<host::RetainedTree<Adapter>&>(tree_).find(node_id);
  return v != nullptr && *v != nullptr ? std::span<const uint8_t>((*v)->draw_list) : std::span<const uint8_t>();
}

std::pair<std::span<const uint8_t>, std::optional<uint32_t>> NveGtkHost::svg_for_node_id(
    uint32_t node_id) const noexcept {
  GtkNodeView* const* v = const_cast<host::RetainedTree<Adapter>&>(tree_).find(node_id);
  if (v == nullptr || *v == nullptr) return {};
  return {std::span<const uint8_t>((*v)->svg_picture), (*v)->svg_tint};
}

uint64_t NveGtkHost::canvas_redraw_count_for_node_id(uint32_t node_id) const noexcept {
  GtkNodeView* const* v = const_cast<host::RetainedTree<Adapter>&>(tree_).find(node_id);
  return v != nullptr && *v != nullptr ? (*v)->redraw_count : 0u;
}

}  // namespace nve::gtk
