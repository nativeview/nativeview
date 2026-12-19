// Verifies `nv::hybrid::GraphLayoutClient` over `nv::host::RuntimeRouterTransport` backed by the
// shared `libnv_runtime` and dynamically loaded `libnativeview_graph_layout` (auto-registered on load).

#include <nv/graph_layout/GraphLayoutHybridSpec.generated.hpp>
#include <nv/host/runtime_session.hpp>
#include <nv/host/service_transport.hpp>

#include <cmath>
#include <cstdint>
#include <cstdlib>
#include <filesystem>
#include <iostream>
#include <limits>
#include <memory>
#include <string>
#include <vector>

#if defined(_WIN32)
#include <windows.h>
#else
#include <dlfcn.h>
#endif

namespace {

void require(bool cond, const char* msg) {
  if (!cond) {
    std::cerr << "FAIL: " << msg << "\n";
    std::abort();
  }
}

std::filesystem::path find_repo_root() {
  std::error_code ec;
  auto cur = std::filesystem::current_path(ec);
  while (!cur.empty() && cur.has_parent_path()) {
    if (std::filesystem::is_regular_file(cur / "Cargo.lock", ec)) return cur;
    auto parent = cur.parent_path();
    if (parent == cur) break;
    cur = parent;
  }
  auto src = std::filesystem::path(__FILE__).parent_path();
  for (int i = 0; i < 5 && !src.empty(); ++i) {
    if (std::filesystem::is_regular_file(src / "Cargo.lock", ec)) return src;
    src = src.parent_path();
  }
  return {};
}

std::string dylib_name(const char* stem) {
#if defined(_WIN32)
  return std::string(stem) + ".dll";
#elif defined(__APPLE__)
  return std::string("lib") + stem + ".dylib";
#else
  return std::string("lib") + stem + ".so";
#endif
}

std::string resolve_lib(const char* env_var, const char* stem) {
  if (const char* v = std::getenv(env_var); v != nullptr && v[0] != '\0') {
    return std::string(v);
  }
  const auto root = find_repo_root();
  if (root.empty()) return {};
  const auto candidate = root / "target" / "debug" / dylib_name(stem);
  std::error_code ec;
  if (std::filesystem::is_regular_file(candidate, ec)) return candidate.string();
  return {};
}

nv::hybrid::GraphInput sample_graph() {
  constexpr uint32_t kNoParent = std::numeric_limits<uint32_t>::max();
  nv::hybrid::GraphInput in{};
  in.parents = {kNoParent, kNoParent, 0u, 0u, 1u};
  in.orders = {0u, 1u, 10u, 20u, 0u};
  in.edgeFrom = {2u, 3u, 2u};
  in.edgeTo = {3u, 4u, 4u};
  in.edgeKind = {1u, 2u, 1u};
  return in;
}

}  // namespace

int main() {
  using GetIfaceFn = const NvRuntimeApi* (*)(uint32_t);
  using UnregisterFn = void (*)();

  const std::string rt_path = resolve_lib("NV_RUNTIME_LIB", "nv_runtime");
  const std::string mod_path = resolve_lib("NV_GRAPH_LAYOUT_DYLIB", "nativeview_graph_layout");
  if (rt_path.empty() || mod_path.empty()) {
    std::cout << "SKIP: run `cargo xtask module build graph-layout` to execute live C++ GraphLayoutClient test\n";
    return 0;
  }

#if defined(_WIN32)
  HMODULE rt_lib = LoadLibraryA(rt_path.c_str());
  require(rt_lib != nullptr, "LoadLibrary(nv_runtime)");
  HMODULE mod_lib = LoadLibraryA(mod_path.c_str());
  require(mod_lib != nullptr, "LoadLibrary(nativeview_graph_layout)");
  auto get_api = reinterpret_cast<GetIfaceFn>(GetProcAddress(rt_lib, "nv_runtime_get_interface"));
  auto unregister_fn = reinterpret_cast<UnregisterFn>(GetProcAddress(mod_lib, "nv_mod_graph_layout_unregister_runtime"));
#else
  void* rt_lib = dlopen(rt_path.c_str(), RTLD_NOW | RTLD_GLOBAL);
  require(rt_lib != nullptr, "dlopen(libnv_runtime)");
  void* mod_lib = dlopen(mod_path.c_str(), RTLD_NOW | RTLD_LOCAL);
  require(mod_lib != nullptr, "dlopen(libnativeview_graph_layout)");
  auto get_api = reinterpret_cast<GetIfaceFn>(dlsym(rt_lib, "nv_runtime_get_interface"));
  auto unregister_fn = reinterpret_cast<UnregisterFn>(dlsym(mod_lib, "nv_mod_graph_layout_unregister_runtime"));
#endif
  require(get_api != nullptr, "nv_runtime_get_interface symbol");
  const NvRuntimeApi* api = get_api(NV_RUNTIME_ABI_VERSION);
  require(api != nullptr, "nv_runtime_get_interface non-null");

  auto session = nv::host::RuntimeSession::create(
      api, nv::host::RuntimeSession::default_config(1u, 390.0f, 844.0f, 2.0f));
  require(session.has_value(), "RuntimeSession::create");

  auto router = std::make_shared<nv::host::RuntimeRouterTransport>(*session);
  nv::hybrid::GraphLayoutClient client(router);

  // 1. RAII handle lifecycle
  {
    auto scoped = client.create_graph(sample_graph());
    require(scoped.has_value(), "create scoped graph");
    auto live = client.live_graph_count();
    require(live.has_value() && *live == 1u, "1 live graph inside scope");
  }
  {
    auto live = client.live_graph_count();
    require(live.has_value() && *live == 0u, "0 live graphs after RAII close");
  }

  // 2. Full layout, focus, neighbourhood, shortest_path, bundles, and codec round-trip
  auto g = client.create_graph(sample_graph());
  require(g.has_value(), "create_graph");

  auto stats = client.graph_stats(*g);
  require(stats.has_value() && stats->nodeCount == 5u && stats->edgeCount == 3u && stats->rootCount == 2u,
          "graph_stats");

  auto ov_params = client.default_overview_params();
  require(ov_params.has_value(), "default_overview_params");
  auto layout = client.compute_overview(*g, *ov_params);
  require(layout.has_value() && layout->pos.size() == 5u && layout->radius.size() == 5u, "compute_overview");
  require(layout->radius[0] > layout->radius[2], "cluster encloses children");

  auto digest = client.layout_digest(*layout);
  require(digest.has_value() && *digest != 0u, "layout_digest");

  auto encoded = client.encode_layout("cpp-demo", *layout);
  require(encoded.has_value() && !encoded->empty(), "encode_layout");
  auto decoded = client.decode_layout(*encoded);
  require(decoded.has_value() && decoded->key == "cpp-demo" && decoded->layout.pos.size() == 5u, "decode_layout");
  auto digest2 = client.layout_digest(decoded->layout);
  require(digest2.has_value() && *digest2 == *digest, "digest parity after codec roundtrip");

  // Corrupted cache rejected
  auto corrupt = *encoded;
  corrupt[0] ^= 0xFFu;
  auto bad_dec = client.decode_layout(corrupt);
  require(!bad_dec.has_value(), "corrupted cache rejected");

  // 3. EXT-6 allowed_edge_kinds filtering
  auto foc_params = client.default_focus_params();
  require(foc_params.has_value(), "default_focus_params");
  auto foc = client.compute_focus(*g, 2u, *foc_params, std::vector<uint32_t>{1u});
  require(foc.has_value() && foc->focus == 2u && foc->edges.size() == 2u, "compute_focus filtered");
  for (const auto& e : foc->edges) {
    require(e.kind == 1u, "only edge kind 1 admitted");
  }

  auto nb = client.neighbourhood(*g, 2u, 1u, 10u, std::vector<uint32_t>{2u});
  require(nb.has_value() && nb->nodes.size() == 1u && nb->nodes[0] == 2u, "neighbourhood filtered");

  auto path = client.shortest_path(*g, 2u, 4u, true, std::vector<uint32_t>{});
  require(path.has_value() && path->has_value() && (*path)->size() == 2u, "shortest_path");
  require((**path)[0].node == 2u && !(**path)[0].edge.has_value(), "origin step");
  require((**path)[1].node == 4u && (**path)[1].edge.has_value() && *(**path)[1].edge == 2u, "target step");

  auto bundles = client.compute_bundles(*g);
  require(bundles.has_value() && bundles->size() == 2u, "compute_bundles");
  require((*bundles)[0].fromCluster == 0u && (*bundles)[0].toCluster == 1u, "bundle endpoints");

  // 4. Explicit close + use-after-close rejection
  auto destroyed = client.destroy_graph(*g);
  require(destroyed.has_value(), "destroy_graph");
  require(!client.graph_stats(*g).has_value(), "use-after-close rejected");

  // 5. Malformed wire payload rejected
  const std::vector<uint8_t> truncated{1u, 2u, 3u};
  auto bad_wire = router->invoke_sync(NV_MOD_GRAPH_LAYOUT_SERVICE_ID,
                                      NV_MOD_GRAPH_LAYOUT_METHOD_CREATE_GRAPH, truncated);
  require(!bad_wire.has_value(), "truncated wire rejected");

  router->shutdown();
  if (unregister_fn != nullptr) unregister_fn();

  std::cout << "graph-layout C++ GraphLayoutClient live libnv_runtime tests passed\n";
  return 0;
}
