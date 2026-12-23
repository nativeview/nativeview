// Standalone GTK4 `ImageWidget` backed by `GtkPicture` + `framed_paintable_new` + `GtkTextureLruCache`
// (zero `NvGtkHost` required).
#pragma once

#include <gtk/gtk.h>
#include <nv/image/gtk/component.hpp>
#include <nv/media_fit/placement.hpp>

#include <cstdint>
#include <optional>
#include <span>
#include <string>
#include <string_view>
#include <vector>

namespace nv::image_gtk {

/// Standalone GTK4 widget rendering an image from a URL (`asset://`, `file://`, `data:`) or inline
/// encoded bytes via `GtkPicture` + `framed_paintable_new` + `GtkTextureLruCache`.
class ImageWidget {
 public:
  explicit ImageWidget(size_t max_cache_entries = 16u);
  ~ImageWidget();

  ImageWidget(const ImageWidget&) = delete;
  ImageWidget& operator=(const ImageWidget&) = delete;

  /// Underlying `GtkWidget*` (`GtkPicture`) to pack into any GTK4 container.
  [[nodiscard]] GtkWidget* widget() const noexcept { return picture_; }

  void set_url(std::string_view url);
  void set_encoded_bytes(std::span<const uint8_t> bytes);
  void set_framing(const nv::media_fit::Framing& framing);
  void set_sampling(uint8_t sampling);
  void set_tint(std::optional<uint32_t> rgba);
  void set_alt(std::string_view alt);

 private:
  void refresh_texture();
  static void on_destroy(GtkWidget* widget, gpointer data);

  GtkWidget* picture_ = nullptr;
  gulong destroy_handler_ = 0u;
  GtkTextureLruCache cache_;
  bool has_source_ = false;
  bool is_url_ = false;
  std::string url_;
  std::vector<uint8_t> encoded_;
  nv::media_fit::Framing framing_{};
  uint8_t sampling_ = NV_IMAGE_SAMPLING_AUTO;
  std::optional<uint32_t> tint_;
};

}  // namespace nv::image_gtk
