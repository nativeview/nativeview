// `nv.video_player` GTK4 standalone `NvVideo` view and `GtkNativeViewComponent` Scene Adapter.
#pragma once

#include <nv/gtk/component.hpp>
#include <nv/video/gtk/host.hpp>
#include <nv/video/nv_video_tables.generated.h>

#include <cstdint>
#include <memory>

namespace nv::video_gtk {

/// Standalone GTK4 video player view wrapping a `GtkPicture` bound to a `GtkVideoRegistry` session.
///
/// Mount directly in any GTK4 widget hierarchy via `widget()` without a `GtkNativeViewComponent`
/// or `SceneReader`.
class NvVideo final {
 public:
  explicit NvVideo(std::shared_ptr<GtkVideoRegistry> registry = nullptr);
  ~NvVideo();

  NvVideo(const NvVideo&) = delete;
  NvVideo& operator=(const NvVideo&) = delete;

  /// Returns the underlying `GtkPicture` widget for embedding in any GTK4 container.
  [[nodiscard]] GtkWidget* widget() const noexcept { return picture_; }

  /// Currently bound session id (`0` when detached).
  [[nodiscard]] uint32_t session_id() const noexcept { return session_id_; }

  /// Attaches (or rebinds) `session_id` and updates the resize mode (`NV_VIDEO_RESIZE_MODE_*`).
  bool attach(uint32_t session_id, uint32_t fit = NV_VIDEO_RESIZE_MODE_CONTAIN) noexcept;

  /// Updates the `GtkContentFit` resize mode without rebinding the session.
  void set_fit(uint32_t fit) noexcept;

  /// Detaches the current session from the `GtkPicture`.
  void detach() noexcept;

 private:
  std::shared_ptr<GtkVideoRegistry> registry_;
  GtkWidget* picture_ = nullptr;
  uint32_t session_id_ = 0;
};

/// Creates the `nv.video_player` GTK4 Scene Adapter component plugin (binds to `shared_registry()`
/// when null).
[[nodiscard]] std::unique_ptr<nv::gtk::GtkNativeViewComponent> make_video_component(
    std::shared_ptr<GtkVideoRegistry> registry = nullptr);

}  // namespace nv::video_gtk
