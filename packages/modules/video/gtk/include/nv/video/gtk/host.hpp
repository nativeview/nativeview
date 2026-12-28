// GTK4 Direct-FFI Video host leaf (`0x001C`, `surface_scoped = true`) backed by GStreamer 1.0
// (`playbin3`/`playbin` + `gtk4paintablesink`/`appsink`) when available (`NV_HAS_GSTREAMER == 1`),
// or honest `supported = false` / `NV_MOD_UNSUPPORTED` otherwise.
#pragma once

#include <nv/media_fit/placement.hpp>
#include <nv/video/VideoHybridSpec.generated.hpp>

#include <gtk/gtk.h>

#include <cstddef>
#include <cstdint>
#include <memory>
#include <string_view>

namespace nv::video_gtk {

class GtkVideoRegistry;

[[nodiscard]] std::shared_ptr<GtkVideoRegistry> shared_registry();
[[nodiscard]] std::shared_ptr<GtkVideoRegistry> create_isolated_registry();

/// Binds a session's `GdkPaintable` (from `gtk4paintablesink`) onto `picture` under `framing`.
bool attach_session_picture(
    const std::shared_ptr<GtkVideoRegistry>& registry, uint32_t session_id, GtkWidget* picture,
    const nv::media_fit::Framing& framing = nv::media_fit::Framing{NV_IMAGE_FIT_CONTAIN}) noexcept;

/// Updates the shared `nv::media_fit::Framing` applied to `picture`.
void update_picture_framing(GtkWidget* picture, const nv::media_fit::Framing& framing) noexcept;

/// Detaches a session from `picture` (pausing playback if `allow_background_audio == false`).
void detach_session_picture(const std::shared_ptr<GtkVideoRegistry>& registry, uint32_t session_id,
                            GtkWidget* picture) noexcept;

/// GTK4 Direct-FFI Video host (`interface_id = 0x001C`, `surface_scoped = true`).
class GtkVideoHost final : public nv::hybrid::VideoProvider {
 public:
  GtkVideoHost();
  explicit GtkVideoHost(std::shared_ptr<GtkVideoRegistry> registry);
  ~GtkVideoHost() override;

  GtkVideoHost(const GtkVideoHost&) = delete;
  GtkVideoHost& operator=(const GtkVideoHost&) = delete;

  [[nodiscard]] const std::shared_ptr<GtkVideoRegistry>& registry() const noexcept {
    return registry_;
  }

  /// Number of live sessions in this host\'s registry.
  [[nodiscard]] size_t sessionCount() const noexcept;

  void set_event_sink(NvDirectEventSink sink) noexcept;

  nv::hybrid::VideoCapabilities capabilities(NvSurfaceToken surface) override;
  uint32_t createSession(NvSurfaceToken surface,
                         const nv::hybrid::VideoPlayerConfig& config) override;
  void closeSession(NvSurfaceToken surface, uint32_t sessionId) override;
  void setSource(NvSurfaceToken surface, uint32_t sessionId, std::string_view uri) override;
  void play(NvSurfaceToken surface, uint32_t sessionId) override;
  void pause(NvSurfaceToken surface, uint32_t sessionId) override;
  void seekMs(NvSurfaceToken surface, uint32_t sessionId, uint64_t positionMs) override;
  void setVolume(NvSurfaceToken surface, uint32_t sessionId, float volume) override;
  void setMuted(NvSurfaceToken surface, uint32_t sessionId, bool muted) override;
  void setLooping(NvSurfaceToken surface, uint32_t sessionId, bool looping) override;
  void setPlaybackRate(NvSurfaceToken surface, uint32_t sessionId, float rate) override;
  void setAllowBackgroundAudio(NvSurfaceToken surface, uint32_t sessionId, bool allow) override;
  void setProgressIntervalMs(NvSurfaceToken surface, uint32_t sessionId,
                             uint32_t intervalMs) override;
  nv::hybrid::VideoPlaybackSnapshot playbackState(NvSurfaceToken surface,
                                                   uint32_t sessionId) override;
  void onSurfaceTeardown(NvSurfaceToken surface) noexcept override;

 private:
  std::shared_ptr<GtkVideoRegistry> registry_;
};

}  // namespace nv::video_gtk
