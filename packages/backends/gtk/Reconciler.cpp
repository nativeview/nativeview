#include <nv/gtk/internal.hpp>

#include <nv/host/drag_events.hpp>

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


void on_scroll_value_changed(GtkAdjustment*, gpointer data) {
  auto* v = static_cast<GtkNodeView*>(data);
  if (v->fading_edge_length > 0.0f && v->fade_bin != nullptr) gtk_widget_queue_draw(v->fade_bin);
  if (v->scrolling_programmatically) return;
  GtkScrolledWindow* sw = GTK_SCROLLED_WINDOW(v->widget);
  const auto x = static_cast<float>(gtk_adjustment_get_value(gtk_scrolled_window_get_hadjustment(sw)));
  const auto y = static_cast<float>(gtk_adjustment_get_value(gtk_scrolled_window_get_vadjustment(sw)));
  (void)v->host->dispatch_scroll(v->id, x, y, v->content_width(), v->content_height());
}

// Single-child bin inside `GtkScrolledWindow` applying `gtk_snapshot_push_mask` linear gradients
// for `Scroll::fading_edge_length` (1-branch no-op when `fading_edge_length == 0`).
struct NvGtkFadeBin {
  GtkWidget parent_instance;
  GtkNodeView* view;
};
struct NvGtkFadeBinClass {
  GtkWidgetClass parent_class;
};
G_DEFINE_TYPE(NvGtkFadeBin, nv_gtk_fade_bin, GTK_TYPE_WIDGET)

void nv_gtk_fade_bin_dispose(GObject* object) {
  auto* self = reinterpret_cast<NvGtkFadeBin*>(object);
  self->view = nullptr;
  while (GtkWidget* child = gtk_widget_get_first_child(GTK_WIDGET(object))) gtk_widget_unparent(child);
  G_OBJECT_CLASS(nv_gtk_fade_bin_parent_class)->dispose(object);
}

void nv_gtk_fade_bin_snapshot(GtkWidget* widget, GtkSnapshot* snapshot) {
  auto* self = reinterpret_cast<NvGtkFadeBin*>(widget);
  GtkNodeView* v = self->view;
#if GTK_CHECK_VERSION(4, 10, 0)
  if (v != nullptr && v->fading_edge_length > 0.0f && v->widget != nullptr && GTK_IS_SCROLLED_WINDOW(v->widget)) {
    GtkScrolledWindow* sw = GTK_SCROLLED_WINDOW(v->widget);
    GtkAdjustment *ha = gtk_scrolled_window_get_hadjustment(sw), *va = gtk_scrolled_window_get_vadjustment(sw);
    const float sx = ha ? static_cast<float>(gtk_adjustment_get_value(ha)) : 0.0f, sy = va ? static_cast<float>(gtk_adjustment_get_value(va)) : 0.0f;
    const float vw = ha ? static_cast<float>(gtk_adjustment_get_page_size(ha)) : 0.0f, vh = va ? static_cast<float>(gtk_adjustment_get_page_size(va)) : 0.0f;
    const float cw = ha ? static_cast<float>(gtk_adjustment_get_upper(ha)) : 0.0f, ch = va ? static_cast<float>(gtk_adjustment_get_upper(va)) : 0.0f;
    const auto [ls, rs] = (v->scroll_axes == NV_SCROLL_AXES_HORIZONTAL || v->scroll_axes == NV_SCROLL_AXES_BOTH) ? host::compute_fading_edge_extents(sx, cw, vw, v->fading_edge_length) : std::pair{0.0f, 0.0f};
    const auto [ts, bs] = (v->scroll_axes == NV_SCROLL_AXES_VERTICAL || v->scroll_axes == NV_SCROLL_AXES_BOTH) ? host::compute_fading_edge_extents(sy, ch, vh, v->fading_edge_length) : std::pair{0.0f, 0.0f};
    const auto st_x = host::fading_edge_mask_stops(ls, rs, vw), st_y = host::fading_edge_mask_stops(ts, bs, vh);
    if (st_x || st_y) {
      const graphene_rect_t vp = GRAPHENE_RECT_INIT(sx, sy, vw, vh);
      auto push_axis = [&](const host::FadingEdgeStops& st, bool horiz) {
        GskColorStop stops[4];
        for (int k = 0; k < 4; ++k) stops[k] = GskColorStop{st.positions[k], GdkRGBA{0, 0, 0, st.alphas[k]}};
        const graphene_point_t p0 = GRAPHENE_POINT_INIT(sx, sy), p1 = horiz ? GRAPHENE_POINT_INIT(sx + vw, sy) : GRAPHENE_POINT_INIT(sx, sy + vh);
        gtk_snapshot_push_mask(snapshot, GSK_MASK_MODE_ALPHA);
        gtk_snapshot_append_linear_gradient(snapshot, &vp, &p0, &p1, stops, 4);
        gtk_snapshot_pop(snapshot);
      };
      if (st_y) push_axis(*st_y, false);
      if (st_x) push_axis(*st_x, true);
      GTK_WIDGET_CLASS(nv_gtk_fade_bin_parent_class)->snapshot(widget, snapshot);
      if (st_x) gtk_snapshot_pop(snapshot);
      if (st_y) gtk_snapshot_pop(snapshot);
      return;
    }
  }
#endif
  GTK_WIDGET_CLASS(nv_gtk_fade_bin_parent_class)->snapshot(widget, snapshot);
}

void nv_gtk_fade_bin_class_init(NvGtkFadeBinClass* klass) {
  G_OBJECT_CLASS(klass)->dispose = &nv_gtk_fade_bin_dispose;
  GTK_WIDGET_CLASS(klass)->snapshot = &nv_gtk_fade_bin_snapshot;
}
void nv_gtk_fade_bin_init(NvGtkFadeBin* self) {
  self->view = nullptr;
  gtk_widget_set_layout_manager(GTK_WIDGET(self), gtk_bin_layout_new());
}

// Lightweight `GtkWidget` container subclass that renders registered `GtkPaintComponent` plugins
// directly inside `GtkWidgetClass::snapshot` via `gtk_snapshot_append_cairo` (zero extra GTK
// widgets, 1-branch bypass on plain nodes) and places children with a `GtkCustomLayout` using
// exact NV layout rects (zero `GTK_IS_FIXED` Liskov violation).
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
  const bool has_clip_path = v != nullptr && v->clip_path.has_value() && v->clip_path->active();
  const bool has_squircle = v != nullptr && v->corner_curve == NV_CORNER_CURVE_CONTINUOUS && v->border_radius > 0.0f;
  if (v == nullptr || (v->active_paint.empty() && !has_clip_path && !has_squircle) || v->host == nullptr) {
    GTK_WIDGET_CLASS(nv_gtk_paint_fixed_parent_class)->snapshot(widget, snapshot);
    return;
  }
  const int w = gtk_widget_get_width(widget);
  const int h = gtk_widget_get_height(widget);
  int pushed_masks = 0;
#if GTK_CHECK_VERSION(4, 14, 0)
  auto push_path_mask = [&](GskPath* path) {
    if (path == nullptr) return;
    const GdkRGBA opaque{0, 0, 0, 1};
    const graphene_rect_t b = GRAPHENE_RECT_INIT(0, 0, static_cast<float>(w), static_cast<float>(h));
    gtk_snapshot_push_mask(snapshot, GSK_MASK_MODE_ALPHA);
    gtk_snapshot_push_fill(snapshot, path, GSK_FILL_RULE_WINDING);
    gtk_snapshot_append_color(snapshot, &opaque, &b);
    gtk_snapshot_pop(snapshot); gtk_snapshot_pop(snapshot);
    gsk_path_unref(path); ++pushed_masks;
  };
  if (w > 0 && h > 0 && has_clip_path) {
    const auto& cs = *v->clip_path;
    const float fw = static_cast<float>(w), fh = static_cast<float>(h);
    GskPathBuilder* pb = gsk_path_builder_new();
    switch (cs.kind) {
      case host::ClipShape::Kind::Inset: {
        const float l = cs.d, t = cs.a, r = fw - cs.b, b = fh - cs.c;
        if (r > l && b > t) {
          const graphene_rect_t ir = GRAPHENE_RECT_INIT(l, t, r - l, b - t);
          if (cs.radius > 0.0f) { GskRoundedRect rr; gsk_rounded_rect_init_from_rect(&rr, &ir, std::min(cs.radius, std::min(r - l, b - t) * 0.5f)); gsk_path_builder_add_rounded_rect(pb, &rr); }
          else gsk_path_builder_add_rect(pb, &ir);
        }
        break;
      }
      case host::ClipShape::Kind::Circle: {
        const float rad = host::resolve_circle_radius_px(cs.c, fw, fh);
        const graphene_point_t c = GRAPHENE_POINT_INIT(cs.a * fw, cs.b * fh);
        if (rad > 0.0f) gsk_path_builder_add_circle(pb, &c, rad);
        break;
      }
      case host::ClipShape::Kind::Ellipse: {
        const float rx = std::max(0.0f, cs.c * fw), ry = std::max(0.0f, cs.d * fh);
        if (rx > 0.0f && ry > 0.0f) {
          const graphene_rect_t er = GRAPHENE_RECT_INIT(cs.a * fw - rx, cs.b * fh - ry, rx * 2.0f, ry * 2.0f);
          const graphene_size_t cr = GRAPHENE_SIZE_INIT(rx, ry);
          GskRoundedRect rr; gsk_rounded_rect_init(&rr, &er, &cr, &cr, &cr, &cr); gsk_path_builder_add_rounded_rect(pb, &rr);
        }
        break;
      }
      case host::ClipShape::Kind::Polygon:
        if (cs.points.size() >= 3u) {
          gsk_path_builder_move_to(pb, cs.points[0].first * fw, cs.points[0].second * fh);
          for (size_t i = 1u; i < cs.points.size(); ++i) gsk_path_builder_line_to(pb, cs.points[i].first * fw, cs.points[i].second * fh);
          gsk_path_builder_close(pb);
        }
        break;
      default: break;
    }
    push_path_mask(gsk_path_builder_free_to_path(pb));
  }
  if (w > 0 && h > 0 && has_squircle) {
    GskPathBuilder* pb = gsk_path_builder_new();
    host::emit_continuous_rrect(
        0.0f, 0.0f, static_cast<float>(w), static_cast<float>(h), v->border_radius,
        [&](float x, float y) { gsk_path_builder_move_to(pb, x, y); },
        [&](float x, float y) { gsk_path_builder_line_to(pb, x, y); },
        [&](float c1x, float c1y, float c2x, float c2y, float x, float y) { gsk_path_builder_cubic_to(pb, c1x, c1y, c2x, c2y, x, y); },
        [&]() { gsk_path_builder_close(pb); });
    push_path_mask(gsk_path_builder_free_to_path(pb));
  }
#endif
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
  GTK_WIDGET_CLASS(nv_gtk_paint_fixed_parent_class)->snapshot(widget, snapshot);
  paint_layer(host::PaintLayer::Foreground);
  while (pushed_masks-- > 0) gtk_snapshot_pop(snapshot);
}

void nv_gtk_paint_fixed_class_init(NvGtkPaintFixedClass* klass) {
  G_OBJECT_CLASS(klass)->dispose = &nv_gtk_paint_fixed_dispose;
  GTK_WIDGET_CLASS(klass)->snapshot = &nv_gtk_paint_fixed_snapshot;
}

void nv_gtk_fixed_measure(GtkWidget*, GtkOrientation, int, int* minimum, int* natural, int* minimum_baseline,
                          int* natural_baseline) {
  // NV's layout engine computes every box's exact size and sets `gtk_widget_set_size_request`.
  // Returning 0 here keeps containers from inflating to enclose overflowing children
  // (which would otherwise defeat `GTK_OVERFLOW_HIDDEN` clipping and exact layout frames).
  if (minimum != nullptr) *minimum = 0;
  if (natural != nullptr) *natural = 0;
  if (minimum_baseline != nullptr) *minimum_baseline = -1;
  if (natural_baseline != nullptr) *natural_baseline = -1;
}

void nv_gtk_fixed_allocate(GtkWidget* widget, int /*width*/, int /*height*/, int /*baseline*/) {
  const auto* self = reinterpret_cast<const NvGtkPaintFixed*>(widget);
  // GTK4's layout-manager coordinate origin is already inset by the widget's CSS border width.
  const float border = self->view != nullptr ? self->view->css_border_width : 0.0f;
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
      x = cv->local.x - border;
      y = cv->local.y - border;
      alloc_w = px(cv->local.width);
      alloc_h = px(cv->local.height);
      gtk_widget_measure(child, GTK_ORIENTATION_VERTICAL, std::max(alloc_w, min_w), &min_h, &nat_h, nullptr, nullptr);
    } else {
      gtk_widget_measure(child, GTK_ORIENTATION_VERTICAL, alloc_w, &min_h, &nat_h, nullptr, nullptr);
      alloc_h = nat_h;
    }
    const graphene_point_t pt = GRAPHENE_POINT_INIT(x, y);
    GskTransform* transform = gsk_transform_translate(nullptr, &pt);
    gtk_widget_allocate(child, std::max(0, alloc_w), std::max(0, alloc_h), -1, transform);
  }
}

void nv_gtk_paint_fixed_init(NvGtkPaintFixed* self) {
  self->view = nullptr;
  gtk_widget_set_layout_manager(GTK_WIDGET(self),
                                gtk_custom_layout_new(nullptr, &nv_gtk_fixed_measure, &nv_gtk_fixed_allocate));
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
  const float next_border =
      (std::isfinite(node.visual.border_width) && node.visual.border_width > 0.0f && node.visual.border_color != 0u)
          ? node.visual.border_width
          : 0.0f;
  if (v.css_border_width != next_border) {
    v.css_border_width = next_border;
    if (w != nullptr) gtk_widget_queue_allocate(w);
  }
  apply_geometry(v, node);
  gtk_widget_set_opacity(w, static_cast<double>(std::clamp(node.visual.opacity, 0.0f, 1.0f)));
  gtk_widget_set_visible(w, !node.display_none && !node.visibility_hidden);
  const bool clips = node.visual.overflow_x != NV_OVERFLOW_VISIBLE || node.visual.overflow_y != NV_OVERFLOW_VISIBLE;
  gtk_widget_set_overflow(w, clips ? GTK_OVERFLOW_HIDDEN : GTK_OVERFLOW_VISIBLE);
  std::optional<host::ClipShape> next_clip;
  if (node.visual.clip_path != 0u) {
    next_clip = host::decode_clip_path(scene_resource(node.visual.clip_path, host::kClipPathKind));
  }
  if (v.corner_curve != node.visual.corner_curve || v.border_radius != node.visual.border_radius ||
      v.clip_path != next_clip) {
    v.corner_curve = node.visual.corner_curve;
    v.border_radius = node.visual.border_radius;
    v.clip_path = std::move(next_clip);
    if (w != nullptr) gtk_widget_queue_draw(w);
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
      v->content = gtk_fixed_new();
      g_object_set_data(G_OBJECT(v->content), kScrollOwnerKey, v);
      v->fade_bin = GTK_WIDGET(g_object_new(nv_gtk_fade_bin_get_type(), nullptr));
      reinterpret_cast<NvGtkFadeBin*>(v->fade_bin)->view = v;
      gtk_widget_set_parent(v->content, v->fade_bin);
      gtk_scrolled_window_set_child(GTK_SCROLLED_WINDOW(v->widget), v->fade_bin);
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
    case WidgetKind::Label:
    case WidgetKind::NativeComponent: break;
  }
  return v;
}

void NvGtkHost::Adapter::update(GtkNodeView*& v, const host::NodeData& node) {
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
            ((node.paragraph->runs[0].run_flags & NV_TEXT_RUN_FLAG_HIDDEN) != 0u ||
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
      const float xalign = t.text_align == NV_TEXT_ALIGN_CENTER                                         ? 0.5f
                           : (t.text_align == NV_TEXT_ALIGN_END || t.text_align == NV_TEXT_ALIGN_RIGHT) ? 1.0f
                                                                                                         : 0.0f;
      gtk_label_set_xalign(GTK_LABEL(w), xalign);
      gtk_label_set_justify(GTK_LABEL(w), t.text_align == NV_TEXT_ALIGN_JUSTIFY ? GTK_JUSTIFY_FILL
                                          : xalign == 0.5f                       ? GTK_JUSTIFY_CENTER
                                          : xalign == 1.0f                       ? GTK_JUSTIFY_RIGHT
                                                                                 : GTK_JUSTIFY_LEFT);
      break;
    }
    case WidgetKind::Scrolled: host->update_scroll(*v, node); break;
    case WidgetKind::Fixed:
    case WidgetKind::NativeComponent: break;
  }
  host->apply_chrome(*v, node);
  v->synced = true;
}

void NvGtkHost::Adapter::move(GtkNodeView*& v, const host::NodeGeometry& node) {
  ++host->reconcile_move_count_;
  host->apply_geometry(*v, node);
  if (v->kind == WidgetKind::NativeComponent) {
    if (auto* native = host->components_.native_for_slot(v->primary_slot)) {
      GtkNativeSyncContext ctx{host->root_widget_, host};
      native->move(ctx, v->widget, node);
    }
  }
}

void NvGtkHost::Adapter::update_root(const host::NodeData& node) {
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

void NvGtkHost::Adapter::destroy(uint32_t id, GtkNodeView*& v) {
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
    if (v->fade_bin != nullptr) {
      reinterpret_cast<NvGtkFadeBin*>(v->fade_bin)->view = nullptr;
      gtk_widget_unparent(v->content);
      v->fade_bin = nullptr;
    }
    gtk_scrolled_window_set_child(sw, nullptr);
  } else if (v->kind == WidgetKind::Fixed) {
    reinterpret_cast<NvGtkPaintFixed*>(v->widget)->view = nullptr;
    gtk_internal::unparent_children(v->content);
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

void NvGtkHost::Adapter::set_children(const host::NodeGeometry&, GtkNodeView** parent_view,
                                       std::span<GtkNodeView** const> kids) {
  GtkWidget* container = parent_view != nullptr ? (*parent_view)->content : host->root_widget_;
  if (container == nullptr) return;  // leaf widgets (label, ...) render no children
  host->mark_scroll_extents(container);
  const bool is_fixed = GTK_IS_FIXED(container);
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
    if (is_fixed) {
      gtk_fixed_move(GTK_FIXED(container), k->widget, static_cast<double>(k->local.x), static_cast<double>(k->local.y));
    } else {
      gtk_widget_queue_allocate(container);
    }
    prev = k->widget;
  }
  // Anything after the last scene child is stale (moved away or removed from this parent).
  while (GtkWidget* extra = prev != nullptr ? gtk_widget_get_next_sibling(prev) : gtk_widget_get_first_child(container)) {
    if (is_fixed) gtk_fixed_remove(GTK_FIXED(container), extra);
    else gtk_widget_unparent(extra);
  }
}

}  // namespace nv::gtk
