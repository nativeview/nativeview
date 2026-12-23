// Standalone Qt 6 `ImageWidget` backed by `nv::image_qt::paint_image` + `NvQtImageCache`
// (zero `NvQtHost` required).
#pragma once

#include <nv/image/qt/paint_component.hpp>
#include <nv/media_fit/placement.hpp>

#include <QImage>
#include <QWidget>

#include <cstdint>
#include <optional>
#include <span>
#include <string>
#include <string_view>
#include <vector>

namespace nv::image_qt {

/// Standalone `QWidget` rendering an image from a URL (`asset://`, `file://`, `data:`) or inline
/// encoded bytes via `QPainter` and shared `nv::media_fit::Framing`.
class ImageWidget final : public QWidget {
 public:
  explicit ImageWidget(QWidget* parent = nullptr, size_t max_cache_entries = 16u);

  void set_url(std::string_view url);
  void set_encoded_bytes(std::span<const uint8_t> bytes);
  void set_framing(const nv::media_fit::Framing& framing);
  void set_sampling(uint8_t sampling);
  void set_tint(std::optional<uint32_t> rgba);
  void set_alt(std::string_view alt);

 protected:
  void paintEvent(QPaintEvent* event) override;

 private:
  void refresh_image();

  NvQtImageCache cache_;
  bool has_source_ = false;
  bool is_url_ = false;
  std::string url_;
  std::vector<uint8_t> encoded_;
  nv::media_fit::Framing framing_{};
  uint8_t sampling_ = NV_IMAGE_SAMPLING_AUTO;
  std::optional<uint32_t> tint_;
  QImage resolved_;
};

}  // namespace nv::image_qt
