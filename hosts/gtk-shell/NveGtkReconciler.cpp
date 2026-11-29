#include "NveGtkInternal.hpp"

#include <nve/host/drag_events.hpp>

#include <algorithm>
#include <cmath>
#include <limits>
#include <string>
#include <utility>

namespace nve::gtk {

using gtk_internal::px;

namespace {

constexpr const char* kScrollOwnerKey = "nve-gtk-scroll-owner";  // on a scroll view's content `GtkFixed`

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

void on_text_changed(GtkNodeView* v) {
  if (v->text.writing()) return;
  if (v->composing || v->preedit_ended_awaiting_commit) {
    v->pending_change_after_compose = true;
    return;
  }
  v->host->edit_text(*v);  // may destroy `v`
}

/// Disconnects every handler bound to `v` before dropping the widget's controller: a controller
/// mid-emission (or still referenced by GTK) must never call back into a freed view.
void remove_controller(GtkNodeView& v, GtkEventController* controller) {
  g_signal_handlers_disconnect_by_data(controller, &v);
  gtk_widget_remove_controller(v.widget, controller);
}

void on_entry_changed(GtkEditable*, gpointer data) { on_text_changed(static_cast<GtkNodeView*>(data)); }
void on_buffer_changed(GtkTextBuffer*, gpointer data) { on_text_changed(static_cast<GtkNodeView*>(data)); }

void on_entry_activate(GtkEntry*, gpointer data) {
  auto* v = static_cast<GtkNodeView*>(data);
  (void)v->host->dispatch_submit(v->id, editable_text(*v));
}

void on_focus_enter(GtkEventControllerFocus*, gpointer data) {
  auto* v = static_cast<GtkNodeView*>(data);
  v->host->on_widget_focus_change(*v, true);
}

void on_focus_leave(GtkEventControllerFocus*, gpointer data) {
  auto* v = static_cast<GtkNodeView*>(data);
  v->host->on_widget_focus_change(*v, false);
}

gboolean on_scroll_contain(GtkEventControllerScroll*, gdouble dx, gdouble dy, gpointer data) {
  auto* v = static_cast<GtkNodeView*>(data);
  if (v == nullptr || v->kind != WidgetKind::Scrolled) return FALSE;
  GtkScrolledWindow* sw = GTK_SCROLLED_WINDOW(v->widget);
  const bool allow_x = v->scroll_axes == NVE_SCROLL_AXES_HORIZONTAL || v->scroll_axes == NVE_SCROLL_AXES_BOTH;
  const bool allow_y = v->scroll_axes == NVE_SCROLL_AXES_VERTICAL || v->scroll_axes == NVE_SCROLL_AXES_BOTH;
  GtkAdjustment* hadj = gtk_scrolled_window_get_hadjustment(sw);
  GtkAdjustment* vadj = gtk_scrolled_window_get_vadjustment(sw);
  const auto can_scroll = [](GtkAdjustment* adj, double delta) {
    if (adj == nullptr || std::abs(delta) <= 1e-4) return false;
    const double val = gtk_adjustment_get_value(adj);
    const double max_v = std::max(0.0, gtk_adjustment_get_upper(adj) - gtk_adjustment_get_page_size(adj));
    return (delta < 0.0 && val > 0.5) || (delta > 0.0 && val < max_v - 0.5);
  };
  if ((allow_x && can_scroll(hadj, dx)) || (allow_y && can_scroll(vadj, dy))) {
    return FALSE;
  }
  const auto at_edge = [](GtkAdjustment* adj, double delta) {
    if (adj == nullptr || std::abs(delta) <= 1e-4) return false;
    const double val = gtk_adjustment_get_value(adj);
    const double max_v = std::max(0.0, gtk_adjustment_get_upper(adj) - gtk_adjustment_get_page_size(adj));
    return (delta < 0.0 && val <= 0.5) || (delta > 0.0 && val >= max_v - 0.5);
  };
  const bool block_x = allow_x && v->overscroll_behavior_x != NVE_OVERSCROLL_BEHAVIOR_AUTO &&
                       at_edge(hadj, dx);
  const bool block_y = allow_y && v->overscroll_behavior_y != NVE_OVERSCROLL_BEHAVIOR_AUTO &&
                       at_edge(vadj, dy);
  return (block_x || block_y) ? TRUE : FALSE;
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

void on_scroll_value_changed(GtkAdjustment*, gpointer data) {
  auto* v = static_cast<GtkNodeView*>(data);
  if (v->scrolling_programmatically) return;
  GtkScrolledWindow* sw = GTK_SCROLLED_WINDOW(v->widget);
  const auto x = static_cast<float>(gtk_adjustment_get_value(gtk_scrolled_window_get_hadjustment(sw)));
  const auto y = static_cast<float>(gtk_adjustment_get_value(gtk_scrolled_window_get_vadjustment(sw)));
  (void)v->host->dispatch_scroll(v->id, x, y, v->content_width(), v->content_height());
}

void on_canvas_draw(GtkDrawingArea*, cairo_t* cr, int width, int height, gpointer data) {
  const auto* v = static_cast<const GtkNodeView*>(data);
  (void)render_draw_list_to_cairo(cr, static_cast<double>(width), static_cast<double>(height), v->draw_list);
}

std::pair<float, float> gtk_to_surface_point(GtkWidget* widget, GtkWidget* root, gdouble x, gdouble y) noexcept {
  if (widget != nullptr && root != nullptr) {
    graphene_point_t in_pt = GRAPHENE_POINT_INIT(static_cast<float>(x), static_cast<float>(y));
    graphene_point_t out_pt{};
    if (gtk_widget_compute_point(widget, root, &in_pt, &out_pt) != FALSE) {
      return {out_pt.x, out_pt.y};
    }
  }
  return {static_cast<float>(x), static_cast<float>(y)};
}

GdkDragAction gdk_drag_action_for(uint8_t drop_effect) noexcept {
  switch (host::effective_drop_effect(drop_effect)) {
    case NVE_DROP_EFFECT_MOVE: return GDK_ACTION_MOVE;
    case NVE_DROP_EFFECT_LINK: return GDK_ACTION_LINK;
    case NVE_DROP_EFFECT_COPY: return GDK_ACTION_COPY;
    default: return static_cast<GdkDragAction>(0);
  }
}

bool gdk_drop_accepted(GtkDropTarget* target, const GtkNodeView& v) noexcept {
  if (v.sem.disabled) return false;
  GdkDrop* drop = gtk_drop_target_get_current_drop(target);
  GdkContentFormats* fmt = drop != nullptr ? gdk_drop_get_formats(drop) : nullptr;
  bool has_files = false;
  bool has_text = false;
  if (fmt != nullptr) {
#if GTK_CHECK_VERSION(4, 6, 0)
    has_files = gdk_content_formats_contain_gtype(fmt, GDK_TYPE_FILE_LIST) != FALSE;
#endif
    has_files = has_files || gdk_content_formats_contain_gtype(fmt, G_TYPE_FILE) != FALSE;
    has_text = gdk_content_formats_contain_gtype(fmt, G_TYPE_STRING) != FALSE;
  }
  return host::drag_accepts_external_drop(v.drag_accept, v.drag_events, has_files, has_text, has_files);
}

GdkDragAction on_drop_enter(GtkDropTarget* target, gdouble x, gdouble y, gpointer data) {
  auto* v = static_cast<GtkNodeView*>(data);
  if (!gdk_drop_accepted(target, *v)) return static_cast<GdkDragAction>(0);
  const uint8_t eff = host::effective_drop_effect(v->drop_effect);
  v->drag_session_id = v->host->next_drag_session_id();
  gtk_widget_add_css_class(v->widget, "nve-drag-over");
  const auto [sx, sy] = gtk_to_surface_point(v->widget, v->host->host_widget(), x, y);
  (void)v->host->dispatch_external_drag(v->id, NVE_DRAG_DROP_EVENT_DRAG_ENTER, sx, sy, v->drag_session_id, eff, {});
  return gdk_drag_action_for(eff);
}

GdkDragAction on_drop_motion(GtkDropTarget* target, gdouble x, gdouble y, gpointer data) {
  auto* v = static_cast<GtkNodeView*>(data);
  if (!gdk_drop_accepted(target, *v)) return static_cast<GdkDragAction>(0);
  const uint8_t eff = host::effective_drop_effect(v->drop_effect);
  if (v->drag_session_id == 0u) v->drag_session_id = v->host->next_drag_session_id();
  const auto [sx, sy] = gtk_to_surface_point(v->widget, v->host->host_widget(), x, y);
  (void)v->host->dispatch_external_drag(v->id, NVE_DRAG_DROP_EVENT_DRAG_OVER, sx, sy, v->drag_session_id, eff, {});
  return gdk_drag_action_for(eff);
}

void on_drop_leave(GtkDropTarget*, gpointer data) {
  auto* v = static_cast<GtkNodeView*>(data);
  gtk_widget_remove_css_class(v->widget, "nve-drag-over");
  const uint32_t sid = std::exchange(v->drag_session_id, 0u);
  if (sid != 0u) {
    (void)v->host->dispatch_external_drag(v->id, NVE_DRAG_DROP_EVENT_DRAG_LEAVE, -1.0f, -1.0f, sid,
                                          NVE_DROP_EFFECT_NONE, {});
  }
}

gboolean on_drop_value(GtkDropTarget*, const GValue* value, gdouble x, gdouble y, gpointer data) {
  auto* v = static_cast<GtkNodeView*>(data);
  gtk_widget_remove_css_class(v->widget, "nve-drag-over");
  if (v->sem.disabled || value == nullptr) return FALSE;
  std::vector<std::string> paths;
  std::string text;
#if GTK_CHECK_VERSION(4, 6, 0)
  if (G_VALUE_HOLDS(value, GDK_TYPE_FILE_LIST)) {
    if (auto* fl = static_cast<GdkFileList*>(g_value_get_boxed(value))) {
      GSList* files = gdk_file_list_get_files(fl);
      for (GSList* it = files; it != nullptr; it = it->next) {
        if (GFile* f = G_FILE(it->data)) {
          if (char* p = g_file_get_path(f)) {
            paths.emplace_back(p);
            g_free(p);
          }
        }
      }
      g_slist_free(files);
    }
  } else
#endif
      if (G_VALUE_HOLDS(value, G_TYPE_FILE)) {
    if (GFile* f = G_FILE(g_value_get_object(value))) {
      if (char* p = g_file_get_path(f)) {
        paths.emplace_back(p);
        g_free(p);
      }
    }
  } else if (G_VALUE_HOLDS(value, G_TYPE_STRING)) {
    if (const char* s = g_value_get_string(value)) text.assign(s);
  }
  const bool has_files = !paths.empty();
  const bool has_text = !text.empty();
  if (!host::drag_accepts_external_drop(v->drag_accept, v->drag_events, has_files, has_text, has_files)) return FALSE;
  const uint32_t sid = v->drag_session_id != 0u ? std::exchange(v->drag_session_id, 0u) : v->host->next_drag_session_id();
  const uint8_t eff = host::effective_drop_effect(v->drop_effect);
  const auto [sx, sy] = gtk_to_surface_point(v->widget, v->host->host_widget(), x, y);
  return v->host->dispatch_external_drag(v->id, NVE_DRAG_DROP_EVENT_DROP, sx, sy, sid, eff, paths, text) ? TRUE
                                                                                                         : FALSE;
}

GtkWidget* new_widget(WidgetKind kind, GtkAccessibleRole role) {
  switch (kind) {
    case WidgetKind::Label: {
      GtkWidget* w = GTK_WIDGET(g_object_new(GTK_TYPE_LABEL, "label", "", "accessible-role", role, nullptr));
      gtk_label_set_xalign(GTK_LABEL(w), 0.0f);
      gtk_label_set_yalign(GTK_LABEL(w), 0.0f);
      gtk_widget_set_can_target(w, FALSE);
      return w;
    }
    case WidgetKind::Picture: {
      GtkWidget* w = GTK_WIDGET(g_object_new(GTK_TYPE_PICTURE, "accessible-role", role, nullptr));
      gtk_picture_set_can_shrink(GTK_PICTURE(w), TRUE);
      return w;
    }
    case WidgetKind::Entry: return GTK_WIDGET(g_object_new(GTK_TYPE_ENTRY, "accessible-role", role, nullptr));
    case WidgetKind::TextView: {
      GtkWidget* w = GTK_WIDGET(g_object_new(GTK_TYPE_TEXT_VIEW, "accessible-role", role, nullptr));
      gtk_text_view_set_wrap_mode(GTK_TEXT_VIEW(w), GTK_WRAP_WORD_CHAR);
      return w;
    }
    case WidgetKind::Scrolled: return GTK_WIDGET(g_object_new(GTK_TYPE_SCROLLED_WINDOW, "accessible-role", role, nullptr));
    case WidgetKind::Canvas: return GTK_WIDGET(g_object_new(GTK_TYPE_DRAWING_AREA, "accessible-role", role, nullptr));
    case WidgetKind::Fixed: break;
  }
  return GTK_WIDGET(g_object_new(GTK_TYPE_FIXED, "accessible-role", role, nullptr));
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

float GtkNodeView::content_width() const noexcept {
  return content != nullptr ? static_cast<float>(std::max(0, gtk_widget_get_width(content))) : 0.0f;
}
float GtkNodeView::content_height() const noexcept {
  return content != nullptr ? static_cast<float>(std::max(0, gtk_widget_get_height(content))) : 0.0f;
}

// --- Adapter ---------------------------------------------------------------------------------

uint32_t NveGtkHost::Adapter::tag(const host::NodeData& node) const {
  const WidgetKind kind = gtk_internal::widget_kind(node, host->canvas_.has(node.index));
  return static_cast<uint32_t>(kind) | (static_cast<uint32_t>(gtk_internal::accessible_role(node)) << 8u);
}

GtkNodeView* NveGtkHost::Adapter::create(const host::NodeData& node) {
  auto* v = new GtkNodeView();
  v->host = host;
  v->id = node.id;
  v->kind = gtk_internal::widget_kind(node, host->canvas_.has(node.index));
  v->widget = new_widget(v->kind, gtk_internal::accessible_role(node));
  g_object_ref_sink(v->widget);
  g_object_set_data(G_OBJECT(v->widget), kViewKey, v);
  gtk_widget_add_css_class(v->widget, host->scoped_class(node.id).c_str());
  switch (v->kind) {
    case WidgetKind::Fixed: v->content = v->widget; break;
    case WidgetKind::Scrolled: {
      v->content = gtk_fixed_new();
      g_object_set_data(G_OBJECT(v->content), kScrollOwnerKey, v);
      gtk_scrolled_window_set_child(GTK_SCROLLED_WINDOW(v->widget), v->content);
      GtkScrolledWindow* sw = GTK_SCROLLED_WINDOW(v->widget);
      v->h_handler = g_signal_connect(gtk_scrolled_window_get_hadjustment(sw), "value-changed",
                                      gtk_detail::to_gcallback(&on_scroll_value_changed), v);
      v->v_handler = g_signal_connect(gtk_scrolled_window_get_vadjustment(sw), "value-changed",
                                      gtk_detail::to_gcallback(&on_scroll_value_changed), v);
      v->scroll_ctrl = gtk_event_controller_scroll_new(GTK_EVENT_CONTROLLER_SCROLL_BOTH_AXES);
      gtk_event_controller_set_propagation_phase(v->scroll_ctrl, GTK_PHASE_BUBBLE);
      g_signal_connect(v->scroll_ctrl, "scroll", gtk_detail::to_gcallback(&on_scroll_contain), v);
      gtk_widget_add_controller(v->widget, v->scroll_ctrl);
      break;
    }
    case WidgetKind::Entry:
    case WidgetKind::TextView: {
      if (v->kind == WidgetKind::Entry) {
        v->changed_handler = g_signal_connect(v->widget, "changed", gtk_detail::to_gcallback(&on_entry_changed), v);
        v->activate_handler = g_signal_connect(v->widget, "activate", gtk_detail::to_gcallback(&on_entry_activate), v);
      } else {
        v->changed_handler = g_signal_connect(gtk_text_view_get_buffer(GTK_TEXT_VIEW(v->widget)), "changed",
                                              gtk_detail::to_gcallback(&on_buffer_changed), v);
      }
      v->focus = gtk_event_controller_focus_new();
      g_signal_connect(v->focus, "enter", gtk_detail::to_gcallback(&on_focus_enter), v);
      g_signal_connect(v->focus, "leave", gtk_detail::to_gcallback(&on_focus_leave), v);
      gtk_widget_add_controller(v->widget, v->focus);
      host->attach_im_context(*v);
      break;
    }
    case WidgetKind::Canvas:
      gtk_drawing_area_set_draw_func(GTK_DRAWING_AREA(v->widget), &on_canvas_draw, v, nullptr);
      break;
    case WidgetKind::Label:
    case WidgetKind::Picture: break;
  }
  return v;
}

void NveGtkHost::Adapter::update(GtkNodeView*& v, const host::NodeData& node) {
  ++host->reconcile_update_count_;
  GtkWidget* w = v->widget;
  host->apply_geometry(*v, node);
  gtk_widget_set_opacity(w, static_cast<double>(std::clamp(node.visual.opacity, 0.0f, 1.0f)));
  gtk_widget_set_visible(w, node.visual.visibility != NVE_VISIBILITY_HIDDEN);
  const bool clips = node.visual.overflow_x != NVE_OVERFLOW_VISIBLE || node.visual.overflow_y != NVE_OVERFLOW_VISIBLE ||
                     node.visual.border_radius > 0.0f;
  gtk_widget_set_overflow(w, clips ? GTK_OVERFLOW_HIDDEN : GTK_OVERFLOW_VISIBLE);
  gtk_widget_set_cursor_from_name(w, gtk_internal::cursor_name(node.interaction.cursor));

  switch (v->kind) {
    case WidgetKind::Label: {
      const std::string text(node.text);
      const char* current = gtk_label_get_text(GTK_LABEL(w));
      if (current == nullptr || text != current) gtk_label_set_text(GTK_LABEL(w), text.c_str());
      const bool rich_para =
          node.paragraph.has_value() && node.paragraph->runs != nullptr &&
          (node.paragraph->run_count > 1u ||
           (node.paragraph->run_count == 1u &&
            ((node.paragraph->runs[0].run_flags & NVE_TEXT_RUN_FLAG_HIDDEN) != 0u ||
             (node.paragraph->runs[0].background >> 24u) != 0u)));
      if (rich_para) {
        PangoAttrList* attrs = host->build_paragraph_attrs(gtk_widget_get_pango_context(w), *node.paragraph, true);
        gtk_label_set_attributes(GTK_LABEL(w), attrs);
        pango_attr_list_unref(attrs);
      } else {
        gtk_label_set_attributes(GTK_LABEL(w), nullptr);
      }
      const host::TextStyle& t = node.text_style;
      gtk_label_set_wrap(GTK_LABEL(w), t.wrap() != host::TextWrap::None ? TRUE : FALSE);
      gtk_label_set_wrap_mode(GTK_LABEL(w), gtk_internal::pango_wrap(t.wrap()));
      const auto lines = static_cast<int>(std::min<uint32_t>(t.max_lines, std::numeric_limits<int>::max()));
      gtk_label_set_lines(GTK_LABEL(w), lines > 0 ? lines : -1);
      gtk_label_set_ellipsize(GTK_LABEL(w), t.max_lines > 0u ? PANGO_ELLIPSIZE_END : PANGO_ELLIPSIZE_NONE);
      const float xalign = t.text_align == NVE_TEXT_ALIGN_CENTER                                   ? 0.5f
                           : (t.text_align == NVE_TEXT_ALIGN_END || t.text_align == NVE_TEXT_ALIGN_RIGHT) ? 1.0f
                                                                                                 : 0.0f;
      gtk_label_set_xalign(GTK_LABEL(w), xalign);
      gtk_label_set_justify(GTK_LABEL(w), t.text_align == NVE_TEXT_ALIGN_JUSTIFY ? GTK_JUSTIFY_FILL
                                          : xalign == 0.5f                       ? GTK_JUSTIFY_CENTER
                                          : xalign == 1.0f                       ? GTK_JUSTIFY_RIGHT
                                                                                 : GTK_JUSTIFY_LEFT);
      break;
    }
    case WidgetKind::Picture: host->update_image(*v, node); break;
    case WidgetKind::Canvas: host->update_canvas(*v, node.index); break;
    case WidgetKind::Entry:
    case WidgetKind::TextView: host->update_text_input(*v, node); break;
    case WidgetKind::Scrolled: host->update_scroll(*v, node); break;
    case WidgetKind::Fixed: break;
  }
  v->href.assign(node.href);
  if (v->dom_id != node.debug_id.id) {
    v->dom_id.assign(node.debug_id.id);
    host->relations_dirty_ = true;
  }
  host->update_press(*v, node);
  host->update_drag_drop(*v, node);
  host->apply_semantics(*v, node);
  host->apply_css(*v, node);
  v->synced = true;
}

void NveGtkHost::Adapter::move(GtkNodeView*& v, const host::NodeGeometry& node) {
  ++host->reconcile_move_count_;
  host->apply_geometry(*v, node);
}

void NveGtkHost::Adapter::update_root(const host::NodeData& node) {
  const std::string rule = "." + host->scoped_class(node.id) + " {\n  background-color: " +
                           (node.visual.background != 0u ? gtk_internal::css_rgba(node.visual.background)
                                                         : std::string("transparent")) +
                           ";\n}\n";
  if (!gtk_widget_has_css_class(host->root_widget_, host->scoped_class(node.id).c_str())) {
    gtk_widget_add_css_class(host->root_widget_, host->scoped_class(node.id).c_str());
    gtk_widget_add_css_class(host->viewport_widget_, host->scoped_class(node.id).c_str());
  }
  host->set_css_rule(node.id, rule);
  gtk_internal::apply_accessibility(host->root_widget_, gtk_internal::node_semantics(node));
}

void NveGtkHost::Adapter::destroy(uint32_t id, GtkNodeView*& v) {
  if (v == nullptr) return;
  for (TopLayerRecord& r : host->top_layers_) {
    if (r.view == v) r.view = nullptr;
  }
  if (host->focused_node_id_ == v->id) host->focused_node_id_ = 0u;
  if (!v->dom_id.empty() || v->aria_relations_res != 0u) host->relations_dirty_ = true;
  host->css_dirty_ = host->css_rules_.erase(id) > 0u || host->css_dirty_;
  if (v->extents_dirty) std::erase(host->dirty_scroll_extents_, v);
  if (v->request_pending) std::erase(host->pending_scroll_requests_, v);
  host->mark_scroll_extents(gtk_widget_get_parent(v->widget));
  if (v->kind == WidgetKind::Scrolled) {
    GtkScrolledWindow* sw = GTK_SCROLLED_WINDOW(v->widget);
    g_signal_handler_disconnect(gtk_scrolled_window_get_hadjustment(sw), v->h_handler);
    g_signal_handler_disconnect(gtk_scrolled_window_get_vadjustment(sw), v->v_handler);
    if (v->scroll_ctrl != nullptr) {
      remove_controller(*v, v->scroll_ctrl);
      v->scroll_ctrl = nullptr;
    }
    // The content may outlive this view (GTK refs): it must not lead back to freed memory.
    g_object_set_data(G_OBJECT(v->content), kScrollOwnerKey, nullptr);
    gtk_internal::unparent_children(v->content);
    gtk_scrolled_window_set_child(sw, nullptr);
  } else if (v->kind == WidgetKind::Fixed) {
    gtk_internal::unparent_children(v->content);
  } else if (v->kind == WidgetKind::Entry || v->kind == WidgetKind::TextView) {
    host->detach_im_context(*v);
    GObject* source = v->kind == WidgetKind::Entry ? G_OBJECT(v->widget)
                                                   : G_OBJECT(gtk_text_view_get_buffer(GTK_TEXT_VIEW(v->widget)));
    g_signal_handler_disconnect(source, v->changed_handler);
    if (v->activate_handler != 0u) g_signal_handler_disconnect(v->widget, v->activate_handler);
  } else if (v->kind == WidgetKind::Canvas) {
    gtk_drawing_area_set_draw_func(GTK_DRAWING_AREA(v->widget), nullptr, nullptr, nullptr);
  }
  if (v->focus != nullptr) {
    remove_controller(*v, v->focus);
    v->focus = nullptr;
  }
  if (v->click != nullptr) remove_controller(*v, GTK_EVENT_CONTROLLER(v->click));
  if (v->drop_target != nullptr) {
    remove_controller(*v, GTK_EVENT_CONTROLLER(v->drop_target));
    v->drop_target = nullptr;
  }
  gtk_internal::detach_from_parent(v->widget);
  g_object_set_data(G_OBJECT(v->widget), kViewKey, nullptr);
  g_object_unref(v->widget);
  delete v;
  v = nullptr;
}

void NveGtkHost::Adapter::set_children(const host::NodeGeometry&, GtkNodeView** parent_view,
                                       std::span<GtkNodeView** const> kids) {
  GtkWidget* container = parent_view != nullptr ? (*parent_view)->content : host->root_widget_;
  if (container == nullptr) return;  // leaf widgets (label, picture, ...) render no children
  host->mark_scroll_extents(container);
  GtkWidget* prev = nullptr;
  for (GtkNodeView** kid : kids) {
    GtkNodeView* k = *kid;
    const bool moved_here = gtk_widget_get_parent(k->widget) != container;
    if (moved_here) {
      host->mark_scroll_extents(gtk_widget_get_parent(k->widget));
      gtk_internal::detach_from_parent(k->widget);
    }
    // Paint order == scene child order. (Re-inserting resets a `GtkFixed` child's position, so the
    // position is applied afterwards, always.)
    if (moved_here || gtk_widget_get_prev_sibling(k->widget) != prev) gtk_widget_insert_after(k->widget, container, prev);
    gtk_fixed_move(GTK_FIXED(container), k->widget, static_cast<double>(k->local.x), static_cast<double>(k->local.y));
    prev = k->widget;
  }
  // Anything after the last scene child is stale (moved away or removed from this parent).
  while (GtkWidget* extra = prev != nullptr ? gtk_widget_get_next_sibling(prev) : gtk_widget_get_first_child(container)) {
    gtk_fixed_remove(GTK_FIXED(container), extra);
  }
}

namespace {

void on_scrim_draw(GtkDrawingArea*, cairo_t* cr, int width, int height, gpointer data) {
  const auto* flags = static_cast<const bool*>(data);
  if (flags == nullptr || !*flags || width <= 0 || height <= 0) return;
  cairo_set_source_rgba(cr, 15.0 / 255.0, 23.0 / 255.0, 42.0 / 255.0, 0.55);
  cairo_rectangle(cr, 0.0, 0.0, static_cast<double>(width), static_cast<double>(height));
  cairo_fill(cr);
}

}  // namespace

void NveGtkHost::Adapter::set_top_layers(std::span<const host::TopLayerEntry<GtkNodeView*>> entries) {
  host->top_layers_.clear();
  host->top_layers_.reserve(entries.size());
  size_t scrim_idx = 0u;
  bool has_modal = false;
  GtkWidget* prev = nullptr;
  const int vw = std::max(1, px(host->config_.width));
  const int vh = std::max(1, px(host->config_.height));

  for (const auto& entry : entries) {
    GtkNodeView* v = entry.handle != nullptr ? *entry.handle : nullptr;
    if (v == nullptr || v->widget == nullptr) continue;
    has_modal = has_modal || entry.is_modal;
    host->top_layers_.push_back(TopLayerRecord{
        entry.node_id,
        v,
        entry.x,
        entry.y,
        entry.width,
        entry.height,
        entry.is_modal,
        entry.has_backdrop_scrim,
        entry.light_dismiss,
        entry.layer,
    });

    if (entry.is_modal || entry.has_backdrop_scrim || entry.light_dismiss) {
      if (scrim_idx == host->scrim_pool_.size()) {
        auto slot = std::make_unique<ScrimSlot>();
        slot->host = host;
        slot->widget = gtk_drawing_area_new();
        g_object_ref_sink(slot->widget);
        gtk_drawing_area_set_draw_func(GTK_DRAWING_AREA(slot->widget), &on_scrim_draw, &slot->paint_scrim, nullptr);
        slot->click = gtk_gesture_click_new();
        gtk_gesture_single_set_button(GTK_GESTURE_SINGLE(slot->click), GDK_BUTTON_PRIMARY);
        g_signal_connect(
            slot->click, "released",
            gtk_detail::to_gcallback(+[](GtkGestureClick*, gint, gdouble, gdouble, gpointer data) {
              auto* s = static_cast<ScrimSlot*>(data);
              if (s != nullptr && s->host != nullptr && s->light_dismiss && s->overlay_node_id != 0u) {
                (void)s->host->dispatch_custom(s->overlay_node_id, "close", NVE_EVENT_FLAG_NO_BUBBLE);
              }
            }),
            slot.get());
        gtk_widget_add_controller(slot->widget, GTK_EVENT_CONTROLLER(slot->click));
        slot->scroll = gtk_event_controller_scroll_new(GTK_EVENT_CONTROLLER_SCROLL_BOTH_AXES);
        gtk_event_controller_set_propagation_phase(slot->scroll, GTK_PHASE_CAPTURE);
        g_signal_connect(
            slot->scroll, "scroll",
            gtk_detail::to_gcallback(+[](GtkEventControllerScroll*, gdouble, gdouble, gpointer data) -> gboolean {
              const auto* s = static_cast<const ScrimSlot*>(data);
              return (s != nullptr && s->blocks_scroll) ? TRUE : FALSE;
            }),
            slot.get());
        gtk_widget_add_controller(slot->widget, slot->scroll);
        host->scrim_pool_.push_back(std::move(slot));
      }
      ScrimSlot& slot = *host->scrim_pool_[scrim_idx++];
      slot.overlay_node_id = entry.node_id;
      const bool paint_changed = slot.paint_scrim != entry.has_backdrop_scrim;
      slot.paint_scrim = entry.has_backdrop_scrim;
      slot.light_dismiss = entry.light_dismiss;
      slot.blocks_scroll = entry.is_modal || entry.has_backdrop_scrim;
      gtk_widget_set_size_request(slot.widget, vw, vh);
      gtk_drawing_area_set_content_width(GTK_DRAWING_AREA(slot.widget), vw);
      gtk_drawing_area_set_content_height(GTK_DRAWING_AREA(slot.widget), vh);
      const bool moved_scrim = gtk_widget_get_parent(slot.widget) != host->top_layer_fixed_;
      if (moved_scrim) gtk_internal::detach_from_parent(slot.widget);
      if (moved_scrim || gtk_widget_get_prev_sibling(slot.widget) != prev) {
        gtk_widget_insert_after(slot.widget, host->top_layer_fixed_, prev);
      }
      gtk_fixed_move(GTK_FIXED(host->top_layer_fixed_), slot.widget, 0.0, 0.0);
      if (paint_changed) gtk_widget_queue_draw(slot.widget);
      prev = slot.widget;
    }

    const bool moved_ov = gtk_widget_get_parent(v->widget) != host->top_layer_fixed_;
    if (moved_ov) {
      host->mark_scroll_extents(gtk_widget_get_parent(v->widget));
      gtk_internal::detach_from_parent(v->widget);
    }
    if (moved_ov || gtk_widget_get_prev_sibling(v->widget) != prev) {
      gtk_widget_insert_after(v->widget, host->top_layer_fixed_, prev);
    }
    gtk_widget_set_size_request(v->widget, px(entry.width) > 0 ? px(entry.width) : -1,
                                px(entry.height) > 0 ? px(entry.height) : -1);
    gtk_fixed_move(GTK_FIXED(host->top_layer_fixed_), v->widget, static_cast<double>(entry.x),
                   static_cast<double>(entry.y));
    prev = v->widget;
  }

  host->active_scrim_count_ = scrim_idx;
  for (size_t i = scrim_idx; i < host->scrim_pool_.size(); ++i) {
    host->scrim_pool_[i]->overlay_node_id = 0u;
    host->scrim_pool_[i]->paint_scrim = false;
    host->scrim_pool_[i]->light_dismiss = false;
    host->scrim_pool_[i]->blocks_scroll = false;
  }
  while (GtkWidget* extra =
             prev != nullptr ? gtk_widget_get_next_sibling(prev) : gtk_widget_get_first_child(host->top_layer_fixed_)) {
    gtk_fixed_remove(GTK_FIXED(host->top_layer_fixed_), extra);
  }
  gtk_widget_set_visible(host->top_layer_fixed_, !host->top_layers_.empty() ? TRUE : FALSE);
  host->has_open_modal_ = has_modal;
  gtk_widget_set_sensitive(host->viewport_widget_, has_modal ? FALSE : TRUE);
  if (has_modal && host->focused_node_id_ != 0u) {
    GtkWidget* fw = host->widget_for_node_id(host->focused_node_id_);
    if (fw == nullptr || !gtk_widget_is_ancestor(fw, host->top_layer_fixed_)) {
      host->pending_blur_id_ = std::exchange(host->focused_node_id_, 0u);
    }
  }
}

void NveGtkHost::clear_top_layer_scrims() {
  for (auto& slot : scrim_pool_) {
    if (!slot || slot->widget == nullptr) continue;
    gtk_drawing_area_set_draw_func(GTK_DRAWING_AREA(slot->widget), nullptr, nullptr, nullptr);
    if (slot->click != nullptr) {
      g_signal_handlers_disconnect_by_data(slot->click, slot.get());
      gtk_widget_remove_controller(slot->widget, GTK_EVENT_CONTROLLER(slot->click));
      slot->click = nullptr;
    }
    if (slot->scroll != nullptr) {
      g_signal_handlers_disconnect_by_data(slot->scroll, slot.get());
      gtk_widget_remove_controller(slot->widget, slot->scroll);
      slot->scroll = nullptr;
    }
    gtk_internal::detach_from_parent(slot->widget);
    g_object_unref(slot->widget);
    slot->widget = nullptr;
  }
  scrim_pool_.clear();
  active_scrim_count_ = 0u;
  has_open_modal_ = false;
}

void NveGtkHost::resize_active_scrims() {
  const int vw = std::max(1, px(config_.width));
  const int vh = std::max(1, px(config_.height));
  for (size_t i = 0u; i < active_scrim_count_ && i < scrim_pool_.size(); ++i) {
    GtkWidget* w = scrim_pool_[i]->widget;
    if (w == nullptr) continue;
    gtk_widget_set_size_request(w, vw, vh);
    gtk_drawing_area_set_content_width(GTK_DRAWING_AREA(w), vw);
    gtk_drawing_area_set_content_height(GTK_DRAWING_AREA(w), vh);
  }
}

bool NveGtkHost::simulate_scrim_click(size_t index) {
  if (index >= active_scrim_count_ || index >= scrim_pool_.size()) return false;
  ScrimSlot& slot = *scrim_pool_[index];
  if (!slot.light_dismiss || slot.overlay_node_id == 0u) return false;
  (void)dispatch_custom(slot.overlay_node_id, "close", NVE_EVENT_FLAG_NO_BUBBLE);
  return true;
}

uint32_t NveGtkHost::topmost_dismissible_overlay() const noexcept {
  for (auto it = top_layers_.rbegin(); it != top_layers_.rend(); ++it) {
    if (it->is_modal || it->light_dismiss) return it->node_id;
  }
  return 0u;
}

// --- Per-kind bindings -------------------------------------------------------------------------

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
    g_signal_connect(v.click, "released", gtk_detail::to_gcallback(&on_click_released), &v);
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
    g_signal_connect(v.focus, "enter", gtk_detail::to_gcallback(&on_focus_enter), &v);
    g_signal_connect(v.focus, "leave", gtk_detail::to_gcallback(&on_focus_leave), &v);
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

void NveGtkHost::update_drag_drop(GtkNodeView& v, const host::NodeData& node) {
  v.drag_events = node.drag_drop.events;
  v.drag_accept = node.drag_drop.accept;
  v.drop_effect = node.drag_drop.drop_effect;
  const bool needs_drop = !node.interaction.disabled && v.drag_accept != 0u;
  if (needs_drop && v.drop_target == nullptr) {
    v.drop_target = gtk_drop_target_new(
        G_TYPE_INVALID, static_cast<GdkDragAction>(GDK_ACTION_COPY | GDK_ACTION_MOVE | GDK_ACTION_LINK));
#if GTK_CHECK_VERSION(4, 6, 0)
    GType gtypes[3] = {GDK_TYPE_FILE_LIST, G_TYPE_FILE, G_TYPE_STRING};
    gtk_drop_target_set_gtypes(v.drop_target, gtypes, 3);
#else
    GType gtypes[2] = {G_TYPE_FILE, G_TYPE_STRING};
    gtk_drop_target_set_gtypes(v.drop_target, gtypes, 2);
#endif
    g_signal_connect(v.drop_target, "enter", gtk_detail::to_gcallback(&on_drop_enter), &v);
    g_signal_connect(v.drop_target, "motion", gtk_detail::to_gcallback(&on_drop_motion), &v);
    g_signal_connect(v.drop_target, "leave", gtk_detail::to_gcallback(&on_drop_leave), &v);
    g_signal_connect(v.drop_target, "drop", gtk_detail::to_gcallback(&on_drop_value), &v);
    gtk_widget_add_controller(v.widget, GTK_EVENT_CONTROLLER(v.drop_target));
  } else if (!needs_drop && v.drop_target != nullptr) {
    gtk_widget_remove_css_class(v.widget, "nve-drag-over");
    remove_controller(v, GTK_EVENT_CONTROLLER(v.drop_target));
    v.drop_target = nullptr;
    v.drag_session_id = 0u;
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
  if (v.kind == WidgetKind::Canvas) {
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
  const uint8_t axes = node.kind == host::NodeKind::Scroll ? node.scroll.axes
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

uint64_t NveGtkHost::canvas_redraw_count_for_node_id(uint32_t node_id) const noexcept {
  GtkNodeView* const* v = const_cast<host::RetainedTree<Adapter>&>(tree_).find(node_id);
  return v != nullptr && *v != nullptr ? (*v)->redraw_count : 0u;
}

}  // namespace nve::gtk
