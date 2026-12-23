// `nv.video_player` Qt 6 Widgets standalone `NvVideo` view and `QtWidgetNativeViewComponent` Scene Adapter.
#pragma once

#include <nv/qt/component.hpp>
#include <nv/video/nv_video_tables.generated.h>
#include <nv/video/qt/host.hpp>

#include <cstdint>
#include <memory>

namespace nv::video_qt {

/// Standalone Qt 6 Widgets video player binding a caller-owned `QWidget*` container to a
/// `QtVideoRegistry` session without a `QtWidgetNativeViewComponent` or `SceneReader`.
class NvVideo final {
 public:
  explicit NvVideo(QWidget* container, std::shared_ptr<QtVideoRegistry> registry = nullptr);
  ~NvVideo();

  NvVideo(const NvVideo&) = delete;
  NvVideo& operator=(const NvVideo&) = delete;

  [[nodiscard]] QWidget* widget() const noexcept { return container_; }
  [[nodiscard]] uint32_t session_id() const noexcept { return session_id_; }

  bool attach(uint32_t session_id, uint32_t fit = NV_VIDEO_RESIZE_MODE_CONTAIN) noexcept;
  void detach() noexcept;

 private:
  std::shared_ptr<QtVideoRegistry> registry_;
  QWidget* container_ = nullptr;
  uint32_t session_id_ = 0;
};

/// Creates the `nv.video_player` Qt 6 Widgets Scene Adapter component plugin (binds to
/// `shared_registry()` when null).
[[nodiscard]] std::unique_ptr<nv::qt::QtWidgetNativeViewComponent> make_video_component(
    std::shared_ptr<QtVideoRegistry> registry = nullptr);

}  // namespace nv::video_qt
