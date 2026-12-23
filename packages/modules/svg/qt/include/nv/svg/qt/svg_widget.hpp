// Standalone Qt 6 SVG widget (`nv::svg_qt::SvgWidget`) backed by `nv::svg_cxx::SvgPicturePlayer`
// and `paint_svg`.
#pragma once

#include <nv/svg/player.hpp>
#include <nv/svg/qt/paint_component.hpp>

#include <QWidget>

#include <cstdint>
#include <optional>
#include <span>

namespace nv::svg_qt {

class SvgWidget final : public QWidget {
 public:
  explicit SvgWidget(QWidget* parent = nullptr);
  ~SvgWidget() override = default;

  [[nodiscard]] svg_cxx::SvgPicturePlayer& player() noexcept { return player_; }
  [[nodiscard]] const svg_cxx::SvgPicturePlayer& player() const noexcept { return player_; }

  bool set_picture(std::span<const uint8_t> bytes);
  void set_props(const svg_cxx::SvgPictureProps& props);
  void set_tint(std::optional<uint32_t> tint);
  void set_mirror_horizontal(bool mirror);
  void set_opacity(float opacity);

 protected:
  void paintEvent(QPaintEvent* event) override;

 private:
  svg_cxx::SvgPicturePlayer player_{};
};

}  // namespace nv::svg_qt
