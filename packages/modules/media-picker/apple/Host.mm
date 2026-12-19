#import <nv/media_picker/apple/host.h>

#include <nv/host/service_registry.hpp>

#include "nv/media_picker/apple/impl.h"

namespace nv::media_picker::apple {

namespace {

nv::hybrid::PickedMedia convert_item(const NvPickedMediaC& it) {
  nv::hybrid::PickedMedia out{};
  out.assetId = it.asset_id ? it.asset_id : "";
  out.uriOrPath = it.uri_or_path ? it.uri_or_path : "";
  out.mimeType = it.mime_type ? it.mime_type : "application/octet-stream";
  out.kind = static_cast<nv::hybrid::MediaKind>(it.kind);
  out.width = it.width;
  out.height = it.height;
  out.durationMs = it.duration_ms;
  out.fileSizeBytes = it.file_size_bytes;
  if (it.thumbnail_uri) out.thumbnailUri = std::string(it.thumbnail_uri);
  return out;
}

}  // namespace

nv::hybrid::MediaPickerCapabilities AppleMediaPickerHost::capabilities(NvSurfaceToken /*surface*/) {
  const auto c = nv_media_picker_apple_capabilities();
  nv::hybrid::MediaPickerCapabilities out{};
  out.supportsPhotoPicker = c.supports_photo_picker != 0u;
  out.supportsEmbeddedPicker = c.supports_embedded_picker != 0u;
  out.supportsSystemCamera = c.supports_system_camera != 0u;
  out.supportsVideo = c.supports_video != 0u;
  out.supportsMultiSelect = c.supports_multi_select != 0u;
  out.supportsOrderedSelection = c.supports_ordered_selection != 0u;
  out.reserved0 = c.reserved0;
  out.reserved1 = c.reserved1;
  return out;
}

void AppleMediaPickerHost::pickMedia(
    NvSurfaceToken /*surface*/,
    uint64_t /*request_id*/,
    const nv::hybrid::MediaPickerOptions& opts,
    std::function<void(int32_t, std::vector<nv::hybrid::PickedMedia>)> on_done) {
  auto* cb = new std::function<void(int32_t, std::vector<nv::hybrid::PickedMedia>)>(std::move(on_done));
  NvMediaPickerOptionsC c_opts{};
  c_opts.filter = static_cast<uint8_t>(opts.filter);
  c_opts.max_selection = opts.maxSelection;
  c_opts.ordered_selection = opts.orderedSelection ? 1u : 0u;
  c_opts.include_thumbnails = opts.includeThumbnails ? 1u : 0u;
  nv_media_picker_apple_pick_media(
      &c_opts,
      [](void* ud, int32_t status, const NvPickedMediaC* items, size_t count) {
        auto* fn = static_cast<std::function<void(int32_t, std::vector<nv::hybrid::PickedMedia>)>*>(ud);
        std::vector<nv::hybrid::PickedMedia> out;
        out.reserve(count);
        for (size_t i = 0; i < count; ++i) out.push_back(convert_item(items[i]));
        (*fn)(status, std::move(out));
        delete fn;
      },
      cb);
}

void AppleMediaPickerHost::captureMedia(
    NvSurfaceToken /*surface*/,
    uint64_t /*request_id*/,
    const nv::hybrid::SystemCaptureOptions& opts,
    std::function<void(int32_t, std::optional<nv::hybrid::PickedMedia>)> on_done) {
  auto* cb = new std::function<void(int32_t, std::optional<nv::hybrid::PickedMedia>)>(std::move(on_done));
  NvSystemCaptureOptionsC c_opts{};
  c_opts.mode = static_cast<uint8_t>(opts.mode);
  c_opts.facing = static_cast<uint8_t>(opts.facing);
  c_opts.max_video_duration_secs = opts.maxVideoDurationSecs;
  nv_media_picker_apple_capture_media(
      &c_opts,
      [](void* ud, int32_t status, const NvPickedMediaC* item) {
        auto* fn = static_cast<std::function<void(int32_t, std::optional<nv::hybrid::PickedMedia>)>*>(ud);
        std::optional<nv::hybrid::PickedMedia> out;
        if (item) out = convert_item(*item);
        (*fn)(status, std::move(out));
        delete fn;
      },
      cb);
}

uint32_t AppleMediaPickerHost::openEmbedded(
    NvSurfaceToken /*surface*/,
    const nv::hybrid::EmbeddedPickerOptions& opts) {
  NvEmbeddedPickerOptionsC c_opts{};
  c_opts.filter = static_cast<uint8_t>(opts.filter);
  c_opts.max_selection = opts.maxSelection;
  c_opts.ordered_selection = opts.orderedSelection ? 1u : 0u;
  c_opts.continuous_selection = opts.continuousSelection ? 1u : 0u;
  c_opts.show_search_bar = opts.showSearchBar ? 1u : 0u;
  c_opts.show_albums = opts.showAlbums ? 1u : 0u;
  c_opts.accent_color_rgba = opts.accentColorRgba;
  int32_t status = 0;
  uint32_t id = nv_media_picker_apple_open_embedded(&c_opts, &status);
  if (status != 0) throw nv::hybrid::DirectError(status, "openEmbedded failed");
  return id;
}

void AppleMediaPickerHost::updateEmbedded(
    NvSurfaceToken /*surface*/,
    uint32_t pickerId,
    const nv::hybrid::EmbeddedPickerOptions& opts) {
  NvEmbeddedPickerOptionsC c_opts{};
  c_opts.filter = static_cast<uint8_t>(opts.filter);
  c_opts.max_selection = opts.maxSelection;
  c_opts.ordered_selection = opts.orderedSelection ? 1u : 0u;
  c_opts.continuous_selection = opts.continuousSelection ? 1u : 0u;
  c_opts.show_search_bar = opts.showSearchBar ? 1u : 0u;
  c_opts.show_albums = opts.showAlbums ? 1u : 0u;
  c_opts.accent_color_rgba = opts.accentColorRgba;
  const int32_t status = nv_media_picker_apple_update_embedded(pickerId, &c_opts);
  if (status != 0) throw nv::hybrid::DirectError(status, "updateEmbedded failed");
}

void AppleMediaPickerHost::deselectItems(
    NvSurfaceToken /*surface*/,
    uint32_t pickerId,
    const std::vector<std::string>& assetIds) {
  std::vector<const char*> ptrs;
  ptrs.reserve(assetIds.size());
  for (const auto& s : assetIds) ptrs.push_back(s.c_str());
  const int32_t status = nv_media_picker_apple_deselect_items(pickerId, ptrs.data(), ptrs.size());
  if (status != 0) throw nv::hybrid::DirectError(status, "deselectItems failed");
}

void AppleMediaPickerHost::closeEmbedded(NvSurfaceToken /*surface*/, uint32_t pickerId) {
  const int32_t status = nv_media_picker_apple_close_embedded(pickerId);
  if (status != 0) throw nv::hybrid::DirectError(status, "closeEmbedded failed");
}

namespace {
struct MediaPickerAppleAutoRegister {
  MediaPickerAppleAutoRegister() {
    nv::host::ServiceRegistry::register_default_provider_factory<nv::hybrid::MediaPickerProvider>(
        nv::hybrid::MediaPickerClient::kServiceId,
        []() -> std::shared_ptr<nv::hybrid::MediaPickerProvider> {
          return std::make_shared<AppleMediaPickerHost>();
        });
    nv::host::ServiceRegistry::register_default_event_transport_factory(
        nv::hybrid::MediaPickerClient::kServiceId,
        []() -> std::shared_ptr<nv::host::ServiceTransport> {
          return std::make_shared<nv::host::LocalEventHub>();
        });
  }
};
const MediaPickerAppleAutoRegister g_media_picker_apple_autoregister{};
}  // namespace

}  // namespace nv::media_picker::apple

extern "C" void nv_media_picker_apple_autoregister_anchor() noexcept {}
