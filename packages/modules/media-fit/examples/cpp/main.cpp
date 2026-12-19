#include <nv/media_fit/MediaFitHybridSpec.generated.hpp>
#include <nv/media_fit/placement.hpp>

#include <cassert>
#include <cmath>
#include <iostream>
#include <memory>
#include <string>
#include <vector>

namespace {

/// Minimal wire `nv::host::ServiceTransport` for standalone execution.
/// In a NativeView app, pass `nv::host::RuntimeRouterTransport` with `libnativeview_media_fit` loaded.
class LocalMediaFitTransport final : public nv::host::ServiceTransport {
 public:
  nv::host::Expected<std::vector<uint8_t>, nv::hybrid::DirectError> invoke_sync(
      uint32_t service_id, uint32_t method_id, std::span<const uint8_t> request) override {
    if (service_id != NV_MOD_MEDIA_FIT_SERVICE_ID) {
      return nv::host::Unexpected<nv::hybrid::DirectError>(
          nv::hybrid::DirectError(NV_MOD_UNSUPPORTED, "unknown service"));
    }
    nv::hybrid::WireWriter w;
    if (method_id == NV_MOD_MEDIA_FIT_METHOD_COMPUTE_PLACEMENT) {
      nv::hybrid::WireReader r(request);
      const float dx = r.read_f32(), dy = r.read_f32(), dw = r.read_f32(), dh = r.read_f32();
      const float iw = r.read_f32(), ih = r.read_f32();
      const auto framing = nv::hybrid::Framing::decode_wire(r);
      if (!r.ok() || !r.require_end()) {
        return nv::host::Unexpected<nv::hybrid::DirectError>(nv::hybrid::DirectError(NV_MOD_CODEC, "bad req"));
      }
      nv::media_fit::Framing f{};
      f.fit = static_cast<uint32_t>(framing.fit);
      f.position = {framing.position.x, framing.position.y};
      f.view_box = {framing.viewBox.x, framing.viewBox.y, framing.viewBox.w, framing.viewBox.h};
      const auto p = nv::media_fit::compute_placement(dx, dy, dw, dh, iw, ih, f);
      w.put_bool(p.has_value());
      if (p.has_value()) {
        nv::hybrid::ImagePlacement out{p->src_x, p->src_y, p->src_w, p->src_h, p->dst_x, p->dst_y,
                                       p->dst_w, p->dst_h, p->image_x, p->image_y, p->image_w, p->image_h};
        out.encode_wire(w);
      }
      return std::vector<uint8_t>(w.bytes().begin(), w.bytes().end());
    }
    if (method_id == NV_MOD_MEDIA_FIT_METHOD_COMPUTE_SCALED_DIMENSIONS) {
      nv::hybrid::WireReader r(request);
      const uint32_t nw = r.read_u32(), nh = r.read_u32(), max_edge = r.read_u32();
      if (!r.ok() || !r.require_end()) {
        return nv::host::Unexpected<nv::hybrid::DirectError>(nv::hybrid::DirectError(NV_MOD_CODEC, "bad req"));
      }
      const auto [sw, sh] = nv::media_fit::compute_scaled_dimensions(nw, nh, max_edge);
      nv::hybrid::ScaledDimensions{sw, sh}.encode_wire(w);
      return std::vector<uint8_t>(w.bytes().begin(), w.bytes().end());
    }
    if (method_id == NV_MOD_MEDIA_FIT_METHOD_RESOLVE_SAMPLING_MODE) {
      nv::hybrid::WireReader r(request);
      const uint32_t s = r.read_u32();
      const bool exact = r.read_bool(), minifying = r.read_bool();
      if (!r.ok() || !r.require_end()) {
        return nv::host::Unexpected<nv::hybrid::DirectError>(nv::hybrid::DirectError(NV_MOD_CODEC, "bad req"));
      }
      const auto resolved = nv::media_fit::resolve_sampling_mode(s, exact, minifying);
      w.put_u32(static_cast<uint32_t>(resolved));
      return std::vector<uint8_t>(w.bytes().begin(), w.bytes().end());
    }
    return nv::host::Unexpected<nv::hybrid::DirectError>(
        nv::hybrid::DirectError(NV_MOD_UNSUPPORTED, "unknown method"));
  }

  nv::host::AsyncCallHandle invoke_async(
      uint32_t service_id, uint32_t method_id, std::span<const uint8_t> request,
      std::function<void(nv::host::Expected<std::vector<uint8_t>, nv::hybrid::DirectError>)> on_done) override {
    if (on_done) on_done(invoke_sync(service_id, method_id, request));
    return {};
  }

  nv::host::EventSubscription subscribe_events(
      uint32_t, std::function<void(uint32_t, uint32_t, std::span<const uint8_t>)>) override {
    return {};
  }
};

}  // namespace

int main() {
  nv::host::ServiceRegistry::set_default_transport(std::make_shared<LocalMediaFitTransport>());

  // #region quickstart
  nv::hybrid::MediaFitClient media_fit;

  nv::hybrid::Framing framing{
      nv::hybrid::ImageFit::Cover,
      nv::hybrid::ObjectPosition{0.5f, 0.5f},
      nv::hybrid::ViewBox{0.0f, 0.0f, 1.0f, 1.0f},
  };
  auto placement = media_fit.compute_placement(0.0f, 0.0f, 100.0f, 100.0f, 200.0f, 100.0f, framing);
  assert(placement.has_value() && placement->has_value());
  assert(std::fabs((*placement)->srcX - 50.0f) < 1e-4f);
  assert(std::fabs((*placement)->srcW - 100.0f) < 1e-4f);

  auto scaled = media_fit.compute_scaled_dimensions(4000u, 2000u, 512u);
  assert(scaled.has_value() && scaled->width == 512u && scaled->height == 256u);

  auto sampling = media_fit.resolve_sampling_mode(nv::hybrid::ImageSampling::Auto, false, true);
  assert(sampling.has_value() && *sampling == nv::hybrid::ResolvedSampling::Trilinear);
  // #endregion quickstart

  std::cout << "C++ MediaFitClient example passed: " << scaled->width << "x" << scaled->height << "\n";
  return 0;
}
