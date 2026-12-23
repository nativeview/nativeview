// Standalone Qt 6 Widgets Liquid Glass container (`nv::glass_qt::GlassWidget`) with
// `QGraphicsBlurEffect` frosted glass wash, tint, and dual-angle specular rim behind an
// unblurred child container (zero `NvQtHost` / `SceneReader` dependency).
#pragma once

#include <nv/glass/spec.hpp>

#include <QWidget>

namespace nv::glass_qt {

class GlassWidget final : public QWidget {
 public:
  explicit GlassWidget(QWidget* parent = nullptr);
  ~GlassWidget() override = default;

  [[nodiscard]] QWidget* content_container() const noexcept { return content_; }

  void set_props(const glass_cxx::GlassProps& props) { set_state(props.to_surface_state()); }
  void set_state(const glass_cxx::GlassSurfaceState& next);

 protected:
  void resizeEvent(QResizeEvent* event) override;

 private:
  void sync_child_geometries();

  QWidget* backdrop_ = nullptr;
  QWidget* rim_ = nullptr;
  QWidget* content_ = nullptr;
  bool synced_ = false;
  glass_cxx::GlassSurfaceState state_{};
};

}  // namespace nv::glass_qt
