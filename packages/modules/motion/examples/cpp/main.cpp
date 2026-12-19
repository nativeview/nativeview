#include <nv/motion/MotionHybridSpec.generated.hpp>

#include <cassert>
#include <cmath>
#include <iostream>
#include <memory>
#include <vector>

namespace {

class LocalMotionTransport final : public nv::host::ServiceTransport {
 public:
  nv::host::Expected<std::vector<uint8_t>, nv::hybrid::DirectError> invoke_sync(
      uint32_t service_id, uint32_t method_id, std::span<const uint8_t> request) override {
    if (service_id != NV_MOD_MOTION_SERVICE_ID) {
      return nv::host::Unexpected<nv::hybrid::DirectError>(
          nv::hybrid::DirectError(NV_MOD_UNSUPPORTED, "unknown service"));
    }
    nv::hybrid::WireWriter w;
    if (method_id == NV_MOD_MOTION_METHOD_SPRING_FROM_DURATION_BOUNCE) {
      nv::hybrid::WireReader r(request);
      (void)r.read_f32(); (void)r.read_f32();
      if (!r.ok() || !r.require_end()) {
        return nv::host::Unexpected<nv::hybrid::DirectError>(nv::hybrid::DirectError(NV_MOD_CODEC, "bad req"));
      }
      nv::hybrid::SpringSpec{157.91f, 18.85f, 1.0f, 0.01f, 0.01f}.encode_wire(w);
      return std::vector<uint8_t>(w.bytes().begin(), w.bytes().end());
    }
    if (method_id == NV_MOD_MOTION_METHOD_EVAL_EASING) {
      nv::hybrid::WireReader r(request);
      (void)nv::hybrid::EasingCurve::decode_wire(r);
      const float t = r.read_f32();
      if (!r.ok() || !r.require_end()) {
        return nv::host::Unexpected<nv::hybrid::DirectError>(nv::hybrid::DirectError(NV_MOD_CODEC, "bad req"));
      }
      w.put_f32(t);
      return std::vector<uint8_t>(w.bytes().begin(), w.bytes().end());
    }
    if (method_id == NV_MOD_MOTION_METHOD_COMPUTE_STAGGER) {
      nv::hybrid::WireReader r(request);
      const uint32_t count = r.read_u32(), delay = r.read_u32(), start = r.read_u32();
      (void)nv::hybrid::StaggerFrom::decode_wire(r);
      if (!r.ok() || !r.require_end()) {
        return nv::host::Unexpected<nv::hybrid::DirectError>(nv::hybrid::DirectError(NV_MOD_CODEC, "bad req"));
      }
      const double origin = (count > 0) ? static_cast<double>(count - 1) / 2.0 : 0.0;
      w.put_u32(count);
      for (uint32_t i = 0; i < count; ++i) {
        w.put_u32(start + static_cast<uint32_t>(std::llround(std::fabs(i - origin) * delay)));
      }
      return std::vector<uint8_t>(w.bytes().begin(), w.bytes().end());
    }
    if (method_id == NV_MOD_MOTION_METHOD_EVAL_RUBBER_BAND) {
      nv::hybrid::WireReader r(request);
      auto rb = nv::hybrid::RubberBandSpec::decode_wire(r);
      const float raw = r.read_f32(), vp = r.read_f32();
      if (!r.ok() || !r.require_end()) {
        return nv::host::Unexpected<nv::hybrid::DirectError>(nv::hybrid::DirectError(NV_MOD_CODEC, "bad req"));
      }
      const float d = std::fmax(vp, rb.minViewport);
      const float c_abs = rb.c * std::fabs(raw);
      const float mag = (c_abs * d) / (d + c_abs);
      w.put_f32(raw < 0.0f ? -mag : mag);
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
  nv::host::ServiceRegistry::set_default_transport(std::make_shared<LocalMotionTransport>());

  // #region quickstart
  nv::hybrid::MotionClient motion;

  auto spring = motion.spring_from_duration_bounce(0.5f, 0.25f);
  assert(spring.has_value() && spring->stiffness > 0.0f);

  auto eased = motion.eval_easing(
      nv::hybrid::EasingCurve{nv::hybrid::EasingCurve::EaseInOut{}}, 0.5f);
  assert(eased.has_value() && std::fabs(*eased - 0.5f) < 1e-3f);

  auto delays = motion.compute_stagger(
      5u, 40u, 0u, nv::hybrid::StaggerFrom{nv::hybrid::StaggerFrom::Center{}});
  assert(delays.has_value() && delays->size() == 5 && (*delays)[0] == 80u && (*delays)[2] == 0u);

  auto resisted = motion.eval_rubber_band(nv::hybrid::RubberBandSpec{0.55f, 200.0f}, 100.0f, 400.0f);
  assert(resisted.has_value() && *resisted > 0.0f && *resisted < 100.0f);
  // #endregion quickstart

  std::cout << "C++ MotionClient example passed: resisted=" << *resisted << "\n";
  return 0;
}
