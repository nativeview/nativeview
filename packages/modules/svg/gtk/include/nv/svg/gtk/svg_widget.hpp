// Standalone GTK4 SVG widget (`nv::svg_gtk::SvgWidget`) backed by `nv::svg_cxx::SvgPicturePlayer`
// and `render_svg_to_cairo`.
#pragma once

#include <nv/svg/gtk/paint_component.hpp>
#include <nv/svg/player.hpp>

#include <cairo.h>
#include <gtk/gtk.h>

#include <cstdint>
#include <optional>
#include <span>

namespace nv::svg_gtk {

class SvgWidget final {
 public:
  SvgWidget();
  ~SvgWidget();

  SvgWidget(const SvgWidget&) = delete;
  SvgWidget& operator=(const SvgWidget&) = delete;
  SvgWidget(SvgWidget&&) = delete;
  SvgWidget& operator=(SvgWidget&&) = delete;

  [[nodiscard]] GtkWidget* widget() const noexcept { return area_; }
  [[nodiscard]] svg_cxx::SvgPicturePlayer& player() noexcept { return player_; }
  [[nodiscard]] const svg_cxx::SvgPicturePlayer& player() const noexcept { return player_; }

  bool set_picture(std::span<const uint8_t> bytes);
  void set_props(const svg_cxx::SvgPictureProps& props);
  void set_tint(std::optional<uint32_t> tint);
  void set_mirror_horizontal(bool mirror);
  void set_opacity(float opacity);

 private:
  static void on_draw(GtkDrawingArea* area, cairo_t* cr, int width, int height, gpointer data);
  static void on_destroy(GtkWidget* widget, gpointer data);
  void queue_draw() noexcept;

  svg_cxx::SvgPicturePlayer player_{};
  GtkWidget* area_ = nullptr;
  gulong destroy_handler_ = 0u;
};

}  // namespace nv::svg_gtk
