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

// Zero-overhead `GtkFixed` subclass that renders registered `GtkPaintComponent` plugins directly
// inside `GtkWidgetClass::snapshot` via `gtk_snapshot_append_cairo` (zero extra GTK widgets,
// 1-branch bypass on plain nodes).
struct NveGtkPaintFixed {
  GtkFixed parent_instance;
  GtkNodeView* view;
};
struct NveGtkPaintFixedClass {
  GtkFixedClass parent_class;
};

G_DEFINE_TYPE(NveGtkPaintFixed, nve_gtk_paint_fixed, GTK_TYPE_FIXED)

void nve_gtk_paint_fixed_snapshot(GtkWidget* widget, GtkSnapshot* snapshot) {
  auto* self = reinterpret_cast<NveGtkPaintFixed*>(widget);
  GtkNodeView* v = self->view;
  if (v == nullptr || v->active_paint.empty() || v->host == nullptr) {
    GTK_WIDGET_CLASS(nve_gtk_paint_fixed_parent_class)->snapshot(widget, snapshot);
    return;
  }
  const int w = gtk_widget_get_width(widget);
  const int h = gtk_widget_get_height(widget);
  const auto paint_layer = [&](host::PaintLayer layer) {
    if (w <= 0 || h <= 0) return;
    const host::SlotMask128 mask =
        layer == host::PaintLayer::Foreground ? v->host->components().paint_foreground_mask()
                                              : v->host->components().paint_before_mask();
    if ((v->active_paint & mask).empty()) return;
    graphene_rect_t bounds = GRAPHENE_RECT_INIT(0.0f, 0.0f, static_cast<float>(w), static_cast<float>(h));
    cairo_t* cr = gtk_snapshot_append_cairo(snapshot, &bounds);
    GtkPaintContext ctx{cr};
    const NveLayoutRect rect{0.0f, 0.0f, static_cast<float>(w), static_cast<float>(h)};
    (void)v->host->components().paint_node(ctx, v->id, v->primary_slot, v->active_paint, layer, rect);
    cairo_destroy(cr);
  };
  paint_layer(host::PaintLayer::BeforeBorders);
  GTK_WIDGET_CLASS(nve_gtk_paint_fixed_parent_class)->snapshot(widget, snapshot);
  paint_layer(host::PaintLayer::Foreground);
}

void nve_gtk_paint_fixed_class_init(NveGtkPaintFixedClass* klass) {
  GTK_WIDGET_CLASS(klass)->snapshot = &nve_gtk_paint_fixed_snapshot;
}

void nve_gtk_paint_fixed_init(NveGtkPaintFixed* self) { self->view = nullptr; }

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
    case WidgetKind::Fixed:
    case WidgetKind::NativeComponent: break;
  }
  return GTK_WIDGET(g_object_new(nve_gtk_paint_fixed_get_type(), "accessible-role", role, nullptr));
}


}  // namespace

float GtkNodeView::content_width() const noexcept {
  return content != nullptr ? static_cast<float>(std::max(0, gtk_widget_get_width(content))) : 0.0f;
}
float GtkNodeView::content_height() const noexcept {
  return content != nullptr ? static_cast<float>(std::max(0, gtk_widget_get_height(content))) : 0.0f;
}

void NveGtkHost::apply_chrome(GtkNodeView& v, const host::NodeData& node) {
  GtkWidget* w = v.widget;
  const host::SlotMask128 prev_paint = v.active_paint;
  if (const NveNodeRow* row = scene_ != nullptr ? scene_->reader().row(node.index) : nullptr) {
    v.primary_slot = row->primary_slot;
    v.active_paint = components_.active_paint_mask(*row);
  } else {
    v.primary_slot = NVE_PRIMARY_SLOT_NONE;
    v.active_paint = {};
  }
  if (prev_paint != v.active_paint && (prev_paint.any() || v.active_paint.any()) && w != nullptr) {
    gtk_widget_queue_draw(w);
  }
  apply_geometry(v, node);
  gtk_widget_set_opacity(w, static_cast<double>(std::clamp(node.visual.opacity, 0.0f, 1.0f)));
  gtk_widget_set_visible(w, node.visual.visibility != NVE_VISIBILITY_HIDDEN);
  const bool clips = node.visual.overflow_x != NVE_OVERFLOW_VISIBLE || node.visual.overflow_y != NVE_OVERFLOW_VISIBLE ||
                     node.visual.border_radius > 0.0f;
  gtk_widget_set_overflow(w, clips ? GTK_OVERFLOW_HIDDEN : GTK_OVERFLOW_VISIBLE);
  gtk_widget_set_cursor_from_name(w, gtk_internal::cursor_name(node.interaction.cursor));
  v.href.assign(node.href);
  if (v.dom_id != node.debug_id.id) {
    v.dom_id.assign(node.debug_id.id);
    relations_dirty_ = true;
  }
  update_press(v, node);
  update_drag_drop(v, node);
  apply_semantics(v, node);
  apply_css(v, node);
}

// --- Adapter ---------------------------------------------------------------------------------

void NveGtkHost::Adapter::begin_sync(const host::SceneReader& scene, bool) { host->components_.bind(scene); }

uint16_t NveGtkHost::Adapter::subtag(const host::SceneReader& scene, const host::SceneTables& tables,
                                     uint32_t index) const noexcept {
  const NveNodeRow* row = scene.row(index);
  if (row != nullptr) {
    if (auto* native = host->components_.native_for_slot(row->primary_slot)) {
      return native->subtag(scene, tables, index);
    }
  }
  const bool realizing_paint = row != nullptr && host->components_.has_realizing_paint(row->primary_slot);
  const host::NodeData node = host::read_node(scene, tables, index, {});
  const WidgetKind kind = gtk_internal::widget_kind(node, realizing_paint);
  return static_cast<uint16_t>(static_cast<uint32_t>(kind) |
                               (static_cast<uint32_t>(gtk_internal::accessible_role(node)) << 8u));
}

bool NveGtkHost::Adapter::recreates_on_tag_change(uint32_t old_tag, uint32_t new_tag) const noexcept {
  return host->components_.recreates_on_tag_change(old_tag, new_tag);
}

bool NveGtkHost::Adapter::handles_slot_batch(uint8_t primary_slot) const noexcept {
  return host->components_.handles_slot_batch(primary_slot);
}

void NveGtkHost::Adapter::mount_batch(const host::SceneReader& scene, const host::SceneTables& tables,
                                      uint8_t primary_slot, std::span<host::MountItem<Handle>> items) {
  auto* native = host->components_.native_for_slot(primary_slot);
  if (native == nullptr || items.empty()) return;
  std::vector<GtkWidget*> widgets(items.size(), nullptr);
  std::vector<host::MountItem<GtkWidget*>> sub;
  sub.reserve(items.size());
  for (size_t i = 0u; i < items.size(); ++i) {
    sub.push_back(host::MountItem<GtkWidget*>{items[i].id, items[i].index, items[i].tag, &widgets[i]});
  }
  GtkNativeSyncContext ctx{host->root_widget_};
  native->mount_batch(ctx, scene, tables, sub);
  for (size_t i = 0u; i < items.size(); ++i) {
    auto* v = new GtkNodeView();
    v->host = host;
    v->id = items[i].id;
    v->kind = WidgetKind::NativeComponent;
    v->primary_slot = primary_slot;
    v->widget = widgets[i] != nullptr ? widgets[i] : new_widget(WidgetKind::Fixed, GTK_ACCESSIBLE_ROLE_GENERIC);
    g_object_ref_sink(v->widget);
    g_object_set_data(G_OBJECT(v->widget), kViewKey, v);
    gtk_widget_add_css_class(v->widget, host->scoped_class(v->id).c_str());
    v->content = native->child_container(v->widget);
    *items[i].handle = v;
    sync_node_chrome(scene, tables, *items[i].handle, items[i].index);
  }
}

void NveGtkHost::Adapter::unmount_batch(uint8_t primary_slot, std::span<host::UnmountItem<Handle>> items) {
  auto* native = host->components_.native_for_slot(primary_slot);
  std::vector<host::UnmountItem<GtkWidget*>> sub;
  sub.reserve(items.size());
  for (auto& it : items) {
    GtkNodeView* v = it.handle;
    if (v == nullptr) continue;
    if (host->focused_node_id_ == v->id) host->focused_node_id_ = 0u;
    if (!v->dom_id.empty() || v->aria_relations_res != 0u) host->relations_dirty_ = true;
    host->css_dirty_ = host->css_rules_.erase(it.id) > 0u || host->css_dirty_;
    if (v->extents_dirty) std::erase(host->dirty_scroll_extents_, v);
    if (v->request_pending) std::erase(host->pending_scroll_requests_, v);
    host->mark_scroll_extents(gtk_widget_get_parent(v->widget));
    if (v->content != nullptr) gtk_internal::unparent_children(v->content);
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
    sub.push_back(host::UnmountItem<GtkWidget*>{it.id, it.index, it.tag, v->widget});
    delete v;
    it.handle = nullptr;
  }
  if (native != nullptr && !sub.empty()) {
    GtkNativeSyncContext ctx{host->root_widget_};
    native->unmount_batch(ctx, sub);
  }
  for (auto& s : sub) {
    if (s.handle != nullptr) g_object_unref(s.handle);
  }
}

void NveGtkHost::Adapter::sync_node_chrome(const host::SceneReader& scene, const host::SceneTables& tables,
                                           GtkNodeView*& v, uint32_t index) {
  if (v == nullptr) return;
  ++host->reconcile_update_count_;
  const host::NodeData node = host::read_node(scene, tables, index, {});
  host->apply_chrome(*v, node);
  v->synced = true;
}

bool NveGtkHost::Adapter::wants_table_prepare(uint8_t slot) const noexcept {
  return host->components_.wants_table_prepare(slot);
}

void NveGtkHost::Adapter::prepare_batch(const host::SceneReader& scene, const host::SceneTables& tables,
                                        const host::TableReader& table, std::span<const uint32_t> dirty_owners,
                                        std::span<const uint32_t> detached_owners,
                                        std::span<const uint32_t> resource_dirty_owners,
                                        host::ResourceBinder& binder) {
  const host::PaintInvalidator inv{
      [](void* ctx, uint32_t nid) noexcept { static_cast<NveGtkHost*>(ctx)->invalidate_node_paint(nid); },
      host,
  };
  host->components_.prepare_table(scene, tables, table, dirty_owners, detached_owners, resource_dirty_owners, binder,
                                  host::ResourceLookup::from_guard(host->scene_), inv);
}

bool NveGtkHost::Adapter::wants_table_sync(uint8_t slot) const noexcept {
  return host->components_.wants_table_sync(slot);
}

void NveGtkHost::Adapter::sync_batch(const host::SceneReader& scene, const host::SceneTables& tables,
                                     const host::TableReader& table,
                                     std::span<const host::SyncItem<Handle>> items,
                                     std::span<const uint32_t> detached_owners) {
  auto* native = host->components_.native_for_slot(static_cast<uint8_t>(table.slot()));
  if (native == nullptr) return;
  std::vector<host::SyncItem<GtkWidget*>> sub;
  sub.reserve(items.size());
  for (const auto& it : items) {
    if (it.handle != nullptr && *it.handle != nullptr) {
      sub.push_back(host::SyncItem<GtkWidget*>{it.id, it.index, it.tag, &(*it.handle)->widget});
    }
  }
  GtkNativeSyncContext ctx{host->root_widget_};
  native->sync_batch(ctx, scene, tables, table, sub, detached_owners);
}

GtkNodeView* NveGtkHost::Adapter::create(const host::NodeData& node) {
  auto* v = new GtkNodeView();
  v->host = host;
  v->id = node.id;
  const NveNodeRow* row = host->scene_ != nullptr ? host->scene_->reader().row(node.index) : nullptr;
  const bool realizing_paint = row != nullptr && host->components_.has_realizing_paint(row->primary_slot);
  v->kind = gtk_internal::widget_kind(node, realizing_paint);
  v->widget = new_widget(v->kind, gtk_internal::accessible_role(node));
  g_object_ref_sink(v->widget);
  g_object_set_data(G_OBJECT(v->widget), kViewKey, v);
  gtk_widget_add_css_class(v->widget, host->scoped_class(node.id).c_str());
  switch (v->kind) {
    case WidgetKind::Fixed:
      reinterpret_cast<NveGtkPaintFixed*>(v->widget)->view = v;
      v->content = v->widget;
      break;
    case WidgetKind::Scrolled: {
      v->content = gtk_fixed_new();
      g_object_set_data(G_OBJECT(v->content), kScrollOwnerKey, v);
      gtk_scrolled_window_set_child(GTK_SCROLLED_WINDOW(v->widget), v->content);
      GtkScrolledWindow* sw = GTK_SCROLLED_WINDOW(v->widget);
      v->h_handler = g_signal_connect(gtk_scrolled_window_get_hadjustment(sw), "value-changed",
                                      host::to_gcallback(&on_scroll_value_changed), v);
      v->v_handler = g_signal_connect(gtk_scrolled_window_get_vadjustment(sw), "value-changed",
                                      host::to_gcallback(&on_scroll_value_changed), v);
      v->scroll_ctrl = gtk_event_controller_scroll_new(GTK_EVENT_CONTROLLER_SCROLL_BOTH_AXES);
      gtk_event_controller_set_propagation_phase(v->scroll_ctrl, GTK_PHASE_BUBBLE);
      g_signal_connect(v->scroll_ctrl, "scroll", host::to_gcallback(&on_scroll_contain), v);
      gtk_widget_add_controller(v->widget, v->scroll_ctrl);
      break;
    }
    case WidgetKind::Entry:
    case WidgetKind::TextView: {
      if (v->kind == WidgetKind::Entry) {
        v->changed_handler = g_signal_connect(v->widget, "changed", host::to_gcallback(&on_entry_changed), v);
        v->activate_handler = g_signal_connect(v->widget, "activate", host::to_gcallback(&on_entry_activate), v);
      } else {
        v->changed_handler = g_signal_connect(gtk_text_view_get_buffer(GTK_TEXT_VIEW(v->widget)), "changed",
                                              host::to_gcallback(&on_buffer_changed), v);
      }
      v->focus = gtk_event_controller_focus_new();
      g_signal_connect(v->focus, "enter", host::to_gcallback(&on_focus_enter), v);
      g_signal_connect(v->focus, "leave", host::to_gcallback(&on_focus_leave), v);
      gtk_widget_add_controller(v->widget, v->focus);
      host->attach_im_context(*v);
      break;
    }
    case WidgetKind::Label:
    case WidgetKind::Picture:
    case WidgetKind::NativeComponent: break;
  }
  return v;
}

void NveGtkHost::Adapter::update(GtkNodeView*& v, const host::NodeData& node) {
  ++host->reconcile_update_count_;
  GtkWidget* w = v->widget;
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
      const float xalign = t.text_align == NVE_TEXT_ALIGN_CENTER                                         ? 0.5f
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
    case WidgetKind::Entry:
    case WidgetKind::TextView: host->update_text_input(*v, node); break;
    case WidgetKind::Scrolled: host->update_scroll(*v, node); break;
    case WidgetKind::Fixed:
    case WidgetKind::NativeComponent: break;
  }
  host->apply_chrome(*v, node);
  v->synced = true;
}

void NveGtkHost::Adapter::move(GtkNodeView*& v, const host::NodeGeometry& node) {
  ++host->reconcile_move_count_;
  host->apply_geometry(*v, node);
  if (v->kind == WidgetKind::NativeComponent) {
    if (auto* native = host->components_.native_for_slot(v->primary_slot)) {
      GtkNativeSyncContext ctx{host->root_widget_};
      native->move(ctx, v->widget, node);
    }
  }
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
    reinterpret_cast<NveGtkPaintFixed*>(v->widget)->view = nullptr;
    gtk_internal::unparent_children(v->content);
  } else if (v->kind == WidgetKind::Entry || v->kind == WidgetKind::TextView) {
    host->detach_im_context(*v);
    GObject* source = v->kind == WidgetKind::Entry ? G_OBJECT(v->widget)
                                                   : G_OBJECT(gtk_text_view_get_buffer(GTK_TEXT_VIEW(v->widget)));
    g_signal_handler_disconnect(source, v->changed_handler);
    if (v->activate_handler != 0u) g_signal_handler_disconnect(v->widget, v->activate_handler);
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
