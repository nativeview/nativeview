#include <nv/media_picker/linux/host.hpp>
#include <nv/host/service_registry.hpp>

#include <thread>

#include "nv/media_picker/linux/core.h"

namespace nv::media_picker_linux {

nv::hybrid::MediaPickerCapabilities LinuxMediaPickerHost::capabilities(NvSurfaceToken /*surface*/) {
  const auto c = nv_media_picker_linux_capabilities();
  nv::hybrid::MediaPickerCapabilities out{};
  out.supportsPhotoPicker = c.supports_photo_picker != 0u;
  out.supportsEmbeddedPicker = c.supports_embedded_picker != 0u;
  out.supportsSystemCamera = c.supports_system_camera != 0u;
  out.supportsVideo = c.supports_video != 0u;
  out.supportsMultiSelect = c.supports_multi_select != 0u;
  out.supportsOrderedSelection = c.supports_ordered_selection != 0u;
  return out;
}

void LinuxMediaPickerHost::pickMedia(
    NvSurfaceToken /*surface*/,
    uint64_t /*request_id*/,
    const nv::hybrid::MediaPickerOptions& opts,
    std::function<void(int32_t, std::vector<nv::hybrid::PickedMedia>)> on_done) {
  const uint8_t filter = static_cast<uint8_t>(opts.filter);
  const uint32_t max_sel = opts.maxSelection;
  std::thread([filter, max_sel, cb = std::move(on_done)]() {
    NvMediaPickerCoreResult res{};
    const int32_t st = nv_media_picker_linux_pick_media(filter, max_sel, &res);
    std::vector<nv::hybrid::PickedMedia> out;
    if (st == 0) {
      out.reserve(res.count);
      for (size_t i = 0; i < res.count; ++i) {
        nv::hybrid::PickedMedia item{};
        item.assetId = res.items[i].asset_id ? res.items[i].asset_id : "";
        item.uriOrPath = res.items[i].uri_or_path ? res.items[i].uri_or_path : "";
        item.mimeType = res.items[i].mime_type ? res.items[i].mime_type : "image/jpeg";
        item.kind = static_cast<nv::hybrid::MediaKind>(res.items[i].kind);
        item.fileSizeBytes = res.items[i].file_size_bytes;
        out.push_back(std::move(item));
      }
    }
    nv_media_picker_core_free_result(&res);
    cb(st, std::move(out));
  }).detach();
}

void LinuxMediaPickerHost::captureMedia(
    NvSurfaceToken /*surface*/,
    uint64_t /*request_id*/,
    const nv::hybrid::SystemCaptureOptions& /*opts*/,
    std::function<void(int32_t, std::optional<nv::hybrid::PickedMedia>)> on_done) {
  on_done(NV_MOD_UNSUPPORTED, std::nullopt);
}

uint32_t LinuxMediaPickerHost::openEmbedded(
    NvSurfaceToken /*surface*/,
    const nv::hybrid::EmbeddedPickerOptions& /*opts*/) {
  throw nv::host::DirectError(NV_MOD_UNSUPPORTED, "embedded media picker is unsupported on this platform");
}

void LinuxMediaPickerHost::updateEmbedded(
    NvSurfaceToken /*surface*/,
    uint32_t /*pickerId*/,
    const nv::hybrid::EmbeddedPickerOptions& /*opts*/) {
  throw nv::host::DirectError(NV_MOD_UNSUPPORTED, "embedded media picker is unsupported on this platform");
}

void LinuxMediaPickerHost::deselectItems(
    NvSurfaceToken /*surface*/,
    uint32_t /*pickerId*/,
    const std::vector<std::string>& /*assetIds*/) {
  throw nv::host::DirectError(NV_MOD_UNSUPPORTED, "embedded media picker is unsupported on this platform");
}

void LinuxMediaPickerHost::closeEmbedded(NvSurfaceToken /*surface*/, uint32_t /*pickerId*/) {
  throw nv::host::DirectError(NV_MOD_UNSUPPORTED, "embedded media picker is unsupported on this platform");
}

namespace {
struct MediaPickerLinuxAutoRegister {
  MediaPickerLinuxAutoRegister() {
    nv::host::ServiceRegistry::register_default_provider_factory<nv::hybrid::MediaPickerProvider>(
        nv::hybrid::MediaPickerClient::kServiceId,
        []() -> std::shared_ptr<nv::hybrid::MediaPickerProvider> {
          return std::make_shared<LinuxMediaPickerHost>();
        });
    nv::host::ServiceRegistry::register_default_event_transport_factory(
        nv::hybrid::MediaPickerClient::kServiceId,
        []() -> std::shared_ptr<nv::host::ServiceTransport> {
          return std::make_shared<nv::host::LocalEventHub>();
        });
  }
};
const MediaPickerLinuxAutoRegister g_media_picker_linux_autoregister{};
}  // namespace

}  // namespace nv::media_picker_linux

extern "C" void nv_media_picker_linux_autoregister_anchor() noexcept {}
