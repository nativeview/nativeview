// Linux Direct-FFI `media-picker` host leaf delegating to `nv_media_picker_linux_core` (zero GTK/Qt dep).
#pragma once

#include <nv/media_picker/MediaPickerHybridSpec.generated.hpp>

namespace nv::media_picker_linux {

/// Linux `HybridMediaPickerHost` delegating to `core.c`.
class LinuxMediaPickerHost final : public nv::hybrid::HybridMediaPickerHost {
 public:
  LinuxMediaPickerHost() = default;
  ~LinuxMediaPickerHost() override = default;

  nv::hybrid::MediaPickerCapabilities capabilities(NvSurfaceToken surface) override;
  void pickMedia(
      NvSurfaceToken surface,
      uint64_t request_id,
      const nv::hybrid::MediaPickerOptions& opts,
      std::function<void(int32_t, std::vector<nv::hybrid::PickedMedia>)> on_done) override;
  void captureMedia(
      NvSurfaceToken surface,
      uint64_t request_id,
      const nv::hybrid::SystemCaptureOptions& opts,
      std::function<void(int32_t, std::optional<nv::hybrid::PickedMedia>)> on_done) override;
  uint32_t openEmbedded(
      NvSurfaceToken surface,
      const nv::hybrid::EmbeddedPickerOptions& opts) override;
  void updateEmbedded(
      NvSurfaceToken surface,
      uint32_t pickerId,
      const nv::hybrid::EmbeddedPickerOptions& opts) override;
  void deselectItems(
      NvSurfaceToken surface,
      uint32_t pickerId,
      const std::vector<std::string>& assetIds) override;
  void closeEmbedded(NvSurfaceToken surface, uint32_t pickerId) override;
};

}  // namespace nv::media_picker_linux
