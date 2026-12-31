#include <nv/gtk/internal.hpp>

#include <nv/host/box_shape.hpp>
#include <nv/host/drag_events.hpp>
#include <nv/generated/nv_mask_image.generated.hpp>
#include <nv/host/scrollbar.hpp>
#include <nv/host/stacking.hpp>

#include <algorithm>
#include <cmath>
#include <limits>
#include <string>
#include <utility>

namespace nv::gtk {

using gtk_internal::px;

namespace {

using gtk_internal::on_focus_enter;
using gtk_internal::on_focus_leave;
using gtk_internal::remove_controller;


gboolean on_scroll_contain(GtkEventControllerScroll*, gdouble dx, gdouble dy, gpointer data) {
  auto* v = static_cast<GtkNodeView*>(data);
  if (v == nullptr || v->kind != WidgetKind::Scrolled) return FALSE;
  GtkScrolledWindow* sw = GTK_SCROLLED_WINDOW(v->widget);
  const bool allow_x = v->scroll_axes == NV_SCROLL_AXES_HORIZONTAL || v->scroll_axes == NV_SCROLL_AXES_BOTH;
  const bool allow_y = v->scroll_axes == NV_SCROLL_AXES_VERTICAL || v->scroll_axes == NV_SCROLL_AXES_BOTH;
  GtkAdjustment* hadj = gtk_scrolled_window_get_hadjustment(sw);
  GtkAdjustment* vadj = gtk_scrolled_window_get_vadjustment(sw);
  const auto can_scroll = [](GtkAdjustment* adj, double delta) {
    if (adj == nullptr || std::abs(delta) <= 1e-4) return false;
    const double val = gtk_adjustment_get_value(adj);
    const double max_v = std::max(0.0, gtk_adjustment_get_upper(adj) - gtk_adjustment_get_page_size(adj));
    return (delta < 0.0 && val > 0.5) || (delta > 0.0 && val < max_v - 0.5);
  };
  if ((allow_x && can_scroll(hadj, dx)) || (allow_y && can_scroll(vadj, dy))) {
    if (v->wants_scroll_prepare && v->host != nullptr && !v->host->is_subtree_disabled(v)) {
      const float cur_x = hadj != nullptr ? static_cast<float>(gtk_adjustment_get_value(hadj)) : 0.0f;
      const float cur_y = vadj != nullptr ? static_cast<float>(gtk_adjustment_get_value(vadj)) : 0.0f;
      const float vp_w = hadj != nullptr && gtk_adjustment_get_page_size(hadj) > 0.0
                             ? static_cast<float>(gtk_adjustment_get_page_size(hadj))
                             : v->local.width;
      const float vp_h = vadj != nullptr && gtk_adjustment_get_page_size(vadj) > 0.0
                             ? static_cast<float>(gtk_adjustment_get_page_size(vadj))
                             : v->local.height;
      const float cw = std::max(vp_w, hadj != nullptr && gtk_adjustment_get_upper(hadj) > 0.0
                                          ? static_cast<float>(gtk_adjustment_get_upper(hadj))
                                          : v->content_width());
      const float ch = std::max(vp_h, vadj != nullptr && gtk_adjustment_get_upper(vadj) > 0.0
                                          ? static_cast<float>(gtk_adjustment_get_upper(vadj))
                                          : v->content_height());
      host::ScrollPrepareRect prep{};
      if (host::scroll_prepare_rect(v->scroll_axes, cur_x, cur_y, vp_w, vp_h, cw, ch,
                                    static_cast<float>(dx) * 48.0f, static_cast<float>(dy) * 48.0f, prep)) {
        (void)v->host->dispatch_scroll_prepare(v->id, prep.x, prep.y, prep.width, prep.height);
      }
    }
    return FALSE;
  }
  const auto at_edge = [](GtkAdjustment* adj, double delta) {
    if (adj == nullptr || std::abs(delta) <= 1e-4) return false;
    const double val = gtk_adjustment_get_value(adj);
    const double max_v = std::max(0.0, gtk_adjustment_get_upper(adj) - gtk_adjustment_get_page_size(adj));
    return (delta < 0.0 && val <= 0.5) || (delta > 0.0 && val >= max_v - 0.5);
  };
  const bool block_x = allow_x && v->overscroll_behavior_x != NV_OVERSCROLL_BEHAVIOR_AUTO &&
                       at_edge(hadj, dx);
  const bool block_y = allow_y && v->overscroll_behavior_y != NV_OVERSCROLL_BEHAVIOR_AUTO &&
                       at_edge(vadj, dy);
  return (block_x || block_y) ? TRUE : FALSE;
}


gboolean on_scroll_settle_timeout(gpointer data) {
  auto* v = static_cast<GtkNodeView*>(data);
  if (v == nullptr) return G_SOURCE_REMOVE;
  v->scroll_settle_source = 0u;
  if (v->host != nullptr) v->host->settle_scroll_snap(v->id);
  return G_SOURCE_REMOVE;
}

void on_hadj_changed(GtkAdjustment* hadj, gpointer data) {
  auto* v = static_cast<GtkNodeView*>(data);
  if (v != nullptr && gtk_internal::reconcile_hadj(*v, hadj) && v->host != nullptr) {
    v->host->sync_sticky_for_scrolled_widget(*v);
  }
}

void on_scroll_value_changed(GtkAdjustment* adj, gpointer data) {
  auto* v = static_cast<GtkNodeView*>(data);
  if (v->fading_edge_length > 0.0f && v->fade_bin != nullptr) gtk_widget_queue_draw(v->fade_bin);
  if (v->host != nullptr && v->widget != nullptr) v->host->sync_sticky_for_scrolled_widget(*v);
  if (v->scrolling_programmatically || v->host == nullptr) { gtk_internal::cancel_scroll_settle(*v); return; }
  GtkScrolledWindow* sw = GTK_SCROLLED_WINDOW(v->widget);
  float x = 0.0f;
  if (!gtk_internal::resolve_user_scroll_x(*v, adj, gtk_scrolled_window_get_hadjustment(sw), x)) return;
  const auto y = static_cast<float>(gtk_adjustment_get_value(gtk_scrolled_window_get_vadjustment(sw)));
  const uint32_t id = v->id;
  const bool snapping = v->has_scroll_snap();
  const auto alive = v->host->alive_token();
  NvGtkHost* host = v->host;
  (void)host->dispatch_scroll(id, x, y, v->content_width(), v->content_height());
  if (!alive->load(std::memory_order_acquire) || !snapping) return;
  GtkWidget* w = host->widget_for_node_id(id);
  auto* cur = w != nullptr ? static_cast<GtkNodeView*>(g_object_get_data(G_OBJECT(w), kViewKey)) : nullptr;
  if (cur != nullptr && cur->kind == WidgetKind::Scrolled && cur->has_scroll_snap() && !host->is_subtree_disabled(cur)) {
    gtk_internal::cancel_scroll_settle(*cur);
    cur->scroll_settle_source = g_timeout_add(60u, &on_scroll_settle_timeout, cur);
  }
}

struct NvGtkPaintFixed {
  GtkWidget parent_instance;
  GtkNodeView* view;
};
struct NvGtkPaintFixedClass {
  GtkWidgetClass parent_class;
};

G_DEFINE_TYPE(NvGtkPaintFixed, nv_gtk_paint_fixed, GTK_TYPE_WIDGET)

void nv_gtk_paint_fixed_dispose(GObject* object) {
  auto* self = reinterpret_cast<NvGtkPaintFixed*>(object);
  self->view = nullptr;
  while (GtkWidget* child = gtk_widget_get_first_child(GTK_WIDGET(object))) {
    gtk_widget_unparent(child);
  }
  G_OBJECT_CLASS(nv_gtk_paint_fixed_parent_class)->dispose(object);
}

void nv_gtk_paint_fixed_snapshot(GtkWidget* widget, GtkSnapshot* snapshot) {
  auto* self = reinterpret_cast<NvGtkPaintFixed*>(widget);
  GtkNodeView* v = self->view;
  const auto snapshot_kids = [&]() { gtk_internal::snapshot_children_with_blend(widget, snapshot); };
  if (v == nullptr || v->active_paint.empty() || v->host == nullptr) {
    snapshot_kids();
    return;
  }
  const int w = gtk_widget_get_width(widget);
  const int h = gtk_widget_get_height(widget);
  const auto paint_layer = [&](host::PaintLayer layer) {
    if (w <= 0 || h <= 0 || v->active_paint.empty()) return;
    const host::SlotMask128 mask =
        layer == host::PaintLayer::Foreground ? v->host->components().paint_foreground_mask()
                                              : v->host->components().paint_before_mask();
    if ((v->active_paint & mask).empty()) return;
    const float cx = v->content_box.x;
    const float cy = v->content_box.y;
    const float max_w = std::max(0.0f, static_cast<float>(w) - cx);
    const float max_h = std::max(0.0f, static_cast<float>(h) - cy);
    const float cw = v->synced ? std::min(v->content_box.width, max_w) : max_w;
    const float ch = v->synced ? std::min(v->content_box.height, max_h) : max_h;
    if (!(cw > 0.0f && ch > 0.0f)) return;
    graphene_rect_t bounds = GRAPHENE_RECT_INIT(cx, cy, cw, ch);
    cairo_t* cr = gtk_snapshot_append_cairo(snapshot, &bounds);
    cairo_rectangle(cr, static_cast<double>(cx), static_cast<double>(cy), static_cast<double>(cw),
                    static_cast<double>(ch));
    cairo_clip(cr);
    cairo_translate(cr, static_cast<double>(cx), static_cast<double>(cy));
    GtkPaintContext ctx{cr};
    const NvLayoutRect rect{0.0f, 0.0f, cw, ch};
    (void)v->host->components().paint_node(ctx, v->id, v->primary_slot, v->active_paint, layer, rect);
    cairo_destroy(cr);
  };
  paint_layer(host::PaintLayer::BeforeBorders);
  snapshot_kids();
  paint_layer(host::PaintLayer::Foreground);
}

gboolean nv_gtk_paint_fixed_contains(GtkWidget* widget, double x, double y) {
  if (!GTK_WIDGET_CLASS(nv_gtk_paint_fixed_parent_class)->contains(widget, x, y)) return FALSE;
  const auto* self = reinterpret_cast<const NvGtkPaintFixed*>(widget);
  return gtk_internal::view_contains_point(self->view, widget, x, y) ? TRUE : FALSE;
}

void nv_gtk_paint_fixed_class_init(NvGtkPaintFixedClass* klass) {
  G_OBJECT_CLASS(klass)->dispose = &nv_gtk_paint_fixed_dispose;
  GTK_WIDGET_CLASS(klass)->snapshot = &nv_gtk_paint_fixed_snapshot;
  GTK_WIDGET_CLASS(klass)->contains = &nv_gtk_paint_fixed_contains;
}

void nv_gtk_fixed_allocate(GtkWidget* widget, int /*width*/, int /*height*/, int /*baseline*/) {
  const auto* self = reinterpret_cast<const NvGtkPaintFixed*>(widget);
  // GTK4's layout-manager coordinate origin is already inset by the widget's CSS border width.
  const float border_x = self->view != nullptr ? self->view->css_border_side(3u) : 0.0f;
  const float border_y = self->view != nullptr ? self->view->css_border_side(0u) : 0.0f;
  for (GtkWidget* child = gtk_widget_get_first_child(widget); child != nullptr;
       child = gtk_widget_get_next_sibling(child)) {
    if (!gtk_widget_should_layout(child)) continue;
    int min_w = 0, nat_w = 0, min_h = 0, nat_h = 0;
    gtk_widget_measure(child, GTK_ORIENTATION_HORIZONTAL, -1, &min_w, &nat_w, nullptr, nullptr);
    float x = 0.0f;
    float y = 0.0f;
    int alloc_w = nat_w;
    int alloc_h = 0;
    if (const GtkNodeView* cv = gtk_internal::view_at_or_above(child); cv != nullptr && cv->widget == child) {
      const NvLayoutRect& loc = cv->effective_local();
      x = loc.x + cv->sticky_dx - border_x; y = loc.y + cv->sticky_dy - border_y;
      alloc_w = px(loc.width); alloc_h = px(loc.height);
      gtk_widget_measure(child, GTK_ORIENTATION_VERTICAL, std::max(alloc_w, min_w), &min_h, &nat_h, nullptr, nullptr);
    } else {
      gtk_widget_measure(child, GTK_ORIENTATION_VERTICAL, alloc_w, &min_h, &nat_h, nullptr, nullptr);
      alloc_h = nat_h;
    }
    const GtkNodeView* cv = gtk_internal::view_at_or_above(child);
    GskTransform* transform = cv != nullptr && cv->widget == child ? placement(*cv, x, y) : nullptr;
    if (transform == nullptr) {
      const graphene_point_t pt = GRAPHENE_POINT_INIT(x, y);
      transform = gsk_transform_translate(nullptr, &pt);
    }
    gtk_widget_allocate(child, std::max(0, alloc_w), std::max(0, alloc_h), -1, transform);
  }
}

void nv_gtk_paint_fixed_init(NvGtkPaintFixed* self) {
  self->view = nullptr;
  gtk_widget_set_layout_manager(GTK_WIDGET(self),
                                gtk_custom_layout_new(nullptr, &zero_measure, &nv_gtk_fixed_allocate));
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
    case WidgetKind::Scrolled: return GTK_WIDGET(g_object_new(GTK_TYPE_SCROLLED_WINDOW, "accessible-role", role, nullptr));
    case WidgetKind::Fixed:
    case WidgetKind::NativeComponent: break;
  }
  return GTK_WIDGET(g_object_new(nv_gtk_paint_fixed_get_type(), "accessible-role", role, nullptr));
}


}  // namespace

namespace gtk_internal {

void cancel_scroll_settle(GtkNodeView& v) noexcept {
  if (v.scroll_settle_source != 0u) {
    g_source_remove(v.scroll_settle_source);
    v.scroll_settle_source = 0u;
  }
}

bool is_paint_fixed(GtkWidget* widget) noexcept {
  return widget != nullptr && G_TYPE_CHECK_INSTANCE_TYPE(widget, nv_gtk_paint_fixed_get_type());
}

}  // namespace gtk_internal

float GtkNodeView::content_width() const noexcept {
  return content != nullptr ? static_cast<float>(std::max(0, gtk_widget_get_width(content))) : 0.0f;
}
float GtkNodeView::content_height() const noexcept {
  return content != nullptr ? static_cast<float>(std::max(0, gtk_widget_get_height(content))) : 0.0f;
}

bool NvGtkHost::resource_unchanged(const GtkNodeView& v, uint32_t id, uint32_t applied) const noexcept {
  return v.synced && scene_ != nullptr && tree_.resource_unchanged(scene_->reader(), id, applied);
}

void NvGtkHost::apply_chrome(GtkNodeView& v, const host::NodeData& node) {
  GtkWidget* w = v.widget;
  const host::SlotMask128 prev_paint = v.active_paint;
  if (const NvNodeRow* row = scene_ != nullptr ? scene_->reader().row(node.index) : nullptr) {
    v.primary_slot = row->primary_slot;
    v.active_paint = components_.active_paint_mask(*row);
  } else {
    v.primary_slot = NV_PRIMARY_SLOT_NONE;
    v.active_paint = {};
  }
  if (prev_paint != v.active_paint && (prev_paint.any() || v.active_paint.any()) && w != nullptr) {
    gtk_widget_queue_draw(w);
  }
  const bool borders_changed = update_box_borders(v, node);
  const uint32_t next_border_color = v.resolved_borders.sides[0].visible() ? v.resolved_borders.sides[0].color : 0u;
  const bool was_rtl = v.is_rtl;
  v.is_rtl = scene_ != nullptr && host::effective_is_rtl(scene_->reader(), tables_.layout, node.index);
  if (v.synced && was_rtl != v.is_rtl && v.kind == WidgetKind::Scrolled) {
    gtk_internal::apply_rtl_direction_flip(v);
    mark_scroll_extents(v.content);
  }
  sync_stacking_rank(v, node.index);
  sync_ordered_container(node.index, v.ordered_container, v.ordered_container_known);
  apply_geometry(v, node);
  gtk_widget_set_opacity(w, static_cast<double>(std::clamp(node.visual.opacity, 0.0f, 1.0f)));
  gtk_widget_set_visible(w, !node.display_none && !node.visibility_hidden);
  const bool clips = node.visual.overflow_x != NV_OVERFLOW_VISIBLE ||
                     node.visual.overflow_y != NV_OVERFLOW_VISIBLE;
  gtk_widget_set_overflow(w, clips ? GTK_OVERFLOW_HIDDEN : GTK_OVERFLOW_VISIBLE);
  auto sync_filter = [&](uint32_t res_id, uint32_t& applied_id, host::FilterStages& dst, bool is_backdrop) {
    if (resource_unchanged(v, res_id, applied_id)) return;
    applied_id = res_id;
    const host::FilterStages next = res_id == 0u ? host::FilterStages{}
        : host::read_filter_stages(scene_resource(res_id, host::kFilterListKind));
    if (next == dst) return;
    dst = next;
    if (GtkWidget* parent = w != nullptr ? gtk_widget_get_parent(w) : nullptr) {
      if (is_backdrop) gtk_internal::sync_blend_host_class(parent);
      gtk_widget_queue_draw(parent);
    }
  };
  sync_filter(node.visual.filter, v.applied_filter_res, v.filter, false);
  sync_filter(node.visual.backdrop_filter, v.applied_backdrop_filter_res, v.backdrop_filter, true);
  // `clip_path` and `border_shape` are both `nv.res.box_shape` resources.
  const auto update_box_shape = [&](uint32_t res_id, uint32_t& applied_id, std::vector<uint8_t>& bytes) -> bool {
    if (resource_unchanged(v, res_id, applied_id)) return false;
    applied_id = res_id;
    const std::span<const uint8_t> raw =
        res_id != 0u ? scene_resource(res_id, host::kBoxShapeKind) : std::span<const uint8_t>{};
    if (std::ranges::equal(bytes, raw)) return false;
    bytes.assign(raw.begin(), raw.end());
    return true;
  };
  const bool clip_changed = update_box_shape(node.visual.clip_path, v.applied_clip_path_res, v.clip_path_bytes);
  const bool shape_changed = update_box_shape(node.visual.border_shape, v.applied_border_shape_res, v.border_shape_bytes);
  const bool mask_unchanged = resource_unchanged(v, node.visual.mask_image, v.applied_mask_image_res);
  const bool blend_mask_changed = gtk_internal::update_blend_mask_state(
      v, node.visual.mix_blend_mode, node.visual.mask_image, mask_unchanged,
      (!mask_unchanged && node.visual.mask_image != 0u) ? scene_resource(node.visual.mask_image, host::kMaskImageKind) : std::span<const uint8_t>{});
  if (blend_mask_changed && w != nullptr) {
    if (GtkWidget* p = gtk_widget_get_parent(w)) { gtk_internal::sync_blend_host_class(p); gtk_widget_queue_draw(p); }
  }
  // `background_fill` (`nv.res.background_fill`): decoded once here and reused by `apply_css` + `ClipFade.cpp`.
  const bool was_conic = v.background_fill.has_value() && v.background_fill->kind == host::BackgroundFill::Kind::Conic;
  bool bg_fill_changed = false;
  if (!resource_unchanged(v, node.visual.background_fill, v.applied_background_fill_res)) {
    v.applied_background_fill_res = node.visual.background_fill;
    std::optional<host::BackgroundFill> next_bg_fill;
    if (node.visual.background_fill != 0u) {
      next_bg_fill = host::decode_background_fill(scene_resource(node.visual.background_fill, host::kBackgroundFillKind));
    }
    if (v.background_fill != next_bg_fill) {
      v.background_fill = std::move(next_bg_fill);
      bg_fill_changed = true;
    }
  }
  const bool snapshot_bg_changed = bg_fill_changed &&
      (host::box_shape_active(v.border_shape_bytes) || v.resolved_borders.has_visible_stripe() || was_conic ||
       (v.background_fill.has_value() && v.background_fill->kind == host::BackgroundFill::Kind::Conic));
  const bool deco_changed = v.text_decoration != node.text_style.text_decoration ||
                            v.text_decoration_style != node.text_style.text_decoration_style ||
                            v.text_rgba != node.text_style.color;
  if (v.corner_curve != node.visual.corner_curve || v.border_radius != node.visual.border_radius ||
      v.border_color != next_border_color || borders_changed || clip_changed || shape_changed ||
      v.background_rgba != node.visual.background || snapshot_bg_changed || deco_changed ||
      v.outline_color != node.visual.outline_color || v.outline_width != node.visual.outline_width ||
      v.outline_offset != node.visual.outline_offset || v.outline_style != node.visual.outline_style ||
      v.clips_overflow != clips) {
    v.corner_curve = node.visual.corner_curve; v.border_radius = node.visual.border_radius;
    v.border_color = next_border_color; v.background_rgba = node.visual.background;
    v.outline_color = node.visual.outline_color; v.outline_width = node.visual.outline_width;
    v.outline_offset = node.visual.outline_offset; v.outline_style = node.visual.outline_style;
    v.clips_overflow = clips;
    v.text_decoration = node.text_style.text_decoration;
    v.text_decoration_style = node.text_style.text_decoration_style; v.text_rgba = node.text_style.color;
    if (w != nullptr) {
      gtk_widget_queue_draw(w);
      if (GtkWidget* parent = gtk_widget_get_parent(w)) gtk_widget_queue_draw(parent);
    }
  }
  gtk_widget_set_cursor_from_name(w, node.pointer_events_none ? nullptr : gtk_internal::cursor_name(node.interaction.cursor));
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

GtkWidget** NvGtkHost::Adapter::native_slot(GtkNodeView* view) noexcept { return &view->widget; }

uint16_t NvGtkHost::Adapter::subtag(const host::SceneReader& scene, const host::SceneTables& tables,
                                     uint32_t index) const noexcept {
  const NvNodeRow* row = scene.row(index);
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

GtkNodeView* NvGtkHost::Adapter::adopt_mounted(uint32_t id, uint8_t primary_slot, GtkWidget* widget,
                                                GtkNativeViewComponent* native) {
  auto* v = new GtkNodeView();
  v->host = host;
  v->id = id;
  v->kind = WidgetKind::NativeComponent;
  v->primary_slot = primary_slot;
  v->widget = widget != nullptr ? widget : new_widget(WidgetKind::Fixed, GTK_ACCESSIBLE_ROLE_GENERIC);
  g_object_ref_sink(v->widget);
  g_object_set_data(G_OBJECT(v->widget), kViewKey, v);
  gtk_widget_add_css_class(v->widget, host->scoped_class(v->id).c_str());
  v->content = native->child_container(v->widget);
  return v;
}

GtkWidget* NvGtkHost::Adapter::detach_unmounted(uint32_t id, Handle& view) {
  GtkNodeView* v = view;
  if (v == nullptr) return nullptr;
  if (host->focused_node_id_ == v->id) host->focused_node_id_ = 0u;
  if (!v->dom_id.empty() || v->aria_relations_res != 0u) host->relations_dirty_ = true;
  host->css_dirty_ = host->css_rules_.erase(id) > 0u || host->css_dirty_;
  if (v->extents_dirty) std::erase(host->dirty_scroll_extents_, v);
  if (v->request_pending) std::erase(host->pending_scroll_requests_, v);
  host->pending_scrolls_.erase(id);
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
  host->sticky_index_.erase(v->id); host->forget_stacking_node(v->id, v);
  if (!host->promoted_nodes_.empty() || !host->stacking_candidates_.empty()) host->any_stacking_dirty_in_sync_ = true;
  gtk_internal::detach_from_parent(v->widget);
  g_object_set_data(G_OBJECT(v->widget), kViewKey, nullptr);
  GtkWidget* w = v->widget;
  delete v;
  view = nullptr;
  return w;
}

void NvGtkHost::Adapter::release_unmounted(GtkWidget*& widget) noexcept {
  if (widget != nullptr) {
    g_object_unref(widget);
    widget = nullptr;
  }
}

void NvGtkHost::Adapter::sync_node_chrome(const host::SceneReader& scene, const host::SceneTables& tables,
                                           GtkNodeView*& v, uint32_t index) {
  if (v == nullptr) return;
  ++host->reconcile_update_count_;
  const host::TextStyle ts = host::resolve_inherited_text_style(scene, tables.typography, index);
  const host::NodeData node = host::read_node(scene, tables, index, ts);
  host->apply_chrome(*v, node);
  v->synced = true;
}

GtkNodeView* NvGtkHost::Adapter::create(const host::NodeData& node) {
  auto* v = new GtkNodeView();
  v->host = host;
  v->id = node.id;
  const NvNodeRow* row = host->scene_ != nullptr ? host->scene_->reader().row(node.index) : nullptr;
  const bool realizing_paint = row != nullptr && host->components_.has_realizing_paint(row->primary_slot);
  v->kind = gtk_internal::widget_kind(node, realizing_paint);
  v->widget = new_widget(v->kind, gtk_internal::accessible_role(node));
  g_object_ref_sink(v->widget);
  g_object_set_data(G_OBJECT(v->widget), kViewKey, v);
  gtk_widget_add_css_class(v->widget, host->scoped_class(node.id).c_str());
  switch (v->kind) {
    case WidgetKind::Fixed:
      reinterpret_cast<NvGtkPaintFixed*>(v->widget)->view = v;
      v->content = v->widget;
      break;
    case WidgetKind::Scrolled: {
      v->content = gtk_internal::new_mask_fixed();
      g_object_set_data(G_OBJECT(v->content), kScrollOwnerKey, v);
      v->fade_bin = gtk_internal::new_fade_bin(v);
      gtk_widget_set_parent(v->content, v->fade_bin);
      gtk_scrolled_window_set_child(GTK_SCROLLED_WINDOW(v->widget), v->fade_bin);
      GtkScrolledWindow* sw = GTK_SCROLLED_WINDOW(v->widget);
      GtkAdjustment* hadj = gtk_scrolled_window_get_hadjustment(sw);
      v->h_handler = g_signal_connect(hadj, "value-changed", host::to_gcallback(&on_scroll_value_changed), v);
      v->h_changed_handler = g_signal_connect(hadj, "changed", host::to_gcallback(&on_hadj_changed), v);
      v->v_handler = g_signal_connect(gtk_scrolled_window_get_vadjustment(sw), "value-changed", host::to_gcallback(&on_scroll_value_changed), v);
      v->scroll_ctrl = gtk_event_controller_scroll_new(GTK_EVENT_CONTROLLER_SCROLL_BOTH_AXES);
      gtk_event_controller_set_propagation_phase(v->scroll_ctrl, GTK_PHASE_BUBBLE);
      g_signal_connect(v->scroll_ctrl, "scroll", host::to_gcallback(&on_scroll_contain), v);
      gtk_widget_add_controller(v->widget, v->scroll_ctrl);
      break;
    }
    case WidgetKind::Label:
    case WidgetKind::NativeComponent: break;
  }
  return v;
}

void NvGtkHost::Adapter::update(GtkNodeView*& v, const host::NodeData& node) {
  ++host->reconcile_update_count_;
  auto sync_label = [&](GtkWidget* w) {
    const std::string text(node.text);
    const char* cur = gtk_label_get_text(GTK_LABEL(w));
    if (cur == nullptr || text != cur) gtk_label_set_text(GTK_LABEL(w), text.c_str());
    if (node.paragraph.has_value() && host::paragraph_needs_runs(*node.paragraph, node.text_style)) {
      const auto resolved = host::resolve_paragraph_font_settings(*node.paragraph, [&](uint32_t id, host::Key64 k) { return host->scene_resource(id, k); });
      PangoAttrList* attrs = host->build_paragraph_attrs(gtk_widget_get_pango_context(w), resolved.view, true);
      gtk_label_set_attributes(GTK_LABEL(w), attrs); pango_attr_list_unref(attrs);
    } else { gtk_label_set_attributes(GTK_LABEL(w), nullptr); }
    const host::TextStyle& t = node.text_style;
    gtk_label_set_wrap(GTK_LABEL(w), t.wrap() != host::TextWrap::None ? TRUE : FALSE);
    gtk_label_set_wrap_mode(GTK_LABEL(w), gtk_internal::pango_wrap(t.wrap()));
    const auto lines = static_cast<int>(std::min<uint32_t>(t.max_lines, std::numeric_limits<int>::max()));
    gtk_label_set_lines(GTK_LABEL(w), lines > 0 ? lines : -1);
    gtk_label_set_ellipsize(GTK_LABEL(w), t.max_lines > 0u ? PANGO_ELLIPSIZE_END : PANGO_ELLIPSIZE_NONE);
    const float xalign = t.text_align == NV_TEXT_ALIGN_CENTER ? 0.5f : (t.text_align == NV_TEXT_ALIGN_END || t.text_align == NV_TEXT_ALIGN_RIGHT) ? 1.0f : 0.0f;
    gtk_label_set_selectable(GTK_LABEL(w), (t.user_select == NV_USER_SELECT_TEXT || t.user_select == NV_USER_SELECT_ALL) ? TRUE : FALSE);
    gtk_label_set_xalign(GTK_LABEL(w), xalign);
    gtk_label_set_justify(GTK_LABEL(w), t.text_align == NV_TEXT_ALIGN_JUSTIFY ? GTK_JUSTIFY_FILL : xalign == 0.5f ? GTK_JUSTIFY_CENTER : xalign == 1.0f ? GTK_JUSTIFY_RIGHT : GTK_JUSTIFY_LEFT);
  };
  switch (v->kind) {
    case WidgetKind::Label: sync_label(v->widget); break;
    case WidgetKind::Scrolled: host->update_scroll(*v, node); break;
    case WidgetKind::Fixed:
      if (node.paragraph.has_value() && (node.paragraph->flags & host::kParagraphFlagHasPlaceholders) != 0u) {
        if (v->own_label == nullptr) {
          v->own_label = gtk_label_new(""); gtk_label_set_yalign(GTK_LABEL(v->own_label), 0.0f);
          gtk_fixed_put(GTK_FIXED(v->content), v->own_label, 0.0, 0.0);
        }
        sync_label(v->own_label);
      } else if (v->own_label != nullptr) { gtk_fixed_remove(GTK_FIXED(v->content), v->own_label); v->own_label = nullptr; }
      break;
    case WidgetKind::NativeComponent: break;
  }
  host->apply_chrome(*v, node); host->refresh_sticky(*v, node.index);
  if (v->own_label != nullptr) gtk_widget_set_size_request(v->own_label, static_cast<int>(std::ceil(v->content_width())), static_cast<int>(std::ceil(v->content_height())));
  v->synced = true;
}

void NvGtkHost::Adapter::move(GtkNodeView*& v, const host::NodeGeometry& node) {
  ++host->reconcile_move_count_;
  host->sync_stacking_rank(*v, node.index);
  host->apply_geometry(*v, node); host->refresh_sticky(*v, node.index);
  if (v->own_label != nullptr) gtk_widget_set_size_request(v->own_label, static_cast<int>(std::ceil(v->content_width())), static_cast<int>(std::ceil(v->content_height())));
  if (v->kind == WidgetKind::NativeComponent) {
    if (auto* native = host->components_.native_for_slot(v->primary_slot)) {
      GtkNativeSyncContext ctx{host->root_widget_, host};
      native->move(ctx, v->widget, node);
    }
  }
}

void NvGtkHost::Adapter::update_root(const host::NodeData& node) {
  std::optional<host::BackgroundFill> bg_fill;
  if (node.visual.background_fill != 0u) bg_fill = host::decode_background_fill(host->scene_resource(node.visual.background_fill, host::kBackgroundFillKind));
  const std::string cls = host->scoped_class(node.id);
  const std::string rule = "." + cls + " {\n  background-color: " + gtk_internal::css_background_fill(bg_fill, node.visual.background) + ";\n}\n";
  if (!gtk_widget_has_css_class(host->root_widget_, cls.c_str())) {
    gtk_widget_add_css_class(host->root_widget_, cls.c_str()); gtk_widget_add_css_class(host->viewport_widget_, cls.c_str());
  }
  host->set_css_rule(node.id, rule); gtk_internal::set_root_blend_backdrop(host->root_widget_, node.visual.background, bg_fill);
  host->root_disabled_ = node.interaction.disabled; gtk_widget_set_sensitive(host->root_widget_, !host->root_disabled_ ? TRUE : FALSE);
  gtk_internal::apply_accessibility(host->root_widget_, gtk_internal::node_semantics(node));
  host->sync_ordered_container(node.index, host->root_ordered_container_, host->root_ordered_known_);
}

void NvGtkHost::Adapter::destroy(uint32_t id, GtkNodeView*& v) {
  if (v == nullptr) return;
  if (host->focused_node_id_ == v->id) host->focused_node_id_ = 0u;
  if (!v->dom_id.empty() || v->aria_relations_res != 0u) host->relations_dirty_ = true;
  host->css_dirty_ = host->css_rules_.erase(id) > 0u || host->css_dirty_;
  if (v->extents_dirty) std::erase(host->dirty_scroll_extents_, v);
  if (v->request_pending) std::erase(host->pending_scroll_requests_, v);
  host->pending_scrolls_.erase(id);
  host->mark_scroll_extents(gtk_widget_get_parent(v->widget));
  if (v->kind == WidgetKind::Scrolled) {
    gtk_internal::cancel_scroll_settle(*v);
    GtkScrolledWindow* sw = GTK_SCROLLED_WINDOW(v->widget);
    GtkAdjustment* hadj = gtk_scrolled_window_get_hadjustment(sw);
    g_signal_handler_disconnect(hadj, v->h_handler);
    if (v->h_changed_handler != 0u) g_signal_handler_disconnect(hadj, v->h_changed_handler);
    g_signal_handler_disconnect(gtk_scrolled_window_get_vadjustment(sw), v->v_handler);
    if (v->scroll_ctrl != nullptr) { remove_controller(*v, v->scroll_ctrl); v->scroll_ctrl = nullptr; }
    g_object_set_data(G_OBJECT(v->content), kScrollOwnerKey, nullptr);
    gtk_internal::unparent_children(v->content);
    if (v->fade_bin != nullptr) { gtk_internal::detach_fade_bin(v->fade_bin); gtk_widget_unparent(v->content); v->fade_bin = nullptr; }
    gtk_scrolled_window_set_child(sw, nullptr);
  } else if (v->kind == WidgetKind::Fixed) {
    reinterpret_cast<NvGtkPaintFixed*>(v->widget)->view = nullptr;
    v->own_label = nullptr; gtk_internal::unparent_children(v->content);
  }
  if (v->focus != nullptr) { remove_controller(*v, v->focus); v->focus = nullptr; }
  if (v->click != nullptr) remove_controller(*v, GTK_EVENT_CONTROLLER(v->click));
  if (v->drop_target != nullptr) { remove_controller(*v, GTK_EVENT_CONTROLLER(v->drop_target)); v->drop_target = nullptr; }
  host->sticky_index_.erase(v->id); host->forget_stacking_node(v->id, v);
  if (!host->promoted_nodes_.empty() || !host->stacking_candidates_.empty()) host->any_stacking_dirty_in_sync_ = true;
  gtk_internal::detach_from_parent(v->widget); g_object_set_data(G_OBJECT(v->widget), kViewKey, nullptr);
  g_object_unref(v->widget); delete v; v = nullptr;
}

void NvGtkHost::Adapter::set_children(const host::NodeGeometry&, GtkNodeView** parent_view,
                                       std::span<GtkNodeView** const> kids) {
  GtkWidget* container = parent_view != nullptr ? (*parent_view)->content : host->root_widget_;
  if (container == nullptr) return;
  host->mark_scroll_extents(container);
  const bool is_fixed = GTK_IS_FIXED(container);
  const host::SceneReader* sr = host->scene_ != nullptr ? &host->scene_->reader() : nullptr;
  std::vector<GtkNodeView*> ordered; ordered.reserve(kids.size()); uint32_t ord = 0u;
  for (GtkNodeView** kid : kids) { (*kid)->sibling_order = ord++; if ((*kid)->stacking_host_id == 0u) ordered.push_back(*kid); }
  if (const uint32_t host_id = parent_view != nullptr ? (*parent_view)->id : (sr != nullptr ? sr->node_id(host::kRootIndex) : 0u); host_id != 0u) {
    if (const auto pit = host->promoted_by_host_.find(host_id); pit != host->promoted_by_host_.end()) {
      for (const uint32_t pid : pit->second) {
        if (auto* pf = host->tree_.find(pid); pf != nullptr && *pf != nullptr && (*pf)->stacking_host_id == host_id) ordered.push_back(*pf);
      }
    }
  }
  if (!host->promoted_nodes_.empty() || !host->stacking_candidates_.empty()) host->any_stacking_dirty_in_sync_ = true;
  host->sort_stacked_views(ordered, sr);
  GtkWidget* own_lbl = (parent_view != nullptr && (*parent_view)->own_label != nullptr) ? (*parent_view)->own_label : nullptr;
  bool placed_label = (own_lbl == nullptr);
  GtkWidget* prev = nullptr;
  for (GtkNodeView* k : ordered) {
    if (!placed_label && k->paint_rank > 0) {
      if (gtk_widget_get_prev_sibling(own_lbl) != prev) gtk_widget_insert_after(own_lbl, container, prev);
      prev = own_lbl; placed_label = true;
    }
    const bool moved_here = gtk_widget_get_parent(k->widget) != container;
    if (moved_here) { host->mark_scroll_extents(gtk_widget_get_parent(k->widget)); gtk_internal::detach_from_parent(k->widget); }
    if (moved_here || gtk_widget_get_prev_sibling(k->widget) != prev) gtk_widget_insert_after(k->widget, container, prev);
    const NvLayoutRect& loc = k->effective_local();
    if (is_fixed) place_in_fixed(container, *k, loc.x + k->sticky_dx, loc.y + k->sticky_dy); else gtk_widget_queue_allocate(container);
    prev = k->widget;
  }
  if (!placed_label) {
    if (gtk_widget_get_prev_sibling(own_lbl) != prev) gtk_widget_insert_after(own_lbl, container, prev);
    prev = own_lbl;
  }
  while (GtkWidget* extra = prev != nullptr ? gtk_widget_get_next_sibling(prev) : gtk_widget_get_first_child(container)) {
    if (is_fixed) gtk_fixed_remove(GTK_FIXED(container), extra); else gtk_widget_unparent(extra);
  }
  gtk_internal::sync_blend_host_class(container);
}

}  // namespace nv::gtk
