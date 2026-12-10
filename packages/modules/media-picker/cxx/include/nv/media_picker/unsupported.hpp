// Honest "unsupported" MediaPicker host for platforms without the capability.
#pragma once

#include <nv/media_picker/MediaPickerHybridSpec.generated.hpp>

namespace nv::media_picker_cxx {

/// `HybridMediaPickerHost` reporting the capability as unsupported.
class UnsupportedMediaPickerHost final : public nv::hybrid::HybridMediaPickerHost {
 public:
  nv::hybrid::MediaPickerCapabilities capabilities(NvSurfaceToken /*surface*/) override {
    return nv::hybrid::MediaPickerCapabilities{};
  }
  void pickMedia(
      NvSurfaceToken /*surface*/,
      uint64_t /*request_id*/,
      const nv::hybrid::MediaPickerOptions& /*opts*/,
      std::function<void(int32_t, std::vector<nv::hybrid::PickedMedia>)> on_done) override {
    on_done(4 /* Unsupported */, {});
  }
  void captureMedia(
      NvSurfaceToken /*surface*/,
      uint64_t /*request_id*/,
      const nv::hybrid::SystemCaptureOptions& /*opts*/,
      std::function<void(int32_t, std::optional<nv::hybrid::PickedMedia>)> on_done) override {
    on_done(4 /* Unsupported */, std::nullopt);
  }
  uint32_t openEmbedded(
      NvSurfaceToken /*surface*/,
      const nv::hybrid::EmbeddedPickerOptions& /*opts*/) override {
    throw nv::hybrid::DirectError(4 /* Unsupported */);
  }
  void updateEmbedded(
      NvSurfaceToken /*surface*/,
      uint32_t /*pickerId*/,
      const nv::hybrid::EmbeddedPickerOptions& /*opts*/) override {
    throw nv::hybrid::DirectError(4 /* Unsupported */);
  }
  void deselectItems(
      NvSurfaceToken /*surface*/,
      uint32_t /*pickerId*/,
      const std::vector<std::string>& /*assetIds*/) override {
    throw nv::hybrid::DirectError(4 /* Unsupported */);
  }
  void closeEmbedded(NvSurfaceToken /*surface*/, uint32_t /*pickerId*/) override {
    throw nv::hybrid::DirectError(4 /* Unsupported */);
  }
};

}  // namespace nv::media_picker_cxx
