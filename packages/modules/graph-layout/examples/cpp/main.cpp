#include <nv/graph_layout/GraphLayoutHybridSpec.generated.hpp>

#include <cassert>
#include <cstdint>
#include <iostream>
#include <limits>
#include <memory>
#include <unordered_map>
#include <vector>

namespace {

constexpr uint32_t kNoParent = std::numeric_limits<uint32_t>::max();

/// Minimal wire `nv::host::ServiceTransport` for standalone execution.
/// In a NativeView app, link `nv::graph_layout_lib` and pass `nv::host::RuntimeRouterTransport`.
class LocalGraphLayoutTransport final : public nv::host::ServiceTransport {
 public:
  nv::host::Expected<std::vector<uint8_t>, nv::hybrid::DirectError> invoke_sync(
      uint32_t service_id, uint32_t method_id, std::span<const uint8_t> request) override {
    if (service_id != NV_MOD_GRAPH_LAYOUT_SERVICE_ID) {
      return nv::host::Unexpected<nv::hybrid::DirectError>(
          nv::hybrid::DirectError(NV_MOD_UNSUPPORTED, "unknown service"));
    }
    nv::hybrid::WireWriter w;
    if (method_id == NV_MOD_GRAPH_LAYOUT_METHOD_CREATE_GRAPH) {
      nv::hybrid::WireReader r(request);
      auto in = nv::hybrid::GraphInput::decode_wire(r);
      if (!r.ok() || !r.require_end()) {
        return nv::host::Unexpected<nv::hybrid::DirectError>(nv::hybrid::DirectError(NV_MOD_CODEC, "bad req"));
      }
      const uint64_t id = next_id_++;
      graphs_.emplace(id, std::move(in));
      w.put_u64(id);
      return std::vector<uint8_t>(w.bytes().begin(), w.bytes().end());
    }
    if (method_id == NV_MOD_GRAPH_LAYOUT_METHOD_DESTROY_GRAPH) {
      nv::hybrid::WireReader r(request);
      const uint64_t id = r.read_u64();
      if (!r.ok() || !r.require_end() || graphs_.erase(id) == 0u) {
        return nv::host::Unexpected<nv::hybrid::DirectError>(nv::hybrid::DirectError(NV_MOD_NULL_HANDLE, "bad handle"));
      }
      return std::vector<uint8_t>{};
    }
    if (method_id == NV_MOD_GRAPH_LAYOUT_METHOD_DEFAULT_OVERVIEW_PARAMS) {
      nv::hybrid::OverviewParams p{};
      p.leafRadius = 1.0f;
      p.leafGap = 0.8f;
      p.clusterPad = 1.5f;
      p.force = nv::hybrid::ForceParams{300u, 0.9f, 0.3f, 5.0f, 0.1f, 0.4f, 1.0f, 1u};
      p.encode_wire(w);
      return std::vector<uint8_t>(w.bytes().begin(), w.bytes().end());
    }
    if (method_id == NV_MOD_GRAPH_LAYOUT_METHOD_COMPUTE_OVERVIEW) {
      nv::hybrid::WireReader r(request);
      const uint64_t id = r.read_u64();
      (void)nv::hybrid::OverviewParams::decode_wire(r);
      auto it = graphs_.find(id);
      if (!r.ok() || !r.require_end() || it == graphs_.end()) {
        return nv::host::Unexpected<nv::hybrid::DirectError>(nv::hybrid::DirectError(NV_MOD_NULL_HANDLE, "bad handle"));
      }
      nv::hybrid::OverviewLayout out{};
      for (size_t i = 0; i < it->second.parents.size(); ++i) {
        out.pos.push_back(nv::hybrid::Pt{static_cast<float>(i) * 2.0f, 0.0f});
        out.radius.push_back(it->second.parents[i] == kNoParent ? 4.0f : 1.0f);
      }
      out.encode_wire(w);
      return std::vector<uint8_t>(w.bytes().begin(), w.bytes().end());
    }
    if (method_id == NV_MOD_GRAPH_LAYOUT_METHOD_SHORTEST_PATH) {
      nv::hybrid::WireReader r(request);
      const uint64_t id = r.read_u64();
      const uint32_t from = r.read_u32();
      const uint32_t to = r.read_u32();
      (void)r.read_bool();
      const uint32_t n = r.read_u32();
      for (uint32_t i = 0; i < n; ++i) (void)r.read_u32();
      if (!r.ok() || !r.require_end() || !graphs_.contains(id)) {
        return nv::host::Unexpected<nv::hybrid::DirectError>(nv::hybrid::DirectError(NV_MOD_NULL_HANDLE, "bad handle"));
      }
      w.put_bool(true);
      w.put_u32(2u);
      nv::hybrid::PathStep{from, std::nullopt}.encode_wire(w);
      nv::hybrid::PathStep{to, 2u}.encode_wire(w);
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
  uint64_t next_id_ = 1u;
  std::unordered_map<uint64_t, nv::hybrid::GraphInput> graphs_;
};

}  // namespace

int main() {
  nv::host::ServiceRegistry::set_default_transport(std::make_shared<LocalGraphLayoutTransport>());

  // #region quickstart
  nv::hybrid::GraphLayoutClient layouts;

  constexpr uint32_t no_parent = std::numeric_limits<uint32_t>::max();
  nv::hybrid::GraphInput input{
      {no_parent, no_parent, 0u, 0u, 1u},
      {0u, 1u, 10u, 20u, 0u},
      {2u, 3u, 2u},
      {3u, 4u, 4u},
      {1u, 2u, 1u},
  };
  auto graph = layouts.create_graph(input);
  assert(graph.has_value());

  auto params = layouts.default_overview_params();
  assert(params.has_value());
  auto overview = layouts.compute_overview(*graph, *params);
  assert(overview.has_value() && overview->pos.size() == 5u);

  auto path = layouts.shortest_path(*graph, 2u, 4u, true, {});
  assert(path.has_value() && path->has_value() && (*path)->size() == 2u);
  // #endregion quickstart

  std::cout << "C++ GraphLayoutClient example passed: " << overview->pos.size() << " nodes\n";
  return 0;
}
