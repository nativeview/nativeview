// Standalone GTK4 Liquid Glass widget (`nv::glass_gtk::GlassWidget`) and GSK snapshot helper
// (zero `NvGtkHost` / `SceneReader` dependency).
#pragma once

#include <gtk/gtk.h>
#include <nv/glass/spec.hpp>

namespace nv::glass_gtk {

void snapshot_glass_surface(GtkSnapshot* snapshot, const glass_cxx::GlassSurfaceState& state,
                            float width, float height) noexcept;

/// Standalone GTK4 Liquid Glass container widget backed by GSK backdrop blur, tint wash,
/// and dual-angle specular rim border behind an unblurred `GtkFixed` child container.
class GlassWidget final {
 public:
  GlassWidget();
  ~GlassWidget();

  GlassWidget(const GlassWidget&) = delete;
  GlassWidget& operator=(const GlassWidget&) = delete;
  GlassWidget(GlassWidget&&) = delete;
  GlassWidget& operator=(GlassWidget&&) = delete;

  [[nodiscard]] GtkWidget* widget() const noexcept { return widget_; }
  [[nodiscard]] GtkWidget* child_container() const noexcept;

  void set_props(const glass_cxx::GlassProps& props) noexcept { set_state(props.to_surface_state()); }
  void set_state(const glass_cxx::GlassSurfaceState& state) noexcept;

 private:
  GtkWidget* widget_ = nullptr;
};

}  // namespace nv::glass_gtk
