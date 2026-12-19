#include <nv/math/MathHybridSpec.generated.hpp>

#include <cassert>
#include <cstdint>
#include <iostream>
#include <memory>
#include <string>
#include <vector>

namespace {

/// Minimal wire `nv::host::ServiceTransport` for standalone execution.
/// In a NativeView app, link `nv::math_lib` + `nv::runtime_shared` and construct `MathClient{}`.
class LocalMathTransport final : public nv::host::ServiceTransport {
 public:
  nv::host::Expected<std::vector<uint8_t>, nv::hybrid::DirectError> invoke_sync(
      uint32_t service_id, uint32_t method_id, std::span<const uint8_t> request) override {
    if (service_id != NV_MOD_MATH_SERVICE_ID) {
      return nv::host::Unexpected<nv::hybrid::DirectError>(
          nv::hybrid::DirectError(NV_MOD_UNSUPPORTED, "unknown service"));
    }
    nv::hybrid::WireWriter w;
    if (method_id == NV_MOD_MATH_METHOD_TEX_TO_SVG) {
      nv::hybrid::WireReader r(request);
      const std::string_view tex = r.read_str();
      const auto cfg = nv::hybrid::MathSvgConfig::decode_wire(r);
      if (!r.ok() || !r.require_end()) {
        return nv::host::Unexpected<nv::hybrid::DirectError>(
            nv::hybrid::DirectError(NV_MOD_CODEC, "bad req"));
      }
      nv::hybrid::RenderedMathSvg out{
          "<svg xmlns=\"http://www.w3.org/2000/svg\"><title>quadratic</title></svg>",
          cfg.fontSize * 6.0f + cfg.padding * 2.0f,
          cfg.fontSize * 2.0f + cfg.padding * 2.0f,
          cfg.fontSize * 1.2f + cfg.padding,
          "x equals fraction minus b plus or minus square root of b squared minus 4 a c over 2 a",
          {},
      };
      (void)tex;
      out.encode_wire(w);
      return std::vector<uint8_t>(w.bytes().begin(), w.bytes().end());
    }
    if (method_id == NV_MOD_MATH_METHOD_TEX_TO_SPOKEN_TEXT) {
      const std::string spoken =
          "x equals fraction minus b plus or minus square root of b squared minus 4 a c over 2 a";
      return std::vector<uint8_t>(spoken.begin(), spoken.end());
    }
    if (method_id == NV_MOD_MATH_METHOD_VALIDATE_TEX) {
      w.put_len(0);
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
  nv::host::ServiceRegistry::set_default_transport(std::make_shared<LocalMathTransport>());

  // #region quickstart
  nv::hybrid::MathClient math;

  const std::string tex = R"(x = \frac{-b \pm \sqrt{b^2 - 4ac}}{2a})";
  auto diagnostics = math.validate_tex(tex);
  assert(diagnostics.has_value() && diagnostics->empty());

  nv::hybrid::MathSvgConfig config{
      nv::hybrid::MathDisplayMode::Display,
      20.0f,
      "#1e293b",
      4.0f,
  };
  auto rendered = math.tex_to_svg(tex, config);
  assert(rendered.has_value() && rendered->svg.starts_with("<svg "));
  assert(rendered->width > 0.0f && rendered->height > 0.0f);

  auto spoken = math.tex_to_spoken_text(tex);
  assert(spoken.has_value() && spoken->find("square root of") != std::string::npos);
  // #endregion quickstart

  std::cout << "C++ MathClient example passed: " << rendered->width << "x" << rendered->height
            << "\n";
  return 0;
}
