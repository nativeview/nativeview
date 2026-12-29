#include <nv/media_picker/linux/host.hpp>
#include <nv/media_picker/desktop_bridge.hpp>
#include <nv/os_modules/auto_register.hpp>

#include "nv/media_picker/linux/core.h"

namespace nv::media_picker_linux {

nv::hybrid::MediaPickerCapabilities LinuxMediaPickerHost::capabilities(NvSurfaceToken /*surface*/) {
  return nv::media_picker_desktop::capabilities_from_c(nv_media_picker_linux_capabilities());
}

void LinuxMediaPickerHost::pickMedia(
    NvSurfaceToken /*surface*/,
    uint64_t /*request_id*/,
    const nv::hybrid::MediaPickerOptions& opts,
    std::function<void(int32_t, std::vector<nv::hybrid::PickedMedia>)> on_done) {
  nv::media_picker_desktop::pick_media_async(&nv_media_picker_linux_pick_media, opts, std::move(on_done));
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
const nv::os_modules::AutoRegisterOsModule<
    nv::hybrid::MediaPickerProvider, LinuxMediaPickerHost, nv::hybrid::MediaPickerClient::kServiceId,
    nv::os_modules::AutoRegisterEventMode::StatelessWithHub>
    g_media_picker_linux_autoregister{};
}  // namespace

}  // namespace nv::media_picker_linux

extern "C" void nv_media_picker_linux_autoregister_anchor() noexcept {}
