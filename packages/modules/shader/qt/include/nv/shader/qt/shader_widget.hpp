// Standalone Qt 6 fragment shader widget (`nv::shader_qt::ShaderWidget`) backed by
// `nv::shader_cxx` with 0 Hz idle `QTimer` scheduling (zero `NvQtHost` / `SceneReader` required).
#pragma once

#include <nv/shader/props.hpp>

#include <QTimer>
#include <QWidget>

#include <cstdint>

namespace nv::shader_qt {

class ShaderWidget final : public QWidget {
 public:
  explicit ShaderWidget(QWidget* parent = nullptr);
  ~ShaderWidget() override = default;

  [[nodiscard]] const shader_cxx::ShaderProps& props() const noexcept { return props_; }

  void set_props(shader_cxx::ShaderProps props);
  void set_time_s(float time_s);
  void sync_timer();

 protected:
  void paintEvent(QPaintEvent* event) override;
  void showEvent(QShowEvent* event) override;
  void hideEvent(QHideEvent* event) override;

 private:
  shader_cxx::ShaderProps props_{};
  uint64_t start_ms_ = 0u;
  QTimer timer_;
};

}  // namespace nv::shader_qt
