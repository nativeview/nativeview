// GTK4 `Visual::mix_blend_mode` (`gtk_snapshot_push_blend`) and `Visual::mask_image`
// (`gtk_snapshot_push_mask` with native `GSK_MASK_MODE_ALPHA` / `GSK_MASK_MODE_LUMINANCE`).
#include <nv/gtk/internal.hpp>

#include <nv/host/mask_image.hpp>

#include <algorithm>
#include <cmath>
#include <string>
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

GdkTexture* load_mask_texture(std::string_view uri) {
  if (uri.size() > 5u && uri.substr(0u, 5u) == "data:") {
    const size_t comma = uri.find(',');
    if (comma != std::string_view::npos && uri.substr(0u, comma).find(";base64") != std::string_view::npos) {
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
  } else if (uri.size() > 7u && uri.substr(0u, 7u) == "file://") {
    std::string path(uri.substr(7u));
    return gdk_texture_new_from_filename(path.c_str(), nullptr);
  }
  return nullptr;
}
#endif

}  // namespace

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
  // Push blend nodes outermost-last so each blended child composites over all prior siblings.
  for (size_t k = blend_idx.size(); k-- > 0;) {
    const auto* v = static_cast<const GtkNodeView*>(g_object_get_data(G_OBJECT(kids[blend_idx[k]]), kViewKey));
    gtk_snapshot_push_blend(snapshot, to_gsk_blend_mode(v->mix_blend_mode));
  }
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
