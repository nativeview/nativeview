// Standalone GTK4 fragment shader widget (`nv::shader_gtk::ShaderWidget`) backed by
// `nv::shader_cxx` with 0 Hz idle frame-clock scheduling (zero `NvGtkHost` / `SceneReader` required).
#pragma once

#include <gtk/gtk.h>
#include <nv/shader/animation.hpp>
#include <nv/shader/props.hpp>

#include <cstdint>

namespace nv::shader_gtk {

class ShaderWidget final {
 public:
  ShaderWidget();
  ~ShaderWidget();

  ShaderWidget(const ShaderWidget&) = delete;
  ShaderWidget& operator=(const ShaderWidget&) = delete;
  ShaderWidget(ShaderWidget&&) = delete;
  ShaderWidget& operator=(ShaderWidget&&) = delete;

  [[nodiscard]] GtkWidget* widget() const noexcept { return area_; }
  [[nodiscard]] const shader_cxx::ShaderProps& props() const noexcept { return props_; }

  [[nodiscard]] bool is_running() const noexcept { return clock_.running(); }
  void set_props(shader_cxx::ShaderProps props);
  void set_time_s(float time_s);
  void sync_tick() noexcept;

 private:
  static void on_draw(GtkDrawingArea* area, cairo_t* cr, int width, int height, gpointer data);
  static gboolean on_tick(GtkWidget* widget, GdkFrameClock* clock, gpointer data);
  static void on_destroy(GtkWidget* widget, gpointer data);
  void stop_tick() noexcept;

  shader_cxx::ShaderProps props_{};
  shader_cxx::AnimationClock clock_;
  GtkSettings* settings_ = nullptr;
  GtkWidget* area_ = nullptr;
  guint tick_id_ = 0u;
  gulong destroy_handler_ = 0u;
};

}  // namespace nv::shader_gtk
