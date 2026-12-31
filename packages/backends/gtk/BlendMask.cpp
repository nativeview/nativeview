// GTK4 `Visual::mix_blend_mode` (`gtk_snapshot_push_blend`) and `Visual::mask_image`
// (`gtk_snapshot_push_mask` with native `GSK_MASK_MODE_ALPHA` / `GSK_MASK_MODE_LUMINANCE`).
#include <nv/gtk/internal.hpp>

#include <nv/host/ascii.hpp>
#include <nv/host/box_shape.hpp>
#include <nv/host/mask_cutout.hpp>

#include <algorithm>
#include <cmath>
#include <string>
#include <utility>
#include <vector>

namespace nv::gtk::gtk_internal {

namespace {

GskBlendMode to_gsk_blend_mode(uint8_t mode) noexcept {
  static constexpr GskBlendMode kMap[] = {
      GSK_BLEND_MODE_DEFAULT,     GSK_BLEND_MODE_MULTIPLY,   GSK_BLEND_MODE_SCREEN,
      GSK_BLEND_MODE_OVERLAY,     GSK_BLEND_MODE_DARKEN,     GSK_BLEND_MODE_LIGHTEN,
      GSK_BLEND_MODE_COLOR_DODGE, GSK_BLEND_MODE_COLOR_BURN, GSK_BLEND_MODE_HARD_LIGHT,
      GSK_BLEND_MODE_SOFT_LIGHT,  GSK_BLEND_MODE_DIFFERENCE, GSK_BLEND_MODE_EXCLUSION,
      GSK_BLEND_MODE_HUE,         GSK_BLEND_MODE_SATURATION, GSK_BLEND_MODE_COLOR,
      GSK_BLEND_MODE_LUMINOSITY,  GSK_BLEND_MODE_SCREEN,
  };
  static_assert(NV_BLEND_MODE_MULTIPLY == 1 && NV_BLEND_MODE_PLUS_LIGHTER == 16);
  return mode < std::size(kMap) ? kMap[mode] : GSK_BLEND_MODE_DEFAULT;
}

struct RootBlendBackdrop {
  uint32_t rgba = 0u;
  std::optional<host::BackgroundFill> fill;
};
constexpr const char* kRootBlendBgKey = "nv-gtk-root-bg";

void append_linear_gradient_deg(GtkSnapshot* snapshot, const graphene_rect_t& b, float angle_deg,
                                const std::vector<GskColorStop>& stops) {
  const auto gl = host::gradient_line_endpoints(b.origin.x, b.origin.y, b.size.width, b.size.height, angle_deg);
  const graphene_point_t p0 = GRAPHENE_POINT_INIT(gl[0], gl[1]);
  const graphene_point_t p1 = GRAPHENE_POINT_INIT(gl[2], gl[3]);
  gtk_snapshot_append_linear_gradient(snapshot, &b, &p0, &p1, stops.data(), stops.size());
}

void paint_parent_blend_backdrop(GtkWidget* parent, GtkSnapshot* snapshot) {
  const int w = gtk_widget_get_width(parent), h = gtk_widget_get_height(parent);
  if (w <= 0 || h <= 0) return;
  const auto* pv = static_cast<const GtkNodeView*>(g_object_get_data(G_OBJECT(parent), kViewKey));
  if (pv == nullptr) {
    if (const auto* rb = static_cast<const RootBlendBackdrop*>(g_object_get_data(G_OBJECT(parent), kRootBlendBgKey))) {
      const graphene_rect_t root_box = GRAPHENE_RECT_INIT(0.0f, 0.0f, static_cast<float>(w), static_cast<float>(h));
      append_background_fill(snapshot, root_box, rb->fill, rb->rgba);
    }
    return;
  }
  // GTK translates a widget's snapshot to its content box (`gtk_widget_get_{width,height}`);
  // expand back to the outer border box so shapes and inset shadows apply `bw` once, not twice.
  const float bt = pv->css_border_side(0u), br = pv->css_border_side(1u), bb = pv->css_border_side(2u), bl = pv->css_border_side(3u);
  const graphene_rect_t bounds = GRAPHENE_RECT_INIT(-bl, -bt, static_cast<float>(w) + bl + br, static_cast<float>(h) + bt + bb);
  const float bw = std::min(pv->resolved_borders.uniform_width(), std::min(bounds.size.width, bounds.size.height) * 0.5f);
  if (host::box_shape_active(pv->border_shape_bytes)) {
    paint_box_shape_background(snapshot, *pv, bounds);
    if (pv->resolved_borders.has_visible_stripe()) paint_edge_stripe(snapshot, *pv, bounds);
    paint_box_shape_shadows(snapshot, *pv, bounds, bw, true);
    return;
  }
  int clip_pushed = 0;
  const bool squircle = pv->corner_curve == NV_CORNER_CURVE_CONTINUOUS && std::isfinite(pv->border_radius) && pv->border_radius > 0.0f;
  if (squircle) push_squircle_clip_mask(snapshot, bounds, pv->border_radius, clip_pushed);
  else if (std::isfinite(pv->border_radius) && pv->border_radius > 0.0f) {
    GskRoundedRect rr; gsk_rounded_rect_init_from_rect(&rr, &bounds, std::min(pv->border_radius, 0.5f * std::min(bounds.size.width, bounds.size.height)));
    gtk_snapshot_push_rounded_clip(snapshot, &rr); ++clip_pushed;
  }
  append_background_fill(snapshot, bounds, pv->background_fill, pv->background_rgba);
  if (pv->resolved_borders.has_visible_stripe()) paint_edge_stripe(snapshot, *pv, bounds);
#if NV_GTK_CHECK_VERSION(4, 14, 0)
  if (squircle && !pv->box_shadows.empty()) paint_box_shape_shadows(snapshot, *pv, bounds, bw, true);
#endif
  while (clip_pushed-- > 0) gtk_snapshot_pop(snapshot);
}

#if NV_GTK_CHECK_VERSION(4, 10, 0)
GdkTexture* decode_mask_texture_uncached(std::string_view uri) {
  if (host::ascii_starts_with_ci(uri, "data:")) {
    const size_t comma = uri.find(',');
    if (comma != std::string_view::npos && host::ascii_contains_ci(uri.substr(0u, comma), ";base64")) {
      std::string b64(uri.substr(comma + 1u));
      gsize len = 0;
      guchar* raw = g_base64_decode(b64.c_str(), &len);
      if (raw != nullptr && len > 0) {
        GBytes* gb = g_bytes_new_take(raw, len);
        GdkTexture* tex = gdk_texture_new_from_bytes(gb, nullptr);
        g_bytes_unref(gb);
        return tex;
      }
      g_free(raw);
    }
  } else if (host::ascii_starts_with_ci(uri, "file://")) {
    return gdk_texture_new_from_filename(std::string(uri.substr(7u)).c_str(), nullptr);
  }
  return nullptr;
}

GdkTexture* load_mask_texture(std::string_view uri) {
  static std::vector<std::pair<std::string, GdkTexture*>> lru;
  for (size_t i = 0u; i < lru.size(); ++i) {
    if (lru[i].first == uri) {
      if (i != 0u) std::rotate(lru.begin(), lru.begin() + static_cast<ptrdiff_t>(i), lru.begin() + static_cast<ptrdiff_t>(i + 1u));
      return lru[0].second != nullptr ? GDK_TEXTURE(g_object_ref(lru[0].second)) : nullptr;
    }
  }
  GdkTexture* tex = decode_mask_texture_uncached(uri);
  if (lru.size() >= 32u) { if (lru.back().second != nullptr) g_object_unref(lru.back().second); lru.pop_back(); }
  lru.insert(lru.begin(), {std::string(uri), tex != nullptr ? GDK_TEXTURE(g_object_ref(tex)) : nullptr});
  return tex;
}
#endif

}  // namespace

void append_background_fill(GtkSnapshot* snapshot, const graphene_rect_t& bounds,
                            const std::optional<host::BackgroundFill>& bg_fill, uint32_t fallback_rgba) {
  if (bg_fill.has_value()) {
    const auto& bf = *bg_fill;
    if (bf.kind == host::BackgroundFill::Kind::Solid && (bf.solid_rgba >> 24u) != 0u) {
      const GdkRGBA c = gdk_rgba(bf.solid_rgba);
      gtk_snapshot_append_color(snapshot, &c, &bounds);
    } else if (bf.kind == host::BackgroundFill::Kind::WideSolid && bf.wide_solid.is_visible()) {
      const GdkRGBA c = gdk_rgba(host::wide_color_to_srgb_gamut_mapped_rgba(bf.wide_solid));
      gtk_snapshot_append_color(snapshot, &c, &bounds);
    } else if (bf.stops.size() >= 2u) {
      std::vector<GskColorStop> stops;
      stops.reserve(bf.stops.size());
      for (const auto& s : bf.stops) stops.push_back(GskColorStop{std::clamp(s.offset, 0.0f, 1.0f), gdk_rgba(s.color)});
      const float ox = bounds.origin.x, oy = bounds.origin.y, w = bounds.size.width, h = bounds.size.height;
      const float cx_n = std::isfinite(bf.center_x) ? bf.center_x : 0.5f;
      const float cy_n = std::isfinite(bf.center_y) ? bf.center_y : 0.5f;
      const graphene_point_t center = GRAPHENE_POINT_INIT(ox + cx_n * w, oy + cy_n * h);
      if (bf.kind == host::BackgroundFill::Kind::Linear) {
        append_linear_gradient_deg(snapshot, bounds, bf.angle_deg, stops);
      } else if (bf.kind == host::BackgroundFill::Kind::Radial) {
        const float r_sc = std::isfinite(bf.radius) ? std::max(0.0f, bf.radius) : 1.0f;
        const float hr = r_sc * w * 0.5f, vr = r_sc * h * 0.5f;
        if (hr <= 1e-6f || vr <= 1e-6f) gtk_snapshot_append_color(snapshot, &stops.back().color, &bounds);
        else gtk_snapshot_append_radial_gradient(snapshot, &bounds, &center, hr, vr, 0.0f, 1.0f, stops.data(), stops.size());
      } else if (bf.kind == host::BackgroundFill::Kind::Conic) {
#if NV_GTK_CHECK_VERSION(4, 10, 0)
        constexpr float kRadToDeg = 180.0f / 3.14159265358979323846f;
        gtk_snapshot_append_conic_gradient(snapshot, &bounds, &center, bf.start_angle_rad * kRadToDeg, stops.data(), stops.size());
#else
        gtk_snapshot_append_color(snapshot, &stops.front().color, &bounds);
#endif
      }
    }
  } else if ((fallback_rgba >> 24u) != 0u) {
    const GdkRGBA c = gdk_rgba(fallback_rgba);
    gtk_snapshot_append_color(snapshot, &c, &bounds);
  }
}

void set_root_blend_backdrop(GtkWidget* root, uint32_t bg_rgba, const std::optional<host::BackgroundFill>& bg_fill) {
  if (root == nullptr) return;
  g_object_set_data_full(G_OBJECT(root), kRootBlendBgKey, new RootBlendBackdrop{bg_rgba, bg_fill},
                         [](gpointer p) { delete static_cast<RootBlendBackdrop*>(p); });
}

int push_mask_image(GtkSnapshot* snapshot, std::span<const uint8_t> bytes, const graphene_rect_t& bounds) {
#if NV_GTK_CHECK_VERSION(4, 10, 0)
  if (bytes.empty() || !(bounds.size.width > 0.0f) || !(bounds.size.height > 0.0f)) return 0;
  const auto m = host::decode_mask_image(bytes);
  if (!m.has_value()) return 0;
  const float ox = bounds.origin.x, oy = bounds.origin.y, w = bounds.size.width, h = bounds.size.height;
  if (m->tag == NV_MASK_IMAGE_TAG_CUTOUT) {
    const bool clip_to_box = host::cutout_clip_to_box(*m);
    int pushed = 0;
    if (clip_to_box) { gtk_snapshot_push_clip(snapshot, &bounds); ++pushed; }
    gtk_snapshot_push_mask(snapshot, GSK_MASK_MODE_INVERTED_ALPHA);
#if NV_GTK_CHECK_VERSION(4, 14, 0)
    const GdkRGBA opaque{0.0f, 0.0f, 0.0f, 1.0f};
    for (uint32_t i = 0u; i < m->cutout_count; ++i) {
      if (GskPath* path = build_box_shape_gsk_path(m->cutout_shape_bytes(i), ox, oy, w, h, 0.0f)) {
        if (!gsk_path_is_empty(path)) gtk_snapshot_append_fill(snapshot, path, GSK_FILL_RULE_EVEN_ODD, &opaque);
        gsk_path_unref(path);
      }
    }
#else
    graphene_rect_t mask_bounds = bounds;
    if (!clip_to_box) {
      const auto eb = host::cutout_shapes_bounds(*m, ox, oy, w, h);
      mask_bounds = GRAPHENE_RECT_INIT(eb[0], eb[1], eb[2], eb[3]);
    }
    cairo_t* cr = gtk_snapshot_append_cairo(snapshot, &mask_bounds);
    cairo_set_source_rgba(cr, 0.0, 0.0, 0.0, 1.0);
    cairo_set_fill_rule(cr, CAIRO_FILL_RULE_EVEN_ODD);
    for (uint32_t i = 0u; i < m->cutout_count; ++i) {
      cairo_new_path(cr);
      if (append_box_shape_cairo(cr, m->cutout_shape_bytes(i), bounds, 0.0f)) cairo_fill(cr);
    }
    cairo_destroy(cr);
#endif
    gtk_snapshot_pop(snapshot);
    return pushed + 1;
  }
  const GskMaskMode mode = m->mode == NV_MASK_MODE_LUMINANCE ? GSK_MASK_MODE_LUMINANCE : GSK_MASK_MODE_ALPHA;
  if (m->tag == NV_MASK_IMAGE_TAG_IMAGE) {
    GdkTexture* tex = load_mask_texture(m->uri);
    if (tex == nullptr) return 0;
    gtk_snapshot_push_mask(snapshot, mode);
    gtk_snapshot_append_texture(snapshot, tex, &bounds);
    gtk_snapshot_pop(snapshot);
    g_object_unref(tex);
    return 1;
  }
  std::vector<GskColorStop> stops;
  stops.reserve(m->stop_count);
  for (uint32_t i = 0u; i < m->stop_count; ++i) { const auto st = m->stop(i); stops.push_back({st.offset, gdk_rgba(st.color)}); }
  if (stops.size() < 2u) return 0;
  gtk_snapshot_push_mask(snapshot, mode);
  const graphene_point_t center = GRAPHENE_POINT_INIT(ox + m->cx * w, oy + m->cy * h);
  if (m->tag == NV_MASK_IMAGE_TAG_LINEAR) {
    append_linear_gradient_deg(snapshot, bounds, m->angle_deg, stops);
  } else if (m->tag == NV_MASK_IMAGE_TAG_RADIAL) {
    const float hrad = m->rx * w * 0.5f, vrad = m->ry * h * 0.5f;
    if (hrad <= 1e-6f || vrad <= 1e-6f) gtk_snapshot_append_color(snapshot, &stops.back().color, &bounds);
    else gtk_snapshot_append_radial_gradient(snapshot, &bounds, &center, hrad, vrad, 0.0f, 1.0f, stops.data(), stops.size());
  } else if (m->tag == NV_MASK_IMAGE_TAG_CONIC) {
    constexpr float kRadToDeg = 180.0f / 3.14159265358979323846f;
    gtk_snapshot_append_conic_gradient(snapshot, &bounds, &center, m->start_angle_rad * kRadToDeg, stops.data(), stops.size());
  }
  gtk_snapshot_pop(snapshot);
  return 1;
#else
  (void)snapshot; (void)bytes; (void)bounds;
  return 0;
#endif
}

void sync_blend_host_class(GtkWidget* container) {
  if (container == nullptr) return;
  bool any_blend = false;
  for (GtkWidget* c = gtk_widget_get_first_child(container); c != nullptr; c = gtk_widget_get_next_sibling(c)) {
    const auto* v = static_cast<const GtkNodeView*>(g_object_get_data(G_OBJECT(c), kViewKey));
    if (v != nullptr && (v->mix_blend_mode != NV_BLEND_MODE_NORMAL || !v->backdrop_filter.empty())) { any_blend = true; break; }
  }
  const bool has_cls = gtk_widget_has_css_class(container, "nv-blend-host") != FALSE;
  if (any_blend && !has_cls) gtk_widget_add_css_class(container, "nv-blend-host");
  else if (!any_blend && has_cls) gtk_widget_remove_css_class(container, "nv-blend-host");
}

static void clip_child_backdrop(GtkSnapshot* snapshot, const GtkNodeView& v, const graphene_rect_t& bounds, int& pushed) {
  if (host::box_shape_active(v.border_shape_bytes)) {
    push_box_shape_clip_mask(snapshot, v.border_shape_bytes, bounds, 0.0f, pushed);
  } else if (v.corner_curve == NV_CORNER_CURVE_CONTINUOUS && std::isfinite(v.border_radius) && v.border_radius > 0.0f) {
    push_squircle_clip_mask(snapshot, bounds, v.border_radius, pushed);
  } else if (std::isfinite(v.border_radius) && v.border_radius > 0.0f) {
    GskRoundedRect rr{};
    gsk_rounded_rect_init_from_rect(&rr, &bounds, std::min(v.border_radius, 0.5f * std::min(bounds.size.width, bounds.size.height)));
    gtk_snapshot_push_rounded_clip(snapshot, &rr);
    ++pushed;
  } else {
    gtk_snapshot_push_clip(snapshot, &bounds);
    ++pushed;
  }
}

void snapshot_children_with_blend(GtkWidget* parent, GtkSnapshot* snapshot) {
  std::vector<GtkWidget*> kids;
  std::vector<size_t> blend_idx;
  bool any_backdrop = false;
  for (GtkWidget* c = gtk_widget_get_first_child(parent); c != nullptr; c = gtk_widget_get_next_sibling(c)) {
    const auto* v = static_cast<const GtkNodeView*>(g_object_get_data(G_OBJECT(c), kViewKey));
    if (v != nullptr) {
      if (v->mix_blend_mode != NV_BLEND_MODE_NORMAL) blend_idx.push_back(kids.size());
      if (!v->backdrop_filter.empty()) any_backdrop = true;
    }
    kids.push_back(c);
  }
  if (blend_idx.empty() && !any_backdrop) {
    for (GtkWidget* c : kids) snapshot_masked_child(parent, c, snapshot);
    return;
  }
  if (any_backdrop) {
    GtkSnapshot* bg_snap = gtk_snapshot_new();
    paint_parent_blend_backdrop(parent, bg_snap);
    for (size_t i = 0u; i < kids.size(); ++i) {
      GtkWidget* c = kids[i];
      const auto* v = static_cast<const GtkNodeView*>(g_object_get_data(G_OBJECT(c), kViewKey));
      if (v != nullptr && !v->backdrop_filter.empty()) {
        GskRenderNode* bg_node = gtk_snapshot_free_to_node(bg_snap);
        bg_snap = gtk_snapshot_new();
        if (bg_node != nullptr) {
          gtk_snapshot_append_node(bg_snap, bg_node);
          graphene_rect_t bounds{};
          if (gtk_widget_compute_bounds(c, parent, &bounds) && bounds.size.width > 0.0f && bounds.size.height > 0.0f) {
            int clip_pushed = 0;
            clip_child_backdrop(bg_snap, *v, bounds, clip_pushed);
            const double scale = static_cast<double>(std::max(1, gtk_widget_get_scale_factor(c)));
            append_filtered_render_node_cpu(bg_snap, bg_node, bounds, v->backdrop_filter, true, scale);
            while (clip_pushed-- > 0) gtk_snapshot_pop(bg_snap);
          }
          gsk_render_node_unref(bg_node);
        }
      }
      if (v != nullptr && v->mix_blend_mode != NV_BLEND_MODE_NORMAL) {
        GskRenderNode* bg_node = gtk_snapshot_free_to_node(bg_snap);
        bg_snap = gtk_snapshot_new();
        gtk_snapshot_push_blend(bg_snap, to_gsk_blend_mode(v->mix_blend_mode));
        if (bg_node != nullptr) { gtk_snapshot_append_node(bg_snap, bg_node); gsk_render_node_unref(bg_node); }
        gtk_snapshot_pop(bg_snap);
        snapshot_masked_child(parent, c, bg_snap);
        gtk_snapshot_pop(bg_snap);
      } else {
        snapshot_masked_child(parent, c, bg_snap);
      }
    }
    if (GskRenderNode* final_node = gtk_snapshot_free_to_node(bg_snap)) {
      gtk_snapshot_append_node(snapshot, final_node);
      gsk_render_node_unref(final_node);
    }
    return;
  }
  for (size_t k = blend_idx.size(); k-- > 0;) {
    const auto* v = static_cast<const GtkNodeView*>(g_object_get_data(G_OBJECT(kids[blend_idx[k]]), kViewKey));
    gtk_snapshot_push_blend(snapshot, to_gsk_blend_mode(v->mix_blend_mode));
  }
  paint_parent_blend_backdrop(parent, snapshot);
  size_t cursor = 0u;
  for (size_t bi : blend_idx) {
    while (cursor < bi) snapshot_masked_child(parent, kids[cursor++], snapshot);
    gtk_snapshot_pop(snapshot);
    snapshot_masked_child(parent, kids[cursor++], snapshot);
    gtk_snapshot_pop(snapshot);
  }
  while (cursor < kids.size()) snapshot_masked_child(parent, kids[cursor++], snapshot);
}

bool update_blend_mask_state(GtkNodeView& v, uint8_t blend_mode, uint32_t mask_res,
                             bool unchanged, std::span<const uint8_t> raw_bytes) {
  bool dirty = false;
  const uint8_t clean = host::is_valid_blend_mode(blend_mode) ? blend_mode : NV_BLEND_MODE_NORMAL;
  if (v.mix_blend_mode != clean) { v.mix_blend_mode = clean; dirty = true; }
  if (!unchanged) {
    v.applied_mask_image_res = mask_res;
    if (!std::ranges::equal(v.mask_image_bytes, raw_bytes)) {
      v.mask_image_bytes.assign(raw_bytes.begin(), raw_bytes.end());
      dirty = true;
    }
  }
  return dirty;
}

}  // namespace nv::gtk::gtk_internal
