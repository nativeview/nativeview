// Shared Qt 6 `NativeViewComponent` helpers (fixed-notation QSS formatting and explicit
// `nv.accessibility` role/label probing).
#pragma once

#include <nv/host/scene_nodes.hpp>
#include <nv/qt/host.hpp>

#include <QString>

#include <algorithm>
#include <cmath>
#include <cstdint>
#include <optional>

namespace nv::qt_util {

struct ExplicitA11y {
  bool has_role = false;
  bool has_label = false;
};

[[nodiscard]] inline ExplicitA11y read_explicit_a11y(const host::SceneReader& scene, const host::SceneTables& tables,
                                                     uint32_t index) noexcept {
  ExplicitA11y out{};
  if (const NvNodeRow* row = scene.row(index)) {
    if (const host::RowRef a = tables.accessibility.at(index, *row); a.present()) {
      out.has_role = a.opt_bits(NV_TABLE_ACCESSIBILITY_ROLE).has_value();
      out.has_label = !a.str(NV_TABLE_ACCESSIBILITY_LABEL, scene).empty();
    }
  }
  return out;
}

[[nodiscard]] inline QString qss_rgba(host::Rgba c) {
  return QStringLiteral("rgba(%1, %2, %3, %4)").arg(c.r()).arg(c.g()).arg(c.b()).arg(c.a());
}

[[nodiscard]] inline QString qss_px(float v) {
  const double clamped = std::isfinite(v) ? static_cast<double>(std::clamp(v, 0.0f, 10000.0f)) : 0.0;
  return QString::number(clamped, 'f', 2);
}

inline void push_progress_semantics(nv::qt::QtHost* host, uint32_t id, bool has_explicit_role,
                                    std::optional<float> frac) {
  if (host == nullptr) return;
  host->update_native_semantics(id, [&](nv::qt::NodeSemantics& s) {
    if (!has_explicit_role) s.role = QAccessible::ProgressBar;
    if (frac.has_value()) {
      s.value_min = 0.0f;
      s.value_max = 1.0f;
      s.value_now = *frac;
      s.busy = false;
    } else {
      s.value_min = NAN;
      s.value_max = NAN;
      s.value_now = NAN;
      s.busy = true;
    }
  });
}

template <class Map, class DetachFn>
inline void teardown_widget_entry(Map& entries, uint32_t id, DetachFn&& detach) {
  const auto it = entries.find(id);
  if (it == entries.end()) return;
  detach(it->second.get());
  entries.erase(it);
}

}  // namespace nv::qt_util
