#include <nv/tv/TvHybridSpec.generated.hpp>

#include <cassert>
#include <cmath>
#include <iostream>
#include <memory>
#include <vector>

namespace {

class LocalTvTransport final : public nv::host::ServiceTransport {
 public:
  nv::host::Expected<std::vector<uint8_t>, nv::hybrid::DirectError> invoke_sync(
      uint32_t service_id, uint32_t method_id, std::span<const uint8_t> request) override {
    if (service_id != NV_MOD_TV_SERVICE_ID) {
      return nv::host::Unexpected<nv::hybrid::DirectError>(
          nv::hybrid::DirectError(NV_MOD_UNSUPPORTED, "unknown service"));
    }
    nv::hybrid::WireWriter w;
    if (method_id == NV_MOD_TV_METHOD_REGISTER_NODES) {
      nv::hybrid::WireReader r(request);
      const uint32_t n = r.read_u32();
      for (uint32_t i = 0; i < n; ++i) nodes_.push_back(nv::hybrid::SpatialFocusNode::decode_wire(r));
      if (!r.ok() || !r.require_end()) {
        return nv::host::Unexpected<nv::hybrid::DirectError>(nv::hybrid::DirectError(NV_MOD_CODEC, "bad req"));
      }
      return std::vector<uint8_t>{};
    }
    if (method_id == NV_MOD_TV_METHOD_SET_FOCUS) {
      nv::hybrid::WireReader r(request);
      (void)r.read_u32();
      if (!r.ok() || !r.require_end()) {
        return nv::host::Unexpected<nv::hybrid::DirectError>(nv::hybrid::DirectError(NV_MOD_CODEC, "bad req"));
      }
      w.put_bool(true);
      return std::vector<uint8_t>(w.bytes().begin(), w.bytes().end());
    }
    if (method_id == NV_MOD_TV_METHOD_HANDLE_INPUT) {
      nv::hybrid::WireReader r(request);
      auto inp = nv::hybrid::RemoteInput::decode_wire(r);
      if (!r.ok() || !r.require_end()) {
        return nv::host::Unexpected<nv::hybrid::DirectError>(nv::hybrid::DirectError(NV_MOD_CODEC, "bad req"));
      }
      nv::hybrid::FocusOutcome outcome = (inp.action == nv::hybrid::RemoteAction::MoveRight)
          ? nv::hybrid::FocusOutcome{nv::hybrid::FocusOutcome::Moved{2u}}
          : nv::hybrid::FocusOutcome{nv::hybrid::FocusOutcome::Action{inp.action}};
      outcome.encode_wire(w);
      return std::vector<uint8_t>(w.bytes().begin(), w.bytes().end());
    }
    if (method_id == NV_MOD_TV_METHOD_OVERSCAN_FOR_VIEWPORT) {
      nv::hybrid::WireReader r(request);
      const float width = r.read_f32(), height = r.read_f32(), ratio = r.read_f32();
      if (!r.ok() || !r.require_end()) {
        return nv::host::Unexpected<nv::hybrid::DirectError>(nv::hybrid::DirectError(NV_MOD_CODEC, "bad req"));
      }
      nv::hybrid::TvOverscanInsets{height * ratio, width * ratio, height * ratio, width * ratio}.encode_wire(w);
      return std::vector<uint8_t>(w.bytes().begin(), w.bytes().end());
    }
    if (method_id == NV_MOD_TV_METHOD_OVERSCAN_SAFE_RECT) {
      nv::hybrid::WireReader r(request);
      auto ins = nv::hybrid::TvOverscanInsets::decode_wire(r);
      const float width = r.read_f32(), height = r.read_f32();
      if (!r.ok() || !r.require_end()) {
        return nv::host::Unexpected<nv::hybrid::DirectError>(nv::hybrid::DirectError(NV_MOD_CODEC, "bad req"));
      }
      nv::hybrid::SpatialRect{ins.left, ins.top, width - ins.left - ins.right, height - ins.top - ins.bottom}
          .encode_wire(w);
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
  std::vector<nv::hybrid::SpatialFocusNode> nodes_;
};

}  // namespace

int main() {
  nv::host::ServiceRegistry::set_default_transport(std::make_shared<LocalTvTransport>());

  // #region quickstart
  nv::hybrid::TvClient tv;

  std::vector<nv::hybrid::SpatialFocusNode> cards{
      {1u, {0.0f, 0.0f, 200.0f, 120.0f}, 0u, false, false, 0u, 0u, 0u, 0u},
      {2u, {240.0f, 0.0f, 200.0f, 120.0f}, 0u, false, false, 0u, 0u, 0u, 0u},
  };
  assert(tv.register_nodes(cards).has_value());
  assert(tv.set_focus(1u).value_or(false));

  auto outcome = tv.handle_input({nv::hybrid::RemoteAction::MoveRight, 1000000u, false});
  assert(outcome.has_value() && std::holds_alternative<nv::hybrid::FocusOutcome::Moved>(outcome->value));
  assert(std::get<nv::hybrid::FocusOutcome::Moved>(outcome->value).value == 2u);

  auto insets = tv.overscan_for_viewport(960.0f, 540.0f, 0.05f);
  assert(insets.has_value());
  auto safe = tv.overscan_safe_rect(*insets, 960.0f, 540.0f);
  assert(safe.has_value() && std::fabs(safe->width - 864.0f) < 1e-3f);
  // #endregion quickstart

  std::cout << "C++ TvClient example passed: safe=" << safe->width << "x" << safe->height << "\n";
  return 0;
}
