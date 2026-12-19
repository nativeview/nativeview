#include <nv/icons/IconsHybridSpec.generated.hpp>

#include <cassert>
#include <iostream>
#include <memory>
#include <string>
#include <vector>

namespace {

/// Minimal wire `nv::host::ServiceTransport` for standalone execution.
/// In a NativeView app, link `nv::icons_lib` + `nv::runtime_shared` and pass `RuntimeRouterTransport`.
class LocalIconsTransport final : public nv::host::ServiceTransport {
 public:
  nv::host::Expected<std::vector<uint8_t>, nv::hybrid::DirectError> invoke_sync(
      uint32_t service_id, uint32_t method_id, std::span<const uint8_t> request) override {
    if (service_id != NV_MOD_ICONS_SERVICE_ID) {
      return nv::host::Unexpected<nv::hybrid::DirectError>(
          nv::hybrid::DirectError(NV_MOD_UNSUPPORTED, "unknown service"));
    }
    nv::hybrid::WireWriter w;
    switch (method_id) {
      case NV_MOD_ICONS_METHOD_CREATE_REGISTRY:
        w.put_u64(1u);
        return std::vector<uint8_t>(w.bytes().begin(), w.bytes().end());
      case NV_MOD_ICONS_METHOD_DESTROY_REGISTRY:
        return std::vector<uint8_t>{};
      case NV_MOD_ICONS_METHOD_BUILD_PACK:
        return std::vector<uint8_t>{'N', 'V', 'I', 'P', 1u, 0u, 0u, 0u};
      case NV_MOD_ICONS_METHOD_MOUNT_PACK: {
        nv::hybrid::IconPackInfo{"lucide", "ISC", "Lucide", "0.460.0", 2u, true}.encode_wire(w);
        return std::vector<uint8_t>(w.bytes().begin(), w.bytes().end());
      }
      case NV_MOD_ICONS_METHOD_RESOLVE: {
        w.put_bool(true);
        nv::hybrid::ResolvedIconData{
            "lucide:arrow-right", 24.0f, 24.0f, 1u, true, false, {1u, 2u},
            "<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 24 24\"></svg>"}
            .encode_wire(w);
        return std::vector<uint8_t>(w.bytes().begin(), w.bytes().end());
      }
      case NV_MOD_ICONS_METHOD_SUGGEST:
        w.put_u32(1u);
        w.put_str("search");
        return std::vector<uint8_t>(w.bytes().begin(), w.bytes().end());
      case NV_MOD_ICONS_METHOD_IS_DIRECTIONAL_NAME: {
        std::string_view name(reinterpret_cast<const char*>(request.data()), request.size());
        w.put_bool(name.ends_with("-right") || name.ends_with("-left"));
        return std::vector<uint8_t>(w.bytes().begin(), w.bytes().end());
      }
      default:
        return nv::host::Unexpected<nv::hybrid::DirectError>(
            nv::hybrid::DirectError(NV_MOD_UNSUPPORTED, "unknown method"));
    }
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
  nv::host::ServiceRegistry::set_default_transport(std::make_shared<LocalIconsTransport>());

  // #region quickstart
  nv::hybrid::IconsClient icons;

  nv::hybrid::IconPackBuildInput input{};
  input.prefix = "lucide";
  input.licenseSpdx = "ISC";
  input.includeNames = true;
  input.icons.push_back(nv::hybrid::IconSourceEntry{
      "arrow-right",
      "<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 24 24\"><path d=\"M5 12h14\"/></svg>",
      1u,
  });

  auto pack = icons.build_pack(input);
  assert(pack.has_value() && !pack->empty());

  auto registry = icons.create_registry();
  assert(registry.has_value());

  auto mounted = icons.mount_pack(*registry, *pack);
  assert(mounted.has_value() && mounted->prefix == "lucide");

  auto resolved = icons.resolve(*registry, "lucide:arrow-right", 24.0f, 24.0f, 0x38BDF8FFu);
  assert(resolved.has_value() && resolved->has_value() && (*resolved)->mirrorRtl);

  auto suggestions = icons.suggest(*registry, "lucide", "serch", 3u);
  assert(suggestions.has_value() && !suggestions->empty());

  assert(icons.is_directional_name("arrow-right").value_or(false));
  // #endregion quickstart

  std::cout << "C++ IconsClient example passed: " << (*resolved)->fullId << "\n";
  return 0;
}
