// Shared C++ bridge over the desktop C11 media-picker cores (`linux/core.c`, `windows/core.c`).
#pragma once

#include <nv/media_picker/MediaPickerHybridSpec.generated.hpp>
#include <nv/media_picker/desktop_core.h>

#include <cstdint>
#include <functional>
#include <thread>
#include <utility>
#include <vector>

namespace nv::media_picker_desktop {

[[nodiscard]] inline nv::hybrid::MediaPickerCapabilities capabilities_from_c(
    const NvMediaPickerCoreCapabilities& c) noexcept {
  nv::hybrid::MediaPickerCapabilities out{};
  out.supportsPhotoPicker = c.supports_photo_picker != 0u;
  out.supportsEmbeddedPicker = c.supports_embedded_picker != 0u;
  out.supportsSystemCamera = c.supports_system_camera != 0u;
  out.supportsVideo = c.supports_video != 0u;
  out.supportsMultiSelect = c.supports_multi_select != 0u;
  out.supportsOrderedSelection = c.supports_ordered_selection != 0u;
  return out;
}

using PickMediaCFn = int32_t (*)(uint8_t filter, uint32_t max_selection, NvMediaPickerCoreResult* out_result);

inline void pick_media_async(
    PickMediaCFn pick_fn,
    const nv::hybrid::MediaPickerOptions& opts,
    std::function<void(int32_t, std::vector<nv::hybrid::PickedMedia>)> on_done) {
  const uint8_t filter = static_cast<uint8_t>(opts.filter);
  const uint32_t max_sel = opts.maxSelection;
  std::thread([pick_fn, filter, max_sel, cb = std::move(on_done)]() {
    NvMediaPickerCoreResult res{};
    const int32_t st = pick_fn(filter, max_sel, &res);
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
    if (cb) cb(st, std::move(out));
  }).detach();
}

}  // namespace nv::media_picker_desktop
