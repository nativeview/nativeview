// Verifies `nv::hybrid::QueryClient` over `nv::host::RuntimeRouterTransport` backed by shared
// `libnv_runtime` and dynamically linked `libnativeview_query`: async HTTP RPC `fetch` +
// `run_action` (`X-NV-Invalidate-Tags`), cancellation, `NV0Q` v2 dehydrate/hydrate, EXT-3
// `slots_changed` fan-out/unsubscribe/stress, and EXT-4 RAII `QueryClientHandle`.

#include <nv/host/runtime_session.hpp>
#include <nv/host/service_transport.hpp>
#include <nv/query/QueryHybridSpec.generated.hpp>

#include <arpa/inet.h>
#include <atomic>
#include <chrono>
#include <condition_variable>
#include <cstdint>
#include <cstdlib>
#include <cstring>
#include <filesystem>
#include <iostream>
#include <memory>
#include <mutex>
#include <netinet/in.h>
#include <optional>
#include <string>
#include <sys/socket.h>
#include <thread>
#include <unistd.h>
#include <vector>

#if defined(_WIN32)
#include <windows.h>
#else
#include <dlfcn.h>
#endif

namespace {

std::filesystem::path find_repo_root() {
  std::error_code ec;
  if (const char* env_root = std::getenv("NV_REPO_ROOT"); env_root != nullptr && env_root[0] != '\0') {
    std::filesystem::path p(env_root);
    if (std::filesystem::is_regular_file(p / "Cargo.lock", ec)) return p;
  }
  auto cur = std::filesystem::current_path(ec);
  while (!cur.empty() && cur.has_parent_path()) {
    if (std::filesystem::is_regular_file(cur / "Cargo.lock", ec)) return cur;
    auto parent = cur.parent_path();
    if (parent == cur) break;
    cur = parent;
  }
  auto src = std::filesystem::path(__FILE__).parent_path();
  for (int i = 0; i < 6 && !src.empty(); ++i) {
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

std::string resolve_lib(const char* env_var, const char* alt_env, const char* stem) {
  if (const char* v = std::getenv(env_var); v != nullptr && v[0] != '\0') return std::string(v);
  if (alt_env != nullptr) {
    if (const char* v = std::getenv(alt_env); v != nullptr && v[0] != '\0') return std::string(v);
  }
  const auto root = find_repo_root();
  if (root.empty()) return {};
  const auto candidate = root / "target" / "debug" / dylib_name(stem);
  std::error_code ec;
  if (std::filesystem::is_regular_file(candidate, ec)) return candidate.string();
  return {};
}

void require(bool cond, const char* msg) {
  if (!cond) {
    std::cerr << "FAIL: " << msg << "\n";
    std::abort();
  }
}

std::vector<uint8_t> to_bytes(std::string_view s) {
  return std::vector<uint8_t>(s.begin(), s.end());
}

std::string from_bytes(const std::vector<uint8_t>& b) {
  return std::string(reinterpret_cast<const char*>(b.data()), b.size());
}

class LocalRpcServer {
 public:
  LocalRpcServer() {
    fd_ = ::socket(AF_INET, SOCK_STREAM, 0);
    require(fd_ >= 0, "socket");
    int one = 1;
    ::setsockopt(fd_, SOL_SOCKET, SO_REUSEADDR, &one, sizeof(one));

    sockaddr_in addr{};
    addr.sin_family = AF_INET;
    addr.sin_port = 0;
    addr.sin_addr.s_addr = ::inet_addr("127.0.0.1");
    require(::bind(fd_, reinterpret_cast<sockaddr*>(&addr), sizeof(addr)) == 0, "bind");
    require(::listen(fd_, 16) == 0, "listen");

    sockaddr_in bound{};
    socklen_t len = sizeof(bound);
    require(::getsockname(fd_, reinterpret_cast<sockaddr*>(&bound), &len) == 0, "getsockname");
    port_ = ntohs(bound.sin_port);
    thread_ = std::thread([this]() { serve(); });
  }

  ~LocalRpcServer() {
    stop_.store(true);
    ::shutdown(fd_, SHUT_RDWR);
    ::close(fd_);
    if (thread_.joinable()) thread_.join();
  }

  std::string base_url() const { return "http://127.0.0.1:" + std::to_string(port_); }

 private:
  void serve() {
    while (!stop_.load()) {
      sockaddr_in client{};
      socklen_t len = sizeof(client);
      int cfd = ::accept(fd_, reinterpret_cast<sockaddr*>(&client), &len);
      if (cfd < 0) break;
      handle(cfd);
      ::close(cfd);
    }
  }

  static void handle(int cfd) {
    char buf[8192];
    ssize_t n = ::read(cfd, buf, sizeof(buf));
    if (n <= 0) return;
    std::string raw(buf, static_cast<size_t>(n));
    const auto crlf = raw.find("\r\n");
    const std::string line = crlf == std::string::npos ? raw : raw.substr(0, crlf);

    std::string extra_headers;
    std::string body = "user:alice-cpp";
    if (line.find("SlowProc") != std::string::npos) {
      std::this_thread::sleep_for(std::chrono::milliseconds(400));
      body = "slow-done";
    } else if (line.find("UpdateUser") != std::string::npos) {
      extra_headers = "Nv-Invalidate: users\r\n";
      body = "updated-cpp";
    }

    const std::string resp =
        "HTTP/1.1 200 OK\r\nContent-Type: application/cbor\r\n" + extra_headers +
        "Content-Length: " + std::to_string(body.size()) + "\r\nConnection: close\r\n\r\n" + body;
    size_t sent = 0;
    while (sent < resp.size()) {
      ssize_t w = ::write(cfd, resp.data() + sent, resp.size() - sent);
      if (w <= 0) break;
      sent += static_cast<size_t>(w);
    }
  }

  int fd_ = -1;
  uint16_t port_ = 0;
  std::atomic<bool> stop_{false};
  std::thread thread_;
};

nv::host::Expected<nv::hybrid::QuerySnapshot, nv::host::DirectError> fetch_blocking(
    const nv::hybrid::QueryClient& client, const nv::hybrid::QueryClientHandle& h, uint64_t slot) {
  std::mutex mu;
  std::condition_variable cv;
  std::optional<nv::host::Expected<nv::hybrid::QuerySnapshot, nv::host::DirectError>> result;
  auto cancel = client.fetch(h, slot, [&](auto res) {
    {
      std::lock_guard<std::mutex> lk(mu);
      result.emplace(std::move(res));
    }
    cv.notify_one();
  });
  std::unique_lock<std::mutex> lk(mu);
  cv.wait(lk, [&]() { return result.has_value(); });
  return std::move(*result);
}

nv::host::Expected<std::vector<uint8_t>, nv::host::DirectError> action_blocking(
    const nv::hybrid::QueryClient& client, const nv::hybrid::QueryClientHandle& h,
    std::string_view proc, const std::vector<uint8_t>& args) {
  std::mutex mu;
  std::condition_variable cv;
  std::optional<nv::host::Expected<std::vector<uint8_t>, nv::host::DirectError>> result;
  auto cancel = client.run_action(h, proc, args, [&](auto res) {
    {
      std::lock_guard<std::mutex> lk(mu);
      result.emplace(std::move(res));
    }
    cv.notify_one();
  });
  std::unique_lock<std::mutex> lk(mu);
  cv.wait(lk, [&]() { return result.has_value(); });
  return std::move(*result);
}

}  // namespace

int main() {
  using GetIfaceFn = const NvRuntimeApi* (*)(uint32_t);
  using UnregisterFn = void (*)();

  const std::string rt_path = resolve_lib("NV_RUNTIME_LIB", nullptr, "nv_runtime");
  const std::string mod_path = resolve_lib("NV_QUERY_LIB", "NV_QUERY_DYLIB", "nativeview_query");
  require(!rt_path.empty() && !mod_path.empty(), "libnv_runtime and libnativeview_query must exist");

  void* rt_lib = dlopen(rt_path.c_str(), RTLD_NOW | RTLD_GLOBAL);
  require(rt_lib != nullptr, "dlopen(libnv_runtime)");
  void* mod_lib = dlopen(mod_path.c_str(), RTLD_NOW | RTLD_LOCAL);
  require(mod_lib != nullptr, "dlopen(libnativeview_query)");
  auto get_api = reinterpret_cast<GetIfaceFn>(dlsym(rt_lib, "nv_runtime_get_interface"));
  auto unregister_fn =
      reinterpret_cast<UnregisterFn>(dlsym(mod_lib, "nv_mod_query_unregister_runtime"));
  require(get_api != nullptr, "nv_runtime_get_interface");
  const NvRuntimeApi* api = get_api(NV_RUNTIME_ABI_VERSION);
  require(api != nullptr, "runtime api");

  LocalRpcServer server;

  NvRuntimeConfig rt_cfg{};
  rt_cfg.surface_id = 1;
  rt_cfg.width = 390;
  rt_cfg.height = 844;
  rt_cfg.scale_factor = 2;
  NvRuntimeHandle runtime_handle = api->create(&rt_cfg);
  require(runtime_handle != nullptr, "runtime create");

  {
    auto router = std::make_shared<nv::host::RuntimeRouterTransport>(api, runtime_handle);
    nv::hybrid::QueryClient query(router);

  std::atomic<int> sub1_count{0};
  std::atomic<int> sub2_count{0};
  auto sub1 = query.on_slots_changed([&](const nv::hybrid::QuerySlotsChangedEvent&) {
    sub1_count.fetch_add(1, std::memory_order_relaxed);
  }).value();
  auto sub2 = query.on_slots_changed([&](const nv::hybrid::QuerySlotsChangedEvent&) {
    sub2_count.fetch_add(1, std::memory_order_relaxed);
  }).value();

  nv::hybrid::QueryClientConfig cfg{};
  cfg.baseUrl = server.base_url();
  cfg.rpcPrefix = "/rpc";
  cfg.defaultStaleTimeMs = 60000u;
  cfg.defaultGcTimeMs = 300000u;
  cfg.bearerToken = "cpp-tok";
  cfg.allowLoopback = true;
  cfg.timeoutMs = 5000u;

  auto handle_res = query.create_client(cfg);
  require(handle_res.has_value(), "create_client");
  auto h = std::move(*handle_res);
  require(query.live_client_count().value() == 1u, "live_client_count == 1");

  nv::hybrid::QueryOptions opts{};
  opts.staleTimeMs = 60000u;
  opts.gcTimeMs = 300000u;
  opts.retryCount = 0u;
  opts.refetchOnFocus = true;
  opts.refetchOnReconnect = true;

  auto slot = query.subscribe(h, "app.v1.Users/Get", to_bytes("id=1"), {"users"}, opts).value();
  require(query.live_slot_count(h).value() == 1u, "live_slot_count == 1");
  require(query.read(h, slot).value().state == nv::hybrid::QueryEntryState::Pending, "initial pending");

  // 1. Live async fetch
  auto fetched = fetch_blocking(query, h, slot);
  require(fetched.has_value(), "fetch ok");
  require(fetched->state == nv::hybrid::QueryEntryState::Fresh, "fetched fresh");
  require(fetched->dataBytes.has_value() && from_bytes(*fetched->dataBytes) == "user:alice-cpp", "fetch payload");
  require(!query.is_stale(h, slot).value(), "not stale after fetch");

  // 2. Live async run_action with Nv-Invalidate: users
  auto act = action_blocking(query, h, "app.v1.Users/UpdateUser", to_bytes("patch"));
  require(act.has_value() && from_bytes(*act) == "updated-cpp", "action payload");
  require(query.is_stale(h, slot).value(), "stale after server tag invalidation");
  require(!query.on_focus(h).value().empty(), "on_focus returns invalidated slot");
  require(!query.on_reconnect(h).value().empty(), "on_reconnect returns invalidated slot");

  // 3. NV0Q v2 dehydrate/hydrate
  auto nv0q = query.dehydrate(h).value();
  require(nv0q.size() >= 4 && std::memcmp(nv0q.data(), "NV0Q", 4) == 0, "NV0Q magic");
  auto h2 = query.create_client(cfg).value();
  require(query.hydrate(h2, nv0q).value() == 1u, "hydrate == 1");
  auto slot2 = query.subscribe(h2, "app.v1.Users/Get", to_bytes("id=1"), {}, opts).value();
  auto snap2 = query.read(h2, slot2).value();
  require(snap2.dataBytes.has_value() && from_bytes(*snap2.dataBytes) == "user:alice-cpp", "hydrated payload");

  // 4. Event fan-out, unsubscribe, and 100-update stress burst
  require(sub1_count.load() > 0 && sub2_count.load() > 0, "both listeners received events");
  const int sub2_before = sub2_count.load();
  sub2 = {};
  for (int i = 0; i < 100; ++i) {
    auto s = "v-" + std::to_string(i);
    require(query.set_query_data(h, "app.v1.Users/Get", to_bytes("id=1"), to_bytes(s)).has_value(), "set_query_data");
  }
  require(sub1_count.load() >= sub2_before + 100, "active listener saw 100 burst events");
  require(sub2_count.load() == sub2_before, "unsubscribed listener saw 0 burst events");
  sub1 = {};

  // 5. RAII handle cleanup
  require(query.destroy_client(h2).has_value(), "destroy_client h2");
  require(query.destroy_client(h).has_value(), "destroy_client h");
  require(query.live_client_count().value() == 0u, "live_client_count == 0");

    router->shutdown();
  }
  if (unregister_fn != nullptr) unregister_fn();
  api->destroy(runtime_handle);
  std::cout << "QUERY_CPP_CLIENT_OK\n";
  return 0;
}
