#include <nv/host/service_transport.hpp>
#include <nv/router/RouterHybridSpec.generated.hpp>

#include <iostream>
#include <memory>
#include <string>
#include <vector>

namespace {

/// Minimal local wire transport for standalone example execution.
/// In apps, link `nv::router_lib` + `nv::runtime_shared` so `RouterClient{}` uses the live Rust engine.
class LocalRouterTransport final : public nv::host::ServiceTransport {
 public:
  nv::host::Expected<std::vector<uint8_t>, nv::hybrid::DirectError> invoke_sync(
      uint32_t service_id, uint32_t method_id, std::span<const uint8_t> request) override {
    using namespace nv::hybrid;
    if (service_id != RouterClient::kServiceId) {
      return nv::host::Unexpected<DirectError>(DirectError(NV_MOD_UNSUPPORTED, "unknown service"));
    }
    WireReader r(request);
    WireWriter w;
    switch (method_id) {
      case NV_MOD_ROUTER_METHOD_CREATE_ROUTER: {
        const uint32_t n = r.read_u32();
        for (uint32_t i = 0; i < n; ++i) (void)RoutePattern::decode_wire(r);
        stack_ = {std::string(r.read_str())};
        w.put_u64(1u);
        return std::vector<uint8_t>(w.bytes().begin(), w.bytes().end());
      }
      case NV_MOD_ROUTER_METHOD_DESTROY_ROUTER:
        return std::vector<uint8_t>{};
      case NV_MOD_ROUTER_METHOD_PUSH: {
        (void)r.read_u64();
        stack_.emplace_back(r.read_str());
        RouteSnapshot snap{stack_.back(), "issue", "Issue", {{"id", "42"}}, {}, std::nullopt,
                           stack_.size() > 1, false, static_cast<uint32_t>(stack_.size()),
                           std::nullopt};
        snap.encode_wire(w);
        return std::vector<uint8_t>(w.bytes().begin(), w.bytes().end());
      }
      case NV_MOD_ROUTER_METHOD_POP: {
        if (stack_.size() > 1) stack_.pop_back();
        RouteSnapshot snap{stack_.back(), "home", "Home", {}, {}, std::nullopt,
                           stack_.size() > 1, true, static_cast<uint32_t>(stack_.size()),
                           std::nullopt};
        snap.encode_wire(w);
        return std::vector<uint8_t>(w.bytes().begin(), w.bytes().end());
      }
      default:
        return nv::host::Unexpected<DirectError>(DirectError(NV_MOD_UNSUPPORTED, "unknown method"));
    }
  }

  nv::host::AsyncCallHandle invoke_async(
      uint32_t service_id, uint32_t method_id, std::span<const uint8_t> request,
      std::function<void(nv::host::Expected<std::vector<uint8_t>, nv::hybrid::DirectError>)>
          on_done) override {
    if (on_done) on_done(invoke_sync(service_id, method_id, request));
    return {};
  }

  nv::host::EventSubscription subscribe_events(
      uint32_t, std::function<void(uint32_t, uint32_t, std::span<const uint8_t>)>) override {
    return {};
  }

 private:
  std::vector<std::string> stack_;
};

}  // namespace

int main() {
  nv::host::ServiceRegistry::set_default_transport(std::make_shared<LocalRouterTransport>());

  // #region quickstart
  nv::hybrid::RouterClient router;
  auto handle = router
                    .create_router(
                        {
                            {"home", "/", "Home"},
                            {"issue", "/issues/:id", "Issue"},
                        },
                        "/")
                    .value();

  auto issue = router.push(handle, "/issues/42").value();
  if (issue.patternName != "issue" || !issue.canGoBack) {
    return 1;
  }

  auto back = router.pop(handle).value();
  if (back.uri != "/") {
    return 1;
  }
  // #endregion quickstart

  std::cout << "C++ RouterClient example passed\n";
  return 0;
}
