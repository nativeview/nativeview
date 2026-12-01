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

using gtk_internal::editable_text;
using gtk_internal::on_focus_enter;
using gtk_internal::on_focus_leave;
using gtk_internal::remove_controller;


void on_text_changed(GtkNodeView* v) {
  if (v->text.writing()) return;
  if (v->composing || v->preedit_ended_awaiting_commit) {
    v->pending_change_after_compose = true;
    return;
  }
  v->host->edit_text(*v);  // may destroy `v`
}


void on_entry_changed(GtkEditable*, gpointer data) { on_text_changed(static_cast<GtkNodeView*>(data)); }
void on_buffer_changed(GtkTextBuffer*, gpointer data) { on_text_changed(static_cast<GtkNodeView*>(data)); }

void on_entry_activate(GtkEntry*, gpointer data) {
  auto* v = static_cast<GtkNodeView*>(data);
  (void)v->host->dispatch_submit(v->id, editable_text(*v));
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

void on_svg_draw(GtkDrawingArea*, cairo_t* cr, int width, int height, gpointer data) {
  const auto* v = static_cast<const GtkNodeView*>(data);
  (void)render_svg_to_cairo(cr, static_cast<double>(width), static_cast<double>(height), v->svg_picture, v->svg_tint);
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
    case WidgetKind::Canvas:
    case WidgetKind::Svg: return GTK_WIDGET(g_object_new(GTK_TYPE_DRAWING_AREA, "accessible-role", role, nullptr));
    case WidgetKind::Fixed: break;
  }
  return GTK_WIDGET(g_object_new(GTK_TYPE_FIXED, "accessible-role", role, nullptr));
}


}  // namespace

float GtkNodeView::content_width() const noexcept {
  return content != nullptr ? static_cast<float>(std::max(0, gtk_widget_get_width(content))) : 0.0f;
}
float GtkNodeView::content_height() const noexcept {
  return content != nullptr ? static_cast<float>(std::max(0, gtk_widget_get_height(content))) : 0.0f;
}

// --- Adapter ---------------------------------------------------------------------------------

uint32_t NveGtkHost::Adapter::tag(const host::NodeData& node) const {
  const WidgetKind kind = gtk_internal::widget_kind(node, host->module_kind(node.index));
  return static_cast<uint32_t>(kind) | (static_cast<uint32_t>(gtk_internal::accessible_role(node)) << 8u);
}

GtkNodeView* NveGtkHost::Adapter::create(const host::NodeData& node) {
  auto* v = new GtkNodeView();
  v->host = host;
  v->id = node.id;
  v->kind = gtk_internal::widget_kind(node, host->module_kind(node.index));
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
                                      os_modules::to_gcallback(&on_scroll_value_changed), v);
      v->v_handler = g_signal_connect(gtk_scrolled_window_get_vadjustment(sw), "value-changed",
                                      os_modules::to_gcallback(&on_scroll_value_changed), v);
      v->scroll_ctrl = gtk_event_controller_scroll_new(GTK_EVENT_CONTROLLER_SCROLL_BOTH_AXES);
      gtk_event_controller_set_propagation_phase(v->scroll_ctrl, GTK_PHASE_BUBBLE);
      g_signal_connect(v->scroll_ctrl, "scroll", os_modules::to_gcallback(&on_scroll_contain), v);
      gtk_widget_add_controller(v->widget, v->scroll_ctrl);
      break;
    }
    case WidgetKind::Entry:
    case WidgetKind::TextView: {
      if (v->kind == WidgetKind::Entry) {
        v->changed_handler = g_signal_connect(v->widget, "changed", os_modules::to_gcallback(&on_entry_changed), v);
        v->activate_handler = g_signal_connect(v->widget, "activate", os_modules::to_gcallback(&on_entry_activate), v);
      } else {
        v->changed_handler = g_signal_connect(gtk_text_view_get_buffer(GTK_TEXT_VIEW(v->widget)), "changed",
                                              os_modules::to_gcallback(&on_buffer_changed), v);
      }
      v->focus = gtk_event_controller_focus_new();
      g_signal_connect(v->focus, "enter", os_modules::to_gcallback(&on_focus_enter), v);
      g_signal_connect(v->focus, "leave", os_modules::to_gcallback(&on_focus_leave), v);
      gtk_widget_add_controller(v->widget, v->focus);
      host->attach_im_context(*v);
      break;
    }
    case WidgetKind::Canvas:
      gtk_drawing_area_set_draw_func(GTK_DRAWING_AREA(v->widget), &on_canvas_draw, v, nullptr);
      break;
    case WidgetKind::Svg:
      gtk_drawing_area_set_draw_func(GTK_DRAWING_AREA(v->widget), &on_svg_draw, v, nullptr);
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
    case WidgetKind::Svg: host->update_svg(*v, node.index); break;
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
  } else if (v->kind == WidgetKind::Canvas || v->kind == WidgetKind::Svg) {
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

}  // namespace nve::gtk
