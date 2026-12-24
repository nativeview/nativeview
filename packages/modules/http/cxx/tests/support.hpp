// Loopback server and native module access shared by the C++ client tests.
#pragma once

#include <nv/host/runtime_session.hpp>
#include <nv/host/service_transport.hpp>
#include <nv/http/HttpHybridSpec.generated.hpp>

#include <arpa/inet.h>
#include <atomic>
#include <chrono>
#include <condition_variable>
#include <csignal>
#include <cstdint>
#include <cstdlib>
#include <cstring>
#include <dlfcn.h>
#include <filesystem>
#include <functional>
#include <iostream>
#include <memory>
#include <mutex>
#include <netinet/in.h>
#include <optional>
#include <string>
#include <string_view>
#include <sys/socket.h>
#include <thread>
#include <unistd.h>
#include <vector>

namespace http_test {

inline void require(bool cond, const char* msg) {
  if (!cond) {
    std::cerr << "FAIL: " << msg << "\n";
    std::abort();
  }
}

inline std::filesystem::path find_repo_root() {
  std::error_code ec;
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

inline std::string dylib_name(const char* stem) {
#if defined(__APPLE__)
  return std::string("lib") + stem + ".dylib";
#else
  return std::string("lib") + stem + ".so";
#endif
}

inline std::string resolve_lib(const char* env_var, const char* stem) {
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

class LocalHttpServer {
 public:
  /// `handle` serves one accepted connection, which is closed afterwards.
  explicit LocalHttpServer(std::function<void(int)> handle) : handle_(std::move(handle)) {
    // Clients that hang up mid-response are part of the tests.
    ::signal(SIGPIPE, SIG_IGN);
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

  ~LocalHttpServer() {
    stop_.store(true);
    // A last connection wakes `accept` on every platform; closing its socket would race with it.
    const int wake = ::socket(AF_INET, SOCK_STREAM, 0);
    sockaddr_in addr{};
    addr.sin_family = AF_INET;
    addr.sin_port = htons(port_);
    addr.sin_addr.s_addr = ::inet_addr("127.0.0.1");
    ::connect(wake, reinterpret_cast<sockaddr*>(&addr), sizeof(addr));
    if (thread_.joinable()) thread_.join();
    ::close(wake);
    ::close(fd_);
    for (auto& worker : workers_) worker.join();
  }

  std::string url(const std::string& path) const {
    return "http://127.0.0.1:" + std::to_string(port_) + path;
  }

 private:
  void serve() {
    while (!stop_.load()) {
      sockaddr_in client{};
      socklen_t len = sizeof(client);
      int cfd = ::accept(fd_, reinterpret_cast<sockaddr*>(&client), &len);
      if (cfd < 0) break;
      if (stop_.load()) {
        ::close(cfd);
        break;
      }
      workers_.emplace_back([this, cfd]() {
        handle_(cfd);
        ::close(cfd);
      });
    }
  }

  std::function<void(int)> handle_;
  std::vector<std::thread> workers_;
  int fd_ = -1;
  uint16_t port_ = 0;
  std::atomic<bool> stop_{false};
  std::thread thread_;
};

/// Reads a request head and its body, which is returned without its chunked framing.
inline std::string read_request(int fd) {
  std::string raw;
  size_t at = 0;
  const auto more = [&]() {
    char buf[4096];
    const ssize_t n = ::read(fd, buf, sizeof(buf));
    if (n > 0) raw.append(buf, static_cast<size_t>(n));
    return n > 0;
  };
  const auto line = [&]() -> std::optional<std::string> {
    size_t end = 0;
    while ((end = raw.find("\r\n", at)) == std::string::npos) {
      if (!more()) return std::nullopt;
    }
    auto text = raw.substr(at, end - at);
    at = end + 2;
    return text;
  };
  const auto take = [&](size_t size) {
    while (raw.size() < at + size && more()) {
    }
    auto bytes = raw.substr(at, size);
    at += size;
    return bytes;
  };

  std::string request;
  size_t length = 0;
  bool chunked = false;
  for (auto text = line(); text.has_value(); text = line()) {
    request += *text + "\r\n";
    if (text->empty()) break;
    if (text->rfind("Content-Length: ", 0) == 0) length = std::stoul(text->substr(16));
    if (*text == "Transfer-Encoding: chunked") chunked = true;
  }
  if (!chunked) return request + take(length);
  for (auto size = line(); size.has_value() && *size != "0"; size = line()) {
    request += take(std::stoul(*size, nullptr, 16));
    line();
  }
  return request;
}

/// Sends everything; returns false once the client went away.
inline bool write_all(int fd, std::string_view data) {
  while (!data.empty()) {
    const ssize_t n = ::send(fd, data.data(), data.size(), 0);
    if (n <= 0) return false;
    data.remove_prefix(static_cast<size_t>(n));
  }
  return true;
}

/// The native module, linked through CMake or loaded from `target/debug`, accepting loopback URLs.
class LiveModule {
 public:
  /// Returns null when the module has not been built.
  static std::unique_ptr<LiveModule> open() {
    void* runtime = RTLD_DEFAULT;
    void* module = RTLD_DEFAULT;
    if (dlsym(runtime, "nv_runtime_get_interface") == nullptr ||
        dlsym(module, "nv_mod_http_set_allow_loopback") == nullptr) {
      const std::string rt_path = resolve_lib("NV_RUNTIME_LIB", "nv_runtime");
      const std::string mod_path = resolve_lib("NV_HTTP_DYLIB", "nativeview_http");
      if (rt_path.empty() || mod_path.empty()) return nullptr;
      runtime = dlopen(rt_path.c_str(), RTLD_NOW | RTLD_GLOBAL);
      require(runtime != nullptr, dlerror());
      module = dlopen(mod_path.c_str(), RTLD_NOW | RTLD_LOCAL);
      require(module != nullptr, dlerror());
    }
    auto live = std::unique_ptr<LiveModule>(new LiveModule());
    const auto get_interface = reinterpret_cast<const NvRuntimeApi* (*)(uint32_t)>(
        dlsym(runtime, "nv_runtime_get_interface"));
    const auto allow_loopback =
        reinterpret_cast<int32_t (*)(uint8_t)>(dlsym(module, "nv_mod_http_set_allow_loopback"));
    live->unregister_ =
        reinterpret_cast<void (*)()>(dlsym(module, "nv_mod_http_unregister_runtime"));
    require(get_interface != nullptr && allow_loopback != nullptr, "resolve module symbols");
    require(allow_loopback(1u) == 0, "nv_mod_http_set_allow_loopback");
    const NvRuntimeApi* api = get_interface(NV_RUNTIME_ABI_VERSION);
    require(api != nullptr, "nv_runtime_get_interface");
    live->session_ = nv::host::RuntimeSession::create(
        api, nv::host::RuntimeSession::default_config(1u, 390.0f, 844.0f, 2.0f));
    require(live->session_.has_value(), "RuntimeSession::create");
    live->router_ = std::make_shared<nv::host::RuntimeRouterTransport>(*live->session_);
    return live;
  }

  ~LiveModule() {
    if (router_) router_->shutdown();
    if (unregister_ != nullptr) unregister_();
  }

  nv::hybrid::HttpClient client() const { return nv::hybrid::HttpClient(router_); }

 private:
  LiveModule() = default;
  // The router borrows the session, so it is declared, and destroyed, in this order.
  std::optional<nv::host::RuntimeSession> session_;
  std::shared_ptr<nv::host::RuntimeRouterTransport> router_;
  void (*unregister_)() = nullptr;
};

/// Runs an asynchronous call and waits for its result.
template <typename T, typename Start>
nv::host::Expected<T, nv::host::DirectError> wait_for(Start start) {
  using Result = nv::host::Expected<T, nv::host::DirectError>;
  std::mutex mu;
  std::condition_variable cv;
  std::optional<Result> result;
  const auto handle = start([&](Result value) {
    std::lock_guard<std::mutex> lock(mu);
    result.emplace(std::move(value));
    cv.notify_one();
  });
  std::unique_lock<std::mutex> lock(mu);
  require(cv.wait_for(lock, std::chrono::seconds(30), [&]() { return result.has_value(); }),
          "asynchronous call completes");
  return std::move(*result);
}

inline nv::host::Expected<nv::hybrid::HttpResponse, nv::host::DirectError> send_blocking(
    const nv::hybrid::HttpClient& client, const nv::hybrid::HttpRequest& req) {
  return wait_for<nv::hybrid::HttpResponse>(
      [&](auto done) { return client.send(req, std::move(done)); });
}

}  // namespace http_test
