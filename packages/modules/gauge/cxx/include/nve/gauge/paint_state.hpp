// Shared per-node snapshot cache, fraction normalizer, and geometry for `nve.gauge`
// `PaintComponent` adapters (GTK4, Qt Widgets/Quick, Windows D2D) and Adaptive Cards leaves.
#pragma once

#include "nve_gauge_tables.generated.h"

#include <nve/host/component_registry.hpp>
#include <nve/paint_helpers.hpp>

#include <algorithm>
#include <bit>
#include <cmath>
#include <cstdint>
#include <optional>
#include <span>
#include <string>
#include <unordered_map>

namespace nve::gauge {

/// Presentation style mirrored from `nve_gauge::GaugeStyle`.
enum class GaugeStyle : uint8_t {
  Circular = NVE_GAUGE_STYLE_CIRCULAR,
  CircularCapacity = NVE_GAUGE_STYLE_CIRCULAR_CAPACITY,
  Linear = NVE_GAUGE_STYLE_LINEAR,
  LinearCapacity = NVE_GAUGE_STYLE_LINEAR_CAPACITY,
};

[[nodiscard]] constexpr bool is_circular(GaugeStyle s) noexcept {
  return s == GaugeStyle::Circular || s == GaugeStyle::CircularCapacity;
}

[[nodiscard]] constexpr bool is_capacity(GaugeStyle s) noexcept {
  return s == GaugeStyle::CircularCapacity || s == GaugeStyle::LinearCapacity;
}

/// Normalizes `value` within `[min_value, max_value]` into `[0.0f, 1.0f]` using `double` span math
/// (matching `nve_gauge::Gauge::normalize`: non-finite, `max <= min` -> `+0.0f`; `-0.0f` -> `+0.0f`).
[[nodiscard]] inline float normalize_fraction(float value, float min_value, float max_value) noexcept {
  if (!std::isfinite(value) || !std::isfinite(min_value) || !std::isfinite(max_value) || max_value <= min_value) {
    return 0.0f;
  }
  const double span = static_cast<double>(max_value) - static_cast<double>(min_value);
  if (!std::isfinite(span) || span <= 0.0) return 0.0f;
  const double ratio = (static_cast<double>(value) - static_cast<double>(min_value)) / span;
  const double clamped_d = ratio < 0.0 ? 0.0 : (ratio > 1.0 ? 1.0 : ratio);
  const float clamped = static_cast<float>(clamped_d);
  return clamped == 0.0f ? 0.0f : clamped;
}

struct GaugeEntry {
  float value = 0.0f;
  float min_value = 0.0f;
  float max_value = 1.0f;
  GaugeStyle style = GaugeStyle::Circular;
  std::string label;
  std::string value_text;
  std::optional<host::Rgba> tint;
  host::Rgba text_color = host::rgba_color(24u, 24u, 27u, 255u);

  [[nodiscard]] bool operator==(const GaugeEntry& o) const noexcept {
    return std::bit_cast<uint32_t>(value) == std::bit_cast<uint32_t>(o.value) &&
           std::bit_cast<uint32_t>(min_value) == std::bit_cast<uint32_t>(o.min_value) &&
           std::bit_cast<uint32_t>(max_value) == std::bit_cast<uint32_t>(o.max_value) && style == o.style &&
           label == o.label && value_text == o.value_text && tint == o.tint && text_color == o.text_color;
  }
};

struct GaugeVisual {
  bool circular = true;
  float fraction = 0.0f;
  host::Rgba fg{};
  host::Rgba track{};
  host::Rgba text_color{};
  // Circular metrics:
  float cx = 0.0f;
  float cy = 0.0f;
  float radius = 0.0f;
  float stroke_w = 0.0f;
  float font_size = 12.0f;
  // Linear metrics:
  float bar_y = 0.0f;
  float bar_h = 0.0f;
  float bar_r = 0.0f;
  float fill_w = 0.0f;
};

/// Resolves gauge colors and geometry matching `nve-gauge-skia`.
[[nodiscard]] inline std::optional<GaugeVisual> compute_visual(const GaugeEntry& entry, float w, float h) noexcept {
  if (!std::isfinite(w) || !std::isfinite(h) || w <= 0.0f || h <= 0.0f) return std::nullopt;
  GaugeVisual out{};
  out.circular = is_circular(entry.style);
  out.fraction = normalize_fraction(entry.value, entry.min_value, entry.max_value);
  out.fg = entry.tint.value_or(host::rgba_color(0u, 122u, 255u, 255u));
  const uint32_t raw_track_a = (static_cast<uint32_t>(out.fg.a()) * 51u + 127u) / 255u;
  const uint8_t track_a = static_cast<uint8_t>(raw_track_a < 24u ? 24u : raw_track_a);
  out.track = host::rgba_color(out.fg.r(), out.fg.g(), out.fg.b(), track_a);
  out.text_color = entry.text_color;

  if (out.circular) {
    const float diameter = std::min(w, h);
    out.stroke_w = std::min(std::clamp(diameter * 0.14f, 2.0f, 12.0f), diameter * 0.45f);
    out.radius = (diameter - out.stroke_w) * 0.5f;
    if (out.radius <= 0.0f) return std::nullopt;
    out.cx = w * 0.5f;
    out.cy = h * 0.5f;
    out.font_size = std::clamp(diameter * 0.25f, 8.0f, 28.0f);
  } else {
    out.bar_h = h <= 12.0f ? h : 8.0f;
    out.bar_y = (h - out.bar_h) * 0.5f;
    out.bar_r = out.bar_h * 0.5f;
    out.fill_w = w * out.fraction;
  }
  return out;
}

class GaugePaintState {
 public:
  void prepare_batch(const host::SceneReader& scene, const host::SceneTables& tables, const host::TableReader& table,
                     std::span<const uint32_t> dirty_owners, std::span<const uint32_t> detached_owners,
                     host::PaintInvalidator invalidator, bool full) {
    const auto drop_owner = [&](uint32_t nid) {
      if (entries_.erase(nid) > 0u) invalidator.invalidate(nid);
    };
    host::prune_detached_owners(scene, table, entries_, detached_owners, full, drop_owner);
    for (const uint32_t nid : dirty_owners) {
      const uint32_t idx = host::node_index(nid);
      const auto row = (scene.is_live(idx) && scene.node_id(idx) == nid) ? table.row_of_node(idx) : std::nullopt;
      if (!row) {
        drop_owner(nid);
        continue;
      }
      GaugeEntry next{};
      next.value = table.f32(*row, NVE_TABLE_GAUGE_VALUE).value_or(0.0f);
      next.min_value = table.f32(*row, NVE_TABLE_GAUGE_MIN).value_or(0.0f);
      next.max_value = table.f32(*row, NVE_TABLE_GAUGE_MAX).value_or(1.0f);
      const uint32_t raw_style = table.enum_value(*row, NVE_TABLE_GAUGE_STYLE).value_or(0u);
      next.style = raw_style <= NVE_GAUGE_STYLE_LINEAR_CAPACITY ? static_cast<GaugeStyle>(raw_style)
                                                                : GaugeStyle::Circular;
      if (const auto span = table.str(*row, NVE_TABLE_GAUGE_LABEL); span && span->len > 0u) {
        if (const auto sv = scene.text(span->offset, span->len)) next.label.assign(sv->begin(), sv->end());
      }
      if (const auto span = table.str(*row, NVE_TABLE_GAUGE_VALUE_TEXT); span && span->len > 0u) {
        if (const auto sv = scene.text(span->offset, span->len)) next.value_text.assign(sv->begin(), sv->end());
      }
      next.tint = table.color(*row, NVE_TABLE_GAUGE_TINT);
      const host::RowRef typo = tables.typography.at(idx);
      if (typo.present() && typo.is_explicit(NVE_TABLE_TYPOGRAPHY_COLOR)) {
        next.text_color = host::Rgba{typo.bits(NVE_TABLE_TYPOGRAPHY_COLOR)};
      }

      auto [it, inserted] = entries_.try_emplace(nid);
      if (inserted || !(it->second == next)) {
        it->second = std::move(next);
        invalidator.invalidate(nid);
      }
    }
  }

  [[nodiscard]] const GaugeEntry* find(uint32_t node_id) const noexcept {
    const auto it = entries_.find(node_id);
    return it == entries_.end() ? nullptr : &it->second;
  }

  [[nodiscard]] size_t size() const noexcept { return entries_.size(); }
  void clear() noexcept { entries_.clear(); }

 private:
  std::unordered_map<uint32_t, GaugeEntry> entries_;
};

}  // namespace nve::gauge
