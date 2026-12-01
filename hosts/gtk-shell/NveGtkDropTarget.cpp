// External drag-and-drop for `NveGtkHost`: one `GtkDropTarget` per node that accepts drops
// (files / text), mapped to `DragEnter` / `DragOver` / `DragLeave` / `Drop` in surface coordinates.
#include "NveGtkInternal.hpp"

#include <nve/host/drag_events.hpp>

#include <string>
#include <utility>
#include <vector>

namespace nve::gtk {

namespace {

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
}  // namespace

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
    g_signal_connect(v.drop_target, "enter", os_modules::to_gcallback(&on_drop_enter), &v);
    g_signal_connect(v.drop_target, "motion", os_modules::to_gcallback(&on_drop_motion), &v);
    g_signal_connect(v.drop_target, "leave", os_modules::to_gcallback(&on_drop_leave), &v);
    g_signal_connect(v.drop_target, "drop", os_modules::to_gcallback(&on_drop_value), &v);
    gtk_widget_add_controller(v.widget, GTK_EVENT_CONTROLLER(v.drop_target));
  } else if (!needs_drop && v.drop_target != nullptr) {
    gtk_widget_remove_css_class(v.widget, "nve-drag-over");
    gtk_internal::remove_controller(v, GTK_EVENT_CONTROLLER(v.drop_target));
    v.drop_target = nullptr;
    v.drag_session_id = 0u;
  }
}

}  // namespace nve::gtk
