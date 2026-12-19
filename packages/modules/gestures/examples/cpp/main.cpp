#include <nv/gestures/GesturesHybridSpec.generated.hpp>

#include <cassert>
#include <cstdint>
#include <iostream>
#include <memory>
#include <optional>
#include <unordered_set>
#include <variant>
#include <vector>

namespace {

class LocalGesturesTransport final : public nv::host::ServiceTransport {
 public:
  nv::host::Expected<std::vector<uint8_t>, nv::hybrid::DirectError> invoke_sync(
      uint32_t service_id, uint32_t method_id, std::span<const uint8_t> request) override {
    if (service_id != NV_MOD_GESTURES_SERVICE_ID) {
      return nv::host::Unexpected<nv::hybrid::DirectError>(
          nv::hybrid::DirectError(NV_MOD_UNSUPPORTED, "unknown service"));
    }
    nv::hybrid::WireWriter w;
    if (method_id == NV_MOD_GESTURES_METHOD_CREATE_ARENA) {
      nv::hybrid::WireReader r(request);
      (void)r.read_f32();
      (void)r.read_f32();
      if (!r.ok() || !r.require_end()) {
        return nv::host::Unexpected<nv::hybrid::DirectError>(nv::hybrid::DirectError(NV_MOD_CODEC, "bad req"));
      }
      const uint64_t id = next_arena_++;
      arenas_.insert(id);
      w.put_u64(id);
      return std::vector<uint8_t>(w.bytes().begin(), w.bytes().end());
    }
    if (method_id == NV_MOD_GESTURES_METHOD_DESTROY_ARENA) {
      nv::hybrid::WireReader r(request);
      const uint64_t id = r.read_u64();
      if (!r.ok() || !r.require_end() || arenas_.erase(id) == 0u) {
        return nv::host::Unexpected<nv::hybrid::DirectError>(nv::hybrid::DirectError(NV_MOD_NULL_HANDLE, "closed"));
      }
      return std::vector<uint8_t>{};
    }
    if (method_id == NV_MOD_GESTURES_METHOD_ADD_TARGET) {
      nv::hybrid::WireReader r(request);
      const uint64_t id = r.read_u64();
      if (r.read_bool()) (void)r.read_u32();
      (void)r.read_u32();
      (void)nv::hybrid::GestureSpecNode::decode_wire(r);
      if (!r.ok() || !r.require_end() || !arenas_.contains(id)) {
        return nv::host::Unexpected<nv::hybrid::DirectError>(nv::hybrid::DirectError(NV_MOD_NULL_HANDLE, "closed"));
      }
      w.put_u32(next_target_++);
      return std::vector<uint8_t>(w.bytes().begin(), w.bytes().end());
    }
    if (method_id == NV_MOD_GESTURES_METHOD_ON_POINTER) {
      nv::hybrid::WireReader r(request);
      const uint64_t id = r.read_u64();
      const auto sample = nv::hybrid::PointerInput::decode_wire(r);
      if (!r.ok() || !r.require_end() || !arenas_.contains(id)) {
        return nv::host::Unexpected<nv::hybrid::DirectError>(nv::hybrid::DirectError(NV_MOD_NULL_HANDLE, "closed"));
      }
      nv::hybrid::GestureStepResult out{};
      out.nextDemand = nv::hybrid::FrameDemand::Idle{};
      if (sample.phase == nv::hybrid::PointerPhase::Up && sample.hitTarget.has_value()) {
        out.outcomes.push_back(nv::hybrid::GestureOutcome::Tap{
            *sample.hitTarget, 0u, nv::hybrid::GesturePhase::End, sample.x, sample.y, 1u,
            sample.timestampUs, 1u, sample.pointerKind, sample.button,
        });
      }
      out.encode_wire(w);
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

 private:
  uint64_t next_arena_ = 1u;
  uint32_t next_target_ = 1u;
  std::unordered_set<uint64_t> arenas_;
};

}  // namespace

int main() {
  nv::host::ServiceRegistry::set_default_transport(std::make_shared<LocalGesturesTransport>());

  // #region quickstart
  nv::hybrid::GesturesClient gestures;

  auto arena = gestures.create_arena(800.0f, 600.0f).value();
  const nv::hybrid::PointerFilter filter{7u, 1u, 1u, 10u};
  const nv::hybrid::GestureSpecNode tap{nv::hybrid::GestureSpecNode::Tap{
      nv::hybrid::TapConfig{1u, 0u, 0u, 0.0f, 0.0f, filter}, 0u, {}}};
  const uint32_t target = gestures.add_target(arena, std::nullopt, nv::hybrid::TreePriority::Default, tap).value();

  (void)gestures.on_pointer(arena, nv::hybrid::PointerInput{
      nv::hybrid::PointerKind::Touch, 1u, nv::hybrid::PointerPhase::Down, 0u, 1u,
      120.0f, 120.0f, true, 0u, 10'000u, target, false,
  }).value();
  const auto up = gestures.on_pointer(arena, nv::hybrid::PointerInput{
      nv::hybrid::PointerKind::Touch, 1u, nv::hybrid::PointerPhase::Up, 0u, 0u,
      120.0f, 120.0f, true, 0u, 40'000u, target, false,
  }).value();

  assert(!up.outcomes.empty());
  assert(std::holds_alternative<nv::hybrid::GestureOutcome::Tap>(up.outcomes[0].value));
  // #endregion quickstart

  std::cout << "C++ GesturesClient example passed\n";
  return 0;
}
