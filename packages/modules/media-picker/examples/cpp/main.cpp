#include <nv/media_picker/MediaPickerHybridSpec.generated.hpp>

#include <cassert>
#include <iostream>
#include <memory>
#include <vector>

namespace {

class ExampleMediaPickerProvider final : public nv::hybrid::MediaPickerProvider {
 public:
  nv::hybrid::MediaPickerCapabilities capabilities(NvSurfaceToken) override {
    return nv::hybrid::MediaPickerCapabilities{true, true, true, true, true, true, 0u, 0u};
  }

  void pickMedia(NvSurfaceToken, uint64_t, const nv::hybrid::MediaPickerOptions&,
                 std::function<void(int32_t, std::vector<nv::hybrid::PickedMedia>)> on_done) override {
    nv::hybrid::PickedMedia item{};
    item.assetId = "photo-1";
    item.uriOrPath = "file:///tmp/photo-1.jpg";
    item.mimeType = "image/jpeg";
    item.kind = nv::hybrid::MediaKind::Image;
    item.width = 1600u;
    item.height = 1200u;
    on_done(NV_MOD_OK, {std::move(item)});
  }

  void captureMedia(NvSurfaceToken, uint64_t, const nv::hybrid::SystemCaptureOptions&,
                    std::function<void(int32_t, std::optional<nv::hybrid::PickedMedia>)> on_done) override {
    on_done(NV_MOD_OK_NONE, std::nullopt);
  }

  uint32_t openEmbedded(NvSurfaceToken, const nv::hybrid::EmbeddedPickerOptions&) override { return 1u; }
  void updateEmbedded(NvSurfaceToken, uint32_t, const nv::hybrid::EmbeddedPickerOptions&) override {}
  void deselectItems(NvSurfaceToken, uint32_t, const std::vector<std::string>&) override {}
  void closeEmbedded(NvSurfaceToken, uint32_t) override {}
};

}  // namespace

int main() {
  auto provider = std::make_shared<ExampleMediaPickerProvider>();
  nv::host::ServiceRegistry::register_provider(nv::hybrid::MediaPickerClient::kServiceId, provider);

  // #region quickstart
  nv::hybrid::MediaPickerClient picker;

  auto caps = picker.capabilities();
  std::vector<nv::hybrid::PickedMedia> selected;
  if (caps.has_value() && caps->supportsPhotoPicker) {
    nv::hybrid::MediaPickerOptions opts{};
    opts.filter = nv::hybrid::MediaFilter::Images;
    opts.maxSelection = 5u;
    opts.orderedSelection = true;

    (void)picker.pick_media(opts, [&](auto result) {
      if (result.has_value()) {
        selected = std::move(result.value());
      }
    });
  }
  // #endregion quickstart

  assert(selected.size() == 1u && selected[0].assetId == "photo-1");
  nv::host::ServiceRegistry::unregister_provider(nv::hybrid::MediaPickerClient::kServiceId);
  std::cout << "C++ MediaPickerClient example passed: count=" << selected.size() << "\n";
  return 0;
}
