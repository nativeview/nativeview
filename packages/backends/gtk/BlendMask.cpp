// GTK4 `Visual::mix_blend_mode` (`gtk_snapshot_push_blend`) and `Visual::mask_image`
// (`gtk_snapshot_push_mask` with native `GSK_MASK_MODE_ALPHA` / `GSK_MASK_MODE_LUMINANCE`).
#include <nv/gtk/internal.hpp>

#include <nv/host/box_shape.hpp>
#include <nv/host/mask_image.hpp>

#include <algorithm>
#include <cmath>
#include <string>
#include <utility>
#include <vector>

namespace nv::gtk::gtk_internal {

namespace {

GskBlendMode to_gsk_blend_mode(uint8_t mode) noexcept {
  switch (mode) {
    case NV_BLEND_MODE_MULTIPLY: return GSK_BLEND_MODE_MULTIPLY;
    case NV_BLEND_MODE_SCREEN: return GSK_BLEND_MODE_SCREEN;
    case NV_BLEND_MODE_OVERLAY: return GSK_BLEND_MODE_OVERLAY;
    case NV_BLEND_MODE_DARKEN: return GSK_BLEND_MODE_DARKEN;
    case NV_BLEND_MODE_LIGHTEN: return GSK_BLEND_MODE_LIGHTEN;
    case NV_BLEND_MODE_COLOR_DODGE: return GSK_BLEND_MODE_COLOR_DODGE;
    case NV_BLEND_MODE_COLOR_BURN: return GSK_BLEND_MODE_COLOR_BURN;
    case NV_BLEND_MODE_HARD_LIGHT: return GSK_BLEND_MODE_HARD_LIGHT;
    case NV_BLEND_MODE_SOFT_LIGHT: return GSK_BLEND_MODE_SOFT_LIGHT;
    case NV_BLEND_MODE_DIFFERENCE: return GSK_BLEND_MODE_DIFFERENCE;
    case NV_BLEND_MODE_EXCLUSION: return GSK_BLEND_MODE_EXCLUSION;
    case NV_BLEND_MODE_HUE: return GSK_BLEND_MODE_HUE;
    case NV_BLEND_MODE_SATURATION: return GSK_BLEND_MODE_SATURATION;
    case NV_BLEND_MODE_COLOR: return GSK_BLEND_MODE_COLOR;
    case NV_BLEND_MODE_LUMINOSITY: return GSK_BLEND_MODE_LUMINOSITY;
    case NV_BLEND_MODE_PLUS_LIGHTER: return GSK_BLEND_MODE_SCREEN;
    default: return GSK_BLEND_MODE_DEFAULT;
  }
}

#if GTK_CHECK_VERSION(4, 10, 0)
GdkRGBA gdk_rgba(uint32_t rgba) noexcept {
  return GdkRGBA{
      static_cast<float>((rgba >> 0u) & 0xFFu) / 255.0f,
      static_cast<float>((rgba >> 8u) & 0xFFu) / 255.0f,
      static_cast<float>((rgba >> 16u) & 0xFFu) / 255.0f,
      static_cast<float>((rgba >> 24u) & 0xFFu) / 255.0f,
  };
}

constexpr size_t kMaxMaskTextureCache = 32u;

struct RootBlendBackdrop {
  uint32_t rgba = 0u;
  std::optional<host::BackgroundFill> fill;
};

constexpr const char* kRootBlendBgKey = "nv-gtk-root-bg";

bool starts_with_ascii_ci(std::string_view s, std::string_view prefix) noexcept {
  if (s.size() < prefix.size()) return false;
  for (size_t i = 0u; i < prefix.size(); ++i) {
    const unsigned char a = static_cast<unsigned char>(s[i]);
    const unsigned char b = static_cast<unsigned char>(prefix[i]);
    if (((a >= 'A' && a <= 'Z') ? (a + 32u) : a) != ((b >= 'A' && b <= 'Z') ? (b + 32u) : b)) return false;
  }
  return true;
}

bool contains_ascii_ci(std::string_view s, std::string_view needle) noexcept {
  if (needle.empty() || s.size() < needle.size()) return false;
  for (size_t i = 0u; i + needle.size() <= s.size(); ++i) {
    if (starts_with_ascii_ci(s.substr(i), needle)) return true;
  }
  return false;
}

GdkTexture* decode_mask_texture_uncached(std::string_view uri) {
  if (starts_with_ascii_ci(uri, "data:")) {
    const size_t comma = uri.find(',');
    if (comma != std::string_view::npos && contains_ascii_ci(uri.substr(0u, comma), ";base64")) {
      std::string b64(uri.substr(comma + 1u));
      gsize out_len = 0;
      guchar* raw = g_base64_decode(b64.c_str(), &out_len);
      if (raw != nullptr && out_len > 0) {
        GBytes* gb = g_bytes_new_take(raw, out_len);
        GdkTexture* tex = gdk_texture_new_from_bytes(gb, nullptr);
        g_bytes_unref(gb);
        return tex;
      }
      g_free(raw);
    }
  } else if (starts_with_ascii_ci(uri, "file://")) {
    std::string path(uri.substr(7u));
    return gdk_texture_new_from_filename(path.c_str(), nullptr);
  }
  return nullptr;
}

/// Bounded 32-entry LRU cache of decoded mask `GdkTexture*`s (returns a new ref owned by caller).
GdkTexture* load_mask_texture(std::string_view uri) {
  static std::vector<std::pair<std::string, GdkTexture*>> lru;
  for (size_t i = 0u; i < lru.size(); ++i) {
    if (lru[i].first == uri) {
      if (i != 0u) std::rotate(lru.begin(), lru.begin() + static_cast<ptrdiff_t>(i), lru.begin() + static_cast<ptrdiff_t>(i + 1u));
      return lru[0].second != nullptr ? GDK_TEXTURE(g_object_ref(lru[0].second)) : nullptr;
    }
  }
  GdkTexture* tex = decode_mask_texture_uncached(uri);
  if (lru.size() >= kMaxMaskTextureCache) {
    if (lru.back().second != nullptr) g_object_unref(lru.back().second);
    lru.pop_back();
  }
  lru.insert(lru.begin(), {std::string(uri), tex != nullptr ? GDK_TEXTURE(g_object_ref(tex)) : nullptr});
  return tex;
}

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
      const float w = bounds.size.width, h = bounds.size.height;
      if (bf.kind == host::BackgroundFill::Kind::Linear) {
        constexpr double kDegToRad = 3.14159265358979323846 / 180.0;
        const double rad = static_cast<double>(bf.angle_deg) * kDegToRad;
        const double dx = std::sin(rad), dy = -std::cos(rad);
        const double half = 0.5 * (std::fabs(dx) * w + std::fabs(dy) * h);
        const float cx = w * 0.5f, cy = h * 0.5f;
        const graphene_point_t p0 = GRAPHENE_POINT_INIT(static_cast<float>(cx - dx * half), static_cast<float>(cy - dy * half));
        const graphene_point_t p1 = GRAPHENE_POINT_INIT(static_cast<float>(cx + dx * half), static_cast<float>(cy + dy * half));
        gtk_snapshot_append_linear_gradient(snapshot, &bounds, &p0, &p1, stops.data(), stops.size());
      } else if (bf.kind == host::BackgroundFill::Kind::Radial) {
        const graphene_point_t center = GRAPHENE_POINT_INIT(bf.center_x * w, bf.center_y * h);
        const float hr = std::max(1e-4f, bf.radius * w * 0.5f);
        const float vr = std::max(1e-4f, bf.radius * h * 0.5f);
        gtk_snapshot_append_radial_gradient(snapshot, &bounds, &center, hr, vr, 0.0f, 1.0f, stops.data(), stops.size());
      } else if (bf.kind == host::BackgroundFill::Kind::Conic) {
        constexpr float kRadToDeg = 180.0f / 3.14159265358979323846f;
        const graphene_point_t center = GRAPHENE_POINT_INIT(bf.center_x * w, bf.center_y * h);
        gtk_snapshot_append_conic_gradient(snapshot, &bounds, &center, bf.start_angle_rad * kRadToDeg, stops.data(), stops.size());
      }
    }
  } else if ((fallback_rgba >> 24u) != 0u) {
    const GdkRGBA c = gdk_rgba(fallback_rgba);
    gtk_snapshot_append_color(snapshot, &c, &bounds);
  }
}

/// Paints `parent`'s own background directly into the bottom layer of `gtk_snapshot_push_blend`
/// so the first blended child composites against its parent's background (and never double-paints
/// because `.nv-blend-host` suppresses the widget's CSS/shape background while blended children exist).
void paint_parent_blend_backdrop(GtkWidget* parent, GtkSnapshot* snapshot) {
  const int w = gtk_widget_get_width(parent);
  const int h = gtk_widget_get_height(parent);
  if (w <= 0 || h <= 0) return;
  const graphene_rect_t bounds = GRAPHENE_RECT_INIT(0.0f, 0.0f, static_cast<float>(w), static_cast<float>(h));
  const auto* pv = static_cast<const GtkNodeView*>(g_object_get_data(G_OBJECT(parent), kViewKey));
  if (pv == nullptr) {
    const auto* root_bg = static_cast<const RootBlendBackdrop*>(g_object_get_data(G_OBJECT(parent), kRootBlendBgKey));
    if (root_bg != nullptr) append_background_fill(snapshot, bounds, root_bg->fill, root_bg->rgba);
    return;
  }
  int clip_pushed = 0;
  if (host::box_shape_active(pv->border_shape_bytes)) {
    push_box_shape_clip_mask(snapshot, pv->border_shape_bytes, bounds, 0.0f, clip_pushed);
  } else if (pv->corner_curve == NV_CORNER_CURVE_CONTINUOUS && std::isfinite(pv->border_radius) && pv->border_radius > 0.0f) {
    push_squircle_clip_mask(snapshot, bounds, pv->border_radius, clip_pushed);
  } else if (std::isfinite(pv->border_radius) && pv->border_radius > 0.0f) {
    const float r = std::min(pv->border_radius, 0.5f * std::min(bounds.size.width, bounds.size.height));
    GskRoundedRect rr;
    gsk_rounded_rect_init_from_rect(&rr, &bounds, r);
    gtk_snapshot_push_rounded_clip(snapshot, &rr);
    ++clip_pushed;
  }
  append_background_fill(snapshot, bounds, pv->background_fill, pv->background_rgba);
  while (clip_pushed-- > 0) gtk_snapshot_pop(snapshot);
}
#endif

}  // namespace

void set_root_blend_backdrop(GtkWidget* root, uint32_t bg_rgba, const std::optional<host::BackgroundFill>& bg_fill) {
#if GTK_CHECK_VERSION(4, 10, 0)
  if (root == nullptr) return;
  auto* slot = new RootBlendBackdrop{bg_rgba, bg_fill};
  g_object_set_data_full(G_OBJECT(root), kRootBlendBgKey, slot,
                         [](gpointer p) { delete static_cast<RootBlendBackdrop*>(p); });
#else
  (void)root; (void)bg_rgba; (void)bg_fill;
#endif
}

bool push_mask_image(GtkSnapshot* snapshot, std::span<const uint8_t> bytes, const graphene_rect_t& bounds) {
#if GTK_CHECK_VERSION(4, 10, 0)
  if (bytes.empty() || !(bounds.size.width > 0.0f) || !(bounds.size.height > 0.0f)) return false;
  const auto m = host::decode_mask_image(bytes);
  if (!m.has_value()) return false;
  const GskMaskMode mode = m->is_luminance() ? GSK_MASK_MODE_LUMINANCE : GSK_MASK_MODE_ALPHA;
  if (m->tag == NV_MASK_IMAGE_TAG_IMAGE) {
    GdkTexture* tex = load_mask_texture(m->uri);
    if (tex == nullptr) return false;
    gtk_snapshot_push_mask(snapshot, mode);
    gtk_snapshot_append_texture(snapshot, tex, &bounds);
    gtk_snapshot_pop(snapshot);
    g_object_unref(tex);
    return true;
  }
  std::vector<GskColorStop> stops;
  stops.reserve(m->stop_count);
  for (uint32_t i = 0u; i < m->stop_count; ++i) {
    const auto st = m->stop(i);
    stops.push_back(GskColorStop{std::clamp(st.offset, 0.0f, 1.0f), gdk_rgba(st.rgba)});
  }
  if (stops.size() < 2u) return false;
  const float ox = bounds.origin.x, oy = bounds.origin.y;
  const float w = bounds.size.width, h = bounds.size.height;
  gtk_snapshot_push_mask(snapshot, mode);
  if (m->tag == NV_MASK_IMAGE_TAG_LINEAR) {
    constexpr double kDegToRad = 3.14159265358979323846 / 180.0;
    const double rad = static_cast<double>(m->angle_deg) * kDegToRad;
    const double dx = std::sin(rad), dy = -std::cos(rad);
    const double half = 0.5 * (std::fabs(dx) * w + std::fabs(dy) * h);
    const float cx = ox + w * 0.5f, cy = oy + h * 0.5f;
    const graphene_point_t p0 = GRAPHENE_POINT_INIT(static_cast<float>(cx - dx * half), static_cast<float>(cy - dy * half));
    const graphene_point_t p1 = GRAPHENE_POINT_INIT(static_cast<float>(cx + dx * half), static_cast<float>(cy + dy * half));
    gtk_snapshot_append_linear_gradient(snapshot, &bounds, &p0, &p1, stops.data(), stops.size());
  } else if (m->tag == NV_MASK_IMAGE_TAG_RADIAL) {
    const graphene_point_t center = GRAPHENE_POINT_INIT(ox + m->cx * w, oy + m->cy * h);
    const float hrad = m->rx * w * 0.5f, vrad = m->ry * h * 0.5f;
    if (hrad <= 1e-6f || vrad <= 1e-6f) {
      gtk_snapshot_append_color(snapshot, &stops.back().color, &bounds);
    } else {
      gtk_snapshot_append_radial_gradient(snapshot, &bounds, &center, hrad, vrad, 0.0f, 1.0f, stops.data(), stops.size());
    }
  } else if (m->tag == NV_MASK_IMAGE_TAG_CONIC) {
    constexpr float kRadToDeg = 180.0f / 3.14159265358979323846f;
    const graphene_point_t center = GRAPHENE_POINT_INIT(ox + m->cx * w, oy + m->cy * h);
    gtk_snapshot_append_conic_gradient(snapshot, &bounds, &center, m->start_angle_rad * kRadToDeg,
                                       stops.data(), stops.size());
  }
  gtk_snapshot_pop(snapshot);
  return true;
#else
  (void)snapshot; (void)bytes; (void)bounds;
  return false;
#endif
}

void sync_blend_host_class(GtkWidget* container) {
  if (container == nullptr) return;
  bool any_blend = false;
  for (GtkWidget* c = gtk_widget_get_first_child(container); c != nullptr; c = gtk_widget_get_next_sibling(c)) {
    const auto* v = static_cast<const GtkNodeView*>(g_object_get_data(G_OBJECT(c), kViewKey));
    if (v != nullptr && v->mix_blend_mode != NV_BLEND_MODE_NORMAL) { any_blend = true; break; }
  }
  const bool has_cls = gtk_widget_has_css_class(container, "nv-blend-host") != FALSE;
  if (any_blend && !has_cls) gtk_widget_add_css_class(container, "nv-blend-host");
  else if (!any_blend && has_cls) gtk_widget_remove_css_class(container, "nv-blend-host");
}

void snapshot_children_with_blend(GtkWidget* parent, GtkSnapshot* snapshot) {
  bool any_blend = false;
  for (GtkWidget* c = gtk_widget_get_first_child(parent); c != nullptr; c = gtk_widget_get_next_sibling(c)) {
    const auto* v = static_cast<const GtkNodeView*>(g_object_get_data(G_OBJECT(c), kViewKey));
    if (v != nullptr && v->mix_blend_mode != NV_BLEND_MODE_NORMAL) { any_blend = true; break; }
  }
  if (!any_blend) {
    for (GtkWidget* c = gtk_widget_get_first_child(parent); c != nullptr; c = gtk_widget_get_next_sibling(c)) {
      snapshot_masked_child(parent, c, snapshot);
    }
    return;
  }
  std::vector<GtkWidget*> kids;
  std::vector<size_t> blend_idx;
  for (GtkWidget* c = gtk_widget_get_first_child(parent); c != nullptr; c = gtk_widget_get_next_sibling(c)) {
    const auto* v = static_cast<const GtkNodeView*>(g_object_get_data(G_OBJECT(c), kViewKey));
    if (v != nullptr && v->mix_blend_mode != NV_BLEND_MODE_NORMAL) blend_idx.push_back(kids.size());
    kids.push_back(c);
  }
  // Push blend nodes outermost-last so each blended child composites over parent's background + prior siblings.
  for (size_t k = blend_idx.size(); k-- > 0;) {
    const auto* v = static_cast<const GtkNodeView*>(g_object_get_data(G_OBJECT(kids[blend_idx[k]]), kViewKey));
    gtk_snapshot_push_blend(snapshot, to_gsk_blend_mode(v->mix_blend_mode));
  }
  paint_parent_blend_backdrop(parent, snapshot);
  size_t cursor = 0u;
  for (size_t bi : blend_idx) {
    while (cursor < bi) snapshot_masked_child(parent, kids[cursor++], snapshot);
    gtk_snapshot_pop(snapshot);  // finish bottom layer
    snapshot_masked_child(parent, kids[cursor++], snapshot);
    gtk_snapshot_pop(snapshot);  // finish blended top layer
  }
  while (cursor < kids.size()) snapshot_masked_child(parent, kids[cursor++], snapshot);
}

bool update_blend_mask_state(GtkNodeView& v, uint8_t blend_mode, uint32_t mask_res,
                             bool unchanged, std::span<const uint8_t> raw_bytes) {
  bool dirty = false;
  const uint8_t clean = host::is_valid_blend_mode(blend_mode) ? blend_mode : NV_BLEND_MODE_NORMAL;
  if (v.mix_blend_mode != clean) {
    v.mix_blend_mode = clean;
    dirty = true;
  }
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
