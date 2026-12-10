#include <nv/media_picker/windows/host.hpp>

#include <thread>

#include "nv/media_picker/windows/core.h"

namespace nv::media_picker_win {

nv::hybrid::MediaPickerCapabilities WinMediaPickerHost::capabilities(NvSurfaceToken /*surface*/) {
  const auto c = nv_media_picker_win_capabilities();
  nv::hybrid::MediaPickerCapabilities out{};
  out.supports_photo_picker = c.supports_photo_picker != 0u;
  out.supports_embedded_picker = c.supports_embedded_picker != 0u;
  out.supports_system_camera = c.supports_system_camera != 0u;
  out.supports_video = c.supports_video != 0u;
  out.supports_multi_select = c.supports_multi_select != 0u;
  out.supports_ordered_selection = c.supports_ordered_selection != 0u;
  return out;
}

void WinMediaPickerHost::pickMedia(
    NvSurfaceToken /*surface*/,
    uint64_t /*request_id*/,
    const nv::hybrid::MediaPickerOptions& opts,
    std::function<void(int32_t, std::vector<nv::hybrid::PickedMedia>)> on_done) {
  const uint8_t filter = static_cast<uint8_t>(opts.filter);
  const uint32_t max_sel = opts.max_selection;
  std::thread([filter, max_sel, cb = std::move(on_done)]() {
    NvMediaPickerWinResult res{};
    const int32_t st = nv_media_picker_win_pick_media(filter, max_sel, &res);
    std::vector<nv::hybrid::PickedMedia> out;
    if (st == 0) {
      out.reserve(res.count);
      for (size_t i = 0; i < res.count; ++i) {
        nv::hybrid::PickedMedia item{};
        item.asset_id = res.items[i].asset_id ? res.items[i].asset_id : "";
        item.uri_or_path = res.items[i].uri_or_path ? res.items[i].uri_or_path : "";
        item.mime_type = res.items[i].mime_type ? res.items[i].mime_type : "image/jpeg";
        item.kind = static_cast<nv::hybrid::MediaKind>(res.items[i].kind);
        item.file_size_bytes = res.items[i].file_size_bytes;
        out.push_back(std::move(item));
      }
    }
    nv_media_picker_win_free_result(&res);
    cb(st, std::move(out));
  }).detach();
}

void WinMediaPickerHost::captureMedia(
    NvSurfaceToken /*surface*/,
    uint64_t /*request_id*/,
    const nv::hybrid::SystemCaptureOptions& /*opts*/,
    std::function<void(int32_t, std::optional<nv::hybrid::PickedMedia>)> on_done) {
  on_done(4 /* Unsupported */, std::nullopt);
}

uint32_t WinMediaPickerHost::openEmbedded(
    NvSurfaceToken /*surface*/,
    const nv::hybrid::EmbeddedPickerOptions& /*opts*/) {
  throw nv::hybrid::DirectError(4 /* Unsupported */);
}

void WinMediaPickerHost::updateEmbedded(
    NvSurfaceToken /*surface*/,
    uint32_t /*pickerId*/,
    const nv::hybrid::EmbeddedPickerOptions& /*opts*/) {
  throw nv::hybrid::DirectError(4 /* Unsupported */);
}

void WinMediaPickerHost::deselectItems(
    NvSurfaceToken /*surface*/,
    uint32_t /*pickerId*/,
    const std::vector<std::string>& /*assetIds*/) {
  throw nv::hybrid::DirectError(4 /* Unsupported */);
}

void WinMediaPickerHost::closeEmbedded(NvSurfaceToken /*surface*/, uint32_t /*pickerId*/) {
  throw nv::hybrid::DirectError(4 /* Unsupported */);
}

}  // namespace nv::media_picker_win
